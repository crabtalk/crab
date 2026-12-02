//! Search volumes come from DataForSEO only for listed queries without a
//! figure from this month, in one request; the tool callers reach reads the
//! deployment's records.

use anyhow::Result;
use berm_host::test::TestHost;
use serde_json::{Value, json};

mod fixture;

const VOLUME: &str = "https://api.dataforseo.com/v3/keywords_data/google_ads/search_volume/live";
/// 2026-12-02T00:00:00Z.
const NOW: u64 = 1_796_169_600_000;
const DAY: u64 = 86_400_000;

fn answer(rows: Value) -> String {
    json!({"status_code":20000,"status_message":"Ok.","tasks":[{"status_code":20000,"status_message":"Ok.","result":rows}]})
        .to_string()
}

async fn deploy(host: &TestHost, queries: &str) -> Result<()> {
    host.deploy_with_vars(fixture::SERVICE, fixture::image()?, &[("queries", queries)])
        .await?;
    Ok(())
}

fn asked(host: &TestHost) -> Vec<Value> {
    host.fetched()
        .iter()
        .filter(|request| request.url == VOLUME)
        .map(|request| {
            serde_json::from_slice::<Value>(&request.body).unwrap()[0]["keywords"].clone()
        })
        .collect()
}

#[tokio::test]
async fn a_listed_query_is_asked_once_a_month_and_read_free_between() -> Result<()> {
    let host = TestHost::open(NOW).await?;
    host.grant(
        fixture::SERVICE,
        "DATAFORSEO_AUTH_TOKEN",
        "api.dataforseo.com",
        "bG9naW46cGFzcw==",
    );
    host.arrange(
        "POST",
        VOLUME,
        200,
        answer(json!([{"keyword":"mcp hosting","search_volume":880,"monthly_searches":[{"year":2026,"month":11,"search_volume":1000}]}])),
    );
    deploy(&host, "MCP  Hosting\nmcp cron\n\nmcp hosting\n").await?;

    let before = host
        .call_json(fixture::SERVICE, "volumes", json!({}))
        .await?;
    assert_eq!(before[0]["volume"], Value::Null);
    assert_eq!(before[0]["month"], Value::Null);
    assert!(asked(&host).is_empty());

    host.call_json(fixture::SERVICE, "refresh", json!({}))
        .await?;
    assert_eq!(asked(&host), [json!(["mcp hosting", "mcp cron"])]);
    let authorization = host.fetched()[0]
        .headers
        .iter()
        .find(|(name, _)| name == "Authorization")
        .map(|(_, value)| value.clone());
    assert_eq!(authorization.as_deref(), Some("Basic bG9naW46cGFzcw=="));

    let read = host
        .call_json(fixture::SERVICE, "volumes", json!({}))
        .await?;
    assert_eq!(read[0]["query"], "mcp hosting");
    assert_eq!(read[0]["volume"], 880);
    assert_eq!(read[0]["month"], "2026-12");
    assert_eq!(read[1]["query"], "mcp cron");
    assert_eq!(read[1]["volume"], Value::Null);
    assert_eq!(read[1]["month"], "2026-12");

    host.advance(DAY);
    host.call_json(fixture::SERVICE, "refresh", json!({}))
        .await?;
    assert_eq!(asked(&host).len(), 1);

    deploy(&host, "mcp hosting\nmcp cron\nmcp server cron\n").await?;
    host.call_json(fixture::SERVICE, "refresh", json!({}))
        .await?;
    assert_eq!(asked(&host)[1], json!(["mcp server cron"]));

    host.advance(31 * DAY);
    host.call_json(fixture::SERVICE, "refresh", json!({}))
        .await?;
    assert_eq!(
        asked(&host)[2],
        json!(["mcp hosting", "mcp cron", "mcp server cron"])
    );
    Ok(())
}

#[tokio::test]
async fn the_volumes_tool_never_asks_dataforseo() -> Result<()> {
    let host = TestHost::open(NOW).await?;
    deploy(&host, "mcp hosting\n").await?;
    host.call_json(fixture::SERVICE, "volumes", json!({}))
        .await?;
    host.advance(40 * DAY);
    host.call_json(fixture::SERVICE, "volumes", json!({}))
        .await?;
    assert!(asked(&host).is_empty());
    Ok(())
}
