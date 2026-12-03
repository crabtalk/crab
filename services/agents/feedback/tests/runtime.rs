//! Anyone sends feedback with no sign-in; the deployment's owner alone reads it,
//! newest first.

use anyhow::Result;
use axum::http::HeaderMap;
use berm_api::{Output, host::Caller};
use berm_build::fixture;
use berm_host::test::TestHost;
use serde_json::{Value, json};

const SERVICE: &str = "crabtalk/feedback";

async fn call(host: &TestHost, tool: &str, args: Value, caller: Option<Value>) -> Result<Value> {
    let caller = caller.map(serde_json::from_value::<Caller>).transpose()?;
    let called = host
        .host
        .outside(
            SERVICE,
            tool,
            false,
            serde_json::to_vec(&args)?,
            caller,
            HeaderMap::new(),
        )
        .await
        .map_err(|denied| {
            anyhow::anyhow!("{} {:?} {}", denied.status, denied.explain, denied.message)
        })?;
    match called
        .into_output()
        .map_err(|denied| anyhow::anyhow!("{}", denied.message))?
        .1
    {
        Output::Done(result) if result.is_empty() => Ok(Value::Null),
        Output::Done(result) => Ok(serde_json::from_str(&result)?),
        Output::Failed(failure) => anyhow::bail!("{failure}"),
    }
}

#[tokio::test]
async fn anyone_sends_and_the_owner_alone_reads_newest_first() -> Result<()> {
    let host = TestHost::open(1_000).await?;
    host.deploy(SERVICE, &fixture::image("crab-feedback")?)
        .await?;

    call(
        &host,
        "send",
        json!({"text": "  deploy failed with E0042  "}),
        None,
    )
    .await?;
    host.advance(1_000);
    call(
        &host,
        "send",
        json!({"text": "the crons guide is clear"}),
        Some(json!({"id": "bob"})),
    )
    .await?;

    let read = call(
        &host,
        "feedback",
        json!({}),
        Some(json!({"id": "crabtalk"})),
    )
    .await?;
    assert_eq!(read[0]["text"], "the crons guide is clear");
    assert_eq!(read[1]["text"], "deploy failed with E0042");
    assert_eq!(read[1]["at"], 1_000);
    assert_eq!(
        read[0].as_object().unwrap().len(),
        3,
        "nothing about the sender"
    );

    let older = call(
        &host,
        "feedback",
        json!({"before": read[0]["id"]}),
        Some(json!({"id": "crabtalk"})),
    )
    .await?;
    assert_eq!(older.as_array().unwrap().len(), 1);

    let member = call(
        &host,
        "feedback",
        json!({}),
        Some(json!({"id": "alice", "member": true})),
    )
    .await?;
    assert_eq!(member, read, "a member of the owning org reads it");

    for caller in [
        None,
        Some(json!({"id": "bob"})),
        Some(json!({"id": "crabtalk", "app": "site"})),
    ] {
        assert!(
            call(&host, "feedback", json!({}), caller.clone())
                .await
                .is_err(),
            "{caller:?}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn empty_and_overlong_feedback_is_refused() -> Result<()> {
    let host = TestHost::open(1_000).await?;
    host.deploy(SERVICE, &fixture::image("crab-feedback")?)
        .await?;
    for text in ["   ".to_owned(), "x".repeat(4_001)] {
        assert!(
            call(&host, "send", json!({"text": text}), None)
                .await
                .is_err()
        );
    }
    let read = call(
        &host,
        "feedback",
        json!({}),
        Some(json!({"id": "crabtalk"})),
    )
    .await?;
    assert_eq!(read, json!([]));
    Ok(())
}
