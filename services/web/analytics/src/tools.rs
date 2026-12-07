use crate::{
    account::Account,
    channels::{By, Channels, Model},
    claim::Claim,
    cloudflare::Cloudflare,
    drain,
    funnel::Funnel,
    journey::Journey,
    period::Window,
    stats::{Interval, Stats},
    stripe::{Stripe, Synced},
    track::{self, Tracked, Utm},
};
use alloc::{string::String, vec::Vec};
use berm_lang::{Result, tool};
use cloudflare_analytics::traffic::Traffic;

/// Claim a website
///
/// Publish the returned token at its URL and call again to verify ownership.
#[tool(
    access = "public",
    catalog = "web.analytics-claim",
    prompt = "claim example.com for my account and tell me where to publish the token",
    budget(written = 55000, memory = 32)
)]
pub fn claim(domain: String) -> Result<Claim> {
    let mut account = Account::calling()?;
    drain::run(&account)?;
    Claim::check(&domain, &mut account)
}

/// Track an anonymous website visit
///
/// Record a view or site event for a verified domain.
#[tool(
    access = "anonymous",
    catalog = "web.analytics-track",
    budget(memory = 16)
)]
#[allow(clippy::too_many_arguments)]
pub fn track(
    domain: String,
    visitor: Option<String>,
    session: String,
    path: String,
    referrer: Option<String>,
    utm: Option<Utm>,
    event: Option<String>,
    value: Option<i64>,
    currency: Option<String>,
) -> Result<Tracked> {
    Tracked::record(
        &domain,
        visitor,
        &session,
        &path,
        referrer.as_deref(),
        utm.unwrap_or_default(),
        event.as_deref(),
        value,
        currency.as_deref(),
    )
}

/// Record a backend event
///
/// Record a named event for a visitor on a domain your account verified.
#[tool(
    access = "public",
    catalog = "web.analytics-event",
    prompt = "record a $49 purchase event for this visitor on example.com",
    budget(written = 35000, memory = 32)
)]
pub fn event(
    domain: String,
    visitor: String,
    session: String,
    name: String,
    value: Option<i64>,
    currency: Option<String>,
) -> Result<()> {
    let account = Account::calling()?;
    drain::run(&account)?;
    track::event(
        &account,
        &domain,
        &visitor,
        &session,
        &name,
        value,
        currency.as_deref(),
    )
}

/// Measure a website funnel
///
/// Count visitors who completed two to eight page or event steps in order.
#[tool(
    access = "public",
    catalog = "web.analytics-funnel",
    prompt = "how many visitors went from the pricing page to checkout last week",
    budget(cpu = 100000, read = 1000000, written = 35000, memory = 32)
)]
pub fn funnel(
    steps: Vec<String>,
    /// Inclusive Unix timestamp in seconds.
    since: u64,
    /// Exclusive Unix timestamp in seconds. Defaults to now.
    until: Option<u64>,
) -> Result<Funnel> {
    let window = Window::new(since, until)?;
    let account = Account::calling()?;
    drain::run(&account)?;
    Funnel::report(steps, window)
}

/// Attribute visitors and Stripe revenue
///
/// Use first or last touch for the reporting window. Revenue may be behind Stripe.
#[tool(
    access = "public",
    catalog = "web.analytics-channels",
    prompt = "which channels brought the most Stripe revenue this month, first touch",
    budget(cpu = 100000, read = 1000000, written = 100000, memory = 32)
)]
pub fn channels(
    /// Inclusive Unix timestamp in seconds.
    since: u64,
    model: Model,
    /// Group by channel (default), source, medium, campaign, or landing page.
    by: Option<By>,
    /// Exclusive Unix timestamp in seconds. Defaults to now.
    until: Option<u64>,
) -> Result<Channels> {
    let window = Window::new(since, until)?;
    let account = Account::calling()?;
    drain::run(&account)?;
    let sync = Stripe::connected()?
        .map(|stripe| stripe.sync())
        .transpose()?;
    let mut report = Channels::report(window, model, by.unwrap_or_default())?;
    if let Some(sync) = sync {
        report.revenue_synced_through = Some(sync.synced_through);
        report.revenue_fully_synced = !sync.has_more && sync.error.is_none();
    }
    Ok(report)
}

