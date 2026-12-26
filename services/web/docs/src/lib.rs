//! A site's documentation for agents: the pages under its `site` URL's path and
//! those its `pages` var names, as its sitemaps list them, read into Markdown
//! sections that `search`, `read` and
//! `grep` answer from. `crawl` keeps them current.

use berm_lang::{CallError, Result, tool};
use crabkit::{
    crawl::{self, Body, Crawler, Schedule},
    webpage::{markdown, page::Page, reading::Reading},
};
use std::sync::OnceLock;
use store::{Document, Hit, Line, Status};
use url::Url;

pub mod store;

/// One day, in milliseconds.
const DAY: u64 = 24 * 60 * 60 * 1000;

/// The key of when the crawl under way began.
const PASS: &str = "pass";

/// The kind every docs page is kept as.
const DOC: &str = "doc";

/// The docs' URL, from the `site` var: its origin's `robots.txt` and sitemaps
/// list the pages, and its path is the prefix a docs page starts with.
fn site() -> Result<Url, CallError> {
    let site = berm_lang::var("site")?;
    Url::parse(site.trim())
        .ok()
        .filter(|url| matches!(url.scheme(), "http" | "https") && url.host_str().is_some())
        .ok_or_else(|| {
            CallError::Failed(String::from(
                "set the site var to the docs' URL, such as https://docs.example.com/docs/",
            ))
        })
}

/// The path a docs page starts with, read once a call: a sitemap's every URL
/// is checked against it.
fn prefix() -> &'static str {
    static PREFIX: OnceLock<String> = OnceLock::new();
    PREFIX.get_or_init(|| site().map_or_else(|_| String::from("/"), |url| url.path().to_owned()))
}

/// The paths of the pages kept beside the docs' path, from the `pages` var, read
/// once a call.
fn pages() -> &'static [String] {
    static PAGES: OnceLock<Vec<String>> = OnceLock::new();
    PAGES.get_or_init(|| {
        let (Ok(site), Ok(pages)) = (site(), berm_lang::var("pages")) else {
            return Vec::new();
        };
        pages
            .lines()
            .map(str::trim)
            .filter(|page| !page.is_empty())
            .filter_map(|page| site.join(page).ok())
            .map(|url| url.path().to_owned())
            .collect()
    })
}

/// The page `page` names: an absolute URL, or a path on the site.
fn page_url(page: &str) -> Result<String> {
    let url = site()?
        .join(page.trim())
        .map_err(|_| berm_lang::deny(&format!("{page} is not a page URL or path")))?;
    Ok(String::from(url))
}

/// The crawler: the site's sitemap URLs under the docs' path or named by `pages`. A page answered as
/// Markdown costs about a millisecond of CPU to keep, and one read from HTML
/// tens of milliseconds, so a run takes 20 pages and one page of HTML at most.
pub struct Docs;

impl Crawler for Docs {
    const SCHEDULE: Schedule = Schedule {
        recrawl: DAY,
        refetch: DAY,
        sites: 1,
        sitemaps: 4 << 20,
        pages: 20,
        html: 512 << 10,
        page: 512 << 10,
        failures: 3,
        timeout: 10_000,
    };
    const AGENT: &'static str = "CrabTalk-Docs/1.0 (+https://crabtalk.ai/docs/reference/crawlers)";
    const ACCEPT: &'static str = "text/markdown, text/html;q=0.9";
    const TEXT: bool = false;

    fn kind(_domain: &str, url: &Url) -> Option<&'static str> {
        let path = url.path();
        if pages().iter().any(|page| page == path) {
            return Some(DOC);
        }
        (path.starts_with(prefix()) && !path.ends_with(".md")).then_some(DOC)
    }

    fn read(_domain: &str, url: &str, _kind: &str, body: &Body) -> Result<usize, CallError> {
        let title = body.title().unwrap_or_else(|| String::from(url));
        let html = match body {
            Body::Markdown(markdown) => {
                return store::save(url, &title, markdown, berm_lang::now());
            }
            Body::Html(html) => html,
            Body::Text(_) | Body::Xml(_) => return Ok(0),
        };
        let Ok(parsed) = Url::parse(url) else {
            return Ok(0);
        };
        let schedule = Self::SCHEDULE;
        if let Some(copy) = markdown::copy(&parsed, Self::AGENT, schedule.timeout, schedule.page)
            .map_err(|error| CallError::Failed(error.to_string()))?
        {
            return store::save(url, &title, &copy, berm_lang::now());
        }
        let reading = match Page::try_from((parsed, html.as_str()))
            .and_then(|page| Reading::try_from(&page))
        {
            Ok(reading) => reading,
            Err(error) => {
                berm_lang::trace(&format!("{url}: {error}"));
                return Ok(0);
            }
        };
        store::save(url, &title, &reading.markdown, berm_lang::now())
    }
}

