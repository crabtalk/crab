//! The docs service against an arranged site: the sitemap's pages under the
//! `site` var's path and those the `pages` var names read into sections, searched, read whole or by section and
//! grepped, a page's Markdown kept in place of its HTML, and a page dropped
//! from the sitemap no longer answered or kept.

use anyhow::Result;
use berm::syscall::http::Response;
use berm_build::fixture;
use berm_host::test::TestHost;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::time::Duration;

/// 2026-11-29T00:00:00Z.
const NOW: u64 = 1_795_910_400_000;

const SERVICE: &str = "docs";

const HOUR: u64 = 60 * 60 * 1000;

const SITEMAP: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
  <url><loc>https://docs.example.com/docs/domains</loc><lastmod>2026-11-28</lastmod></url>
  <url><loc>https://docs.example.com/docs/budgets</loc><lastmod>2026-11-28</lastmod></url>
  <url><loc>https://docs.example.com/docs/secrets</loc><lastmod>2026-11-28</lastmod></url>
  <url><loc>https://docs.example.com/blog/launch</loc><lastmod>2026-11-28</lastmod></url>
  <url><loc>https://docs.example.com/pricing</loc><lastmod>2026-11-28</lastmod></url>
</urlset>"#;

/// The domains page, which answers its URL with Markdown to an `Accept` that
/// names it.
const DOMAINS: &str = "# Custom domains\n\nServe a service at a hostname of your own.\n\n## Adding a domain\n\nRun `crab domain add acme/search mcp.acme.dev` and create the DNS records it prints.\n\n## [Limits](https://docs.example.com/docs/domains#limits)\n\nEach custom domain costs $0.10 a month. Refusals carry E0110.\n";

const SECRETS: &str = r#"<html><head><title>Secrets</title></head><body><main>
<h1>Secrets</h1><p>HTML the Markdown copy stands in for.</p></main></body></html>"#;

/// The secrets page's Markdown copy at its `.md` URL.
const SECRETS_COPY: &str = "# Secrets\n\nSet a provider key with `crab secret set`.\n";

const BUDGETS: &str = r#"<html><head><title>Budgets</title></head><body><main>
<h1>Budgets</h1><p>Each tool declares a memory budget from 1 to 128 MB.</p></main></body></html>"#;

const LAUNCH: &str = r#"<html><head><title>Launch</title></head><body><main>
<h1>Launch</h1><p>We launched custom domains today.</p></main></body></html>"#;

/// The pricing page, outside the docs' path and named by the `pages` var.
const PRICING: &str = "# Pricing\n\nGo is $5.00 monthly.\n";

fn markdown(body: &str) -> Response {
    Response {
        status: 200,
        headers: vec![("content-type".into(), "text/markdown; charset=utf-8".into())],
        body: body.into(),
    }
}

async fn crawled() -> Result<TestHost> {
    let host = TestHost::open(NOW).await?;
    host.deploy_with_vars(
        SERVICE,
        &fixture::image("crab-docs")?,
        &[
            ("site", "https://docs.example.com/docs/"),
            ("pages", "\n/pricing\n"),
        ],
    )
    .await?;
    host.arrange("GET", "https://docs.example.com/robots.txt", 404, "");
    host.arrange("GET", "https://docs.example.com/sitemap.xml", 200, SITEMAP);
    host.fetch.respond(
        "GET",
        "https://docs.example.com/docs/domains",
        markdown(DOMAINS),
        Duration::ZERO,
    );
    host.arrange("GET", "https://docs.example.com/docs/budgets", 200, BUDGETS);
    host.arrange("GET", "https://docs.example.com/docs/secrets", 200, SECRETS);
    host.fetch.respond(
        "GET",
        "https://docs.example.com/docs/secrets.md",
        markdown(SECRETS_COPY),
        Duration::ZERO,
    );
    host.arrange("GET", "https://docs.example.com/blog/launch", 200, LAUNCH);
    host.fetch.respond(
        "GET",
        "https://docs.example.com/pricing",
        markdown(PRICING),
        Duration::ZERO,
    );
    crawl(&host).await?;
    Ok(host)
}

/// Crawl, a run after another until none is left.
async fn crawl(host: &TestHost) -> Result<()> {
    host.call_json(SERVICE, "crawl", json!({})).await?;
    while !host.fire().await?.is_empty() {}
    Ok(())
}

