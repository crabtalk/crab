//! A page's canonical declarations.

use crate::webpage::page::Page;
use berm_lang::Schema;
use scraper::{ElementRef, Selector};
use std::sync::LazyLock;

#[derive(Debug, Schema)]
pub enum Source {
    HtmlHead,
    HtmlBody,
    HttpHeader,
}

#[derive(Debug, Schema)]
pub struct Canonical {
    pub source: Source,
    pub href: Option<String>,
    pub target: Option<String>,
    pub context: String,
}

#[derive(Debug, Schema)]
pub struct LinkHeader {
    pub value: String,
    pub error: Option<String>,
}

impl Canonical {
    /// Each canonical the page declares, in a `<link rel="canonical">` or a
    /// `Link` header, and each `Link` header with why it could not be parsed.
    pub fn declared(page: &Page) -> (Vec<Self>, Vec<LinkHeader>) {
        static LINKS: LazyLock<Selector> =
            LazyLock::new(|| Selector::parse("link[rel]").expect("static selector"));
        let mut declarations = Vec::new();
        for element in page.document.select(&LINKS) {
            if !element
                .value()
                .attr("rel")
                .unwrap_or_default()
                .split_ascii_whitespace()
                .any(|rel| rel.eq_ignore_ascii_case("canonical"))
            {
                continue;
            }
            let in_head = element
                .ancestors()
                .filter_map(ElementRef::wrap)
                .any(|ancestor| ancestor.value().name() == "head");
            let href = element.value().attr("href").map(str::to_owned);
            let target = href
                .as_deref()
                .and_then(|href| page.base.join(href).ok())
                .filter(|url| matches!(url.scheme(), "http" | "https"))
                .map(|url| url.to_string());
            declarations.push(Self {
                source: if in_head {
                    Source::HtmlHead
                } else {
                    Source::HtmlBody
                },
                href,
                target,
                context: page.url.to_string(),
            });
        }
        let mut headers = Vec::new();
        for (_, value) in page
            .response
            .headers
            .iter()
            .filter(|(name, _)| name.eq_ignore_ascii_case("link"))
        {
            let error = match http_link::parse_link_header(value, &page.url) {
                Ok(links) => {
                    for link in links.into_iter().filter(|link| link.rel == "canonical") {
                        let target = matches!(link.target.scheme(), "http" | "https")
                            .then(|| link.target.to_string());
                        declarations.push(Self {
                            source: Source::HttpHeader,
                            href: Some(link.target.to_string()),
                            target,
                            context: link.context.to_string(),
                        });
                    }
                    None
                }
                Err(error) => Some(error.to_string()),
            };
            headers.push(LinkHeader {
                value: value.clone(),
                error,
            });
        }
        (declarations, headers)
    }

    /// Whether it applies to `page`: a head link or header declared for its URL.
    pub fn applies_to(&self, page: &Page) -> bool {
        !matches!(self.source, Source::HtmlBody) && self.context == page.url.as_str()
    }
}
