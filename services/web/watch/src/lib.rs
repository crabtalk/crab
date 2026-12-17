//! Pages a caller watches, checked on a schedule, and the sections that
//! changed since the caller last acknowledged. Each caller's pages and how far
//! it read are in its caller storage; each page's versions are in service
//! storage, read once for every caller watching it.

use berm_lang::{CallError, Result, Schema, tool};
use change::{Change, Edit};
use crawl::{Body, Crawler, Schedule};
use list::Entry;
use sitemap::Sitemap;
use store::Version;
use url::Url;
use webpage::{
    canonical::Canonical, page::Page, reading::Reading, robots::Directive, structured::Block,
};

pub mod change;
pub mod list;
pub mod store;
pub mod x;

/// One hour, in milliseconds.
const HOUR: u64 = 60 * 60 * 1000;

/// One day, in milliseconds.
const DAY: u64 = 24 * HOUR;

/// How long a page is checked after the last call that named it.
const EXPIRY: u64 = 30 * DAY;

/// How long a version is kept once a newer one is read.
const RETENTION: u64 = 365 * DAY;

/// How long after a pass began a `check` begins another: a little under the
/// six hours of its schedule.
const PASSES: u64 = 5 * HOUR;

/// How long after an X profile failed a `check` reads it again.
const RETRY: u64 = 10 * 60 * 1000;

/// The key of when the pass under way began.
const PASS: &str = "pass";

/// The key of when the last pass began.
const LAST: &str = "last";

/// The kind every page watched is kept as.
const PAGE: &str = "page";

/// The most changes `changes` answers.
const CHANGES: usize = 10;

/// The most versions `changes` reads a call.
const SCAN: u64 = 50;

/// Bytes a watched `.xml` URL, such as a sitemap, is read for.
const XML_BYTES: usize = 4 << 20;

/// The crawler: the pages some caller watches, and no other URL their sites'
/// sitemaps list.
pub struct Watch;

impl Crawler for Watch {
    const SCHEDULE: Schedule = Schedule {
        recrawl: DAY,
        refetch: DAY,
        sites: 4,
        sitemaps: 4 << 20,
        pages: 20,
        html: 512 << 10,
        page: 512 << 10,
        failures: 3,
        timeout: 10_000,
    };
    const AGENT: &'static str = "CrabTalk-Watch/1.0 (+https://crabtalk.ai/docs/reference/crawlers)";
    const ACCEPT: &'static str = "text/markdown, text/html;q=0.9, text/plain;q=0.8";
    const LASTMOD: bool = false;

    fn kind(_domain: &str, url: &Url) -> Option<&'static str> {
        store::wanted(url.as_str()).then_some(PAGE)
    }

    fn read(_domain: &str, url: &str, _kind: &str, body: &Body) -> Result<usize, CallError> {
        let title = body.title().unwrap_or_else(|| String::from(url));
        let (head, markdown) = match body {
            Body::Markdown(markdown) | Body::Text(markdown) => (String::new(), markdown.clone()),
            Body::Xml(xml) => {
                let sitemap = Sitemap::parse(xml);
                if !sitemap.complete {
                    return Ok(0);
                }
                let mut lines: Vec<String> = sitemap
                    .sitemaps
                    .into_iter()
                    .chain(sitemap.urls.into_iter().map(|(url, _)| url))
                    .collect();
                lines.sort();
                lines.dedup();
                (String::new(), lines.join("\n"))
            }
            Body::Html(html) => match Url::parse(url)
                .map_err(|error| berm_lang::Error::from(error.to_string()))
                .and_then(|parsed| Page::try_from((parsed, html.as_str())))
            {
                Ok(page) => (
                    head(&page),
                    Reading::try_from(&page)
                        .map(|reading| reading.markdown)
                        .unwrap_or_else(|error| {
                            berm_lang::trace(&format!("{url}: {error}"));
                            String::new()
                        }),
                ),
                Err(error) => {
                    berm_lang::trace(&format!("{url}: {error}"));
                    (String::new(), String::new())
                }
            },
        };
        store::save(url, &title, &head, &markdown, berm_lang::now())
    }
}

