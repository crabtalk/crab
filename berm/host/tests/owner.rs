use anyhow::Result;
use axum::http::StatusCode;
use berm_api::{Output, host::Caller};
use berm_build::fixture;
use berm_host::test::TestHost;
use serde_json::json;

#[tokio::test]
async fn a_tool_sees_its_caller_and_whether_it_stands_in_the_deployments_account() -> Result<()> {
    let host = TestHost::open(100).await?;
    host.deploy("acme/fixture", &fixture::image("berm-fixture")?)
        .await?;
    let user = json!({"issuer": "https://id.example", "subject": "42"});
    for (caller, said) in [
        (Some(json!({"id": "acme"})), "account acme owner"),
        (
            Some(json!({"id": "alice", "account": "acme"})),
            "account acme owner",
        ),
        (
            Some(json!({"id": "alice", "member": true})),
            "account alice owner",
        ),
        (Some(json!({"id": "bob"})), "account bob"),
        (
            Some(json!({"id": "acme", "app": "site"})),
            "app site acme owner",
        ),
        (
            Some(json!({"id": "bob", "app": "site", "user": user})),
            "app site bob user https://id.example 42",
        ),
    ] {
        let caller: Option<Caller> = caller.map(serde_json::from_value).transpose()?;
        let (_, output) = host
            .host
            .call(
                "acme/fixture",
                caller.as_ref(),
                "whoami",
                b"{}".to_vec(),
                false,
            )
            .await?;
        assert_eq!(
            output,
            Output::Done(serde_json::to_string(said)?),
            "{caller:?}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn a_public_tool_takes_every_signed_in_caller_and_no_other() -> Result<()> {
    let host = TestHost::open(100).await?;
    host.deploy("acme/fixture", &fixture::image("berm-fixture")?)
        .await?;
    let denied = host
        .host
        .call("acme/fixture", None, "guarded", b"{}".to_vec(), false)
        .await
        .unwrap_err();
    assert_eq!(denied.status, StatusCode::UNAUTHORIZED);
    let app: Caller = serde_json::from_value(json!({"id": "acme", "app": "site"}))?;
    let (_, output) = host
        .host
        .call("acme/fixture", Some(&app), "guarded", b"{}".to_vec(), false)
        .await?;
    assert!(
        matches!(output, Output::Failed(_)),
        "an app's call reaches the tool, which refuses it itself"
    );
    Ok(())
}