#[tokio::test]
async fn reads_only_the_docs_paths_and_named_pages_into_searchable_sections() -> Result<()> {
    let host = crawled().await?;
    let fetched = host.fetched();
    let urls: Vec<&str> = fetched.iter().map(|request| request.url.as_str()).collect();
    assert!(
        !urls.iter().any(|url| url.ends_with("/blog/launch")),
        "{urls:?}"
    );
    assert!(
        !urls.contains(&"https://docs.example.com/docs/domains.md"),
        "{urls:?}"
    );
    let header = |request: &berm::syscall::http::Request, name: &str| {
        request
            .headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.clone())
    };
    for request in &fetched {
        let agent = header(request, "user-agent").unwrap_or_default();
        assert!(
            agent.starts_with("CrabTalk-Docs/"),
            "{}: {agent}",
            request.url
        );
    }
    let domains = fetched
        .iter()
        .find(|request| request.url == "https://docs.example.com/docs/domains")
        .unwrap();
    assert!(
        header(domains, "accept").is_some_and(|accept| accept.starts_with("text/markdown")),
        "{:?}",
        domains.headers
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
    assert_eq!(page["markdown"], DOMAINS);
    assert_eq!(page["title"], "Custom domains");

    let copy = host
        .call_json(SERVICE, "read", json!({"page": "/docs/secrets"}))
        .await?;
    assert_eq!(copy["markdown"], SECRETS_COPY);

    let converted = host
        .call_json(SERVICE, "read", json!({"page": "/docs/budgets"}))
        .await?;
    let markdown = converted["markdown"].as_str().unwrap();
    assert!(
        markdown.contains("memory budget from 1 to 128 MB"),
        "{markdown}"
    );
    assert!(!markdown.contains("<main>"), "{markdown}");

    let pages = host.call_json(SERVICE, "read", json!({})).await?;
    let list = pages["markdown"].as_str().unwrap();
    assert!(
        list.contains("/docs/budgets") && list.contains("/docs/domains"),
        "{list}"
    );
    assert!(!list.contains("/blog/"));

    let pricing = host
        .call_json(SERVICE, "read", json!({"page": "/pricing"}))
        .await?;
    assert_eq!(pricing["markdown"], PRICING);

    let missing = host
        .call(
            SERVICE,
            "read",
            br#"{"page":"gopher://127.0.0.1:6379/_INFO"}"#,
        )
        .await?;
    assert!(missing.denied, "{:?}", missing.result);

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
    crawl(&host).await?;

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

    let kept = Connection::open(host.host.databases.path(SERVICE))?.query_row(
        "SELECT (SELECT count(*) FROM docs_pages WHERE url = ?1)
              + (SELECT count(*) FROM docs_sections WHERE url = ?1)
              + (SELECT count(*) FROM docs_search WHERE docs_search MATCH 'budget')",
        ["https://docs.example.com/docs/budgets"],
        |row| row.get::<_, i64>(0),
    )?;
    assert_eq!(kept, 0);
    Ok(())
}

#[tokio::test]
async fn one_crawl_reads_every_page_a_run_after_another() -> Result<()> {
    let host = TestHost::open(NOW).await?;
    host.deploy_with_vars(
        SERVICE,
        &fixture::image("crab-docs")?,
        &[("site", "https://docs.example.com")],
    )
    .await?;
    let urls: Vec<String> = (0..45)
        .map(|page| format!("https://docs.example.com/docs/page-{page}"))
        .collect();
    let sitemap: String = urls
        .iter()
        .map(|url| format!("<url><loc>{url}</loc></url>"))
        .collect();
    host.arrange("GET", "https://docs.example.com/robots.txt", 404, "");
    host.arrange(
        "GET",
        "https://docs.example.com/sitemap.xml",
        200,
        format!(
            r#"<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">{sitemap}</urlset>"#
        ),
    );
    for (page, url) in urls.iter().enumerate() {
        host.fetch.respond(
            "GET",
            url,
            markdown(&format!("# Page {page}\n\nThe text of page {page}.\n")),
            Duration::ZERO,
        );
    }

    // An hour between runs: a page a run fetched stays done for the rest of
    // the crawl, and none is fetched twice.
    host.call_json(SERVICE, "crawl", json!({})).await?;
    host.advance(HOUR);
    while !host.fire().await?.is_empty() {
        host.advance(HOUR);
    }
    let fetched: Vec<String> = host
        .fetched()
        .into_iter()
        .map(|request| request.url)
        .filter(|url| url.contains("/docs/page-"))
        .collect();
    assert_eq!(fetched.len(), urls.len(), "{fetched:?}");
    let pages = host.call_json(SERVICE, "read", json!({})).await?;
    let list = pages["markdown"].as_str().unwrap();
    assert_eq!(list.lines().count(), urls.len(), "{list}");

    // The next crawl checks each page whose sitemap gives no lastmod once.
    let before = host.fetched().len();
    host.call_json(SERVICE, "crawl", json!({})).await?;
    while !host.fire().await?.is_empty() {}
    let checked = host.fetched()[before..]
        .iter()
        .filter(|request| request.url.contains("/docs/page-"))
        .count();
    assert_eq!(checked, urls.len());
    Ok(())
}

#[tokio::test]
async fn status_reports_counts_and_indexed_pages() -> Result<()> {
    let host = crawled().await?;
    let status = host.call_json(SERVICE, "status", json!({})).await?;
    assert_eq!(status["site"], "https://docs.example.com/docs/");
    assert_eq!(status["listed"], 4);
    assert_eq!(status["pages"], 4);
    assert_eq!(status["failed"], 0);
    assert_eq!(status["crawled_at"], NOW);
    assert!(status["sections"].as_u64().unwrap() >= 4);
    assert!(status["bytes"].as_u64().unwrap() > 0);
    let items = status["items"].as_array().unwrap();
    assert_eq!(items.len(), 4);
    assert_eq!(items[0]["url"], "https://docs.example.com/docs/budgets");
    Ok(())
}

