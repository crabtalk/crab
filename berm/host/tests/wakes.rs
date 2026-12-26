use anyhow::Result;
use axum::http::StatusCode;
use berm::syscall::http::Response;
use berm_api::{Output, host::CronJob};
use berm_build::fixture;
use berm_host::test::TestHost;
use serde_json::json;
use std::{sync::Arc, time::Duration};

/// 2026-11-29T00:00:30Z: a while before its feed's next tick.
const NOW: u64 = 1_795_910_430_000;

#[tokio::test]
async fn an_empty_target_wakes_the_current_deployment_after_restart() -> Result<()> {
    let mut host = TestHost::open(1000).await?;
    host.deploy("acct/renamed", &fixture::image("berm-fixture")?)
        .await?;
    host.call_json(
        "acct/renamed",
        "invoke",
        json!({"service":"","tool":"note","args":"{\"word\":\"kept\"}","delay":0}),
    )
    .await?;
    host.reopen().await?;
    let wakes = host.wakes().await?;
    assert_eq!(wakes.len(), 1);
    assert_eq!(wakes[0].0.calls, "renamed");
    assert_eq!(wakes[0].1, 1000);
    let fired = host.fire().await?;
    assert_eq!(fired.len(), 1);
    assert!(matches!(fired[0].1.result, Output::Done(_)));
    assert_eq!(
        host.state("acct/renamed", "note").await?,
        Some(b"kept".to_vec())
    );
    assert!(host.wakes().await?.is_empty());
    Ok(())
}

#[tokio::test]
async fn a_wake_is_armed_only_once_the_call_arming_it_is_done() -> Result<()> {
    const URL: &str = "http://127.0.0.1/ready";
    let host = Arc::new(TestHost::open(1000).await?);
    host.deploy("armer", &fixture::image("berm-fixture")?)
        .await?;
    for (word, status, armed) in [("kept", 200, "kept"), ("dropped", 500, "kept")] {
        let fetched = host.fetch.fetched().len();
        let before = host.wakes().await?.len();
        let ready = host.fetch.respond_blocked(
            "GET",
            URL,
            Response {
                status,
                headers: Vec::new(),
                body: Vec::new(),
            },
        );
        let calling = host.clone();
        let call = tokio::spawn(async move {
            calling
                .call_json("armer", "arm", json!({"word":word,"url":URL}))
                .await
        });
        while host.fetch.fetched().len() == fetched {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(host.wakes().await?.len(), before, "armed while it runs");
        ready.notify_one();
        assert_eq!(call.await?.is_ok(), status == 200);
        let wakes = host.wakes().await?;
        assert_eq!(wakes.len(), 1);
        assert_eq!(wakes[0].0.args, json!({"word":armed}).to_string());
    }
    assert_eq!(host.fire().await?.len(), 1);
    assert_eq!(host.state("armer", "note").await?, Some(b"kept".to_vec()));
    Ok(())
}

#[tokio::test]
async fn a_stopped_target_keeps_its_wake_until_it_starts() -> Result<()> {
    let host = TestHost::open(1000).await?;
    let image = fixture::image("berm-fixture")?;
    host.deploy("acct/armer", &image).await?;
    host.deploy("acct/target", &image).await?;
    host.call_json(
        "acct/armer",
        "invoke",
        json!({"service":"target","tool":"note","args":"{\"word\":\"kept\"}","delay":500}),
    )
    .await?;
    assert!(host.host.stop("acct/target").await?);
    host.advance(500);
    assert!(host.fire().await?.is_empty());
    assert_eq!(host.wakes().await?.len(), 1);
    assert_eq!(host.state("acct/target", "note").await?, None);

    assert!(host.host.start("acct/target").await?);
    let fired = host.fire().await?;
    assert_eq!(fired.len(), 1);
    assert!(matches!(fired[0].1.result, Output::Done(_)));
    assert_eq!(
        host.state("acct/target", "note").await?,
        Some(b"kept".to_vec())
    );
    assert!(host.wakes().await?.is_empty());
    Ok(())
}

#[tokio::test]
async fn a_cron_run_now_runs_once_beside_its_schedule() -> Result<()> {
    const FEED: &str = "http://127.0.0.1/feed.xml";
    let host = TestHost::open(NOW).await?;
    host.deploy("feed", &fixture::image("berm-feed")?).await?;
    let scheduled = host.host.crons("feed").await?.crons[0].due;
    let ready = host.fetch.respond_blocked(
        "GET",
        FEED,
        Response {
            status: 200,
            headers: Vec::new(),
            body: br#"<?xml version="1.0"?><rss version="2.0"><channel><title>Feed</title></channel></rss>"#.to_vec(),
        },
    );

    let running = host.host.clone();
    let run = tokio::spawn(async move { running.run_cron("feed", "tick").await });
    while host.fetch.fetched().is_empty() {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let again = host.host.run_cron("feed", "tick").await.unwrap_err();
    assert_eq!(again.status, StatusCode::CONFLICT);
    assert_eq!(again.explain, Some(CronJob::RUNNING));

    ready.notify_one();
    let job = run
        .await?
        .map_err(|denied| anyhow::anyhow!(denied.message))?;
    assert_eq!(job.last.expect("it ran").tool, "tick");
    assert_eq!(job.due, scheduled);

    let other = host.host.run_cron("feed", "posts").await.unwrap_err();
    assert_eq!(other.status, StatusCode::NOT_FOUND);

    assert!(host.host.stop("feed").await?);
    let stopped = host.host.run_cron("feed", "tick").await.unwrap_err();
    assert_eq!(stopped.status, StatusCode::FORBIDDEN);
    assert_eq!(stopped.explain, Some("E0018"));
    Ok(())
}
