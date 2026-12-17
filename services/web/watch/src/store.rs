//! The pages callers watch and their versions, in service storage, shared by
//! every caller watching a page: `watch_pages`, `watch_versions`, and
//! `watch_profiles` for the X profiles among them.

use berm_lang::{CallError, rows};
use std::{
    collections::BTreeSet,
    sync::{Mutex, PoisonError},
};
use webpage::section::Section;

/// The anchor a version's head is answered under, as a section of its own.
pub const HEAD: &str = "head";

/// A version of a page.
pub struct Version {
    pub id: u64,
    pub url: String,
    /// When it was read, in Unix milliseconds.
    pub at: u64,
    pub title: String,
    /// Its `<title>`, meta description, canonical, robots and JSON-LD types,
    /// one `name: value` a line; empty for a page with no head.
    pub head: String,
    pub markdown: String,
}

impl Version {
    fn from_row(
        (id, url, at, title, head, markdown): (u64, String, u64, String, String, String),
    ) -> Self {
        Self {
            id,
            url,
            at,
            title,
            head,
            markdown,
        }
    }

    /// Its sections: its head first, under [`HEAD`], then its Markdown cut at
    /// its headings.
    pub fn sections(&self) -> Vec<Section> {
        let head = (!self.head.is_empty()).then(|| Section {
            anchor: HEAD.into(),
            heading: String::from("Head"),
            body: self.head.clone(),
        });
        head.into_iter()
            .chain(Section::split(&self.title, &self.markdown))
            .collect()
    }

    /// `url`'s version read at `at` or before, the latest when `at` is absent.
    pub fn at(url: &str, at: Option<u64>) -> Result<Option<Self>, CallError> {
        Ok(rows(
            "SELECT id, url, at, title, head, markdown FROM watch_versions
              WHERE url = ? AND at <= ? ORDER BY id DESC LIMIT 1",
            &(url, at.unwrap_or(u64::MAX >> 1)),
        )?
        .pop()
        .map(Self::from_row))
    }

    /// The version of the same page before this one.
    pub fn previous(&self) -> Result<Option<Self>, CallError> {
        Ok(rows(
            "SELECT id, url, at, title, head, markdown FROM watch_versions
              WHERE url = ? AND id < ? ORDER BY id DESC LIMIT 1",
            &(&self.url, self.id),
        )?
        .pop()
        .map(Self::from_row))
    }

    /// Up to `limit` versions of `urls` after `after`, oldest first.
    pub fn after(after: u64, urls: &[String], limit: u64) -> Result<Vec<Self>, CallError> {
        Ok(rows(
            "SELECT id, url, at, title, head, markdown FROM watch_versions
              WHERE id > ? AND url IN (SELECT value FROM json_each(?)) ORDER BY id LIMIT ?",
            &(after, urls, limit),
        )?
        .into_iter()
        .map(Self::from_row)
        .collect())
    }

    /// The last version written of any page; 0 before the first.
    pub fn last() -> Result<u64, CallError> {
        Ok(
            rows::<(Option<u64>,)>("SELECT max(id) FROM watch_versions", &[(); 0])?
                .pop()
                .and_then(|(id,)| id)
                .unwrap_or(0),
        )
    }
}

/// Keep `url` checked until `until`, on `domain`'s site. Answers whether no
/// caller watched it before.
pub fn want(url: &str, domain: &str, until: u64) -> Result<bool, CallError> {
    let new = rows::<(u8,)>(
        "INSERT INTO watch_pages (url, domain, until) VALUES (?, ?, ?)
         ON CONFLICT (url) DO NOTHING RETURNING 1",
        &(url, domain, until),
    )?;
    rows::<()>(
        "UPDATE watch_pages SET until = max(until, ?) WHERE url = ?",
        &(until, url),
    )?;
    Ok(!new.is_empty())
}

/// Whether some caller watches `url`. The pages watched are read once a call:
/// a site's sitemaps ask about each URL they list.
pub fn wanted(url: &str) -> bool {
    static WANTED: Mutex<Option<(String, BTreeSet<String>)>> = Mutex::new(None);
    let Ok(call) = berm_lang::call_id() else {
        return false;
    };
    let mut wanted = WANTED.lock().unwrap_or_else(PoisonError::into_inner);
    if wanted.as_ref().is_none_or(|(id, _)| *id != call) {
        let urls = rows::<(String,)>("SELECT url FROM watch_pages", &[(); 0])
            .unwrap_or_default()
            .into_iter()
            .map(|(url,)| url)
            .collect();
        *wanted = Some((call, urls));
    }
    wanted.as_ref().is_some_and(|(_, urls)| urls.contains(url))
}

