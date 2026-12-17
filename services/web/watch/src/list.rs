//! The pages a caller watches and how far it read their changes, in caller
//! storage.

use berm_lang::{CallError, caller_storage};
use url::Url;

/// The most pages a caller watches.
pub const PAGES: u64 = 20;

/// The key of the last version a caller acknowledged.
const READ: &str = "read";

/// A page a caller watches.
pub struct Entry {
    /// The page's URL, without a fragment.
    pub url: String,
    /// The anchor of the one section watched; empty for the whole page.
    pub section: String,
    /// The last version written before it was watched.
    pub after: u64,
}

impl Entry {
    /// The page `given` names: an absolute HTTP or HTTPS URL, its fragment the
    /// section watched; an X profile as `https://x.com/{handle}`.
    pub fn parse(given: &str) -> Result<(Url, String), CallError> {
        let mut url = Url::parse(given.trim())
            .ok()
            .filter(|url| matches!(url.scheme(), "http" | "https") && url.host_str().is_some())
            .ok_or_else(|| CallError::Failed(format!("{given} is not an HTTP or HTTPS URL")))?;
        let section = url.fragment().unwrap_or_default().to_owned();
        url.set_fragment(None);
        if let Some(profile) = crate::x::profile(&url).and_then(|profile| Url::parse(&profile).ok())
        {
            url = profile;
        }
        Ok((url, section))
    }

    /// The page as the caller named it, its section as the fragment.
    pub fn named(&self) -> String {
        match self.section.as_str() {
            "" => self.url.clone(),
            section => format!("{}#{section}", self.url),
        }
    }

    /// Every page the caller watches, by URL.
    pub fn all() -> Result<Vec<Self>, CallError> {
        Ok(caller_storage::rows::<(String, String, u64)>(
            "SELECT url, section, after FROM pages ORDER BY url, section",
            &[(); 0],
        )?
        .into_iter()
        .map(|(url, section, after)| Self {
            url,
            section,
            after,
        })
        .collect())
    }

    /// Watch `url`'s `section`, versions up to `after` written before. Refused
    /// past [`PAGES`]; one already watched is left as it is.
    pub fn add(url: &str, section: &str, after: u64, now: u64) -> Result<(), CallError> {
        let watched = caller_storage::rows::<(u64,)>("SELECT count(*) FROM pages", &[(); 0])?
            .pop()
            .map_or(0, |(count,)| count);
        let known = !caller_storage::rows::<(u8,)>(
            "SELECT 1 FROM pages WHERE url = ? AND section = ?",
            &(url, section),
        )?
        .is_empty();
        if !known && watched >= PAGES {
            return Err(CallError::Failed(format!(
                "a caller watches at most {PAGES} pages; unwatch one first"
            )));
        }
        caller_storage::rows::<()>(
            "INSERT INTO pages (url, section, after, created_at) VALUES (?, ?, ?, ?)
             ON CONFLICT (url, section) DO NOTHING",
            &(url, section, after, now),
        )?;
        Ok(())
    }

    /// Stop watching `url`'s `section`.
    pub fn remove(url: &str, section: &str) -> Result<(), CallError> {
        caller_storage::rows::<()>(
            "DELETE FROM pages WHERE url = ? AND section = ?",
            &(url, section),
        )?;
        Ok(())
    }
}

/// The last version the caller acknowledged; 0 before the first.
pub fn read() -> Result<u64, CallError> {
    Ok(caller_storage::get::<u64>(READ)?.unwrap_or(0))
}

/// Acknowledge every version up to `id`.
pub fn acknowledge(id: u64) -> Result<(), CallError> {
    if id > read()? {
        caller_storage::set(READ, &id)?;
    }
    Ok(())
}
