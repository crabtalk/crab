//! The watch service against an arranged site: a page two callers watch read
//! once a pass, whatever its sitemap's `lastmod` says, its changed sections
//! answered to each caller as it watches them until acknowledged, pages
//! without text, failing or disallowed shown as such, the limit on pages, a
//! page no caller named for 30 days dropped, a page's head and plain-text
//! files compared as its text is, a sitemap compared as its URLs, and an X
//! profile read through FxEmbed.

use anyhow::{Result, bail};
use berm::syscall::http::Response;
use berm_api::{
    Output,
    host::{Caller, DENIED},
};
use berm_build::fixture;
use berm_host::test::TestHost;
use serde_json::{Value, json};
use std::time::Duration;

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
    let (headers, output) = host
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
        Output::Failed(error) if headers.contains_key(DENIED) => bail!("denied: {error}"),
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
    let early = call(
        &host,
        "bob",
        "read",
        json!({"page": PRICING, "at": NOW - HOUR}),
    )
    .await;
    assert!(
        early
            .as_ref()
            .is_err_and(|error| error.to_string().starts_with("denied")),
        "{early:?}"
    );
    let unwatched = call(&host, "carol", "read", json!({"page": PRICING})).await;
    assert!(
        unwatched
            .as_ref()
            .is_err_and(|error| error.to_string().starts_with("denied")),
        "{unwatched:?}"
    );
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

fn text(body: &str) -> Response {
    Response {
        status: 200,
        headers: vec![("content-type".into(), "text/plain; charset=utf-8".into())],
        body: body.into(),
    }
}

fn landing(title: &str, schema: &str) -> String {
    format!(
        r#"<html><head><title>{title}</title><meta name="description" content="Hosting for agents.">
<link rel="canonical" href="https://rival.example/"><script type="application/ld+json">{schema}</script></head>
<body><main><h1>Rival</h1><p>Deploy anywhere.</p></main></body></html>"#
    )
}

/// The section of the first change on `url` under `anchor`, as `changes` answers it.
fn edit<'a>(changes: &'a Value, url: &str, anchor: &str) -> Option<&'a Value> {
    changes["changes"]
        .as_array()?
        .iter()
        .find(|change| change["url"] == url)?["sections"]
        .as_array()?
        .iter()
        .find(|section| section["anchor"] == anchor)
}

fn lines(section: &Value, key: &str) -> Vec<String> {
    section[key]
        .as_array()
        .map(|lines| {
            lines
                .iter()
                .map(|line| line.as_str().unwrap_or_default().to_owned())
                .collect()
        })
        .unwrap_or_default()
}

