//! A restart restores what was deployed: a budget past this host's most is
//! held to it, and an import this host doesn't link fails at load, not on the
//! first call.

use anyhow::Result;
use berm_abi::{ABI_SECTION, ABI_VERSION, SERVICE_SECTION};
use berm_api::{Image, Output};
use berm_host::{Config, test::TestHost};
use serde_json::json;
use std::time::Duration;

fn image(import: &str, budget: serde_json::Value) -> Result<Vec<u8>> {
    let wasm = wat::parse_str(format!(
        r#"(module
            (import "berm" "berm.done" (func $done (param i32 i32) (result i64)))
            (import "berm" "{import}" (func $other (param i32 i32) (result i64)))
            (memory (export "memory") 1)
            (data (i32.const 0) "1")
            (func (export "berm_tool_live") i32.const 0 i32.const 1 call $done drop)
        )"#
    ))?;
    let record = json!({
        "tool": {"name":"live","description":"Tool","parameters":{"type":"object"},"access":"anonymous","budget":budget},
        "abi_version":ABI_VERSION,"crate":"kept"
    });
    let image = Image(&wasm).with_section(ABI_SECTION, record.to_string().as_bytes())?;
    Image(&image).with_section(
        SERVICE_SECTION,
        &serde_json::to_vec(&json!({"name":"kept","buffer":16384}))?,
    )
}

#[tokio::test]
async fn a_restored_tool_past_the_hosts_most_runs_held_to_it() -> Result<()> {
    let image = image("berm.fail", json!({"cpu": 60_000_000}))?;
    let config = Config {
        cpu: Duration::from_secs(1),
        ..Config::default()
    };
    let host = TestHost::open_with(0, config).await?;
    assert!(host.deploy("kept", &image).await.is_err());
    host.restored("kept", &image).await?;
    let (_, output) = host
        .host
        .call("kept", None, "live", b"{}".to_vec(), false)
        .await?;
    assert!(matches!(output, Output::Done(_)), "{output:?}");
    Ok(())
}

#[tokio::test]
async fn a_restored_image_importing_a_call_this_host_does_not_link_fails_at_load() -> Result<()> {
    let image = image("berm.never.served", json!({}))?;
    let host = TestHost::open(0).await?;
    host.restored("kept", &image).await?;
    assert!(host.host.get("kept").is_none());
    Ok(())
}
