//! What an audit answers: the site's score, its nine checks with the issues
//! each found, and the evidence behind them.

use crate::{crawlers::ContentSignals, llms::LlmsTxt};
use berm_lang::Schema;

/// The most sample URLs an issue names.
pub const SAMPLES: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Schema)]
pub enum Level {
    /// Keeps agents or answer engines from reaching or reading pages.
    KeepsAgentsOut,
    Fix,
    Info,
}

/// The nine checks, in the order a report lists them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Schema)]
pub enum CheckName {
    CrawlerRules,
    TextWithoutJs,
    IndexablePages,
    Sitemaps,
    LlmsTxt,
    MarkdownCopy,
    LinkHeaders,
    DiscoveryFiles,
    McpServer,
}

impl CheckName {
    pub const ALL: [Self; 9] = [
        Self::CrawlerRules,
        Self::TextWithoutJs,
        Self::IndexablePages,
        Self::Sitemaps,
        Self::LlmsTxt,
        Self::MarkdownCopy,
        Self::LinkHeaders,
        Self::DiscoveryFiles,
        Self::McpServer,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Schema)]
pub enum Code {
    RobotsUnreachable,
    CrawlerBlocked,
    ContentSignal,
    ContentNeedsJavaScript,
    PageNotOk,
    Noindex,
    CanonicalElsewhere,
    MissingSitemap,
    UnreadableSitemap,
    SitemapNotInRobots,
    MissingLlmsTxt,
    InvalidLlmsTxt,
    DeadLlmsTxtLinks,
    MarkdownWithoutVary,
    NoMarkdown,
    MissingAgentLinks,
    InvalidDiscoveryFile,
    NoDiscoveryFiles,
    NoMcpServer,
}

impl Code {
    /// The check that finds it.
    pub fn check(self) -> CheckName {
        match self {
            Self::RobotsUnreachable | Self::CrawlerBlocked | Self::ContentSignal => {
                CheckName::CrawlerRules
            }
            Self::ContentNeedsJavaScript => CheckName::TextWithoutJs,
            Self::PageNotOk | Self::Noindex | Self::CanonicalElsewhere => CheckName::IndexablePages,
            Self::MissingSitemap | Self::UnreadableSitemap | Self::SitemapNotInRobots => {
                CheckName::Sitemaps
            }
            Self::MissingLlmsTxt | Self::InvalidLlmsTxt | Self::DeadLlmsTxtLinks => {
                CheckName::LlmsTxt
            }
            Self::MarkdownWithoutVary | Self::NoMarkdown => CheckName::MarkdownCopy,
            Self::MissingAgentLinks => CheckName::LinkHeaders,
            Self::InvalidDiscoveryFile | Self::NoDiscoveryFiles => CheckName::DiscoveryFiles,
            Self::NoMcpServer => CheckName::McpServer,
        }
    }
}

#[derive(Debug, Schema)]
pub struct Issue {
    pub code: Code,
    pub level: Level,
    /// The crawlers, signal, file or sitemap it is about, when it is about one.
    pub subject: Option<String>,
    /// What is wrong and how to fix it.
    pub message: String,
    /// Pages affected, of those the issue was checked on.
    pub pages: usize,
    /// Up to three affected URLs.
    pub samples: Vec<String>,
}

impl Issue {
    pub fn new(code: Code, level: Level, message: impl Into<String>) -> Self {
        Self {
            code,
            level,
            subject: None,
            message: message.into(),
            pages: 0,
            samples: Vec::new(),
        }
    }

    pub fn about(self, subject: impl Into<String>) -> Self {
        Self {
            subject: Some(subject.into()),
            ..self
        }
    }

    /// `pages` affected, naming the first three of `urls`.
    pub fn on<'a>(self, pages: usize, urls: impl IntoIterator<Item = &'a str>) -> Self {
        Self {
            pages,
            samples: urls.into_iter().take(SAMPLES).map(Into::into).collect(),
            ..self
        }
    }
}

#[derive(Debug, Schema)]
pub struct Report {
    /// The site's home page, after its redirects.
    pub site: String,
    /// Its host without `www.`: the key it is stored and ranked by.
    pub domain: String,
    /// When the site was read, in Unix milliseconds.
    pub audited_at: u64,
    /// Answered from the audit of the last ten minutes, not read again.
    pub cached: bool,
    pub score: Score,
    /// All nine checks, in `CheckName` order.
    pub checks: Vec<Check>,
    pub evidence: Evidence,
}

/// One stored audit, placed among those the query matched.
#[derive(Debug, Schema)]
pub struct Listed {
    /// Its place by score among the audits matched; equal scores share one.
    pub rank: u32,
    pub domain: String,
    /// Checks its latest audit passed, of nine.
    pub score: u8,
    /// When it was audited, in Unix milliseconds.
    pub audited_at: u64,
}

