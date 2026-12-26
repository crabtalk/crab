use crate::{
    channels::{By, Channels, Model},
    cloudflare::Cloudflare,
    funnel::Funnel,
    journey::Journey,
    owner,
    period::Window,
    search::{self, Inspected},
    site::{self, Site},
    stats::{Interval, Stats},
    stripe::{Stripe, Synced},
    track::{self, Tracked, Utm},
};
use alloc::{string::String, vec::Vec};
use berm_lang::{Result, tool};
use crabkit::{
    cloudflare_analytics::traffic::Traffic,
    search_console::{Dimension, Performance, Sitemap},
};

/// Add a site
///
/// Measure a domain: its snippet's page views and events are recorded from
/// now on. Adding a removed site measures it again.
#[tool(
    access = "public",
    catalog = "web.analytics-add-site",
    prompt = "Add bezel.gallery to my analytics.",
    budget(read = 10, written = 10, memory = 16)
)]
pub fn add_site(domain: String) -> Result<Site> {
    owner()?;
    Site::add(&domain)
}

/// Remove a site
///
/// Stop recording a domain's page views and events, keeping what it recorded.
#[tool(
    access = "public",
    catalog = "web.analytics-remove-site",
    prompt = "Stop measuring bezel.gallery.",
    budget(read = 10, written = 10, memory = 16)
)]
pub fn remove_site(domain: String) -> Result<Site> {
    owner()?;
    Site::remove(&domain)
}

/// List the sites
///
/// The domains this deployment measures, and those it stopped measuring.
#[tool(
    query,
    access = "public",
    catalog = "web.analytics-sites",
    prompt = "Which sites does crabtalk/analytics measure?",
    budget(read = 1000, written = 1, memory = 16)
)]
pub fn sites() -> Result<Vec<Site>> {
    Site::all()
}

/// Track a website visit
///
/// Record a page view, or a named event such as a click, from a measured
/// site's snippet.
#[tool(
    access = "anonymous",
    catalog = "web.analytics-track",
    budget(read = 20, written = 20, memory = 16)
)]
pub fn track(
    domain: String,
    visitor: Option<String>,
    session: String,
    path: String,
    referrer: Option<String>,
    utm: Option<Utm>,
    /// A named event, such as `subscribe_click`, in place of a page view.
    event: Option<String>,
) -> Result<Tracked> {
    Tracked::record(
        &domain,
        visitor,
        &session,
        &path,
        referrer.as_deref(),
        utm.unwrap_or_default(),
        event.as_deref(),
    )
}

/// Record a backend event
///
/// Record a named event, such as a signup, for a visitor of a measured site,
/// from the owner's backend.
#[tool(
    access = "public",
    catalog = "web.analytics-event",
    prompt = "Record a signup for this visitor on crabtalk.ai.",
    budget(read = 20, written = 20, memory = 16)
)]
pub fn event(domain: String, visitor: String, session: String, name: String) -> Result<()> {
    owner()?;
    track::event(&domain, &visitor, &session, &name)
}

/// Measure a website funnel
///
/// Count visitors who completed two to eight page or event steps in order.
#[tool(
    query,
    access = "public",
    catalog = "web.analytics-funnel",
    prompt = "How many visitors went from crabtalk.ai's pricing page to the subscribe click last week?",
    budget(cpu = 500000, read = 100000, written = 1, memory = 32)
)]
pub fn funnel(
    steps: Vec<String>,
    /// Inclusive Unix timestamp in seconds.
    since: u64,
    /// Exclusive Unix timestamp in seconds. Defaults to now.
    until: Option<u64>,
    /// One site; every site when left out.
    domain: Option<String>,
) -> Result<Funnel> {
    let domain = domain.as_deref().map(site::normalize).transpose()?;
    Funnel::report(steps, Window::new(since, until)?, domain.as_deref())
}

/// Attribute visitors and Stripe revenue
///
/// Use first or last touch for the reporting window. Revenue is as far as
/// Stripe was synced.
#[tool(
    query,
    access = "public",
    catalog = "web.analytics-channels",
    prompt = "Which channels brought crabtalk.ai's paying customers this month, first touch?",
    budget(cpu = 500000, read = 100000, written = 1, memory = 32)
)]
pub fn channels(
    /// Inclusive Unix timestamp in seconds.
    since: u64,
    model: Model,
    /// Group by channel (default), source, medium, campaign, or landing page.
    by: Option<By>,
    /// Exclusive Unix timestamp in seconds. Defaults to now.
    until: Option<u64>,
    /// One site; every site when left out.
    domain: Option<String>,
) -> Result<Channels> {
    let domain = domain.as_deref().map(site::normalize).transpose()?;
    let mut report = Channels::report(
        Window::new(since, until)?,
        model,
        by.unwrap_or_default(),
        domain.as_deref(),
    )?;
    report.revenue_synced_through = Some(Stripe::synced_through()?).filter(|through| *through > 0);
    Ok(report)
}

/// Report Cloudflare traffic
///
/// Read daily HTML page views, visits, top paths and referrers Cloudflare
/// served for a site.
#[tool(
    access = "public",
    catalog = "web.analytics-cloudflare-traffic",
    prompt = "Show Cloudflare's visits and top pages for crabtalk.ai last week.",
    budget(cpu = 50000, read = 10, written = 10, memory = 32)
)]
pub fn cloudflare_traffic(
    domain: String,
    /// Inclusive Unix timestamp in seconds.
    since: u64,
    /// Exclusive Unix timestamp in seconds. Defaults to now.
    until: Option<u64>,
) -> Result<Traffic> {
    Cloudflare::traffic(&domain, Window::new(since, until)?)
}

