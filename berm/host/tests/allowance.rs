//! What an account's plan lets one call to its services use.

use anyhow::Result;
use berm::bound::cpu::Overrun;
use berm_api::host::{Allowance, Share};
use berm_build::fixture;
use berm_host::{Denied, test::TestHost};
use rusqlite::Connection;
use serde_json::json;
use std::collections::HashMap;

fn allow(host: &TestHost, included: Share, most: Share) {
    host.host.allow(HashMap::from([(
        String::new(),
        Allowance { included, most },
    )]));
}

/// Have each word put write `rows` rows more, in the same statement.
fn copies(host: &TestHost, service: &str, rows: u32) -> Result<()> {
    let conn = Connection::open(host.host.databases.path(service))?;
    conn.execute_batch(&format!(
        "CREATE TABLE copies (n INTEGER);
         CREATE TRIGGER copy AFTER INSERT ON words BEGIN
             INSERT INTO copies SELECT value FROM json_each('{}');
         END",
        serde_json::to_string(&(0..rows).collect::<Vec<_>>())?
    ))?;
    Ok(())
}

const ROOMY: Share = Share {
    cpu: 5_000_000,
    read: 100_000,
    written: 100_000,
};

#[tokio::test]
async fn a_call_past_its_accounts_allowance_stops_and_keeps_nothing() -> Result<()> {
    let host = TestHost::open(0).await?;
    host.deploy("keeper", &fixture::image("berm-keeper")?)
        .await?;
    copies(&host, "keeper", 50)?;
    let tight = Share {
        written: 20,
        ..ROOMY
    };

    // The tool declares no number, so it gets what is included.
    allow(&host, tight, ROOMY);
    let denied = Denied::from(
        host.call("keeper", "put", br#"{"word":"stopped"}"#)
            .await
            .expect_err("past the tool's budget"),
    );
    assert_eq!(denied.status.as_u16(), 503);
    assert_eq!(denied.explain, Some(Overrun::EXPLANATION));

    allow(&host, tight, tight);
    let denied = Denied::from(
        host.call("keeper", "put", br#"{"word":"stopped"}"#)
            .await
            .expect_err("past the account's allowance"),
    );
    assert_eq!(denied.explain, Some(Overrun::ACCOUNT));
    assert_eq!(host.call_json("keeper", "count", json!({})).await?, 0);

    allow(&host, ROOMY, ROOMY);
    host.call("keeper", "put", br#"{"word":"kept"}"#).await?;
    assert_eq!(host.call_json("keeper", "count", json!({})).await?, 1);
    Ok(())
}

#[tokio::test]
async fn the_calls_inside_a_call_share_the_accounts_allowance() -> Result<()> {
    let host = TestHost::open(0).await?;
    let image = fixture::image("berm-keeper")?;
    host.deploy("keeper", &image).await?;
    host.deploy("inner", &image).await?;
    copies(&host, "inner", 50)?;
    allow(
        &host,
        ROOMY,
        Share {
            written: 20,
            ..ROOMY
        },
    );
    let denied = Denied::from(
        host.call("keeper", "relay", br#"{"word":"stopped"}"#)
            .await
            .expect_err("the inner call passes the allowance"),
    );
    assert_eq!(denied.explain, Some(Overrun::ACCOUNT));
    assert_eq!(host.call_json("inner", "count", json!({})).await?, 0);
    Ok(())
}
