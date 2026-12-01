//! Scope memory counts retained code and running invocations' linear memory.
//! Each call reserves and is metered for its memory budget.

use anyhow::Result;
use berm_api::{Budget, Meter, Output};
use berm_build::fixture;
use berm_host::{Denied, test::TestHost};
use std::{collections::HashMap, time::Duration};

/// A page of linear memory.
const PAGE: u64 = 64 << 10;

#[tokio::test]
async fn loaded_images_count_and_a_call_gives_back_what_it_held() -> Result<()> {
    let host = TestHost::open(0).await?;
    let service = host
        .deploy("acct/fixture", &fixture::image("berm-fixture")?)
        .await?;
    host.call("acct/fixture", "carry", b"{}").await?;
    let memory = host.host.memory("acct");
    assert_eq!(memory.limit, 0);
    assert_eq!(memory.loaded, service.bytes);
    assert_eq!(memory.running, 0);
    Ok(())
}

#[tokio::test]
async fn a_call_past_the_limit_fails() -> Result<()> {
    let host = TestHost::open(0).await?;
    let service = host
        .deploy("acct/fixture", &fixture::image("berm-fixture")?)
        .await?;
    host.host
        .limit(HashMap::from([("acct".to_owned(), service.bytes + PAGE)]));
    let failed = match host.call("acct/fixture", "carry", b"{}").await {
        Ok(ran) => format!("{:?}", ran.result),
        Err(e) => format!("{e:#}"),
    };
    assert!(failed.contains("past its limit"), "{failed}");
    assert_eq!(host.host.memory("acct").running, 0);

    host.host.limit(HashMap::new());
    host.call("acct/fixture", "carry", b"{}").await?;
    Ok(())
}

#[tokio::test]
async fn a_deploy_reclaims_idle_images_to_fit_the_limit() -> Result<()> {
    let host = TestHost::open(0).await?;
    let image = fixture::image("berm-fixture")?;
    let bytes = host.deploy("acct/fixture", &image).await?.bytes;
    host.host
        .limit(HashMap::from([("acct".to_owned(), bytes + PAGE)]));
    host.deploy("acct/fixture", &image).await?;
    host.deploy("acct/inner", &image).await?;
    let memory = host.host.memory("acct");
    assert!(memory.loaded <= bytes);
    assert_eq!(memory.services["fixture"].loaded, 0);
    assert_eq!(host.host.list("acct").len(), 2);

    host.host.limit(HashMap::new());
    for service in ["acct/fixture", "acct/inner"] {
        let ran = host.call(service, "carry", b"{}").await?;
        assert!(matches!(ran.result, Output::Done(_)), "{:?}", ran.result);
    }
    Ok(())
}

#[tokio::test]
async fn a_deploy_whose_image_exceeds_the_limit_is_refused() -> Result<()> {
    let host = TestHost::open(0).await?;
    let image = fixture::image("berm-fixture")?;
    let bytes = host.deploy("acct/fixture", &image).await?.bytes;
    host.host
        .limit(HashMap::from([("acct".to_owned(), bytes - 1)]));
    let Err(refused) = host.deploy("acct/inner", &image).await else {
        panic!("an image larger than the limit must be refused");
    };
    assert!(
        format!("{refused:#}").contains("past its limit"),
        "{refused:#}"
    );
    let denied = refused.downcast_ref::<Denied>().expect("a refusal");
    assert_eq!(denied.status, 400);
    assert_eq!(denied.explain, Some("E0019"));
    assert!(host.host.get("acct/inner").is_none());
    assert!(host.host.get("acct/fixture").is_some());
    host.deploy("other/fixture", &image).await?;
    Ok(())
}

/// A host whose tools that set no budget hold `memory`.
async fn holding(memory: u64) -> Result<TestHost> {
    let defaults = berm_host::Config::default();
    let host = TestHost::open_with(
        0,
        berm_host::Config {
            budget: Budget {
                memory,
                ..defaults.budget
            },
            ..defaults
        },
    )
    .await?;
    host.deploy("fixture", &fixture::image("berm-fixture")?)
        .await?;
    Ok(host)
}

#[tokio::test]
async fn a_call_is_metered_its_budget_not_what_it_used() -> Result<()> {
    // Milliseconds of CPU, so a runner's scheduling noise in wall time stays
    // small beside it.
    let spin = br#"{"rounds":5000000}"#;
    let unset = holding(berm_host::Config::default().budget.memory)
        .await?
        .call("fixture", "spin", spin)
        .await?
        .meter;
    let budgeted = holding(2 << 20)
        .await?
        .call("fixture", "spin", spin)
        .await?
        .meter;
    assert!(unset.memory > 0 && unset.held > 0, "{unset:?}");
    assert_eq!(unset.memory, budgeted.memory);
    // Held per CPU microsecond is the budget in MiB, within twice for wall time
    // past CPU time.
    let rate = |meter: &Meter| meter.held as f64 / meter.cpu as f64;
    let ratio = (berm_host::Config::default().budget.memory / (2 << 20)) as f64;
    assert!(
        rate(&budgeted) * ratio < rate(&unset) * 2.0,
        "{unset:?} {budgeted:?}"
    );
    Ok(())
}