/// Connect a Cloudflare zone
///
/// Save a granted Analytics Read secret and one hostname in the caller's storage.
#[tool(
    access = "public",
    catalog = "web.analytics-connect-cloudflare",
    prompt = "connect the Cloudflare traffic data for my website",
    budget(memory = 16)
)]
pub fn connect_cloudflare(secret_id: String, zone_id: String, hostname: String) -> Result<()> {
    Cloudflare::connect(&Account::calling()?, &zone_id, &hostname, secret_id)
}

/// Report Cloudflare traffic
///
/// Read daily HTML page views, visits, top paths and referrers for the connected hostname.
#[tool(
    access = "public",
    catalog = "web.analytics-cloudflare-traffic",
    prompt = "show the Cloudflare visits and top pages for my site last week",
    budget(cpu = 50000, memory = 32)
)]
pub fn cloudflare_traffic(
    /// Inclusive Unix timestamp in seconds.
    since: u64,
    /// Exclusive Unix timestamp in seconds. Defaults to now.
    until: Option<u64>,
) -> Result<Traffic> {
    Cloudflare::traffic(&Account::calling()?, Window::new(since, until)?)
}

/// Report website traffic and stored Stripe revenue
///
/// Compare the current and previous periods and break down the current period by day or week.
#[tool(
    access = "public",
    catalog = "web.analytics-stats",
    prompt = "compare daily visitors this month with last month",
    prompt = "show weekly traffic and revenue since January",
    budget(cpu = 100000, read = 800000, written = 35000, memory = 32)
)]
pub fn stats(
    /// Inclusive Unix timestamp in seconds.
    since: u64,
    /// Exclusive Unix timestamp in seconds. Defaults to now.
    until: Option<u64>,
    /// UTC calendar day or week (starting Monday). Defaults to day.
    interval: Option<Interval>,
) -> Result<Stats> {
    let window = Window::new(since, until)?;
    let account = Account::calling()?;
    drain::run(&account)?;
    Stats::report(window, interval.unwrap_or_default())
}

/// Follow a customer or visitor's journey
///
/// Show recorded visits and stored Stripe payments in time order.
#[tool(
    access = "public",
    catalog = "web.analytics-journey",
    prompt = "show what this Stripe customer visited before they paid",
    budget(cpu = 100000, read = 300000, written = 35000, memory = 32)
)]
pub fn journey(
    /// Stripe customer ID or website visitor ID.
    customer: String,
) -> Result<Journey> {
    let account = Account::calling()?;
    drain::run(&account)?;
    Journey::report(&customer)
}

/// Sync Stripe revenue
///
/// Import a bounded part of Stripe history. Call again while has_more is true.
#[tool(
    access = "public",
    catalog = "web.analytics-sync-revenue",
    prompt = "import my Stripe payments so revenue shows up in my reports",
    budget(written = 100000, memory = 32)
)]
pub fn sync_revenue() -> Result<Synced> {
    let account = Account::calling()?;
    drain::run(&account)?;
    Stripe::required()?.sync()
}

/// Connect a Stripe key
///
/// Save the ID of a granted runtime secret for api.stripe.com.
#[tool(
    access = "public",
    catalog = "web.analytics-connect-stripe",
    prompt = "connect my granted Stripe key to my website analytics",
    budget(written = 35000, memory = 32)
)]
pub fn connect_stripe(secret_id: String) -> Result<()> {
    let account = Account::calling()?;
    drain::run(&account)?;
    Stripe::connect(&account, &secret_id)
}
