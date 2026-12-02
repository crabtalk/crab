//! `crab feedback` — tell CrabTalk about a problem, through `crabtalk/feedback`
//! with no sign-in: the call carries no account, and the service keeps only the
//! text and when it arrived.

use crate::runtime;
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

/// `crabtalk/feedback`'s own MCP server.
const SERVER: &str = "https://crabtalk.crabtalk.app/feedback";
/// The MCP revision the request is written in.
const VERSION: &str = "2026-07-28";

pub fn run(text: &str) -> Result<()> {
    let request = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {
            "name": "send",
            "arguments": {"text": text},
            "_meta": {
                "io.modelcontextprotocol/protocolVersion": VERSION,
                "io.modelcontextprotocol/clientInfo": {"name": "crab", "version": env!("CARGO_PKG_VERSION")},
                "io.modelcontextprotocol/clientCapabilities": {},
            },
        },
    });
    let response = runtime::wait(
        reqwest::Client::new()
            .post(SERVER)
            .header("accept", "application/json, text/event-stream")
            .header("mcp-protocol-version", VERSION)
            .header("mcp-method", "tools/call")
            .header("mcp-name", "send")
            .json(&request)
            .send(),
    )
    .context("reaching crabtalk/feedback")?;
    let status = response.status();
    let body = runtime::wait(response.text())?;
    if !status.is_success() {
        bail!("crabtalk/feedback answered {status}: {}", body.trim());
    }
    // A Streamable HTTP server answers with JSON or with one SSE event.
    let message = body
        .lines()
        .find_map(|line| line.strip_prefix("data:"))
        .unwrap_or(&body);
    let answer: Value = serde_json::from_str(message.trim())
        .with_context(|| format!("crabtalk/feedback answered {body:?}"))?;
    if let Some(error) = answer.get("error") {
        bail!("crabtalk/feedback refused it: {}", error["message"]);
    }
    if answer["result"]["isError"] == true {
        bail!(
            "crabtalk/feedback refused it: {}",
            answer["result"]["content"][0]["text"]
        );
    }
    println!("Sent to CrabTalk. Thank you.");
    Ok(())
}