#[tokio::test]
async fn a_pages_head_and_plain_text_files_are_compared() -> Result<()> {
    let host = open().await?;
    let home = "https://rival.example/";
    let robots = "https://rival.example/robots.txt";
    let llms = "https://rival.example/llms.txt";
    let organization = r#"{"@context":"https://schema.org","@type":"Organization"}"#;
    host.arrange("GET", home, 200, landing("Rival", organization));
    host.fetch.respond(
        "GET",
        robots,
        text("User-agent: *\nDisallow: /private\n"),
        Duration::ZERO,
    );
    host.fetch.respond(
        "GET",
        llms,
        text("# Rival\n\n- [Docs](https://rival.example/docs)\n"),
        Duration::ZERO,
    );
    for url in [home, robots, llms] {
        call(&host, "alice", "watch", json!({"url": url})).await?;
    }
    settle(&host).await?;
    let pages = call(&host, "alice", "pages", json!({})).await?;
    assert!(
        pages
            .as_array()
            .unwrap()
            .iter()
            .all(|page| page["status"] == "ok"),
        "{pages}"
    );
    let head = call(
        &host,
        "alice",
        "read",
        json!({"page": format!("{home}#head")}),
    )
    .await?;
    let markdown = head["markdown"].as_str().unwrap();
    assert!(markdown.contains("title: Rival"), "{markdown}");
    assert!(
        markdown.contains("canonical: https://rival.example/"),
        "{markdown}"
    );
    assert!(markdown.contains("schema: Organization"), "{markdown}");

    let faq = r#"[{"@context":"https://schema.org","@type":"Organization"},{"@context":"https://schema.org","@type":"FAQPage"}]"#;
    host.arrange("GET", home, 200, landing("Rival: hosting for agents", faq));
    host.fetch.respond(
        "GET",
        robots,
        text("User-agent: *\nDisallow: /private\n\nUser-agent: GPTBot\nDisallow: /\n"),
        Duration::ZERO,
    );
    host.fetch.respond("GET", llms, text("# Rival\n\n- [Docs](https://rival.example/docs)\n- [Pricing](https://rival.example/pricing)\n"), Duration::ZERO);
    check(&host).await?;

    let changes = call(&host, "alice", "changes", json!({})).await?;
    let head = edit(&changes, home, "head").unwrap_or_else(|| panic!("{changes}"));
    let added = lines(head, "added");
    assert!(
        added.contains(&"title: Rival: hosting for agents".to_owned()),
        "{added:?}"
    );
    assert!(
        added
            .iter()
            .any(|line| line.starts_with("schema:") && line.contains("FAQPage")),
        "{added:?}"
    );
    assert!(
        lines(head, "removed").contains(&"title: Rival".to_owned()),
        "{head}"
    );
    let rules: Vec<String> = changes["changes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|change| change["url"] == robots)
        .map(|change| {
            change["sections"]
                .as_array()
                .unwrap()
                .iter()
                .flat_map(|section| lines(section, "added"))
                .collect()
        })
        .unwrap_or_default();
    assert_eq!(rules, ["User-agent: GPTBot", "Disallow: /"], "{changes}");
    let listed = edit(&changes, llms, "rival").unwrap_or_else(|| panic!("{changes}"));
    assert_eq!(
        lines(listed, "added"),
        ["- [Pricing](https://rival.example/pricing)"]
    );
    Ok(())
}

fn xml(body: &str) -> Response {
    Response {
        status: 200,
        headers: vec![("content-type".into(), "application/xml".into())],
        body: body.into(),
    }
}

fn urlset(urls: &[&str], indent: bool) -> String {
    let gap = if indent { "\n  " } else { "" };
    let entries: String = urls
        .iter()
        .map(|url| format!("{gap}<url><loc>{url}</loc></url>"))
        .collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">{entries}{gap}</urlset>"#
    )
}

#[tokio::test]
async fn a_sitemap_is_compared_as_its_urls() -> Result<()> {
    let host = open().await?;
    let map = "https://rival.example/sitemap-pages.xml";
    let index = "https://rival.example/sitemap-index.xml";
    let (blog, docs, pricing) = (
        "https://rival.example/blog",
        "https://rival.example/docs",
        "https://rival.example/pricing/enterprise",
    );
    host.fetch.respond(
        "GET",
        map,
        xml(&urlset(&[docs, blog], true)),
        Duration::ZERO,
    );
    host.fetch.respond(
        "GET",
        index,
        xml(&format!(
            r#"<sitemapindex xmlns="http://www.sitemaps.org/schemas/sitemap/0.9"><sitemap><loc>{map}</loc></sitemap><sitemap><loc>https://rival.example/sitemap-blog.xml</loc></sitemap></sitemapindex>"#
        )),
        Duration::ZERO,
    );
    for url in [map, index] {
        call(&host, "alice", "watch", json!({"url": url})).await?;
    }
    settle(&host).await?;
    let read = call(&host, "alice", "read", json!({"page": map})).await?;
    assert_eq!(read["markdown"], format!("{blog}\n{docs}"), "{read}");
    let children = call(&host, "alice", "read", json!({"page": index})).await?;
    assert_eq!(
        children["markdown"],
        format!("https://rival.example/sitemap-blog.xml\n{map}"),
        "{children}"
    );

    // The same URLs, minified, are no change.
    host.fetch.respond(
        "GET",
        map,
        xml(&urlset(&[blog, docs], false)),
        Duration::ZERO,
    );
    check(&host).await?;
    let same = call(&host, "alice", "changes", json!({})).await?;
    assert_eq!(same["changes"], json!([]), "{same}");

    // A sitemap cut short writes no version.
    let cut = urlset(&[blog, pricing], true);
    host.fetch
        .respond("GET", map, xml(&cut[..cut.len() - 12]), Duration::ZERO);
    check(&host).await?;
    let none = call(&host, "alice", "changes", json!({})).await?;
    assert_eq!(none["changes"], json!([]), "{none}");

    host.fetch.respond(
        "GET",
        map,
        xml(&urlset(&[blog, pricing], true)),
        Duration::ZERO,
    );
    check(&host).await?;
    let changes = call(&host, "alice", "changes", json!({})).await?;
    let pages = edit(&changes, map, "").unwrap_or_else(|| panic!("{changes}"));
    assert_eq!(lines(pages, "added"), [pricing], "{changes}");
    assert_eq!(lines(pages, "removed"), [docs], "{changes}");
    Ok(())
}