/// `page`'s head as lines of `name: value`: its `<title>`, meta description,
/// the canonical that applies to it, its robots directives and its JSON-LD
/// types, each only when it has one.
fn head(page: &Page) -> String {
    let canonical = Canonical::declared(page)
        .0
        .into_iter()
        .find(|canonical| canonical.applies_to(page))
        .and_then(|canonical| canonical.target);
    let robots = Directive::inspect(page).0.join("; ");
    let mut types: Vec<String> = Block::all(page)
        .into_iter()
        .flat_map(|block| block.types)
        .collect();
    types.sort();
    types.dedup();
    [
        ("title", page.title()),
        ("description", page.meta("description").map(String::from)),
        ("canonical", canonical),
        ("robots", (!robots.is_empty()).then_some(robots)),
        ("schema", (!types.is_empty()).then(|| types.join(", "))),
    ]
    .into_iter()
    .filter_map(|(name, value)| value.map(|value| format!("{name}: {value}\n")))
    .collect()
}

/// A page a caller watches, as last checked.
#[derive(Schema)]
pub struct Watched {
    /// The page's URL, with the anchor of the section watched as its fragment.
    pub url: String,
    /// `pending` until first read, then `ok`, `no text` (nothing readable
    /// without running JavaScript), `blocked` (its robots.txt disallows it) or
    /// `error`.
    pub status: String,
    /// When it was last fetched, in Unix milliseconds.
    pub checked: Option<u64>,
    /// When its latest version was read, in Unix milliseconds.
    pub changed: Option<u64>,
    pub error: Option<String>,
}

impl Watched {
    fn of(entry: &Entry) -> Result<Self, CallError> {
        if is_profile(&entry.url) {
            let fetched = store::profile(&entry.url)?;
            let version = Version::at(&entry.url, None)?;
            let (status, error) = match fetched.as_ref().map(|(_, error)| error) {
                None => ("pending", None),
                Some(Some(error)) => ("error", Some(error.clone())),
                Some(None) if version.is_none() => ("no text", None),
                Some(None) => ("ok", None),
            };
            return Ok(Self {
                url: entry.named(),
                status: status.into(),
                checked: fetched.map(|(at, _)| at),
                changed: version.map(|version| version.at),
                error,
            });
        }
        let page = crawl::store::page(&entry.url)?;
        let version = Version::at(&entry.url, None)?;
        let (status, error) = match &page {
            None if blocked(&entry.url)? => ("blocked", None),
            None => ("pending", None),
            Some(page) if page.status == 0 => ("error", page.error.clone()),
            Some(page) if !(200..300).contains(&page.status) => {
                ("error", Some(format!("HTTP {}", page.status)))
            }
            Some(_) if version.is_none() || store::empty(&entry.url)? => ("no text", None),
            Some(_) => ("ok", None),
        };
        Ok(Self {
            url: entry.named(),
            status: status.into(),
            checked: page.map(|page| page.fetched),
            changed: version.map(|version| version.at),
            error,
        })
    }
}

/// Whether `url` is an X profile, read through [`x`] rather than crawled.
fn is_profile(url: &str) -> bool {
    Url::parse(url)
        .ok()
        .and_then(|parsed| x::profile(&parsed))
        .as_deref()
        == Some(url)
}

/// Whether `url`'s site was read and its robots.txt left `url` out.
fn blocked(url: &str) -> Result<bool, CallError> {
    let domain = domain(url)?;
    if crawl::store::site(&domain)?.is_none_or(|site| site.read == 0) {
        return Ok(false);
    }
    Ok(!crawl::store::urls(&domain, Some(PAGE))?
        .iter()
        .any(|listed| listed.url == url))
}

/// The site `url` is on.
fn domain(url: &str) -> Result<String, CallError> {
    Url::parse(url)
        .ok()
        .and_then(|url| url.host_str().map(str::to_ascii_lowercase))
        .ok_or_else(|| CallError::Failed(format!("{url} has no host")))
}

/// Keep `url` checked for another [`EXPIRY`], its site read before the others
/// due when `first`. Answers whether no caller watched it.
fn want(url: &str, first: bool) -> Result<bool, CallError> {
    if is_profile(url) {
        return store::want(url, x::DOMAIN, berm_lang::now() + EXPIRY);
    }
    let domain = domain(url)?;
    let new = store::want(url, &domain, berm_lang::now() + EXPIRY)?;
    if new {
        let domains = [domain.clone()];
        if first {
            crawl::watch_first(&domains)?;
        } else {
            crawl::watch(&domains)?;
        }
        let xml = Url::parse(url).is_ok_and(|parsed| parsed.path().ends_with(".xml"));
        let bytes = xml.then_some(XML_BYTES);
        crawl::list::<Watch>(&domain, &[url.to_owned()], bytes)?;
    }
    Ok(new)
}