/// Search queries for a site
///
/// Clicks, impressions, click-through rate and average position in Google
/// Search for each query that showed a measured site, most clicked first.
/// Search Console data lags two to three days.
#[tool(
    query,
    access = "public",
    catalog = "google.search-console",
    prompt = "What did people search to find crabtalk.ai this month?",
    prompt = "Which searches show my pricing page but rarely get clicked?",
    budget(cpu = 20000, read = 10, written = 1, memory = 16)
)]
pub fn search_queries(
    domain: String,
    /// Days back from today, 1 to 480. Defaults to 28.
    days: Option<u32>,
    /// Only searches that showed this page, as its full URL.
    page: Option<String>,
    /// Most rows, 1 to 1,000. Defaults to 100.
    limit: Option<u32>,
) -> Result<Vec<Performance>> {
    search::report(
        &domain,
        Dimension::Query,
        days,
        page.map(|page| (Dimension::Page, page)),
        limit,
    )
}

/// Search performance by page
///
/// Clicks, impressions, click-through rate and average position in Google
/// Search for each page of a measured site, most clicked first. Search
/// Console data lags two to three days.
#[tool(
    query,
    access = "public",
    catalog = "google.search-console",
    prompt = "Which of crabtalk.ai's pages get the most clicks from Google?",
    prompt = "Which page ranks for the search hosting mcp server?",
    budget(cpu = 20000, read = 10, written = 1, memory = 16)
)]
pub fn search_pages(
    domain: String,
    /// Days back from today, 1 to 480. Defaults to 28.
    days: Option<u32>,
    /// Only pages shown for this exact search query.
    query: Option<String>,
    /// Most rows, 1 to 1,000. Defaults to 100.
    limit: Option<u32>,
) -> Result<Vec<Performance>> {
    search::report(
        &domain,
        Dimension::Page,
        days,
        query.map(|query| (Dimension::Query, query)),
        limit,
    )
}

/// Inspect a URL in Google's index
///
/// Whether Google indexed a page of a measured site and why, when it last
/// crawled it, and the canonical Google chose. Google is asked about a URL at
/// most once an hour, and 2,000 times a day across a site's URLs; between, the
/// last answer is returned, marked cached, with when it updates next.
#[tool(
    access = "public",
    catalog = "google.search-console",
    prompt = "Is my new blog post on crabtalk.ai indexed by Google yet?",
    budget(cpu = 20000, read = 8000, written = 4100, memory = 16)
)]
pub fn search_inspect(
    /// The page's full URL, on a measured site.
    url: String,
) -> Result<Inspected> {
    Inspected::url(&url)
}

/// Sitemaps submitted to Google
///
/// The sitemaps submitted for a measured site, when Google last read each, the
/// URLs it lists, and its errors and warnings.
#[tool(
    query,
    access = "public",
    catalog = "google.search-console",
    prompt = "Has Google read crabtalk.ai's sitemap, and did it find errors?",
    budget(cpu = 20000, read = 10, written = 1, memory = 16)
)]
pub fn search_sitemaps(domain: String) -> Result<Vec<Sitemap>> {
    search::sitemaps(&domain)
}

/// Report website traffic and Stripe revenue
///
/// Compare the current and previous periods and break down the current period
/// by day or week.
#[tool(
    query,
    access = "public",
    catalog = "web.analytics-stats",
    prompt = "Compare daily visitors across crabtalk.ai, cydonia.sh and bezel.gallery this month.",
    prompt = "Show crabtalk.ai's weekly traffic and revenue since January.",
    budget(cpu = 500000, read = 100000, written = 1, memory = 32)
)]
pub fn stats(
    /// Inclusive Unix timestamp in seconds.
    since: u64,
    /// Exclusive Unix timestamp in seconds. Defaults to now.
    until: Option<u64>,
    /// UTC calendar day or week (starting Monday). Defaults to day.
    interval: Option<Interval>,
    /// One site; every site when left out.
    domain: Option<String>,
) -> Result<Stats> {
    let domain = domain.as_deref().map(site::normalize).transpose()?;
    Stats::report(
        Window::new(since, until)?,
        interval.unwrap_or_default(),
        domain.as_deref(),
    )
}

/// Follow a customer or visitor's journey
///
/// Show recorded visits and Stripe payments in time order.
#[tool(
    query,
    access = "public",
    catalog = "web.analytics-journey",
    prompt = "Show what this crabtalk.ai customer visited before they paid.",
    budget(cpu = 100000, read = 10000, written = 1, memory = 32)
)]
pub fn journey(
    /// Stripe customer ID or website visitor ID.
    customer: String,
) -> Result<Journey> {
    Journey::report(&customer)
}

/// Sync Stripe revenue
///
/// Import a bounded part of Stripe history with the deployment's key, and run
/// again at once while more is left.
#[tool(cron, budget(read = 10000, written = 1000, memory = 32))]
pub fn sync_revenue() -> Result<Synced> {
    let synced = Stripe::sync()?;
    if synced.has_more && synced.error.is_none() {
        berm_lang::after(0, "", "sync_revenue", "{}")?;
    }
    Ok(synced)
}
