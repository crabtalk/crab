//! A sample page: its HTML as crawlers read it, and its answer to
//! `Accept: text/markdown`.

use crate::{fetch::Answer, report::Sample};
use crabkit::webpage::{canonical::Canonical, markdown, page::Page, robots::Directive};
use scraper::{Node, Selector};
use url::Url;

impl Sample {
    /// `url` read from what its HTML and Markdown requests answered.
    pub fn read(url: &Url, html: Option<Answer>, markdown: Option<Answer>) -> Self {
        let mut sample = Self {
            url: url.to_string(),
            ..Self::default()
        };
        if let Some(answer) = markdown.filter(|answer| markdown::negotiated(&answer.response)) {
            sample.markdown = true;
            sample.vary_accept = answer
                .response
                .headers
                .iter()
                .filter(|(name, _)| name.eq_ignore_ascii_case("vary"))
                .flat_map(|(_, value)| value.split(','))
                .any(|field| field.trim().eq_ignore_ascii_case("accept"));
        }
        let Some(html) = html else {
            return sample;
        };
        sample.status = Some(html.response.status);
        if !html.response.is_success() {
            return sample;
        }
        let page = match Page::try_from((html.url, html.response)) {
            Ok(page) => page,
            Err(error) => {
                sample.error = Some(error.to_string());
                return sample;
            }
        };
        sample.text = Some(text(&page));
        sample.scripts = Some(page.scripts);
        sample.noindex = Directive::inspect(&page).1.iter().any(Directive::noindex);
        sample.canonical = Canonical::declared(&page)
            .0
            .into_iter()
            .find(|canonical| canonical.applies_to(&page))
            .and_then(|canonical| canonical.target);
        sample
    }

    pub fn ok(&self) -> bool {
        self.status
            .is_some_and(|status| (200..300).contains(&status))
    }

    /// Whether its canonical names another URL.
    pub fn canonical_elsewhere(&self) -> bool {
        self.canonical.as_deref().is_some_and(|canonical| {
            Url::parse(canonical).is_ok_and(|canonical| canonical.as_str() != self.url)
        })
    }
}

/// Characters of visible text in the page's body.
fn text(page: &Page) -> usize {
    let hidden = ["script", "style", "noscript", "template"];
    page.document
        .select(&Selector::parse("body").expect("static selector"))
        .flat_map(|body| body.descendants())
        .filter_map(|node| match node.value() {
            Node::Text(text) => Some((node, text)),
            _ => None,
        })
        .filter(|(node, _)| {
            !node.ancestors().any(|ancestor| {
                ancestor
                    .value()
                    .as_element()
                    .is_some_and(|element| hidden.contains(&element.name()))
            })
        })
        .map(|(_, text)| {
            text.split_whitespace()
                .map(|word| word.chars().count())
                .sum::<usize>()
        })
        .sum()
}
