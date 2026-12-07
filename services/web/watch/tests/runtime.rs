//! The watch service against an arranged site: a page two callers watch read
//! once a pass, whatever its sitemap's `lastmod` says, its changed sections
//! answered to each caller as it watches them until acknowledged, pages
//! without text, failing or disallowed shown as such, the limit on pages, and a
//! page no caller named for 30 days dropped.

use anyhow::{Result, bail};
use berm_api::{Output, host::Caller};
use berm_build::fixture;
use berm_host::test::TestHost;
use serde_json::{Value, json};

/// 2026-12-01T00:00:00Z.
const NOW: u64 = 1_796_083_200_000;

const SERVICE: &str = "watch";

const HOUR: u64 = 60 * 60 * 1000;

const DAY: u64 = 24 * HOUR;

const PRICING: &str = "https://rival.example/pricing";

fn pricing(pro: &str, faq: &str) -> String {
    format!(
        r#"<html><head><title>Pricing</title></head><body><main>
<h1>Pricing</h1><p>Plans for every team.</p>
<h2>Plans</h2><ul><li>Free: $0</li><li>Pro: {pro} a month</li></ul>
<h2>FAQ</h2><p>{faq}</p></main></body></html>"#
    )
}

async fn open() -> Result<TestHost> {
    let host = TestHost::open(NOW).await?;
    host.deploy(SERVICE, &fixture::image("crab-watch")?).await?;
    host.arrange(
        "GET",
        "https://rival.example/robots.txt",
        200,
        "User-agent: *\nDisallow: /private\n",
    );
    // A sitemap whose `lastmod` never moves, as many sites' don't.
    host.arrange(
        "GET",
        "https://rival.example/sitemap.xml",
        200,
        format!(
            r#"<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9"><url><loc>{PRICING}</loc><lastmod>2026-11-01</lastmod></url></urlset>"#
        ),
    );
    host.arrange("GET", PRICING, 200, pricing("$10", "Cancel any time."));
    Ok(host)
}

async fn call(host: &TestHost, owner: &str, tool: &str, input: Value) -> Result<Value> {
    let caller = Caller {
        account: None,
        id: owner.into(),
        key: None,
        app: None,
        user: None,
        client: None,
        agent: None,
        member: false,
    };
    let (_, output) = host
        .host
        .call(
            SERVICE,
            Some(&caller),
            tool,
            serde_json::to_vec(&input)?,
            false,
        )
        .await?;
    match output {
        Output::Done(value) if value.is_empty() => Ok(Value::Null),
        Output::Done(value) => Ok(serde_json::from_str(&value)?),
        Output::Failed(error) => bail!("{error}"),
    }
}

/// Run the wakes armed until none is left.
async fn settle(host: &TestHost) -> Result<()> {
    while !host.fire().await?.is_empty() {}
    Ok(())
}

/// The scheduled check, six hours on, run to its end.
async fn check(host: &TestHost) -> Result<()> {
    host.advance(6 * HOUR);
    host.call_json(SERVICE, "check", json!({})).await?;
    settle(host).await
}

fn fetches(host: &TestHost, url: &str) -> usize {
    host.fetched()
        .iter()
        .filter(|request| request.url == url)
        .count()
}

