//! The docs service against an arranged site: the sitemap's pages under the
//! `paths` var read into sections, searched, read whole or by section and
//! grepped, and a page dropped from the sitemap no longer answered.

use anyhow::Result;
use berm_build::fixture;
use berm_host::test::TestHost;
use serde_json::{Value, json};

/// 2026-11-29T00:00:00Z.
const NOW: u64 = 1_795_910_400_000;

const SERVICE: &str = "docs";

const SITEMAP: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
  <url><loc>https://docs.example.com/docs/domains</loc><lastmod>2026-11-28</lastmod></url>
  <url><loc>https://docs.example.com/docs/budgets</loc><lastmod>2026-11-28</lastmod></url>
  <url><loc>https://docs.example.com/blog/launch</loc><lastmod>2026-11-28</lastmod></url>
</urlset>"#;

const DOMAINS: &str = r#"<html><head><title>Custom domains</title></head><body>
<nav><a href="/docs/budgets">Budgets</a></nav>
<main><h1>Custom domains</h1><p>Serve a service at a hostname of your own.</p>
<h2>Adding a domain</h2><p>Run <code>crab domain add acme/search mcp.acme.dev</code> and create the DNS records it prints.</p>
<h2>Limits</h2><p>Each custom domain costs $0.10 a month. Refusals carry E0110.</p></main>
<footer>Footer text</footer></body></html>"#;

const BUDGETS: &str = r#"<html><head><title>Budgets</title></head><body><main>
<h1>Budgets</h1><p>Each tool declares a memory budget from 1 to 128 MB.</p></main></body></html>"#;

const LAUNCH: &str = r#"<html><head><title>Launch</title></head><body><main>
<h1>Launch</h1><p>We launched custom domains today.</p></main></body></html>"#;

async fn crawled() -> Result<TestHost> {
    let host = TestHost::open(NOW).await?;
    host.deploy(SERVICE, &fixture::image("crab-docs")?).await?;
    host.host
        .set_var(SERVICE, "site", Some("https://docs.example.com".into()))
        .await?;
    host.host
        .set_var(SERVICE, "paths", Some("/docs/".into()))
        .await?;
    host.arrange("GET", "https://docs.example.com/robots.txt", 404, "");
    host.arrange("GET", "https://docs.example.com/sitemap.xml", 200, SITEMAP);
    host.arrange("GET", "https://docs.example.com/docs/domains", 200, DOMAINS);
    host.arrange("GET", "https://docs.example.com/docs/budgets", 200, BUDGETS);
    host.arrange("GET", "https://docs.example.com/blog/launch", 200, LAUNCH);
    host.call_json(SERVICE, "crawl", json!({})).await?;
    Ok(host)
}

#[tokio::test]
async fn reads_only_the_docs_paths_into_searchable_sections() -> Result<()> {
    let host = crawled().await?;
    let fetched: Vec<String> = host
        .fetched()
        .into_iter()
        .map(|request| request.url)
        .collect();
    assert!(
        !fetched.iter().any(|url| url.ends_with("/blog/launch")),
        "{fetched:?}"
    );

    let hits = host
        .call_json(SERVICE, "search", json!({"query": "custom domain"}))
        .await?;
    let hits = hits.as_array().unwrap();
    assert!(!hits.is_empty());
    assert!(
        hits.iter()
            .all(|hit| hit["url"] != "https://docs.example.com/blog/launch")
    );
    assert_eq!(hits[0]["url"], "https://docs.example.com/docs/domains");
    assert_eq!(hits[0]["title"], "Custom domains");

    let limits = host
        .call_json(
            SERVICE,
            "search",
            json!({"query": "how much does a domain cost"}),
        )
        .await?;
    assert_eq!(limits[0]["anchor"], "limits", "{limits}");

    let section = host
        .call_json(
            SERVICE,
            "read",
            json!({"page": "/docs/domains", "section": "limits"}),
        )
        .await?;
    let markdown = section["markdown"].as_str().unwrap();
    assert!(markdown.contains("$0.10 a month"), "{markdown}");
    assert!(!markdown.contains("crab domain add"));

    let page = host
        .call_json(
            SERVICE,
            "read",
            json!({"page": "https://docs.example.com/docs/domains"}),
        )
        .await?;
    let markdown = page["markdown"].as_str().unwrap();
    assert!(markdown.contains("crab domain add") && markdown.contains("E0110"));
    assert!(!markdown.contains("Footer text"), "{markdown}");

    let pages = host.call_json(SERVICE, "read", json!({})).await?;
    let list = pages["markdown"].as_str().unwrap();
    assert!(
        list.contains("/docs/budgets") && list.contains("/docs/domains"),
        "{list}"
    );
    assert!(!list.contains("/blog/"));

    let lines = host
        .call_json(SERVICE, "grep", json!({"text": "CRAB DOMAIN ADD"}))
        .await?;
    let lines = lines.as_array().unwrap();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert_eq!(lines[0]["anchor"], "adding-a-domain");
    assert!(
        lines[0]["line"]
            .as_str()
            .unwrap()
            .contains("crab domain add acme/search")
    );
    Ok(())
}

#[tokio::test]
async fn a_page_dropped_from_the_sitemap_is_no_longer_answered() -> Result<()> {
    let host = crawled().await?;
    let unlisted = SITEMAP.replace(
        "  <url><loc>https://docs.example.com/docs/budgets</loc><lastmod>2026-11-28</lastmod></url>\n",
        "",
    );
    host.arrange("GET", "https://docs.example.com/sitemap.xml", 200, unlisted);
    host.advance(16 * 60 * 1000);
    host.call_json(SERVICE, "crawl", json!({})).await?;

    let hits = host
        .call_json(SERVICE, "search", json!({"query": "memory budget"}))
        .await?;
    assert_eq!(hits, json!([]));
    let read = host
        .call(
            SERVICE,
            "read",
            json!({"page": "/docs/budgets"}).to_string().as_bytes(),
        )
        .await?;
    assert!(
        !matches!(read.result, berm_api::Output::Done(_)),
        "{:?}",
        read.result
    );
    let unknown: Value = host
        .call_json(SERVICE, "grep", json!({"text": "128 MB"}))
        .await?;
    assert_eq!(unknown, json!([]));
    Ok(())
}
