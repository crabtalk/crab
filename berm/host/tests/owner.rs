use anyhow::Result;
use axum::http::{HeaderMap, StatusCode};
use berm_abi::ABI_SECTION;
use berm_api::{Image, host::Caller};
use berm_build::fixture;
use berm_host::test::TestHost;
use serde_json::{Value, json};

/// The fixture with `fromaccounts` declared `access = "owner"`.
fn owned() -> Result<Vec<u8>> {
    let image = fixture::image("berm-fixture")?;
    let records =
        serde_json::Deserializer::from_slice(Image(&image).section(ABI_SECTION)?.unwrap())
            .into_iter::<Value>()
            .map(|record| {
                let mut record = record?;
                if record["tool"]["name"] == "fromaccounts" {
                    record["tool"]["access"] = "owner".into();
                }
                serde_json::to_vec(&record)
            })
            .collect::<Result<Vec<_>, _>>()?
            .concat();
    Ok(Image(&image).replace_section(ABI_SECTION, &records)?)
}

#[tokio::test]
async fn an_owner_tool_answers_its_deployments_account_alone() -> Result<()> {
    let host = TestHost::open(100).await?;
    host.deploy("acme/fixture", &owned()?).await?;
    let call = |caller: Value| {
        let caller: Caller = serde_json::from_value(caller).unwrap();
        let host = &host;
        async move {
            host.host
                .outside(
                    "acme/fixture",
                    "fromaccounts",
                    false,
                    b"{}".to_vec(),
                    Some(caller),
                    HeaderMap::new(),
                )
                .await
        }
    };
    assert!(call(json!({"id": "acme"})).await.is_ok());
    assert!(
        call(json!({"id": "alice", "account": "acme"}))
            .await
            .is_ok(),
        "calling as the org"
    );
    assert!(
        call(json!({"id": "acme", "app": "site"})).await.is_err(),
        "an app's call with no user"
    );
    for caller in [
        json!({"id": "bob"}),
        json!({"id": "acme", "app": "site", "user": {"issuer": "https://id.example", "subject": "42"}}),
    ] {
        let denied = call(caller.clone()).await.unwrap_err();
        assert_eq!(denied.status, StatusCode::FORBIDDEN, "{caller}");
        assert_eq!(denied.explain, Some("E0117"), "{caller}");
    }
    Ok(())
}
