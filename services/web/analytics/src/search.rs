//! A measured site's Google Search Console data, read as its domain property,
//! `sc-domain:<domain>`, through the deployment's Google credential.

use crate::site::{self, Site};
use alloc::{format, string::String, vec::Vec};
use berm_lang::{Result, Schema, rows, serde_json, sql};
use crabkit::search_console::{
    self, Dimension, Inspection, Performance, Property, Search, Sitemap,
};

/// How long a URL's inspection answers before Google is asked again.
const FRESH: u64 = 3_600_000;
/// Google's URL inspections per property in any 24 hours.
const QUOTA: u64 = 2_000;
const DAY: u64 = 86_400_000;

/// Google's index status of a URL, and whether the deployment's cache
/// answered it.
#[derive(Debug, Schema)]
pub struct Inspected {
    pub inspection: Inspection,
    /// Answered from the cache, not asked of Google on this call.
    pub cached: bool,
    /// When Google answered, RFC 3339.
    pub inspected_at: String,
    /// When Google is next asked about the URL, RFC 3339.
    pub next_update: String,
}

/// The Search Console property of `domain`, a site measured now.
fn property(domain: &str) -> Result<Property> {
    Ok(Property(format!("sc-domain:{}", Site::measured(domain)?)))
}

/// Each value of `by` for `domain`, most clicked first.
pub(crate) fn report(
    domain: &str,
    by: Dimension,
    days: Option<u32>,
    filter: Option<(Dimension, String)>,
    limit: Option<u32>,
) -> Result<Vec<Performance>> {
    let search = Search {
        filter,
        limit: limit.unwrap_or(100).clamp(1, 1_000),
        ..Search::last(days.unwrap_or(28).clamp(1, 480), berm_lang::now(), by)
    };
    property(domain)?.search(&search)
}

pub(crate) fn sitemaps(domain: &str) -> Result<Vec<Sitemap>> {
    property(domain)?.sitemaps()
}

impl Inspected {
    /// Google's index status of `url`, asked at most once an hour, and at
    /// most 2,000 times in any 24 hours across the property's URLs.
    pub(crate) fn url(url: &str) -> Result<Self> {
        let property = property(&site::normalize(url)?)?;
        let now = berm_lang::now();
        let cached = rows::<(String, u64)>(
            "SELECT result, inspected_at FROM inspections WHERE url = ?",
            &(url,),
        )?
        .pop();
        let answer = |(result, at): (String, u64), next: u64| -> Result<Self> {
            Ok(Self {
                inspection: serde_json::from_str(&result)?,
                cached: true,
                inspected_at: search_console::rfc3339(at),
                next_update: search_console::rfc3339(next),
            })
        };
        if let Some((result, at)) = cached.clone().filter(|(_, at)| now < at + FRESH) {
            return answer((result, at), at + FRESH);
        }
        sql(
            "DELETE FROM inspected WHERE at <= ?",
            &serde_json::to_string(&(now.saturating_sub(DAY),))?,
        )?;
        let (used, oldest) = rows::<(u64, Option<u64>)>(
            "SELECT count(*), min(at) FROM inspected WHERE property = ?",
            &(&property.0,),
        )?
        .pop()
        .unwrap_or_default();
        if used >= QUOTA {
            let next = oldest.unwrap_or(now) + DAY;
            return match cached {
                Some(found) => answer(found, next),
                None => Err(format!(
                    "{} used Google's {QUOTA} URL inspections for 24 hours; the next is possible at {}",
                    property.0,
                    search_console::rfc3339(next)
                )
                .into()),
            };
        }
        let inspection = property.inspect(url)?;
        sql(
            "INSERT INTO inspected (property, at) VALUES (?, ?)",
            &serde_json::to_string(&(&property.0, now))?,
        )?;
        sql(
            "INSERT INTO inspections (url, result, inspected_at) VALUES (?, ?, ?)
             ON CONFLICT (url) DO UPDATE SET result = excluded.result, inspected_at = excluded.inspected_at",
            &serde_json::to_string(&(url, serde_json::to_string(&inspection)?, now))?,
        )?;
        Ok(Self {
            inspection,
            cached: false,
            inspected_at: search_console::rfc3339(now),
            next_update: search_console::rfc3339(now + FRESH),
        })
    }
}
