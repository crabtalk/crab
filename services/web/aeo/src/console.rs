use berm_lang::{Result, Schema, serde_json, tool};
use search_console::{Dimension, Inspection, Performance, Property, Search, Sitemap};

/// Search queries
///
/// Clicks, impressions, click-through rate and average position in Google
/// Search for each query that showed this site, most clicked first. Search
/// Console data lags two to three days.
#[tool(
    access = "public",
    query,
    catalog = "google.search-console",
    prompt = "what did people search to find my site this month",
    prompt = "which searches show my pricing page but rarely get clicked",
    budget(cpu = 20000, read = 1, written = 1, memory = 16)
)]
pub fn queries(
    /// Days back from today, 1 to 480. Defaults to 28.
    days: Option<u32>,
    /// Only searches that showed this page, as its full URL.
    page: Option<String>,
    /// Most rows, 1 to 1,000. Defaults to 100.
    limit: Option<u32>,
) -> Result<Vec<Performance>> {
    report(
        Dimension::Query,
        days,
        page.map(|page| (Dimension::Page, page)),
        limit,
    )
}

/// Search performance by page
///
/// Clicks, impressions, click-through rate and average position in Google
/// Search for each page of this site, most clicked first. Search Console data
/// lags two to three days.
#[tool(
    access = "public",
    query,
    catalog = "google.search-console",
    prompt = "which of my pages get the most clicks from Google",
    prompt = "which page ranks for the search hosting mcp server",
    budget(cpu = 20000, read = 1, written = 1, memory = 16)
)]
pub fn pages(
    /// Days back from today, 1 to 480. Defaults to 28.
    days: Option<u32>,
    /// Only pages shown for this exact search query.
    query: Option<String>,
    /// Most rows, 1 to 1,000. Defaults to 100.
    limit: Option<u32>,
) -> Result<Vec<Performance>> {
    report(
        Dimension::Page,
        days,
        query.map(|query| (Dimension::Query, query)),
        limit,
    )
}

/// How long a URL's inspection answers before Google is asked again.
const FRESH: u64 = 3_600_000;
/// Google's URL inspections per property in any 24 hours.
const QUOTA: u64 = 2_000;
const DAY: u64 = 86_400_000;

/// Google's index status of a URL, and whether this deployment's cache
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

/// Inspect a URL in Google's index
///
/// Whether Google indexed a page of this site and why, when it last crawled
/// it, and the canonical Google chose. Google is asked about a URL at most
/// once an hour, and 2,000 times a day across all URLs; between, the last
/// answer is returned, marked cached, with when it updates next.
#[tool(
    access = "public",
    catalog = "google.search-console",
    prompt = "is my new blog post indexed by Google yet",
    budget(cpu = 20000, read = 8000, written = 4100, memory = 16)
)]
pub fn inspect(
    /// The page's full URL, within this site.
    url: String,
) -> Result<Inspected> {
    let now = berm_lang::now();
    let cached = berm_lang::rows::<(String, u64)>(
        "SELECT result, inspected_at FROM inspections WHERE url = ?",
        &(&url,),
    )?
    .pop();
    let answer = |(result, at): (String, u64), next: u64| -> Result<Inspected> {
        Ok(Inspected {
            inspection: serde_json::from_str(&result)?,
            cached: true,
            inspected_at: search_console::rfc3339(at),
            next_update: search_console::rfc3339(next),
        })
    };
    if let Some((result, at)) = cached.clone().filter(|(_, at)| now < at + FRESH) {
        return answer((result, at), at + FRESH);
    }
    berm_lang::sql(
        "DELETE FROM inspected WHERE at <= ?",
        &serde_json::to_string(&(now.saturating_sub(DAY),))?,
    )?;
    let (used, oldest) = berm_lang::rows::<(u64, Option<u64>)>(
        "SELECT count(*), min(at) FROM inspected",
        &[0u8; 0],
    )?
    .pop()
    .unwrap_or_default();
    if used >= QUOTA {
        let next = oldest.unwrap_or(now) + DAY;
        return match cached {
            Some(found) => answer(found, next),
            None => Err(format!(
                "this site used Google's {QUOTA} URL inspections for 24 hours; the next is possible at {}",
                search_console::rfc3339(next)
            )
            .into()),
        };
    }
    let inspection = property()?.inspect(&url)?;
    berm_lang::sql(
        "INSERT INTO inspected (at) VALUES (?)",
        &serde_json::to_string(&(now,))?,
    )?;
    berm_lang::sql(
        "INSERT INTO inspections (url, result, inspected_at) VALUES (?, ?, ?)
         ON CONFLICT (url) DO UPDATE SET result = excluded.result, inspected_at = excluded.inspected_at",
        &serde_json::to_string(&(&url, serde_json::to_string(&inspection)?, now))?,
    )?;
    Ok(Inspected {
        inspection,
        cached: false,
        inspected_at: search_console::rfc3339(now),
        next_update: search_console::rfc3339(now + FRESH),
    })
}

/// Submitted sitemaps
///
/// The sitemaps submitted for this site, when Google last read each, the URLs
/// it lists, and its errors and warnings.
#[tool(
    access = "public",
    query,
    catalog = "google.search-console",
    prompt = "has Google read my sitemap and did it find errors",
    budget(cpu = 20000, read = 1, written = 1, memory = 16)
)]
pub fn sitemaps() -> Result<Vec<Sitemap>> {
    property()?.sitemaps()
}

fn property() -> Result<Property> {
    Ok(Property(berm_lang::var("property")?))
}

fn report(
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
    property()?.search(&search)
}