/// Read the docs site
///
/// Read the site's sitemaps and fetch the docs pages that are new, changed or
/// failed last time, a run after another until none is left.
#[tool(
    cron,
    access = "internal",
    budget(cpu = 100000, read = 1000000, written = 1000, memory = 64)
)]
pub fn crawl() -> Result<()> {
    if store::cut()? {
        return Ok(berm_lang::after(0, "", "crawl", "{}")?);
    }
    let host = site()?.host_str().unwrap_or_default().to_owned();
    crawl::watch(&[host])?;
    let since = match berm_lang::get::<u64>(PASS)? {
        Some(since) => since,
        None => {
            let now = berm_lang::now();
            berm_lang::set(PASS, &now)?;
            now
        }
    };
    if crawl::pass::<Docs>(since)? || store::uncut()? || store::prune()? {
        berm_lang::after(0, "", "crawl", "{}")?;
    } else {
        berm_lang::delete(PASS)?;
    }
    Ok(())
}

/// Search the docs
///
/// Find up to ten sections of the docs that match the words given, best first,
/// each with its page, heading and an excerpt. Read the page or section for the
/// whole text.
#[tool(
    query,
    access = "anonymous",
    catalog = "web.docs",
    prompt = "How do I install it?",
    prompt = "Where do the docs explain authentication?",
    budget(cpu = 50000, read = 10000, written = 1, memory = 16)
)]
pub fn search(
    /// Words describing what to find.
    query: String,
) -> Result<Vec<Hit>> {
    Ok(store::search(&query)?)
}

/// Read a docs page
///
/// Answer a page's Markdown, or only the section under `section`, the anchor
/// `search` answered. With no page, answer the list of every docs page.
#[tool(
    query,
    access = "anonymous",
    catalog = "web.docs",
    prompt = "Read the getting started page.",
    prompt = "List every page in the docs.",
    budget(cpu = 50000, read = 5000, written = 1, memory = 16)
)]
pub fn read(
    /// The page's URL or path on the site; leave it out to list every page.
    page: Option<String>,
    /// The anchor of one section of the page.
    section: Option<String>,
) -> Result<Document> {
    let Some(page) = page else {
        return Ok(Document {
            url: String::from(site()?),
            title: String::from("Pages"),
            markdown: store::pages()?,
        });
    };
    let url = page_url(&page)?;
    store::read(&url, section.as_deref())?.ok_or_else(|| {
        berm_lang::deny(&match section {
            Some(section) => {
                format!("no docs page at {url} with a section {section:?}; search for it first")
            }
            None => format!("no docs page at {url}; search for it first"),
        })
    })
}

/// Find exact text in the docs
///
/// Answer up to fifty lines of the docs that hold the text, ignoring case, such
/// as a command, a flag, an error code or a setting's name.
#[tool(
    query,
    access = "anonymous",
    catalog = "web.docs",
    prompt = "Find every mention of rate limits in the docs.",
    prompt = "Which pages mention the configuration file?",
    budget(cpu = 100000, read = 10000, written = 1, memory = 16)
)]
pub fn grep(
    /// The text to find.
    text: String,
) -> Result<Vec<Line>> {
    Ok(store::grep(&text)?)
}

/// Docs index status
///
/// Answer the configured docs URL, page and section counts, last crawl time,
/// failed fetch count, and the list of indexed pages.
#[tool(
    query,
    access = "anonymous",
    catalog = "web.docs",
    prompt = "How many docs pages are indexed and when were they last crawled?",
    budget(cpu = 50000, read = 10000, written = 1, memory = 16)
)]
pub fn status() -> Result<Status> {
    Ok(store::status(String::from(site()?))?)
}
