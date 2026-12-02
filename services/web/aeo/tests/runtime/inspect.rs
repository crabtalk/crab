use anyhow::Result;
use berm_api::Output;
use berm_host::test::TestHost;
use serde_json::{Value, json};

mod fixture;

const INSPECT: &str = "https://searchconsole.googleapis.com/v1/urlInspection/index:inspect";
const HOUR: u64 = 3_600_000;
const DAY: u64 = 86_400_000;

async fn host() -> Result<TestHost> {
    let host = fixture::host().await?;
    host.grant(
        fixture::SERVICE,
        "SEARCH_CONSOLE",
        "searchconsole.googleapis.com",
        "ya29.a",
    );
    host.arrange(
        "POST",
        INSPECT,
        200,
        r#"{"inspectionResult":{"inspectionResultLink":"https://search.google.com/inspect","indexStatusResult":{"verdict":"PASS"}}}"#,
    );
    Ok(host)
}

async fn inspect(host: &TestHost, url: &str) -> Result<Value> {
    host.call_json(fixture::SERVICE, "inspect", json!({ "url": url }))
        .await
}

fn asked(host: &TestHost) -> usize {
    host.fetched()
        .iter()
        .filter(|request| request.url == INSPECT)
        .count()
}

#[tokio::test]
async fn a_url_is_asked_of_google_at_most_once_an_hour() -> Result<()> {
    let host = host().await?;
    let first = inspect(&host, "https://example.com/").await?;
    assert_eq!(first["cached"], false);
    assert_eq!(first["inspection"]["verdict"], "PASS");
    assert_eq!(
        host.fetched()[0].headers,
        [
            ("Accept".to_owned(), "application/json".to_owned()),
            ("Content-Type".to_owned(), "application/json".to_owned()),
            ("Authorization".to_owned(), "Bearer ya29.a".to_owned()),
        ]
    );

    host.advance(HOUR - 1);
    let again = inspect(&host, "https://example.com/").await?;
    assert_eq!(again["cached"], true);
    assert_eq!(again["inspected_at"], first["inspected_at"]);
    assert_eq!(again["next_update"], first["next_update"]);
    assert_eq!(asked(&host), 1);

    host.advance(1);
    assert_eq!(
        inspect(&host, "https://example.com/").await?["cached"],
        false
    );
    assert_eq!(asked(&host), 2);
    Ok(())
}

#[tokio::test]
async fn past_the_daily_quota_a_url_answers_from_the_cache_or_is_refused() -> Result<()> {
    let host = host().await?;
    inspect(&host, "https://example.com/").await?;
    for page in 1..2_000 {
        inspect(&host, &format!("https://example.com/{page}")).await?;
    }
    host.advance(HOUR);

    let stale = inspect(&host, "https://example.com/").await?;
    assert_eq!(stale["cached"], true);
    let new = host
        .call(
            fixture::SERVICE,
            "inspect",
            br#"{"url":"https://example.com/new"}"#,
        )
        .await?;
    assert!(matches!(new.result, Output::Failed(_)), "{:?}", new.result);
    assert_eq!(asked(&host), 2_000);

    host.advance(DAY - HOUR);
    assert_eq!(
        inspect(&host, "https://example.com/new").await?["cached"],
        false
    );
    Ok(())
}
