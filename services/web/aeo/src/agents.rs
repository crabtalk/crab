//! What a site publishes for agents: `Link` headers on its home page, the
//! discovery files at their well-known paths, and an MCP server.

use crate::{
    fetch::Answer,
    report::{AgentLink, Discovered, Mcp, State},
};
use berm_lang::serde_json::{self, Value};
use crabkit::webpage::markdown;
use url::Url;

/// The discovery files: each one's name, well-known path, and whether it is
/// JSON.
pub const DISCOVERY: [(&str, &str, bool); 7] = [
    ("API catalog", "/.well-known/api-catalog", true),
    ("MCP Server Card", "/.well-known/mcp/server-card.json", true),
    (
        "Agent Skills index",
        "/.well-known/agent-skills/index.json",
        true,
    ),
    ("A2A agent card", "/.well-known/agent-card.json", true),
    (
        "OAuth protected resource metadata",
        "/.well-known/oauth-protected-resource",
        true,
    ),
    ("auth.md", "/auth.md", false),
    ("AI catalog", "/.well-known/ai-catalog.json", true),
];
/// The MCP Server Card's place in `DISCOVERY`.
pub const CARD: usize = 1;
pub const MAX_FILE: usize = 1024 * 1024;
pub const MAX_MCP: usize = 64 * 1024;
/// The request an MCP server answers with its capabilities, or a sign-in
/// challenge.
pub const INITIALIZE: &[u8] = br#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"CrabTalk-AEO","version":"1.0"}}}"#;

impl AgentLink {
    /// The home page's `Link` headers an agent follows: an API catalog, API
    /// descriptions and docs, `describedby`, and a Markdown alternate.
    pub fn inspect(home: &Answer) -> Vec<Self> {
        home.response
            .headers
            .iter()
            .filter(|(name, _)| name.eq_ignore_ascii_case("link"))
            .filter_map(|(_, value)| http_link::parse_link_header(value, &home.url).ok())
            .flatten()
            .filter_map(|link| {
                let media_type = link
                    .attributes
                    .into_iter()
                    .find(|param| param.name == "type")
                    .map(|param| param.value);
                let useful = match link.rel.as_str() {
                    "api-catalog" | "service-desc" | "service-doc" | "describedby" => true,
                    "alternate" => media_type.as_deref().is_some_and(markdown::is_markdown),
                    _ => false,
                };
                useful.then(|| Self {
                    rel: link.rel,
                    target: link.target.into(),
                    media_type,
                })
            })
            .collect()
    }
}

impl Discovered {
    /// The file `name` at `url`, from what it answered. An HTML answer is a
    /// site's page for any path, so the file is absent.
    pub fn read(name: &str, url: &Url, json: bool, answer: Option<&Answer>) -> Self {
        let state = match answer.map(|answer| &answer.response) {
            Some(response)
                if response.is_success()
                    && !response
                        .header("content-type")
                        .is_some_and(|kind| kind.to_ascii_lowercase().contains("html")) =>
            {
                if !json
                    || serde_json::from_slice::<Value>(&response.body)
                        .is_ok_and(|value| value.is_object())
                {
                    State::Found
                } else {
                    State::Invalid
                }
            }
            _ => State::Absent,
        };
        Self {
            name: name.into(),
            url: url.to_string(),
            state,
        }
    }
}

/// The endpoint an MCP Server Card names: its `url` or `endpoint`, else its
/// first remote's `url`.
pub fn card_endpoint(card: &Answer) -> Option<Url> {
    let card: Value = serde_json::from_slice(&card.response.body).ok()?;
    let remotes = card["remotes"].as_array().into_iter().flatten();
    [&card["url"], &card["endpoint"]]
        .into_iter()
        .chain(remotes.map(|remote| &remote["url"]))
        .find_map(|url| Url::parse(url.as_str()?).ok())
        .filter(|url| matches!(url.scheme(), "http" | "https"))
}

impl Mcp {
    /// An MCP server, when `answer` to `INITIALIZE` is a JSON-RPC answer or a
    /// 401 whose `WWW-Authenticate` names `resource_metadata`.
    pub fn read(answer: Option<&Answer>) -> Option<Self> {
        let answer = answer?;
        let response = &answer.response;
        let json_rpc = response.header("content-type").is_some_and(|kind| {
            let kind = kind.to_ascii_lowercase();
            kind.contains("json") || kind.contains("event-stream")
        }) && response
            .body
            .windows(b"\"jsonrpc\"".len())
            .any(|window| window == b"\"jsonrpc\"");
        let challenge = response.status == 401
            && response.headers.iter().any(|(name, value)| {
                name.eq_ignore_ascii_case("www-authenticate")
                    && value.to_ascii_lowercase().contains("resource_metadata")
            });
        (json_rpc || challenge).then(|| Self {
            url: answer.url.to_string(),
            sign_in: response.status == 401,
        })
    }
}