/// Check the pages watched
///
/// Every six hours, read each watched site's robots.txt and sitemaps and fetch
/// each page watched, and each X profile watched, a run after another until
/// none is left. Called sooner, read only what was watched since.
#[tool(
    cron,
    access = "internal",
    budget(cpu = 100000, read = 1000000, written = 100000, memory = 64)
)]
pub fn check() -> Result<()> {
    let now = berm_lang::now();
    let pass = match berm_lang::get::<u64>(PASS)? {
        Some(since) => Some(since),
        None if now.saturating_sub(berm_lang::get::<u64>(LAST)?.unwrap_or(0)) >= PASSES => {
            let (urls, domains) = store::expire(now)?;
            crawl::unlist(&urls)?;
            crawl::unwatch(&domains)?;
            store::prune(now.saturating_sub(RETENTION))?;
            berm_lang::set(PASS, &now)?;
            berm_lang::set(LAST, &now)?;
            Some(now)
        }
        None => None,
    };
    let crawled = match pass {
        Some(since) => crawl::pass::<Watch>(since)?,
        None => crawl::tick::<Watch>()?,
    };
    let profiles = x::refresh(
        now.saturating_sub(PASSES),
        now.saturating_sub(RETRY),
        Watch::AGENT,
        Watch::SCHEDULE.timeout,
    )?;
    let more = crawled || profiles;
    if more {
        berm_lang::after(0, "", "check", "{}")?;
    } else if pass.is_some() {
        berm_lang::delete(PASS)?;
    }
    Ok(())
}

/// Watch a page
///
/// Check a public page every six hours from now on, and report the sections
/// that change through `changes`. A fragment, such as `/docs/guides/plans#limits`, watches
/// only the section under that heading. A caller watches up to 20 pages; a page
/// is read within minutes of the first caller watching it, and checked until 30
/// days after the caller last calls `watch` or `changes`.
#[tool(
    access = "public",
    catalog = "web.watch",
    prompt = "Watch https://crabtalk.ai/sitemap.xml and tell me when pages are added or removed.",
    prompt = "Tell me if a deploy ever drops pages from my sitemap.",
    budget(cpu = 50000, read = 20000, written = 1000, memory = 16)
)]
pub fn watch(
    /// The page's HTTP or HTTPS URL; a fragment watches only that section.
    url: String,
) -> Result<Watched> {
    let (parsed, section) = Entry::parse(&url)?;
    let page = String::from(parsed);
    Entry::add(&page, &section, Version::last()?, berm_lang::now())?;
    if want(&page, true)? {
        berm_lang::after(0, "", "check", "{}")?;
    }
    Ok(Watched::of(&Entry {
        url: page,
        section,
        after: 0,
    })?)
}

/// Stop watching a page
///
/// Stop reporting a page, or the section its fragment names, to this caller.
#[tool(
    access = "public",
    catalog = "web.watch",
    prompt = "Stop watching the crabtalk.ai sitemap.",
    budget(cpu = 20000, read = 100, written = 100, memory = 8)
)]
pub fn unwatch(
    /// The URL as it was watched, its fragment included.
    url: String,
) -> Result<()> {
    let (parsed, section) = Entry::parse(&url)?;
    Ok(Entry::remove(parsed.as_str(), &section)?)
}

/// List the pages watched
///
/// Answer each page this caller watches with its status, when it was last
/// checked and when it last changed.
#[tool(
    query,
    access = "public",
    catalog = "web.watch",
    prompt = "Which pages am I watching, and are they all working?",
    budget(cpu = 50000, read = 20000, written = 1, memory = 16)
)]
pub fn pages() -> Result<Vec<Watched>> {
    Ok(Entry::all()?
        .iter()
        .map(Watched::of)
        .collect::<Result<_, _>>()?)
}

/// What changed on the pages watched.
#[derive(Schema)]
pub struct Changes {
    /// Each version whose watched sections changed, oldest first.
    pub changes: Vec<Change>,
    /// Pass as `after` to acknowledge every change up to here; absent when
    /// nothing was read.
    pub next: Option<u64>,
    /// Whether more changes wait after `next`.
    pub more: bool,
}

