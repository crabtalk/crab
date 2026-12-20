//! MCP Apps extension (SEP-1865): capability ID, MIME type, digest-versioned
//! `ui://` resource URIs and `_meta.ui` builders.

use berm_api::{
    ToolSpec,
    ui::{Csp, MIME_TYPE as API_MIME_TYPE, check_name},
};
use serde_json::{Map, Value, json};

/// The extension's ID in a server's `capabilities.extensions`.
pub const EXTENSION: &str = "io.modelcontextprotocol/ui";

/// The MIME type MCP Apps use for bundled HTML UI resources.
pub const MIME_TYPE: &str = API_MIME_TYPE;

/// The scheme a service's MCP App UIs are read at:
/// `ui://{service}/{digest_short}/{name}`.
pub const SCHEME: &str = "ui://";

/// Number of hex characters from the image digest embedded in a `ui://` URI so
/// MCP hosts bust prefetch caches automatically on every deploy.
const DIGEST_LEN: usize = 12;

/// Short digest prefix for `digest` (with or without a `sha256:` prefix).
pub fn short_digest(digest: &str) -> &str {
    let hex = digest.strip_prefix("sha256:").unwrap_or(digest);
    let end = hex.len().min(DIGEST_LEN);
    &hex[..end]
}

/// The digest-versioned `ui://` URI for `service`'s bundled UI view `name`:
/// `ui://{service}/{digest_short}/{name}`.
pub fn uri(service: &str, digest: &str, name: &str) -> String {
    format!("{SCHEME}{service}/{}/{name}", short_digest(digest))
}

/// Parse `ui://{service}/{digest}/{name}` into `(service, digest, name)`.
pub fn parse(uri: &str) -> Option<(&str, &str, &str)> {
    let rest = uri.strip_prefix(SCHEME)?;
    let (service, rest) = rest.split_once('/')?;
    let (digest, name) = rest.split_once('/')?;
    if service.is_empty()
        || digest.is_empty()
        || !digest.bytes().all(|b| b.is_ascii_hexdigit())
        || check_name(name).is_err()
    {
        return None;
    }
    Some((service, digest, name))
}

/// The `_meta` of `tool` as `service`'s image `digest` lists it over MCP:
/// `ui.resourceUri` naming its page, and, for a [`ToolSpec::entrypoint`],
/// draft SEP-1865 `entrypoints` under `ui` and `openai/ui`. `None` for a tool
/// naming no page.
pub fn tool_meta(tool: &ToolSpec, service: &str, digest: &str) -> Option<Map<String, Value>> {
    let page = tool.ui.as_deref()?;
    let mut ui = Map::new();
    ui.insert("resourceUri".into(), json!(uri(service, digest, page)));
    let mut meta = Map::new();
    if tool.entrypoint() {
        let entrypoints = json!([{ "type": "global" }, { "type": "thread" }]);
        ui.insert("entrypoints".into(), entrypoints.clone());
        meta.insert("openai/ui".into(), json!({ "entrypoints": entrypoints }));
    }
    meta.insert("ui".into(), Value::Object(ui));
    Some(meta)
}

/// SEP-1865 `_meta` object attached to a `ui://` resource and its contents.
pub fn resource_meta(csp: &Csp) -> Option<Map<String, Value>> {
    if csp.is_empty() {
        return None;
    }
    let mut obj = Map::new();
    if !csp.connect_domains.is_empty() {
        obj.insert("connectDomains".into(), json!(csp.connect_domains));
    }
    if !csp.resource_domains.is_empty() {
        obj.insert("resourceDomains".into(), json!(csp.resource_domains));
    }
    if !csp.frame_domains.is_empty() {
        obj.insert("frameDomains".into(), json!(csp.frame_domains));
    }
    if !csp.base_uri_domains.is_empty() {
        obj.insert("baseUriDomains".into(), json!(csp.base_uri_domains));
    }
    let mut meta = Map::new();
    meta.insert("ui".into(), json!({ "csp": Value::Object(obj) }));
    Some(meta)
}