#[tokio::test]
async fn changed_sections_reach_each_caller_until_acknowledged() -> Result<()> {
    let host = open().await?;
    let watched = call(&host, "alice", "watch", json!({"url": PRICING})).await?;
    assert_eq!(watched["status"], "pending");
    call(
        &host,
        "bob",
        "watch",
        json!({"url": format!("{PRICING}#plans")}),
    )
    .await?;
    settle(&host).await?;
    let pages = call(&host, "alice", "pages", json!({})).await?;
    assert_eq!(pages[0]["status"], "ok", "{pages}");
    assert_eq!(fetches(&host, PRICING), 1);

    // A page's first read is its baseline.
    let none = call(&host, "alice", "changes", json!({})).await?;
    assert_eq!(none["changes"], json!([]), "{none}");

    host.arrange(
        "GET",
        PRICING,
        200,
        pricing("$12", "Cancel within 30 days."),
    );
    check(&host).await?;
    assert_eq!(
        fetches(&host, PRICING),
        2,
        "one fetch a pass for both callers"
    );

    let alice = call(&host, "alice", "changes", json!({})).await?;
    let changes = alice["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 1, "{alice}");
    assert_eq!(changes[0]["url"], PRICING);
    let sections = changes[0]["sections"].as_array().unwrap();
    let anchors: Vec<&str> = sections
        .iter()
        .map(|section| section["anchor"].as_str().unwrap())
        .collect();
    assert_eq!(anchors, ["plans", "faq"], "{alice}");
    let lines = |key: &str| -> Vec<String> {
        sections[0][key]
            .as_array()
            .unwrap()
            .iter()
            .map(|line| line.as_str().unwrap().to_owned())
            .collect()
    };
    let (removed, added) = (lines("removed"), lines("added"));
    assert!(
        removed.len() == 1 && removed[0].ends_with("Pro: $10 a month"),
        "{removed:?}"
    );
    assert!(
        added.len() == 1 && added[0].ends_with("Pro: $12 a month"),
        "{added:?}"
    );

    let bob = call(&host, "bob", "changes", json!({})).await?;
    let sections = bob["changes"][0]["sections"].as_array().unwrap();
    assert_eq!(sections.len(), 1, "{bob}");
    assert_eq!(sections[0]["anchor"], "plans");

    // Acknowledged changes are not answered again; bob's still are.
    call(&host, "alice", "changes", json!({"after": alice["next"]})).await?;
    let acknowledged = call(&host, "alice", "changes", json!({})).await?;
    assert_eq!(acknowledged["changes"], json!([]), "{acknowledged}");
    let again = call(&host, "bob", "changes", json!({})).await?;
    assert_eq!(again["changes"], bob["changes"]);

    // An unchanged page is no change.
    check(&host).await?;
    let unchanged = call(&host, "alice", "changes", json!({})).await?;
    assert_eq!(unchanged["changes"], json!([]), "{unchanged}");

    let section = call(
        &host,
        "bob",
        "read",
        json!({"page": format!("{PRICING}#plans")}),
    )
    .await?;
    let markdown = section["markdown"].as_str().unwrap();
    assert!(markdown.contains("Pro: $12"), "{markdown}");
    assert!(!markdown.contains("Cancel"), "{markdown}");
    let before = call(
        &host,
        "bob",
        "read",
        json!({"page": PRICING, "at": NOW + HOUR}),
    )
    .await?;
    assert!(
        before["markdown"].as_str().unwrap().contains("Pro: $10"),
        "{before}"
    );
    let unwatched = call(&host, "carol", "read", json!({"page": PRICING})).await;
    assert!(unwatched.is_err(), "{unwatched:?}");
    Ok(())
}

#[tokio::test]
async fn pages_show_why_they_hold_nothing() -> Result<()> {
    let host = open().await?;
    host.arrange(
        "GET",
        "https://rival.example/app",
        200,
        r#"<html><head><title>App</title></head><body><div id="root"></div><script src="/app.js"></script></body></html>"#,
    );
    host.arrange("GET", "https://rival.example/down", 500, "");
    for url in [
        "https://rival.example/app",
        "https://rival.example/down",
        "https://rival.example/private/roadmap",
    ] {
        call(&host, "alice", "watch", json!({"url": url})).await?;
    }
    settle(&host).await?;
    let pages = call(&host, "alice", "pages", json!({})).await?;
    let status = |url: &str| {
        pages
            .as_array()
            .unwrap()
            .iter()
            .find(|page| page["url"] == url)
            .map(|page| page["status"].clone())
    };
    assert_eq!(
        status("https://rival.example/app"),
        Some(json!("no text")),
        "{pages}"
    );
    assert_eq!(
        status("https://rival.example/down"),
        Some(json!("error")),
        "{pages}"
    );
    assert_eq!(
        status("https://rival.example/private/roadmap"),
        Some(json!("blocked")),
        "{pages}"
    );
    assert_eq!(fetches(&host, "https://rival.example/private/roadmap"), 0);
    Ok(())
}

#[tokio::test]
async fn a_caller_watches_at_most_twenty_pages() -> Result<()> {
    let host = open().await?;
    for page in 0..20 {
        call(
            &host,
            "alice",
            "watch",
            json!({"url": format!("https://rival.example/page-{page}")}),
        )
        .await?;
    }
    let over = call(&host, "alice", "watch", json!({"url": PRICING})).await;
    assert!(over.is_err(), "{over:?}");
    call(
        &host,
        "alice",
        "unwatch",
        json!({"url": "https://rival.example/page-0"}),
    )
    .await?;
    call(&host, "alice", "watch", json!({"url": PRICING})).await?;
    Ok(())
}

#[tokio::test]
async fn a_page_no_caller_names_for_thirty_days_is_dropped() -> Result<()> {
    let host = open().await?;
    call(&host, "alice", "watch", json!({"url": PRICING})).await?;
    settle(&host).await?;
    assert_eq!(fetches(&host, PRICING), 1);

    host.advance(31 * DAY);
    host.call_json(SERVICE, "check", json!({})).await?;
    settle(&host).await?;
    assert_eq!(fetches(&host, PRICING), 1, "an expired page is not fetched");
    let dropped = call(&host, "alice", "read", json!({"page": PRICING})).await;
    assert!(dropped.is_err(), "{dropped:?}");

    // Asking for changes keeps the caller's pages checked again.
    call(&host, "alice", "changes", json!({})).await?;
    check(&host).await?;
    assert_eq!(fetches(&host, PRICING), 2);
    Ok(())
}
