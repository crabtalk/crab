//! The site's sitemaps: those `robots.txt` names, else `/sitemap.xml`, and the
//! sitemaps an index names, read round by round.

use crate::{fetch::Answer, report::SitemapFile};
use sitemap::Sitemap;
use std::collections::{BTreeSet, VecDeque};
use url::Url;

/// The most bytes of a sitemap read, one under the 8 MiB Cloud's egress
/// reads, so that a longer one shows as cut.
pub const MAX_SITEMAP: usize = 8 * 1024 * 1024 - 1;
const MAX_SITEMAPS: usize = 8;
/// Sitemaps read in one round.
const ROUND: usize = 2;
const MAX_LISTED: usize = 50_000;

pub struct Sitemaps {
    origin: Url,
    queue: VecDeque<Url>,
    seen: BTreeSet<Url>,
    pub files: Vec<SitemapFile>,
    /// The site's pages they list, in the order listed.
    pub listed: Vec<Url>,
    known: BTreeSet<Url>,
}

impl Sitemaps {
    /// Sitemaps for the site at `origin`, starting from `sources`.
    pub fn new(origin: Url, sources: impl IntoIterator<Item = Url>) -> Self {
        let mut sitemaps = Self {
            origin,
            queue: VecDeque::new(),
            seen: BTreeSet::new(),
            files: Vec::new(),
            listed: Vec::new(),
            known: BTreeSet::new(),
        };
        sitemaps.enqueue(sources);
        sitemaps
    }

    fn enqueue(&mut self, urls: impl IntoIterator<Item = Url>) {
        for url in urls {
            if self.seen.insert(url.clone()) {
                self.queue.push_back(url);
            }
        }
    }

    /// Whether `url` waits to be read; it is taken from the queue.
    pub fn take(&mut self, url: &Url) -> bool {
        let before = self.queue.len();
        self.queue.retain(|queued| queued != url);
        self.queue.len() < before
    }

    /// The next sitemaps to read, at most eight read in all.
    pub fn next(&mut self) -> Vec<Url> {
        let room = MAX_SITEMAPS.saturating_sub(self.files.len()).min(ROUND);
        let count = room.min(self.queue.len());
        self.queue.drain(..count).collect()
    }

    /// Whether `url` was read and answered.
    pub fn answered(&self, url: &Url) -> bool {
        self.files
            .iter()
            .any(|file| file.status.is_some() && file.url == url.as_str())
    }

    /// Read what `url` answered; what is wrong with it when it is no
    /// sitemap. A sitemap past 8 MiB is read up to there.
    pub fn read(&mut self, url: Url, answer: Option<Answer>) -> Option<String> {
        let mut file = SitemapFile {
            url: url.to_string(),
            status: answer.as_ref().map(|answer| answer.response.status),
            pages: 0,
            sitemaps: 0,
            complete: false,
            cut: false,
        };
        let sitemap = match answer {
            None => Err("did not answer".to_owned()),
            Some(answer) if !answer.response.is_success() => {
                Err(format!("answered {}", answer.response.status))
            }
            Some(answer) => {
                let mut body = answer.response.body;
                file.cut = body.len() > MAX_SITEMAP;
                body.truncate(MAX_SITEMAP);
                let text = match String::from_utf8(body) {
                    Ok(text) => text,
                    Err(error) if file.cut => {
                        let valid = error.utf8_error().valid_up_to();
                        let mut body = error.into_bytes();
                        body.truncate(valid);
                        String::from_utf8(body).unwrap_or_default()
                    }
                    Err(_) => String::new(),
                };
                let sitemap = Sitemap::parse(&text);
                if sitemap.complete || (file.cut && !sitemap.urls.is_empty()) {
                    Ok(sitemap)
                } else {
                    Err("is not a sitemap".to_owned())
                }
            }
        };
        let sitemap = match sitemap {
            Ok(sitemap) => sitemap,
            Err(problem) => {
                self.files.push(file);
                return Some(problem);
            }
        };
        file.complete = sitemap.complete;
        file.sitemaps = sitemap.sitemaps.len();
        let children: Vec<_> = sitemap
            .sitemaps
            .iter()
            .filter_map(|child| url.join(child).ok())
            .filter(|child| matches!(child.scheme(), "http" | "https"))
            .collect();
        self.enqueue(children);
        for (given, _) in sitemap.urls {
            let Ok(mut page) = Url::parse(&given) else {
                continue;
            };
            page.set_fragment(None);
            if page.origin() != self.origin.origin() {
                continue;
            }
            file.pages += 1;
            if self.listed.len() < MAX_LISTED && self.known.insert(page.clone()) {
                self.listed.push(page);
            }
        }
        self.files.push(file);
        None
    }
}
