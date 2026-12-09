//! The requests of an audit, each round sent at once in one `fetch_all`.

use crate::AGENT;
use berm_lang::{
    Result,
    http::{self, Response},
};
use url::Url;

/// Milliseconds a request waits for its answer.
const TIMEOUT: u64 = 8_000;
const REDIRECTS: usize = 3;

pub const HTML: &str = "text/html, application/xhtml+xml";
pub const MARKDOWN: &str = "text/markdown";
const MCP: &str = "application/json, text/event-stream";

/// One request of a round.
pub struct Ask {
    method: &'static str,
    url: Url,
    accept: Option<&'static str>,
    body: &'static [u8],
    limit: usize,
    follow: bool,
}

/// What a request answered, and the URL that answered it.
pub struct Answer {
    pub url: Url,
    pub response: Response,
}

impl Ask {
    /// A GET reading `limit` bytes of the body, following up to three
    /// redirects.
    pub fn get(url: Url, limit: usize) -> Self {
        Self {
            method: "GET",
            url,
            accept: None,
            body: &[],
            limit,
            follow: true,
        }
    }

    /// A POST of the JSON-RPC `body` an MCP server answers, reading `limit`
    /// bytes; redirects are answered as they are.
    pub fn mcp(url: Url, body: &'static [u8], limit: usize) -> Self {
        Self {
            method: "POST",
            url,
            accept: Some(MCP),
            body,
            limit,
            follow: false,
        }
    }

    pub fn accept(self, accept: &'static str) -> Self {
        Self {
            accept: Some(accept),
            ..self
        }
    }

    /// Answer a redirect as it is.
    pub fn once(self) -> Self {
        Self {
            follow: false,
            ..self
        }
    }
}

/// Send `asks` at once and each redirect they follow in a round of its own;
/// why nothing answered where nothing did, a redirect followed included.
pub fn all(mut asks: Vec<Ask>) -> Result<Vec<std::result::Result<Answer, String>>> {
    let mut answers: Vec<_> = asks.iter().map(|_| Err(String::new())).collect();
    let mut pending: Vec<usize> = (0..asks.len()).collect();
    for hop in 0..=REDIRECTS {
        if pending.is_empty() {
            break;
        }
        let headers: Vec<Vec<(&str, &str)>> = pending
            .iter()
            .map(|&index| {
                let ask = &asks[index];
                let mut headers = vec![("User-Agent", AGENT)];
                headers.extend(ask.accept.map(|accept| ("Accept", accept)));
                if !ask.body.is_empty() {
                    headers.push(("Content-Type", "application/json"));
                }
                headers
            })
            .collect();
        let requests: Vec<_> = pending
            .iter()
            .zip(&headers)
            .map(|(&index, headers)| http::Request {
                method: asks[index].method,
                url: asks[index].url.as_str(),
                headers,
                body: asks[index].body,
                timeout: Some(TIMEOUT),
                limit: Some(asks[index].limit),
            })
            .collect();
        let responses = http::fetch_all(&requests)?;
        let mut next = Vec::new();
        for (index, response) in pending.into_iter().zip(responses) {
            let response = match response {
                Ok(response) => response,
                Err(error) => {
                    answers[index] = Err(error.to_string());
                    continue;
                }
            };
            let ask = &mut asks[index];
            let location = (ask.follow
                && hop < REDIRECTS
                && matches!(response.status, 301 | 302 | 303 | 307 | 308))
            .then(|| response.header("location"))
            .flatten()
            .and_then(|location| ask.url.join(location).ok())
            .filter(|url| matches!(url.scheme(), "http" | "https"));
            answers[index] = Ok(Answer {
                url: ask.url.clone(),
                response,
            });
            if let Some(url) = location {
                ask.url = url;
                next.push(index);
            }
        }
        pending = next;
    }
    Ok(answers)
}