fn profile(followers: u64) -> Response {
    Response {
        status: 200,
        headers: vec![("content-type".into(), "application/json".into())],
        body: json!({"code": 200, "message": "OK", "user": {
            "screen_name": "Rival", "name": "Rival", "followers": followers,
            "following": 12, "tweets": 340, "description": "Rival ships.",
        }})
        .to_string()
        .into(),
    }
}

#[tokio::test]
async fn an_x_profile_is_read_through_fxembed_and_its_counts_compared() -> Result<()> {
    let host = open().await?;
    let api = "https://api.fxtwitter.com/2/profile/rival";
    host.fetch
        .respond("GET", api, profile(1000), Duration::ZERO);
    let watched = call(
        &host,
        "alice",
        "watch",
        json!({"url": "https://twitter.com/Rival"}),
    )
    .await?;
    assert_eq!(watched["url"], "https://x.com/rival", "{watched}");
    settle(&host).await?;
    let pages = call(&host, "alice", "pages", json!({})).await?;
    assert_eq!(pages[0]["status"], "ok", "{pages}");
    assert_eq!(fetches(&host, api), 1);
    assert!(
        host.fetched()
            .iter()
            .all(|request| !request.url.starts_with("https://x.com/")),
        "x.com itself is never fetched"
    );

    host.fetch
        .respond("GET", api, profile(1250), Duration::ZERO);
    check(&host).await?;
    let changes = call(&host, "alice", "changes", json!({})).await?;
    let sections = changes["changes"][0]["sections"]
        .as_array()
        .unwrap_or_else(|| panic!("{changes}"));
    assert_eq!(
        lines(&sections[0], "removed"),
        ["Followers: 1000"],
        "{changes}"
    );
    assert_eq!(
        lines(&sections[0], "added"),
        ["Followers: 1250"],
        "{changes}"
    );

    let before = call(
        &host,
        "alice",
        "read",
        json!({"page": "https://x.com/rival", "at": NOW + HOUR}),
    )
    .await?;
    assert!(
        before["markdown"]
            .as_str()
            .unwrap()
            .contains("Followers: 1000"),
        "{before}"
    );

    // FxEmbed answers a handle with no account 404.
    let gone = "https://api.fxtwitter.com/2/profile/nobody";
    host.fetch.respond(
        "GET",
        gone,
        Response {
            status: 404,
            headers: vec![("content-type".into(), "application/json".into())],
            body: json!({"code": 404, "message": "User not found"})
                .to_string()
                .into(),
        },
        Duration::ZERO,
    );
    call(
        &host,
        "alice",
        "watch",
        json!({"url": "https://x.com/nobody"}),
    )
    .await?;
    settle(&host).await?;
    let pages = call(&host, "alice", "pages", json!({})).await?;
    let nobody = pages
        .as_array()
        .unwrap()
        .iter()
        .find(|page| page["url"] == "https://x.com/nobody")
        .unwrap_or_else(|| panic!("{pages}"));
    assert_eq!(nobody["status"], "error", "{pages}");
    assert_eq!(nobody["error"], "no such account", "{pages}");

    // A failed profile is read again by the next check, inside the pass.
    host.fetch.respond("GET", gone, profile(10), Duration::ZERO);
    host.advance(HOUR);
    host.call_json(SERVICE, "check", json!({})).await?;
    settle(&host).await?;
    let pages = call(&host, "alice", "pages", json!({})).await?;
    let nobody = pages
        .as_array()
        .unwrap()
        .iter()
        .find(|page| page["url"] == "https://x.com/nobody")
        .unwrap_or_else(|| panic!("{pages}"));
    assert_eq!(nobody["status"], "ok", "{pages}");
    Ok(())
}