/// Whether `url`'s last read held no text.
pub fn empty(url: &str) -> Result<bool, CallError> {
    Ok(
        rows::<(u8,)>("SELECT empty FROM watch_pages WHERE url = ?", &(url,))?
            .pop()
            .is_some_and(|(empty,)| empty != 0),
    )
}

/// Keep what `url` read as at `now`: a version when its `head` or `markdown`
/// differs from its last, and whether it held no text. Answers the bytes
/// written.
pub fn save(
    url: &str,
    title: &str,
    head: &str,
    markdown: &str,
    now: u64,
) -> Result<usize, CallError> {
    let empty = markdown.trim().is_empty();
    let watched = rows::<(u8,)>(
        "UPDATE watch_pages SET empty = ? WHERE url = ? RETURNING 1",
        &(u8::from(empty), url),
    )?;
    if watched.is_empty() || (empty && head.is_empty()) {
        return Ok(0);
    }
    if Version::at(url, None)?.is_some_and(|last| last.head == head && last.markdown == markdown) {
        return Ok(0);
    }
    rows::<()>(
        "INSERT INTO watch_versions (url, at, title, head, markdown) VALUES (?, ?, ?, ?, ?)",
        &(url, now, title, head, markdown),
    )?;
    Ok(head.len() + markdown.len())
}

/// Up to `limit` X profiles watched and not fetched since `due`, the longest
/// unfetched first.
pub fn profiles(due: u64, retry: u64, limit: u64) -> Result<Vec<String>, CallError> {
    Ok(rows::<(String,)>(
        "SELECT p.url FROM watch_pages p LEFT JOIN watch_profiles f ON f.url = p.url
          WHERE p.domain = ?
            AND (coalesce(f.fetched, 0) < ? OR (f.error IS NOT NULL AND f.fetched < ?))
          ORDER BY coalesce(f.fetched, 0) LIMIT ?",
        &(crate::x::DOMAIN, due, retry, limit),
    )?
    .into_iter()
    .map(|(url,)| url)
    .collect())
}

/// Record that the X profile `url` was fetched at `now`, and why it failed.
pub fn fetched(url: &str, now: u64, error: Option<&str>) -> Result<(), CallError> {
    rows::<()>(
        "INSERT INTO watch_profiles (url, fetched, error) VALUES (?, ?, ?)
         ON CONFLICT (url) DO UPDATE SET fetched = excluded.fetched, error = excluded.error",
        &(url, now, error),
    )?;
    Ok(())
}

/// When the X profile `url` was last fetched, and why that fetch failed.
pub fn profile(url: &str) -> Result<Option<(u64, Option<String>)>, CallError> {
    Ok(rows::<(u64, Option<String>)>(
        "SELECT fetched, error FROM watch_profiles WHERE url = ?",
        &(url,),
    )?
    .pop())
}

/// Stop checking the pages no caller named by `now`, dropping their versions.
/// Answers their URLs, and the sites left with no page watched.
pub fn expire(now: u64) -> Result<(Vec<String>, Vec<String>), CallError> {
    let expired = rows::<(String, String)>(
        "DELETE FROM watch_pages WHERE until < ? RETURNING url, domain",
        &(now,),
    )?;
    let urls: Vec<String> = expired.iter().map(|(url, _)| url.clone()).collect();
    rows::<()>(
        "DELETE FROM watch_versions WHERE url IN (SELECT value FROM json_each(?))",
        &(&urls,),
    )?;
    rows::<()>(
        "DELETE FROM watch_profiles WHERE url IN (SELECT value FROM json_each(?))",
        &(&urls,),
    )?;
    let domains: BTreeSet<String> = expired.into_iter().map(|(_, domain)| domain).collect();
    let domains: Vec<String> = domains.into_iter().collect();
    let left = rows::<(String,)>(
        "SELECT value FROM json_each(?)
          WHERE value NOT IN (SELECT domain FROM watch_pages)",
        &(&domains,),
    )?
    .into_iter()
    .map(|(domain,)| domain)
    .collect();
    Ok((urls, left))
}

/// Drop versions read before `before`, keeping each page's last.
pub fn prune(before: u64) -> Result<(), CallError> {
    rows::<()>(
        "DELETE FROM watch_versions WHERE at < ?
            AND id NOT IN (SELECT max(id) FROM watch_versions GROUP BY url)",
        &(before,),
    )?;
    Ok(())
}
