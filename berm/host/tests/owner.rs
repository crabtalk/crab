use anyhow::Result;
use axum::http::{HeaderMap, StatusCode};
use berm_abi::{ABI_SECTION, SERVICE_SECTION};
use berm_api::{
    Image, Output, digest,
    host::{self, Caller, Deploy, Link},
};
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
        assert_eq!(denied.explain, Some("E0117".into()), "{caller}");
    }
    Ok(())
}

/// [`owned`] with `[access] owner = ["aeo"]`.
fn trusting() -> Result<Vec<u8>> {
    let image = owned()?;
    let mut record: Value =
        serde_json::from_slice(Image(&image).section(SERVICE_SECTION)?.unwrap())?;
    record["owners"] = json!(["aeo"]);
    Ok(Image(&image).replace_section(SERVICE_SECTION, &serde_json::to_vec(&record)?)?)
}

/// What `from`'s call of `acme/fixture`'s owner-only tool answered.
async fn through(host: &TestHost, from: &str) -> Result<Output> {
    let args = json!({"service": "fixture", "tool": "fromaccounts", "args": "{}"}).to_string();
    Ok(host.call(from, "invoke", args.as_bytes()).await?.result)
}

/// `from`'s call of `acme/fixture`'s owner-only tool from another host.
async fn linked(host: &TestHost, from: &str) -> Result<Option<String>> {
    let link = Link {
        account: None,
        scheduled: false,
        retained_until: None,
        replay: None,
        accepted: None,
        run: None,
        workflow: None,
        operation: None,
        caller: Some(from.into()),
        from: from.into(),
        key: None,
        user: None,
        client: None,
        client_ip: None,
        depth: 2,
        query: false,
        timeout: 5000,
        stack: vec![from.into(), "acme/fixture".into()],
    };
    let Err(denied) = host
        .host
        .link("acme/fixture", "fromaccounts", b"{}".to_vec(), link)
        .await
    else {
        return Ok(None);
    };
    let failure = denied
        .failure
        .expect("a link's refusal travels as a failure");
    assert_eq!(failure.status, 403, "{}", failure.body);
    Ok(failure.body["explain"].as_str().map(str::to_owned))
}

#[tokio::test]
async fn an_owner_tool_answers_the_services_of_its_account_its_list_names() -> Result<()> {
    let host = TestHost::open(100).await?;
    let plain = fixture::image("berm-fixture")?;
    host.deploy("acme/fixture", &trusting()?).await?;
    for service in ["acme/aeo", "acme/other", "bob/aeo"] {
        host.deploy(service, &plain).await?;
    }
    let ok = Output::Done(serde_json::to_string(&serde_json::to_string("ok")?)?);
    assert_eq!(through(&host, "acme/aeo").await?, ok);
    assert!(
        matches!(through(&host, "acme/other").await?, Output::Failed(message) if message.contains("takes no calls from acme/other"))
    );
    assert_eq!(linked(&host, "acme/aeo").await?, None);
    assert_eq!(linked(&host, "acme/other").await?, Some("E0117".into()));
    assert_eq!(
        linked(&host, "bob/aeo").await?,
        Some("E0117".into()),
        "the listed name in another account"
    );
    Ok(())
}

#[tokio::test]
async fn a_remixs_owner_list_replaces_its_images_through_a_restart() -> Result<()> {
    let mut host = TestHost::open(100).await?;
    let image = trusting()?;
    host.deploy("acme/fixture", &image).await?;
    let remix = |owners: Option<Vec<String>>| Deploy {
        storage_id: None,
        reference: "test/acme/fixture".to_owned(),
        digest: digest::of(&image),
        force: true,
        size: host::database_size(),
        stopped: false,
        check_secrets: false,
        project: None,
        exempt: Vec::new(),
        vars: Default::default(),
        text: None,
        schedules: Default::default(),
        owners,
    };
    host.host
        .deploy("acme/fixture", remix(Some(vec!["other".into()])), None)
        .await?;
    host.reopen().await?;
    assert_eq!(linked(&host, "acme/other").await?, None);
    assert_eq!(linked(&host, "acme/aeo").await?, Some("E0117".into()));

    host.host
        .deploy("acme/fixture", remix(Some(Vec::new())), None)
        .await?;
    assert_eq!(linked(&host, "acme/other").await?, Some("E0117".into()));

    host.host.deploy("acme/fixture", remix(None), None).await?;
    assert_eq!(linked(&host, "acme/aeo").await?, None, "the image's list");
    Ok(())
}
