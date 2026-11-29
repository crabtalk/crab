//! A site's documentation for agents: the pages under its `paths`, as its
//! sitemaps list them, read into Markdown sections that `search`, `read` and
//! `grep` answer from. `crawl` keeps them current.

use berm_lang::{CallError, Result, http::Response, tool};
use crawl::{Body, Crawler, Schedule};
use std::sync::OnceLock;
use store::{Document, Hit, Line};
use url::Url;
use webpage::{markdown, page::Page, reading::Reading};

pub mod section;
pub mod store;

/// One day, in milliseconds.
const DAY: u64 = 24 * 60 * 60 * 1000;

/// The key of when the crawl under way began.
const PASS: &str = "pass";

/// The kind every docs page is kept as.
const DOC: &str = "doc";

/// The site's URL, from the `site` var.
fn site() -> Result<Url, CallError> {
    let site = berm_lang::var("site")?;
    Url::parse(site.trim())
        .ok()
        .filter(|url| matches!(url.scheme(), "http" | "https") && url.host_str().is_some())
        .ok_or_else(|| {
            CallError::Failed(String::from(
                "set the site var to the docs site's URL, such as https://docs.example.com",
            ))
        })
}

/// The path prefixes of the docs pages, from the `paths` var, read once a
/// call: a sitemap's every URL is checked against them.
fn paths() -> &'static [String] {
    static PATHS: OnceLock<Vec<String>> = OnceLock::new();
    PATHS.get_or_init(|| {
        let paths: Vec<String> = berm_lang::var("paths")
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|path| !path.is_empty())
            .map(String::from)
            .collect();
        if paths.is_empty() {
            vec![String::from("/")]
        } else {
            paths
        }
    })
}

/// The page `page` names: an absolute URL, or a path on the site.
fn page_url(page: &str) -> Result<String, CallError> {
    let url = site()?
        .join(page.trim())
        .map_err(|_| CallError::Failed(format!("{page} is not a page URL or path")))?;
    Ok(String::from(url))
}

/// The crawler: the site's sitemap URLs under `paths`. A page answered as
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

    fn kind(_domain: &str, url: &Url) -> Option<&'static str> {
        let path = url.path();
        paths()
            .iter()
            .any(|prefix| path.starts_with(prefix.as_str()))
            .then_some(DOC)
    }

    fn read(_domain: &str, url: &str, _kind: &str, body: &Body) -> Result<usize, CallError> {
        let title = body.title().unwrap_or_else(|| String::from(url));
        let html = match body {
            Body::Markdown(markdown) => {
                return store::save(url, &title, markdown, berm_lang::now());
            }
            Body::Html(html) => html,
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
        let response = Response {
            status: 200,
            headers: vec![("content-type".into(), "text/html".into())],
            body: html.as_bytes().to_vec(),
        };
        let reading =
            match Page::try_from((parsed, response)).and_then(|page| Reading::try_from(&page)) {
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
    budget(cpu = 100000, read = 1000000, written = 100000, memory = 64)
)]
pub fn crawl() -> Result<()> {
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
    if crawl::pass::<Docs>(since)? {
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
    example = "search the docs for how to serve a service at a custom domain",
    example = "find where the docs explain memory budgets",
    budget(cpu = 50000, read = 20000, written = 1, memory = 16)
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
    example = "read the docs page on custom domains",
    example = "list every page in the docs",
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
        format!("no docs page at {url} with that section; search for it first").into()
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
    example = "find every mention of crab domain add in the docs",
    example = "find where the docs mention error E0038",
    budget(cpu = 50000, read = 20000, written = 1, memory = 16)
)]
pub fn grep(
    /// The text to find.
    text: String,
) -> Result<Vec<Line>> {
    Ok(store::grep(&text)?)
}
