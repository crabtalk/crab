use anyhow::Result;
use axum::http::HeaderMap;
use berm_abi::{ABI_SECTION, ABI_VERSION, SERVICE_SECTION, wire};
use berm_api::{
    Image,
    host::{Caller, READS, Watch},
};
use berm_host::test::TestHost;
use serde_json::{Value, json};

const SERVICE: &str = "acct/inbox";

/// A service whose `own` and `shared` tools write its caller's storage and its
/// own database, whose `failed` writes both and fails, and whose event tools
/// `own_events` and `shared_events` read one of the two each.
fn image() -> Result<Vec<u8>> {
    let write = wire::request(&[b"INSERT INTO rows DEFAULT VALUES", b"[]"]);
    let read = wire::request(&[b"SELECT id FROM rows", b"[]"]);
    let bytes =
        |request: &[u8]| -> String { request.iter().map(|byte| format!("\\{byte:02x}")).collect() };
    let (w, r) = (write.len(), read.len());
    let wasm = wat::parse_str(format!(
        r#"(module
            (import "berm" "berm.caller.sql" (func $own (param i32 i32) (result i64)))
            (import "berm" "berm.sql" (func $shared (param i32 i32) (result i64)))
            (import "berm" "berm.done" (func $done (param i32 i32) (result i64)))
            (import "berm" "berm.fail" (func $fail (param i32 i32) (result i64)))
            (memory (export "memory") 1)
            (data (i32.const 0) "{}")
            (data (i32.const 128) "{}")
            (func $end i32.const 0 i32.const 0 call $done drop)
            (func (export "berm_tool_own") i32.const 0 i32.const {w} call $own drop call $end)
            (func (export "berm_tool_shared") i32.const 0 i32.const {w} call $shared drop call $end)
            (func (export "berm_tool_failed")
                i32.const 0 i32.const {w} call $own drop
                i32.const 0 i32.const {w} call $shared drop
                i32.const 0 i32.const 0 call $fail drop)
            (func (export "berm_tool_own_events")
                i32.const 128 i32.const {r} call $own drop call $end)
            (func (export "berm_tool_shared_events")
                i32.const 128 i32.const {r} call $shared drop call $end)
        )"#,
        bytes(&write),
        bytes(&read),
    ))?;
    let record = |spec: Value| {
        json!({"tool": spec, "abi_version": ABI_VERSION, "crate": "inbox"}).to_string()
    };
    let mut records: String = ["own", "shared", "failed"]
        .map(|name| {
            record(json!({
                "name": name, "description": "Write", "parameters": {"type": "object"},
                "access": "public",
            }))
        })
        .concat();
    for name in ["own_events", "shared_events"] {
        records += &record(json!({
            "name": name, "description": "Rows", "access": "public", "query": true,
            "events": name,
            "parameters": {"type": "object", "properties": {"cursor": {"type": "string"}}},
            "returns": {
                "type": "object", "required": ["events", "cursor", "has_more"],
                "properties": {
                    "cursor": {"type": "string"}, "has_more": {"type": "boolean"},
                    "events": {"type": "array", "items": {
                        "type": "object", "required": ["id", "cursor", "at", "data"],
                        "properties": {
                            "id": {"type": "string"}, "cursor": {"type": "string"},
                            "at": {"type": "integer"}, "data": {"type": "string"},
                        },
                    }},
                },
            },
        }));
    }
    let image = Image(&wasm).with_section(ABI_SECTION, records.as_bytes())?;
    let migrations = json!({"migrations": [
        {"name": "001.sql", "sql": "CREATE TABLE rows (id INTEGER PRIMARY KEY);"}
    ]});
    Image(&image).with_section(
        SERVICE_SECTION,
        &serde_json::to_vec(&json!({
            "name": "inbox", "buffer": 16384,
            "database": migrations, "caller_storage": migrations,
        }))?,
    )
}

fn caller(account: &str) -> Caller {
    Caller {
        account: Some(account.into()),
        id: "member".into(),
        key: None,
        app: None,
        user: None,
        client: None,
        agent: None,
        member: false,
    }
}

fn data(whose: Option<&str>) -> Watch {
    Watch {
        service: SERVICE.into(),
        whose: whose.map(Into::into),
    }
}

async fn call(host: &TestHost, account: &str, tool: &str) -> Result<HeaderMap> {
    let (headers, _) = host
        .host
        .call(SERVICE, Some(&caller(account)), tool, b"{}".to_vec(), false)
        .await?;
    Ok(headers)
}

#[tokio::test]
async fn a_save_is_told_once_and_only_of_watched_data() -> Result<()> {
    let mut host = TestHost::open(0).await?;
    host.deploy(SERVICE, &image()?).await?;
    call(&host, "alice", "own").await?;
    assert!(host.saved().await?.is_empty());

    let watches = [data(None), data(Some("alice"))];
    host.host.watch(watches.clone().into()).await?;
    assert_eq!(host.saved().await?, watches, "newly watched data");
    host.host.watch(watches.clone().into()).await?;
    assert!(host.saved().await?.is_empty());

    call(&host, "bob", "own").await?;
    call(&host, "alice", "failed").await?;
    call(&host, "alice", "own_events").await?;
    assert!(host.saved().await?.is_empty());

    call(&host, "alice", "own").await?;
    call(&host, "alice", "own").await?;
    host.reopen().await?;
    assert_eq!(host.saved().await?, [data(Some("alice"))]);
    assert!(host.saved().await?.is_empty());

    call(&host, "bob", "shared").await?;
    assert_eq!(host.saved().await?, [data(None)]);

    host.deploy(SERVICE, &image()?).await?;
    assert_eq!(host.saved().await?, watches, "a deploy");

    host.host.watch([data(None)].into()).await?;
    call(&host, "alice", "own").await?;
    assert!(host.saved().await?.is_empty());
    Ok(())
}

#[tokio::test]
async fn an_event_read_answers_whose_data_it_read() -> Result<()> {
    let host = TestHost::open(0).await?;
    host.deploy(SERVICE, &image()?).await?;
    for (tool, whose) in [("own_events", Some("alice")), ("shared_events", None)] {
        let headers = call(&host, "alice", tool).await?;
        let read: Vec<Watch> = serde_json::from_slice(headers[READS].as_bytes())?;
        assert_eq!(read, [data(whose)], "{tool}");
    }
    assert!(!call(&host, "alice", "own").await?.contains_key(READS));
    Ok(())
}