#[tokio::test]
async fn skips_md_sitemap_duplicates_and_reads_trailing_slash_md_copy() -> Result<()> {
    let host = TestHost::open(NOW).await?;
    host.deploy_with_vars(
        SERVICE,
        &fixture::image("crab-docs")?,
        &[
            ("site", "https://docs.example.com/docs/"),
            ("pages", "/pricing.md\n"),
        ],
    )
    .await?;
    let sitemap = r#"<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
      <url><loc>https://docs.example.com/docs/runners/</loc></url>
      <url><loc>https://docs.example.com/docs/runners.md</loc></url>
      <url><loc>https://docs.example.com/pricing.md</loc></url>
    </urlset>"#;
    host.arrange("GET", "https://docs.example.com/robots.txt", 404, "");
    host.arrange("GET", "https://docs.example.com/sitemap.xml", 200, sitemap);
    host.arrange(
        "GET",
        "https://docs.example.com/docs/runners/",
        200,
        "<html><head><title>Runners</title></head><body><main><h1>Runners</h1><p>HTML copy</p></main></body></html>",
    );
    host.arrange(
        "GET",
        "https://docs.example.com/docs/runners/index.html.md",
        404,
        "",
    );
    host.fetch.respond(
        "GET",
        "https://docs.example.com/docs/runners.md",
        markdown("# Runners\n\nUse `jog-max-4vcpu` for CPU-bound jobs.\n"),
        Duration::ZERO,
    );
    host.fetch.respond(
        "GET",
        "https://docs.example.com/pricing.md",
        markdown("# Pricing\n\nBilled by the second.\n"),
        Duration::ZERO,
    );

    crawl(&host).await?;
    let status = host.call_json(SERVICE, "status", json!({})).await?;
    assert_eq!(status["listed"], 2);
    assert_eq!(status["pages"], 2);
    let hits = host
        .call_json(SERVICE, "grep", json!({"text": "jog-max-4vcpu"}))
        .await?;
    let hits = hits.as_array().unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0]["url"], "https://docs.example.com/docs/runners/");
    Ok(())
}

/// The rows `crawl` has written since the service was deployed.
async fn written(host: &TestHost) -> Result<u64> {
    Ok(host
        .host
        .meters(SERVICE)
        .await?
        .into_iter()
        .filter(|meter| meter.tool == "crawl")
        .map(|meter| meter.written)
        .sum())
}

/// Crawl to the end, each run held to the rows `crawl` may write.
async fn crawl_within(host: &TestHost, budget: u64) -> Result<()> {
    let mut before = written(host).await?;
    host.call_json(SERVICE, "crawl", json!({})).await?;
    loop {
        let after = written(host).await?;
        assert!(after - before <= budget, "{}", after - before);
        before = after;
        if host.fire().await?.is_empty() {
            return Ok(());
        }
    }
}

#[tokio::test]
async fn a_large_site_is_crawled_within_each_runs_rows() -> Result<()> {
    let host = TestHost::open(NOW).await?;
    let service = host
        .deploy_with_vars(
            SERVICE,
            &fixture::image("crab-docs")?,
            &[("site", "https://docs.example.com")],
        )
        .await?;
    let budget = service.service.budget("crawl").unwrap().written;
    let sitemap = |pages: usize| {
        let urls: String = (0..pages)
            .map(|page| format!("<url><loc>https://docs.example.com/page-{page}</loc></url>"))
            .collect();
        format!(r#"<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">{urls}</urlset>"#)
    };
    let long = |sections: usize| -> String {
        (0..sections)
            .map(|section| format!("## Part {section}\n\nWord{section} is here.\n\n"))
            .collect()
    };
    let serve = |page: usize, body: &str| {
        host.fetch.respond(
            "GET",
            &format!("https://docs.example.com/page-{page}"),
            markdown(body),
            Duration::ZERO,
        );
    };
    host.arrange("GET", "https://docs.example.com/robots.txt", 404, "");
    host.arrange(
        "GET",
        "https://docs.example.com/sitemap.xml",
        200,
        sitemap(260),
    );
    serve(0, &long(400));
    for page in 1..260 {
        serve(page, "# Page\n\nShort.\n");
    }
    crawl_within(&host, budget).await?;
    let status = host.call_json(SERVICE, "status", json!({})).await?;
    assert_eq!(status["pages"], 260);
    assert_eq!(status["sections"], 400 + 259);

    // The long page shrinks, and most of the others leave the sitemap.
    serve(0, &long(10));
    host.arrange(
        "GET",
        "https://docs.example.com/sitemap.xml",
        200,
        sitemap(5),
    );
    host.advance(24 * HOUR);
    crawl_within(&host, budget).await?;
    let status = host.call_json(SERVICE, "status", json!({})).await?;
    assert_eq!(status["pages"], 5);
    assert_eq!(status["sections"], 10 + 4);
    let gone = host
        .call_json(SERVICE, "grep", json!({"text": "Word399"}))
        .await?;
    assert_eq!(gone, json!([]));
    Ok(())
}
