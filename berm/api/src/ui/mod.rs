//! Named HTML MCP App UIs (SEP-1865) a service carries in its image.

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::ops::Range;

mod read;

/// The MIME type MCP Apps use for bundled HTML UI resources.
pub const MIME_TYPE: &str = "text/html;profile=mcp-app";

/// The longest UI view name, in bytes.
pub const MAX_NAME: usize = 64;

/// The most UI views one service image may hold.
pub const MAX_FILES: usize = 64;

/// The most bytes one UI HTML file may hold (`2 MiB`).
pub const MAX_FILE_BYTES: u64 = 2 << 20;

/// The most bytes all UI files in one service image may hold together (`8 MiB`).
pub const MAX_TOTAL_BYTES: u64 = 8 << 20;

/// Content Security Policy allowlists declared for a UI view.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Csp {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub connect_domains: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub resource_domains: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub frame_domains: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub base_uri_domains: Vec<String>,
}

impl Csp {
    pub fn is_empty(&self) -> bool {
        self.connect_domains.is_empty()
            && self.resource_domains.is_empty()
            && self.frame_domains.is_empty()
            && self.base_uri_domains.is_empty()
    }

    /// Refuse empty, malformed or directive-injecting CSP domain entries.
    pub fn check(&self) -> Result<()> {
        for (field, domains) in [
            ("connect_domains", &self.connect_domains),
            ("resource_domains", &self.resource_domains),
            ("frame_domains", &self.frame_domains),
            ("base_uri_domains", &self.base_uri_domains),
        ] {
            for domain in domains {
                ensure!(
                    valid_domain(domain),
                    "ui csp `{field}` entry {domain:?} must be an https/http origin or host pattern"
                );
            }
        }
        Ok(())
    }

    /// A strict HTTP `Content-Security-Policy` header enforcing these allowlists
    /// for a bundled single-file HTML document.
    pub fn header(&self) -> String {
        let join = |base: &str, extra: &[String]| match extra.is_empty() {
            true => base.to_owned(),
            false => format!("{base} {}", extra.join(" ")),
        };
        let only = |extra: &[String]| match extra.is_empty() {
            true => "'none'".to_owned(),
            false => extra.join(" "),
        };
        format!(
            "default-src 'none'; script-src {}; style-src {}; img-src {}; font-src {}; media-src {}; connect-src {}; frame-src {}; base-uri {}",
            join("'unsafe-inline'", &self.resource_domains),
            join("'unsafe-inline'", &self.resource_domains),
            join("data: blob:", &self.resource_domains),
            join("data:", &self.resource_domains),
            only(&self.resource_domains),
            only(&self.connect_domains),
            only(&self.frame_domains),
            only(&self.base_uri_domains),
        )
    }
}

/// One named HTML UI view in a service's [`berm_abi::UI_SECTION`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// Logical view name, backed on disk by `{name}.html`.
    pub name: String,
    /// `sha256:` and the lowercase hex of its bytes.
    pub digest: String,
    pub size: u64,
    /// Public tools whose calls open this view (`_meta.ui.resourceUri`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Csp::is_empty")]
    pub csp: Csp,
}

/// UI metadata declared under `[ui.<name>]` in `crab.toml`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Meta {
    /// Tools whose calls open this view; defaults to `[name]` when a public
    /// tool has the same name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Csp::is_empty")]
    pub csp: Csp,
}

/// UI entries and their HTML bytes, back to back in the order `index` lists
/// them: what an image's [`berm_abi::UI_SECTION`] holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Bundle {
    pub index: Vec<Entry>,
    pub content: Vec<u8>,
}

impl Bundle {
    /// The bytes of the UI view named `name`.
    pub fn file(&self, name: &str) -> Option<&[u8]> {
        self.content.get(range(&self.index, name)?)
    }
}

/// Where the UI view `name` sits in the content `index` describes.
pub fn range(index: &[Entry], name: &str) -> Option<Range<usize>> {
    let mut start = 0usize;
    for entry in index {
        let end = start.checked_add(usize::try_from(entry.size).ok()?)?;
        if entry.name == name {
            return Some(start..end);
        }
        start = end;
    }
    None
}

/// The UI entry whose `tools` list includes `tool`, when one does.
pub fn entry_for_tool<'a>(index: &'a [Entry], tool: &str) -> Option<&'a Entry> {
    index
        .iter()
        .find(|entry| entry.tools.iter().any(|name| name == tool))
}

/// Refuse UI view names that are not 1 to [`MAX_NAME`] lowercase ASCII
/// letters, digits, `-` or `_`.
pub fn check_name(name: &str) -> Result<()> {
    ensure!(
        !name.is_empty()
            && name.len() <= MAX_NAME
            && name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_')),
        "ui name {name:?} must be 1 to {MAX_NAME} lowercase letters, digits, `-` or `_`"
    );
    Ok(())
}

fn valid_domain(value: &str) -> bool {
    if value.is_empty()
        || value.len() > 256
        || value.bytes().any(|b| {
            b.is_ascii_control() || b.is_ascii_whitespace() || matches!(b, b';' | b'\'' | b'"')
        })
    {
        return false;
    }
    if let Some(rest) = value
        .strip_prefix("https://")
        .or_else(|| value.strip_prefix("http://"))
    {
        let host_port = rest.split('/').next().unwrap_or("");
        if rest.contains(['?', '#']) || host_port.contains('@') {
            return false;
        }
        return valid_host_pattern(host_port);
    }
    valid_host_pattern(value)
}

fn valid_host_pattern(host_port: &str) -> bool {
    let (host, port) = match host_port.rsplit_once(':') {
        Some((host, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => {
            (host, Some(port))
        }
        _ => (host_port, None),
    };
    if let Some(port) = port
        && port.parse::<u16>().is_err()
    {
        return false;
    }
    let host = host.strip_prefix("*.").unwrap_or(host);
    !host.is_empty()
        && host.split('.').all(|label| {
            !label.is_empty()
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}