#[tokio::test]
async fn a_call_past_its_memory_budget_fails() -> Result<()> {
    let host = holding(PAGE).await?;
    let trapped = host.call("fixture", "carry", b"{}").await.unwrap_err();
    assert!(
        format!("{trapped:#}").contains(&format!("budget of {PAGE}")),
        "{trapped:#}"
    );
    Ok(())
}

#[tokio::test]
async fn a_budget_past_the_hosts_most_is_refused() -> Result<()> {
    let defaults = berm_host::Config::default();
    let host = TestHost::open_with(
        0,
        berm_host::Config {
            memory: 8 << 20,
            budget: Budget {
                memory: 8 << 20,
                ..defaults.budget
            },
            ..defaults
        },
    )
    .await?;
    let Err(refused) = host
        .deploy("fixture", &fixture::image("berm-fixture")?)
        .await
    else {
        panic!("echo's budget of 16 MiB is past the host's 8 MiB");
    };
    assert!(
        format!("{refused:#}").contains("\"echo\"'s budget sets memory past"),
        "{refused:#}"
    );
    let denied = refused.downcast_ref::<Denied>().expect("a refusal");
    assert_eq!(denied.explain, Some("E0013"));
    Ok(())
}

#[tokio::test]
async fn a_call_lowers_its_memory_once_and_is_metered_the_lower_after() -> Result<()> {
    let host = TestHost::open(0).await?;
    host.deploy("fixture", &fixture::image("berm-fixture")?)
        .await?;
    let kept = host
        .call("fixture", "lowered", br#"{"memory":0,"rounds":20000000}"#)
        .await?;
    let lowered = host
        .call(
            "fixture",
            "lowered",
            format!(r#"{{"memory":{},"rounds":20000000}}"#, 2 << 20).as_bytes(),
        )
        .await?;
    assert!(
        matches!(&lowered.result, Output::Done(refused) if refused == "true"),
        "{:?}",
        lowered.result
    );
    // Held per CPU microsecond is the budget in MiB, within twice for wall time
    // past CPU time.
    let rate = |meter: &Meter| meter.held as f64 / meter.cpu as f64;
    let ratio = (berm_host::Config::default().budget.memory / (2 << 20)) as f64;
    assert!(
        rate(&lowered.meter) * ratio < rate(&kept.meter) * 2.0,
        "{:?} {:?}",
        kept.meter,
        lowered.meter
    );
    Ok(())
}

#[tokio::test]
async fn a_call_cannot_raise_its_memory_or_lower_it_below_what_it_holds() -> Result<()> {
    let host = holding(4 << 20).await?;
    for memory in [8 << 20, PAGE] {
        let ran = host
            .call(
                "fixture",
                "lowered",
                format!(r#"{{"memory":{memory},"rounds":0}}"#).as_bytes(),
            )
            .await?;
        assert!(matches!(ran.result, Output::Failed(_)), "{:?}", ran.result);
    }
    Ok(())
}

#[tokio::test]
async fn a_call_waiting_on_a_fetch_holds_only_the_memory_it_grew_to() -> Result<()> {
    const URL: &str = "http://127.0.0.1/slow";
    const WAIT: Duration = Duration::from_millis(300);
    let host = TestHost::open(0).await?;
    host.deploy("fixture", &fixture::image("berm-fixture")?)
        .await?;
    host.arrange_after("GET", URL, 200, "slow", WAIT);
    let meter = host
        .call(
            "fixture",
            "fetch",
            format!(r#"{{"url":"{URL}"}}"#).as_bytes(),
        )
        .await?
        .meter;
    // Held is in MiB-microseconds: the wait at what the guest grew to, never
    // at its budget.
    let wait = WAIT.as_micros() as f64;
    let grown = meter.memory as f64 / (1 << 20) as f64;
    let budget = (berm_host::Config::default().budget.memory >> 20) as f64;
    assert!(grown < budget, "{meter:?}");
    assert!(meter.held as f64 >= grown * wait * 0.9, "{meter:?}");
    let held = meter.held as f64;
    assert!(held < (grown + budget) / 2.0 * wait, "{meter:?}");
    Ok(())
}
