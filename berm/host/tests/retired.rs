//! An image importing a retired host call still deploys and loads; only a call
//! that reaches the retired one fails.

use anyhow::Result;
use berm_abi::{ABI_SECTION, ABI_VERSION, SERVICE_SECTION};
use berm_api::{Image, Output};
use berm_host::test::TestHost;
use serde_json::json;

fn image() -> Result<Vec<u8>> {
    let wasm = wat::parse_str(
        r#"(module
            (import "berm" "berm.workflow.run" (func $retired (param i32 i32) (result i64)))
            (import "berm" "berm.result.read" (func $result (param i32 i32) (result i64)))
            (import "berm" "berm.done" (func $done (param i32 i32) (result i64)))
            (import "berm" "berm.fail" (func $fail (param i32 i32) (result i64)))
            (memory (export "memory") 1)
            (data (i32.const 0) "1")
            (func (export "berm_tool_live") i32.const 0 i32.const 1 call $done drop)
            (func (export "berm_tool_retired") (local $n i32)
                i32.const 0 i32.const 0 call $retired
                i64.const 0x3fffffffffffffff i64.and i32.wrap_i64 local.set $n
                i32.const 64 local.get $n call $result drop
                i32.const 64 local.get $n call $fail drop)
        )"#,
    )?;
    let records = ["live", "retired"]
        .map(|name| {
            json!({
                "tool": {"name":name,"description":"Tool","parameters":{"type":"object"},"access":"anonymous"},
                "abi_version":ABI_VERSION,"crate":"old"
            })
            .to_string()
        })
        .concat();
    let image = Image(&wasm).with_section(ABI_SECTION, records.as_bytes())?;
    Ok(Image(&image).with_section(
        SERVICE_SECTION,
        &serde_json::to_vec(&json!({"name":"old","buffer":16384}))?,
    )?)
}

#[tokio::test]
async fn an_image_importing_a_retired_call_runs_its_other_tools() -> Result<()> {
    let host = TestHost::open(0).await?;
    host.deploy("old", &image()?).await?;
    let (_, live) = host
        .host
        .call("old", None, "live", b"{}".to_vec(), false)
        .await?;
    assert!(matches!(live, Output::Done(_)), "{live:?}");
    let (_, retired) = host
        .host
        .call("old", None, "retired", b"{}".to_vec(), false)
        .await?;
    assert!(matches!(retired, Output::Failed(_)), "{retired:?}");
    Ok(())
}
