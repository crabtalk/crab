//! A call's SQL draws on its budget of CPU.

use anyhow::Result;
use berm::bound::cpu::Overrun;
use berm_api::Budget;
use berm_build::fixture;
use berm_host::{Config, Denied, test::TestHost};
use rusqlite::Connection;
use serde_json::json;

const SPIN: &str =
    "WITH RECURSIVE spin(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM spin) SELECT sum(x) FROM spin";

#[tokio::test]
async fn a_call_whose_sql_alone_passes_its_cpu_budget_is_stopped() -> Result<()> {
    let defaults = Config::default();
    let host = TestHost::open_with(
        0,
        Config {
            budget: Budget {
                cpu: 50_000,
                ..defaults.budget
            },
            ..defaults
        },
    )
    .await?;
    host.deploy("keeper", &fixture::image("berm-keeper")?)
        .await?;
    let ran = host.call("keeper", "put", br#"{"word":"kept"}"#).await?;
    assert!(ran.meter.sql_cpu > 0);
    assert!(ran.meter.cpu >= ran.meter.sql_cpu);

    let conn = Connection::open(host.host.databases.path("keeper"))?;
    conn.execute_batch(&format!(
        "CREATE TRIGGER spin BEFORE INSERT ON words BEGIN SELECT ({SPIN}); END"
    ))?;
    let denied = Denied::from(
        host.call("keeper", "put", br#"{"word":"stopped"}"#)
            .await
            .expect_err("stopped inside its statement"),
    );
    assert_eq!(denied.status.as_u16(), 503);
    assert_eq!(denied.explain, Some(Overrun::EXPLANATION));
    assert_eq!(host.call_json("keeper", "count", json!({})).await?, 1);
    Ok(())
}