/// How many of the audits matched failed one check.
#[derive(Debug, Schema)]
pub struct Failed {
    pub check: CheckName,
    pub failed: u32,
}

#[derive(Debug, Schema)]
pub struct Audits {
    /// Stored audits the query matched.
    pub count: u32,
    /// Of the domains asked for, those with no stored audit.
    pub missing: Vec<String>,
    /// The matched audits' mean score; absent when none matched.
    pub average: Option<f64>,
    /// All nine checks, in `CheckName` order.
    pub failed: Vec<Failed>,
    /// A page of the matched audits, highest score first.
    pub audits: Vec<Listed>,
    /// Pass as `after` for the next page; absent on the last.
    pub next: Option<String>,
}

/// A domain's stored audit, placed among every stored audit.
#[derive(Debug, Schema)]
pub struct Stored {
    pub report: Report,
    /// Stored audits that scored lower.
    pub below: u32,
    /// Every stored audit.
    pub of: u32,
    /// How many stored audits passed each of 0 to 9 checks.
    pub scores: Vec<u32>,
}

/// Checks passed: a check passes when it found no issue.
#[derive(Debug, Schema)]
pub struct Score {
    pub passed: u8,
    pub of: u8,
}

#[derive(Debug, Schema)]
pub struct Check {
    pub check: CheckName,
    pub passed: bool,
    /// The worst level of its issues; absent when it passed.
    pub severity: Option<Level>,
    /// Most severe first.
    pub issues: Vec<Issue>,
}

/// What the checks read.
#[derive(Debug, Schema)]
pub struct Evidence {
    /// The icon the home page declares, an `apple-touch-icon` first, or
    /// `/favicon.ico` when it declares none. Not fetched; absent in audits
    /// stored before aeo recorded it.
    pub icon: Option<String>,
    /// The status `/robots.txt` answered; absent when nothing answered.
    pub robots: Option<u16>,
    pub crawlers: Vec<Crawler>,
    pub sitemaps: Vec<SitemapFile>,
    /// Pages of the site the sitemaps read list.
    pub pages: usize,
    pub llms: LlmsTxt,
    pub links: Vec<AgentLink>,
    pub samples: Vec<Sample>,
    pub discovery: Vec<Discovered>,
    /// The MCP server found; absent when none answered.
    pub mcp: Option<Mcp>,
}

/// What `robots.txt` lets one crawler do.
#[derive(Debug, Schema)]
pub struct Crawler {
    pub agent: String,
    /// Listed pages and the home page that `robots.txt` blocks it from.
    pub blocked: usize,
    pub content_signals: ContentSignals,
}

#[derive(Debug, Schema)]
pub struct SitemapFile {
    pub url: String,
    /// The status it answered; absent when nothing answered.
    pub status: Option<u16>,
    /// Pages of the site it lists.
    pub pages: usize,
    /// Sitemaps it names, as a sitemap index.
    pub sitemaps: usize,
    /// Whether a complete sitemap was read.
    pub complete: bool,
    /// Read only up to 8 MiB.
    pub cut: bool,
}

#[derive(Debug, Schema)]
pub struct AgentLink {
    pub rel: String,
    pub target: String,
    pub media_type: Option<String>,
}

/// A page read as crawlers and agents read it.
#[derive(Debug, Default, Schema)]
pub struct Sample {
    pub url: String,
    /// The status its HTML answered; absent when nothing answered.
    pub status: Option<u16>,
    /// Characters of visible text in its HTML.
    pub text: Option<usize>,
    /// Script elements in its HTML, JSON-LD left out.
    pub scripts: Option<usize>,
    /// Whether it answers `Accept: text/markdown` with Markdown.
    pub markdown: bool,
    /// Whether that Markdown answer sends `Vary: Accept`.
    pub vary_accept: bool,
    pub noindex: bool,
    /// The canonical it declares for itself.
    pub canonical: Option<String>,
    /// Why its HTML could not be read.
    pub error: Option<String>,
}

#[derive(Debug, PartialEq, Eq, Schema)]
pub enum State {
    Found,
    Absent,
    /// Answered, but not as the file's format.
    Invalid,
}

/// An agent discovery file at its well-known path.
#[derive(Debug, Schema)]
pub struct Discovered {
    pub name: String,
    pub url: String,
    pub state: State,
}

#[derive(Debug, Schema)]
pub struct Mcp {
    pub url: String,
    /// Whether it asks for sign-in before it answers.
    pub sign_in: bool,
}
