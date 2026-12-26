//! The pages callers watch and their versions, in service storage, shared by
//! every caller watching a page: `watch_pages` and `watch_versions`.

use berm_lang::{CallError, rows};
use crabkit::{crawl, webpage::section::Section};
use std::{
    collections::BTreeSet,
    sync::{Mutex, PoisonError},
};

/// The anchor a version's head is answered under, as a section of its own.
pub const HEAD: &str = "head";

/// The most versions a run drops.
const DROPPED: usize = 400;

/// The most pages a run stops checking, each a row in four tables.
const EXPIRED: usize = 100;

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
    let watched = rows::<(u8,)>(
        "UPDATE watch_pages SET until = max(until, ?) WHERE url = ? RETURNING 1",
        &(until, url),
    )?;
    if !watched.is_empty() {
        return Ok(false);
    }
    let new = rows::<(u8,)>(
        "INSERT INTO watch_pages (url, domain, until) VALUES (?, ?, ?)
         ON CONFLICT (url) DO NOTHING RETURNING 1",
        &(url, domain, until),
    )?;
    Ok(!new.is_empty())
}

/// A watched page as last checked.
pub struct Checked {
    /// The status its last fetch answered, 0 when nothing was answered;
    /// `None` before its first fetch.
    pub status: Option<u16>,
    /// When it was last fetched, in Unix milliseconds.
    pub fetched: Option<u64>,
    /// Why nothing was answered, when `status` is 0.
    pub error: Option<String>,
    /// When its latest version was read, in Unix milliseconds.
    pub changed: Option<u64>,
    /// Whether its last read held no text.
    pub empty: bool,
}

impl Checked {
    /// `url` as last checked.
    pub fn of(url: &str) -> Result<Self, CallError> {
        let (status, fetched, error, changed, empty) =
            rows::<(Option<u16>, Option<u64>, Option<String>, Option<u64>, u8)>(
                "SELECT p.status, p.fetched, p.error,
                    (SELECT at FROM watch_versions WHERE url = ?1 ORDER BY id DESC LIMIT 1),
                    coalesce((SELECT empty FROM watch_pages WHERE url = ?1), 0)
               FROM (SELECT 1) LEFT JOIN crawl_pages p ON p.url = ?1",
                &(url,),
            )?
            .pop()
            .unwrap_or_default();
        Ok(Self {
            status,
            fetched,
            error,
            changed,
            empty: empty != 0,
        })
    }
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

/// Drop the pages no caller named by `now` with their versions, and the
/// versions read before `before` but each page's last, [`DROPPED`] versions and
/// [`EXPIRED`] pages at most. Answers whether it dropped any.
pub fn expire(now: u64, before: u64) -> Result<bool, CallError> {
    let versions = rows::<(u8,)>(
        "DELETE FROM watch_versions WHERE id IN (
           SELECT v.id FROM watch_pages p JOIN watch_versions v ON v.url = p.url
            WHERE p.until < ? LIMIT ?)
         RETURNING 1",
        &(now, DROPPED),
    )?;
    if versions.len() == DROPPED {
        return Ok(true);
    }
    let expired = rows::<(String, String)>(
        "DELETE FROM watch_pages WHERE url IN (SELECT url FROM watch_pages WHERE until < ? LIMIT ?)
         RETURNING url, domain",
        &(now, EXPIRED),
    )?;
    if !expired.is_empty() {
        let (urls, domains): (Vec<String>, BTreeSet<String>) = expired.into_iter().unzip();
        crawl::unlist(&urls)?;
        let left: Vec<String> = rows::<(String,)>(
            "SELECT value FROM json_each(?)
              WHERE value NOT IN (SELECT domain FROM watch_pages)",
            &(&domains,),
        )?
        .into_iter()
        .map(|(domain,)| domain)
        .collect();
        crawl::unwatch(&left)?;
        return Ok(true);
    }
    let old = rows::<(u8,)>(
        "DELETE FROM watch_versions WHERE id IN (
           SELECT v.id FROM watch_versions v WHERE v.at < ? AND EXISTS (
             SELECT 1 FROM watch_versions n WHERE n.url = v.url AND n.id > v.id) LIMIT ?)
         RETURNING 1",
        &(before, DROPPED),
    )?;
    Ok(!old.is_empty())
}
