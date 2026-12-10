//! The icon a site's home page names for itself.

use crate::fetch::Answer;
use scraper::{Html, Selector};
use url::Url;

/// The icon `home` declares in its head: its `apple-touch-icon`, else its
/// largest `icon` (`sizes="any"` the largest); `/favicon.ico` when it declares
/// none.
pub fn icon(home: &Answer) -> Url {
    let body = String::from_utf8_lossy(&home.response.body);
    let head = &body[..body
        .to_ascii_lowercase()
        .find("</head")
        .unwrap_or(body.len())];
    let document = Html::parse_document(head);
    let base = document
        .select(&Selector::parse("base[href]").expect("static selector"))
        .next()
        .and_then(|base| home.url.join(base.value().attr("href")?).ok())
        .unwrap_or_else(|| home.url.clone());
    let mut touch = None;
    let mut largest: Option<(u32, Url)> = None;
    for link in document.select(&Selector::parse("link[rel][href]").expect("static selector")) {
        let Some(url) = link
            .value()
            .attr("href")
            .and_then(|href| base.join(href).ok())
            .filter(|url| matches!(url.scheme(), "http" | "https"))
        else {
            continue;
        };
        let rels = link.value().attr("rel").unwrap_or_default();
        let has = |name: &str| {
            rels.split_ascii_whitespace()
                .any(|rel| rel.eq_ignore_ascii_case(name))
        };
        if has("apple-touch-icon") || has("apple-touch-icon-precomposed") {
            touch.get_or_insert(url);
        } else if has("icon") {
            let size = link.value().attr("sizes").map_or(0, |sizes| {
                sizes
                    .split_ascii_whitespace()
                    .map(|size| match size.split_once(['x', 'X']) {
                        _ if size.eq_ignore_ascii_case("any") => u32::MAX,
                        Some((width, _)) => width.parse().unwrap_or(0),
                        None => 0,
                    })
                    .max()
                    .unwrap_or(0)
            });
            if largest.as_ref().is_none_or(|(most, _)| size >= *most) {
                largest = Some((size, url));
            }
        }
    }
    touch.or(largest.map(|(_, url)| url)).unwrap_or_else(|| {
        home.url
            .join("/favicon.ico")
            .expect("a path joins the root")
    })
}
