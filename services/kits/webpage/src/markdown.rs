//! A page's Markdown copy: at its URL with `.md` appended (`index.html.md` for
//! a directory URL, the llms.txt convention), or answered at its own URL to
//! `Accept: text/markdown`.

use berm_lang::{
    Result,
    http::{self, Response},
};
use url::Url;

pub const ACCEPT: (&str, &str) = ("Accept", "text/markdown");

/// Where `url`'s Markdown copy is by the `.md` convention.
pub fn copy_url(url: &Url) -> Url {
    let mut copy = url.clone();
    copy.set_query(None);
    let path = if url.path().ends_with('/') {
        format!("{}index.html.md", url.path())
    } else {
        format!("{}.md", url.path())
    };
    copy.set_path(&path);
    copy
}

fn media_type(value: &str) -> &str {
    value.split(';').next().unwrap_or_default().trim()
}

/// Whether a `Content-Type` value names Markdown.
pub fn is_markdown(value: &str) -> bool {
    media_type(value).eq_ignore_ascii_case(ACCEPT.1)
}

/// Whether `response`, to a `.md` URL, is a Markdown copy.
pub fn has_copy(response: &Response) -> bool {
    response.is_success()
        && !response.body.is_empty()
        && response.header("content-type").is_some_and(|kind| {
            let kind = media_type(kind);
            [ACCEPT.1, "text/x-markdown", "text/plain"]
                .iter()
                .any(|media_type| kind.eq_ignore_ascii_case(media_type))
        })
}

/// Whether `response`, to `Accept: text/markdown`, is Markdown.
pub fn negotiated(response: &Response) -> bool {
    response.is_success()
        && !response.body.is_empty()
        && response.header("content-type").is_some_and(is_markdown)
}

/// `url`'s Markdown copy at its `.md` URL, fetched as `agent`; `None` when the
/// site serves none there. For a trailing-slash URL such as `/docs/runners/`,
/// checks `/docs/runners/index.html.md` first and falls back to `/docs/runners.md`.
/// The request waits `timeout` milliseconds at most and reads `limit` bytes at most.
pub fn copy(url: &Url, agent: &str, timeout: u64, limit: usize) -> Result<Option<String>> {
    let mut urls = vec![copy_url(url)];
    let trimmed = url.path().trim_end_matches('/');
    if url.path().ends_with('/') && !trimmed.is_empty() {
        let mut flat = url.clone();
        flat.set_query(None);
        flat.set_path(&format!("{trimmed}.md"));
        urls.push(flat);
    }
    let headers = [("User-Agent", agent)];
    let requests: Vec<_> = urls
        .iter()
        .map(|candidate| http::Request {
            method: "GET",
            url: candidate.as_str(),
            headers: &headers,
            body: &[],
            timeout: Some(timeout),
            limit: Some(limit),
        })
        .collect();
    let response = http::fetch_all(&requests)?
        .into_iter()
        .filter_map(Result::ok)
        .find(has_copy);
    Ok(response.and_then(|response| String::from_utf8(response.body).ok()))
}