/// Read what changed
///
/// Answer up to ten changes to the pages this caller watches, oldest first,
/// since the last it acknowledged: per page, each section that changed, with
/// the lines removed and added. Pass `next` as `after` once they are handled to
/// acknowledge them; unacknowledged changes are answered again. A page's first
/// read is its baseline, never a change.
#[tool(
    access = "public",
    catalog = "web.watch",
    prompt = "Which pages did crabtalk.ai add or remove since I last asked?",
    prompt = "Did any page drop out of my sitemap this week?",
    budget(cpu = 100000, read = 20000, written = 1000, memory = 64)
)]
pub fn changes(
    /// The `next` of the changes handled, acknowledging them.
    after: Option<u64>,
) -> Result<Changes> {
    if let Some(after) = after {
        if after > Version::last()? {
            return Err("acknowledge a `next` that changes answered".into());
        }
        list::acknowledge(after)?;
    }
    let entries = Entry::all()?;
    let mut urls: Vec<String> = entries.iter().map(|entry| entry.url.clone()).collect();
    urls.dedup();
    for url in &urls {
        want(url, false)?;
    }
    let versions = Version::after(list::read()?, &urls, SCAN)?;
    let mut more = versions.len() as u64 == SCAN;
    let mut changes = Vec::new();
    let mut next = None;
    for version in versions {
        if changes.len() == CHANGES {
            more = true;
            break;
        }
        next = Some(version.id);
        let watching: Vec<&Entry> = entries
            .iter()
            .filter(|entry| entry.url == version.url && entry.after < version.id)
            .collect();
        if watching.is_empty() {
            continue;
        }
        let Some(previous) = version.previous()? else {
            continue;
        };
        let anchors: Vec<&str> = watching
            .iter()
            .map(|entry| entry.section.as_str())
            .collect();
        let whole = anchors.contains(&"");
        let sections = Edit::between(&previous, &version, (!whole).then_some(&anchors[..]));
        if !sections.is_empty() {
            changes.push(Change {
                url: version.url,
                at: version.at,
                sections,
            });
        }
    }
    Ok(Changes {
        changes,
        next,
        more,
    })
}

/// A page, or a section of one, as it was read.
#[derive(Schema)]
pub struct Snapshot {
    pub url: String,
    pub title: String,
    /// When this version was read, in Unix milliseconds.
    pub at: u64,
    pub markdown: String,
}

/// Read a watched page
///
/// Answer a page this caller watches as it was last read, or as it was at
/// `at`, in Markdown; a fragment answers only that section, and `#head` the
/// page's title, meta description, canonical, robots tags and schema types.
#[tool(
    query,
    access = "public",
    catalog = "web.watch",
    prompt = "List every page in the crabtalk.ai sitemap right now.",
    prompt = "What did the crabtalk.ai sitemap list last month?",
    budget(cpu = 50000, read = 100, written = 1, memory = 16)
)]
pub fn read(
    /// A watched page's URL; a fragment answers only that section.
    page: String,
    /// Unix milliseconds: the version read at or before it. Leave it out for
    /// the latest.
    at: Option<u64>,
) -> Result<Snapshot> {
    let (parsed, section) = Entry::parse(&page)?;
    let url = String::from(parsed);
    if !Entry::all()?.iter().any(|entry| entry.url == url) {
        return Err(berm_lang::deny(&format!(
            "{url} is not watched; watch it first"
        )));
    }
    let version = match Version::at(&url, at)? {
        Some(version) => version,
        None if Version::at(&url, None)?.is_none() => {
            return Err(berm_lang::deny(&format!(
                "{url} is not read yet: a page is read within minutes of being watched; `pages` shows its status"
            )));
        }
        None => {
            return Err(berm_lang::deny(&format!(
                "{url} has no version read by then; it is kept from when it was first watched"
            )));
        }
    };
    let markdown = match section.as_str() {
        "" => version.markdown,
        anchor => version
            .sections()
            .into_iter()
            .find(|found| found.anchor == anchor)
            .map(|found| found.body)
            .ok_or_else(|| berm_lang::deny(&format!("{url} has no section #{anchor}")))?,
    };
    Ok(Snapshot {
        url,
        title: version.title,
        at: version.at,
        markdown,
    })
}
