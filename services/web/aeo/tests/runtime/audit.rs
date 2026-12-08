use anyhow::{Context, Result};
use berm::{Caller, Client, syscall::http::Response};
use berm_api::{Meter, Output, storage::Identity};
use berm_host::test::TestHost;
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};
use std::{fs, path::PathBuf, time::Duration};

mod fixture;

const SITE: &str = "https://seo.example/";
const ACCOUNT: &str = "fixture-caller";

/// A finished audit: its report and what each call it took used.
struct Audit {
    report: Value,
    calls: Vec<Meter>,
}

/// Calls `audit` as `account` until it answers a report.
async fn run(host: &TestHost, account: &str, input: Value) -> Result<Audit> {
    host.advance(1);
    let mut calls = Vec::new();
    for _ in 0..50 {
        let invoked = host
            .host
            .execute(
                fixture::SERVICE,
                "audit",
                serde_json::to_vec(&input)?,
                Some(Caller::Account {
                    id: account.into(),
                    owner: false,
                }),
                None,
                Client::default(),
            )
            .await?;
        let Output::Done(result) = invoked.result else {
            anyhow::bail!("audit failed: {:?}", invoked.result);
        };
        calls.push(invoked.meter);
        let progress: Value = serde_json::from_str(&result)?;
        if !progress["report"].is_null() {
            return Ok(Audit {
                report: progress["report"].clone(),
                calls,
            });
        }
    }
    anyhow::bail!("audit did not finish in 50 calls")
}

fn report(audit: &Audit) -> &Value {
    &audit.report
}

fn sitemap(host: &TestHost, pages: impl IntoIterator<Item = String>) {
    let mut xml = String::from("<urlset>");
    for page in pages {
        xml.push_str(&format!(
            "<url><loc>{page}</loc><lastmod>2020-01-01</lastmod></url>"
        ));
    }
    xml.push_str("</urlset>");
    host.arrange("GET", &format!("{SITE}sitemap.xml"), 200, xml);
}

fn respond(host: &TestHost, url: &str, status: u16, html: String, delay: Duration) {
    host.fetch.respond(
        "GET",
        url,
        Response {
            status,
            body: html.into_bytes(),
            headers: vec![
                ("content-type".into(), "text/html; charset=utf-8".into()),
                ("etag".into(), "\"fixture\"".into()),
                (
                    "last-modified".into(),
                    "Wed, 18 Nov 2026 00:00:00 GMT".into(),
                ),
            ],
        },
        delay,
    );
}

fn respond_content(host: &TestHost, url: &str, kind: &str, body: &str) {
    host.fetch.respond(
        "GET",
        url,
        Response {
            status: 200,
            body: body.as_bytes().to_vec(),
            headers: vec![("content-type".into(), kind.into())],
        },
        Duration::ZERO,
    );
}

fn html(title: &str, body: &str) -> String {
    format!(
        "<!doctype html><html lang=en><head><title>{title}</title><meta name=description content='{title}'></head><body><h1>{title}</h1>{body}</body></html>"
    )
}

fn database(host: &TestHost, account: &str) -> Result<PathBuf> {
    let service = host.host.get(fixture::SERVICE).context("AEO service")?;
    let storage = service.storage_id.get().context("caller storage ID")?;
    let identity = Identity {
        account: account.into(),
        user: None,
    };
    let file = format!("{}.sqlite", identity.digest());
    let prefix = format!("berm-test-{}-", std::process::id());
    for entry in fs::read_dir(std::env::temp_dir())? {
        let entry = entry?;
        if entry.file_name().to_string_lossy().starts_with(&prefix) {
            let path = entry
                .path()
                .join("databases/callers")
                .join(storage)
                .join(&file);
            if path.is_file() {
                return Ok(path);
            }
        }
    }
    anyhow::bail!("fixture caller database missing")
}

/// The pages `account`'s latest audit of `site` audited, in URL order.
fn audited(host: &TestHost, account: &str, site: &str) -> Result<Vec<String>> {
    let conn =
        Connection::open_with_flags(database(host, account)?, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut statement = conn.prepare(
        "SELECT url FROM pages WHERE site = ?1
         AND scanned_run = (SELECT run FROM reports WHERE site = ?1) ORDER BY url",
    )?;
    let urls = statement
        .query_map([site], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(urls)
}

#[tokio::test]
async fn incremental_reports_and_priority() -> Result<()> {
    let host = fixture::host().await?;
    let a = format!("{SITE}a");
    let b = format!("{SITE}b");
    let c = format!("{SITE}c");
    let blocked = format!("{SITE}blocked");
    let redirect = format!("{SITE}redirect");
    let dead = format!("{SITE}dead");
    let missing = format!("{SITE}missing");
    let robots = format!("{SITE}robots.txt");
    let listings = [
        a.clone(),
        b.clone(),
        c.clone(),
        blocked.clone(),
        redirect.clone(),
        dead.clone(),
    ];
    sitemap(&host, listings.clone());
    host.arrange(
        "GET",
        &robots,
        200,
        "User-agent: CrabTalk-AEO\nDisallow: /blocked",
    );
    let a_body = "<a href='/b'>b</a><a href='/dead'>dead</a><a href='/missing'>missing</a><img alt='before'>";
    let b_body = "<a href='/c'>c</a><a href='/a'>a</a>";
    respond(&host, &a, 200, html("Duplicate", a_body), Duration::ZERO);
    respond(&host, &b, 200, html("Duplicate", b_body), Duration::ZERO);
    respond(
        &host,
        &c,
        200,
        html("C", "<a href='/b'>b</a>"),
        Duration::ZERO,
    );
    respond(&host, &redirect, 301, String::new(), Duration::ZERO);
    respond(&host, &dead, 404, String::new(), Duration::ZERO);
    respond(&host, &missing, 200, html("Missing", ""), Duration::ZERO);

    let first = run(
        &host,
        ACCOUNT,
        json!({"site": SITE, "pages": [b], "max": 1}),
    )
    .await?;
    let baseline = report(&first);
    assert_eq!(audited(&host, ACCOUNT, SITE)?, [b.as_str()]);
    assert_eq!(baseline["listed"], 6);
    assert_eq!(baseline["checked"], 6);
    assert_eq!(baseline["audited"], 1);
    assert_eq!(baseline["pending"], 2);
    assert_eq!(baseline["new"], json!([]));
    assert_eq!(baseline["fixed"], json!([]));
    assert!(host.fetched().iter().all(|request| request.url != blocked));
    for kind in ["sitemap_disallows", "page_redirect", "page_unavailable"] {
        assert!(
            baseline["findings"]
                .as_array()
                .unwrap()
                .iter()
                .any(|finding| finding["kind"] == kind)
        );
    }

    for url in [&a, &b, &c] {
        respond(&host, url, 304, String::new(), Duration::ZERO);
    }
    let second = run(&host, ACCOUNT, json!({"site": SITE})).await?;
    let filled = report(&second);
    assert_eq!(audited(&host, ACCOUNT, SITE)?, [a.as_str(), c.as_str()]);
    assert_eq!(filled["audited"], 2);
    assert_eq!(filled["pending"], 0);
    for kind in [
        "duplicate_title",
        "duplicate_description",
        "broken_link",
        "missing_from_sitemap",
    ] {
        assert!(
            filled["new"]
                .as_array()
                .unwrap()
                .iter()
                .any(|finding| finding["kind"] == kind)
        );
    }
    assert!(
        filled["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|finding| {
                finding["kind"] == "duplicate_title"
                    && finding["page"] == a
                    && finding["stale"] == true
            })
    );
    let fetched = host.fetched();
    assert!(fetched.iter().any(|request| {
        request.url == b
            && request
                .headers
                .iter()
                .any(|(name, value)| name == "If-None-Match" && value == "\"fixture\"")
            && request
                .headers
                .iter()
                .any(|(name, _)| name == "If-Modified-Since")
    }));

    respond(
        &host,
        &a,
        200,
        html("Duplicate", &format!("{a_body}<p>New build</p>")),
        Duration::ZERO,
    );
    let unchanged = run(&host, ACCOUNT, json!({"site": SITE})).await?;
    assert_eq!(report(&unchanged)["audited"], 0);

    respond(
        &host,
        &a,
        200,
        html("Duplicate", &format!("{a_body}<img alt='new evidence'>")),
        Duration::ZERO,
    );
    let one_changed = run(&host, ACCOUNT, json!({"site": SITE})).await?;
    assert_eq!(report(&one_changed)["audited"], 1);
    assert_eq!(audited(&host, ACCOUNT, SITE)?, [a.as_str()]);

    respond(
        &host,
        &a,
        200,
        html("A unique title", "<img alt='after'>"),
        Duration::ZERO,
    );
    respond(
        &host,
        &b,
        200,
        html("Duplicate", &format!("{b_body}<img alt='changed'>")),
        Duration::ZERO,
    );
    respond(
        &host,
        &c,
        200,
        html("C", "<a href='/b'>b</a><img alt='changed'>"),
        Duration::ZERO,
    );
    respond(&host, &dead, 200, html("Now reachable", ""), Duration::ZERO);
    let capped = run(&host, ACCOUNT, json!({"site": SITE, "max": 1})).await?;
    assert_eq!(report(&capped)["pending"], 3);
    assert_eq!(audited(&host, ACCOUNT, SITE)?, [dead.as_str()]);
    let prioritized = run(&host, ACCOUNT, json!({"site": SITE, "max": 1})).await?;
    assert_eq!(report(&prioritized)["audited"], 1);
    assert_eq!(audited(&host, ACCOUNT, SITE)?, [b.as_str()]);
    let fixed = run(&host, ACCOUNT, json!({"site": SITE})).await?;
    let fixed = report(&fixed);
    for kind in [
        "duplicate_title",
        "duplicate_description",
        "broken_link",
        "missing_from_sitemap",
    ] {
        assert!(
            fixed["fixed"]
                .as_array()
                .unwrap()
                .iter()
                .any(|finding| finding["kind"] == kind)
        );
    }

    host.arrange("GET", &robots, 503, "");
    sitemap(&host, [a.clone()]);
    let incomplete = run(&host, ACCOUNT, json!({"site": SITE})).await?;
    let incomplete = report(&incomplete);
    assert_eq!(incomplete["sitemap_complete"], false);
    assert_eq!(incomplete["robots_read"], false);
    assert_eq!(incomplete["audited"], 0);
    assert!(
        incomplete["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|finding| finding["page"] == c)
    );
    host.arrange(
        "GET",
        &robots,
        200,
        "User-agent: CrabTalk-AEO\nDisallow: /blocked",
    );

    host.arrange(
        "GET",
        &format!("{SITE}sitemap.xml"),
        200,
        format!("<urlset><url><loc>{a}</loc></url><url><loc>{redirect}</loc></url><url><loc>invalid</loc></url></urlset>"),
    );
    let partial = run(&host, ACCOUNT, json!({"site": SITE})).await?;
    assert_eq!(report(&partial)["sitemap_complete"], false);
    assert_eq!(report(&partial)["listed"], 2);
    assert_eq!(report(&partial)["checked"], 2);
    assert!(audited(&host, ACCOUNT, SITE)?.is_empty());

    sitemap(&host, listings.into_iter().filter(|url| url != &c));
    let removed = run(&host, ACCOUNT, json!({"site": SITE, "max": 0})).await?;
    assert_eq!(report(&removed)["listed"], 5);
    assert!(audited(&host, ACCOUNT, SITE)?.is_empty());
    let conn =
        Connection::open_with_flags(database(&host, ACCOUNT)?, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let rows: i64 = conn.query_row("SELECT count(*) FROM pages WHERE url = ?1", [&c], |row| {
        row.get(0)
    })?;
    assert_eq!(rows, 0);
    let active: i64 = conn.query_row("SELECT count(*) FROM runs", [], |row| row.get(0))?;
    assert_eq!(active, 0);

    let another = run(&host, "another-caller", json!({"site": SITE, "max": 1})).await?;
    assert_eq!(report(&another)["new"], json!([]));
    assert_eq!(audited(&host, "another-caller", SITE)?.len(), 1);
    Ok(())
}

#[tokio::test]
async fn markdown_coverage_tracks_changes_independently_of_html() -> Result<()> {
    let host = fixture::host().await?;
    let section = format!("{SITE}docs/");
    let copy = format!("{section}index.html.md");
    let missing = format!("{section}guide");
    let missing_copy = format!("{missing}.md");
    let robots = format!("{SITE}robots.txt");
    sitemap(&host, [section.clone(), missing.clone()]);
    host.arrange("GET", &robots, 404, "");
    host.arrange("GET", &format!("{SITE}index.html.md"), 404, "");
    host.arrange("GET", SITE, 404, "");
    respond(&host, &section, 200, html("Docs", ""), Duration::ZERO);
    respond(&host, &missing, 200, html("Guide", ""), Duration::ZERO);

    let input = json!({"site": section});
    let has_finding =
        |report: &Value, field: &str| {
            report[field].as_array().unwrap().iter().any(|finding| {
                finding["kind"] == "missing_markdown_copy" && finding["page"] == missing
            })
        };
    let first = run(&host, ACCOUNT, input.clone()).await?;
    assert!(!has_finding(report(&first), "findings"));
    assert!(
        host.fetched()
            .iter()
            .all(|request| request.url != copy && request.url != missing_copy)
    );

    respond_content(&host, SITE, "text/markdown", "# Root");
    respond_content(&host, &copy, "text/plain", "# Docs");
    respond_content(
        &host,
        &missing_copy,
        "application/json",
        r#"{"error":"not found"}"#,
    );
    respond(&host, &section, 304, String::new(), Duration::ZERO);
    let second = run(&host, ACCOUNT, input.clone()).await?;
    let second = report(&second);
    assert_eq!(second["audited"], 0);
    assert!(has_finding(second, "new"));
    let markdown_findings: Vec<_> = second["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|finding| finding["kind"] == "missing_markdown_copy")
        .collect();
    assert_eq!(markdown_findings.len(), 1);
    assert_eq!(markdown_findings[0]["stale"], false);
    assert!(host.fetched().iter().any(|request| {
        request.url == missing
            && request
                .headers
                .iter()
                .any(|(name, value)| name == "Accept" && value == "text/markdown")
            && !request
                .headers
                .iter()
                .any(|(name, _)| name.starts_with("If-"))
    }));

    host.arrange("GET", &missing_copy, 503, "");
    let uncertain = run(&host, ACCOUNT, input.clone()).await?;
    assert!(!has_finding(report(&uncertain), "fixed"));

    respond_content(
        &host,
        &missing_copy,
        "text/x-markdown; charset=utf-8",
        "# Guide",
    );
    respond(&host, &missing, 304, String::new(), Duration::ZERO);
    let fixed = run(&host, ACCOUNT, input).await?;
    let fixed = report(&fixed);
    assert_eq!(fixed["audited"], 0);
    assert!(has_finding(fixed, "fixed"));
    assert!(!has_finding(fixed, "findings"));
    Ok(())
}

#[tokio::test]
async fn markdown_probes_follow_audit_selection_without_repeating_rechecks() -> Result<()> {
    let host = fixture::host().await?;
    let a = format!("{SITE}a");
    let b = format!("{SITE}b");
    let a_copy = format!("{a}.md");
    let b_copy = format!("{b}.md");
    sitemap(&host, [a.clone(), b.clone()]);
    host.arrange("GET", &format!("{SITE}robots.txt"), 404, "");
    respond_content(
        &host,
        &format!("{SITE}index.html.md"),
        "text/markdown",
        "# Root",
    );
    for (url, title) in [(&a, "A"), (&b, "B")] {
        respond(&host, url, 200, html(title, ""), Duration::ZERO);
    }
    respond_content(&host, &a_copy, "text/markdown", "# Guide");
    respond_content(
        &host,
        &b_copy,
        "application/json",
        r#"{"error":"not found"}"#,
    );

    let zero = run(&host, ACCOUNT, json!({"site": SITE, "max": 0})).await?;
    assert_eq!(report(&zero)["pending"], 2);
    assert!(
        host.fetched()
            .iter()
            .all(|request| request.url != a_copy && request.url != b_copy)
    );

    let one = run(
        &host,
        ACCOUNT,
        json!({"site": SITE, "max": 1, "pages": [&b]}),
    )
    .await?;
    assert_eq!(report(&one)["pending"], 1);
    assert_eq!(audited(&host, ACCOUNT, SITE)?, [b.as_str()]);
    assert!(
        report(&one)["new"]
            .as_array()
            .unwrap()
            .iter()
            .any(|finding| { finding["kind"] == "missing_markdown_copy" && finding["page"] == b })
    );
    let fetched = host.fetched();
    assert!(fetched.iter().all(|request| request.url != a_copy));
    assert_eq!(
        fetched
            .iter()
            .filter(|request| request.url == b_copy)
            .count(),
        1
    );

    respond(&host, &b, 200, html("B changed", ""), Duration::ZERO);
    respond_content(&host, &b_copy, "text/markdown", "# Guide");
    let changed = run(
        &host,
        ACCOUNT,
        json!({"site": SITE, "max": 1, "pages": [&b]}),
    )
    .await?;
    assert_eq!(report(&changed)["pending"], 1);
    assert_eq!(audited(&host, ACCOUNT, SITE)?, [b.as_str()]);
    assert!(
        report(&changed)["fixed"]
            .as_array()
            .unwrap()
            .iter()
            .any(|finding| { finding["kind"] == "missing_markdown_copy" && finding["page"] == b })
    );
    let rechecked = host.fetched();
    let rechecked = &rechecked[fetched.len()..];
    assert!(rechecked.iter().all(|request| request.url != a_copy));
    assert_eq!(
        rechecked
            .iter()
            .filter(|request| request.url == b_copy)
            .count(),
        1
    );
    Ok(())
}

#[tokio::test]
async fn check_cursor_resumes_and_wraps() -> Result<()> {
    let host = fixture::host().await?;
    let prefix = format!("{SITE}page-");
    let urls: Vec<_> = (0..1_003)
        .map(|index| format!("{prefix}{index:04}"))
        .collect();
    sitemap(&host, urls.iter().rev().cloned());
    host.arrange("GET", &format!("{SITE}robots.txt"), 404, "");
    let body = html("Cursor fixture", "");
    for url in &urls {
        respond(&host, url, 200, body.clone(), Duration::ZERO);
    }

    let first_window = &urls[..1_000];
    let wrapped_window: Vec<_> = urls[1_000..].iter().chain(&urls[..997]).cloned().collect();
    let mut request_offset = host.fetched().len();
    for (index, window) in [first_window, &wrapped_window].into_iter().enumerate() {
        let completed = run(&host, ACCOUNT, json!({"site": SITE, "max": 0})).await?;
        let report = report(&completed);
        assert_eq!(report["listed"], 1_003);
        assert_eq!(report["checked"], 1_000);

        let expected: Vec<_> = window.iter().map(String::as_str).collect();

        let requests = host.fetched();
        let mut fetched: Vec<_> = requests[request_offset..]
            .iter()
            .map(|request| request.url.as_str())
            .filter(|url| url.starts_with(&prefix))
            .collect();
        request_offset = requests.len();
        fetched.sort_unstable();
        let mut sorted_expected = expected;
        sorted_expected.sort_unstable();
        assert_eq!(
            fetched,
            sorted_expected,
            "page requests in run {}",
            index + 1
        );

        let conn = Connection::open_with_flags(
            database(&host, ACCOUNT)?,
            OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?;
        let cursor: String = conn.query_row(
            "SELECT cursor FROM reports WHERE site = ?1",
            [SITE],
            |row| row.get(0),
        )?;
        assert_eq!(
            &cursor,
            window.last().unwrap(),
            "saved cursor in run {}",
            index + 1
        );
    }
    Ok(())
}

#[tokio::test]
async fn thousand_page_fixture() -> Result<()> {
    let host = fixture::host().await?;
    let urls: Vec<_> = (0..1_000)
        .map(|index| format!("{SITE}page-{index:04}"))
        .collect();
    sitemap(&host, urls.iter().cloned());
    host.arrange("GET", &format!("{SITE}robots.txt"), 404, "");
    let links: Vec<String> = (0..urls.len())
        .map(|index| {
            (1..=24)
                .map(|offset| format!("<a href='{}'>Next</a>", urls[(index + offset) % urls.len()]))
                .collect()
        })
        .collect();
    for (index, (url, links)) in urls.iter().zip(&links).enumerate() {
        respond(
            &host,
            url,
            200,
            html(&format!("Guide {index}"), links),
            Duration::ZERO,
        );
    }
    let first = run(&host, ACCOUNT, json!({"site": SITE})).await?;
    assert_eq!(report(&first)["checked"], 1_000);
    assert_eq!(report(&first)["audited"], 1_000);
    assert_eq!(report(&first)["pending"], 0);
    within_budget("first", &first);

    let path = database(&host, ACCOUNT)?;
    let conn = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let (count, scans): (i64, i64) = conn.query_row(
        "SELECT count(scan), sum(length(CAST(scan AS BLOB))) FROM pages",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    assert_eq!(count, 1_000);
    let pages_bytes: i64 = conn.query_row(
        "SELECT sum(pgsize) FROM dbstat WHERE name = 'pages'",
        [],
        |row| row.get(0),
    )?;
    let pages: i64 = conn.query_row("PRAGMA page_count", [], |row| row.get(0))?;
    let page_size: i64 = conn.query_row("PRAGMA page_size", [], |row| row.get(0))?;
    println!(
        "storage scans_bytes={scans} pages_bytes={pages_bytes} sqlite_bytes={}",
        pages * page_size
    );

    for url in &urls {
        respond(&host, url, 304, String::new(), Duration::from_millis(100));
    }
    let conditional = run(&host, ACCOUNT, json!({"site": SITE})).await?;
    assert_eq!(report(&conditional)["checked"], 1_000);
    assert_eq!(report(&conditional)["audited"], 0);
    within_budget("unchanged", &conditional);

    for (index, (url, links)) in urls.iter().zip(&links).enumerate() {
        respond(
            &host,
            url,
            200,
            html(&format!("Revised guide {index}"), links),
            Duration::from_millis(100),
        );
    }
    let changed = run(&host, ACCOUNT, json!({"site": SITE, "max": 1_001})).await?;
    assert_eq!(report(&changed)["checked"], 1_000);
    assert_eq!(report(&changed)["audited"], 1_000);
    assert_eq!(report(&changed)["pending"], 0);
    within_budget("all_changed", &changed);

    for url in &urls {
        respond(&host, url, 304, String::new(), Duration::ZERO);
    }
    let extra = format!("{SITE}zz-last");
    sitemap(&host, urls.iter().cloned().chain([extra.clone()]));
    respond(&host, &extra, 200, html("Extra", ""), Duration::ZERO);
    let offset = host.fetched().len();
    let rotated = run(&host, ACCOUNT, json!({"site": SITE})).await?;
    assert_eq!(report(&rotated)["listed"], 1_001);
    assert_eq!(report(&rotated)["checked"], 1_000);
    assert_eq!(audited(&host, ACCOUNT, SITE)?, [extra.as_str()]);
    let mut actual: Vec<_> = host.fetched()[offset..]
        .iter()
        .map(|request| request.url.clone())
        .filter(|url| url.starts_with(&format!("{SITE}page-")) || url == &extra)
        .collect();
    actual.sort_unstable();
    let mut expected: Vec<_> = std::iter::once(extra.clone())
        .chain(urls[..999].iter().cloned())
        .collect();
    expected.sort_unstable();
    assert_eq!(actual, expected);
    let cursor: String = conn.query_row("SELECT cursor FROM reports", [], |row| row.get(0))?;
    assert_eq!(cursor, urls[998]);
    Ok(())
}

#[tokio::test]
async fn a_large_site_finishes_across_calls() -> Result<()> {
    let host = fixture::host().await?;
    let urls: Vec<_> = (0..50_000)
        .map(|index| format!("{SITE}page-{index:05}"))
        .collect();
    sitemap(&host, urls.iter().cloned());
    host.arrange("GET", &format!("{SITE}robots.txt"), 404, "");
    let links: String = urls[..120]
        .iter()
        .map(|url| format!("<a href='{url}'>Related guide</a>"))
        .collect();
    let text = "<p>A paragraph of a long guide that a real site serves.</p>".repeat(2_500);
    for (index, url) in urls[..1_000].iter().enumerate() {
        let body = match index < 50 {
            true => format!("{links}{text}"),
            false => String::new(),
        };
        respond(
            &host,
            url,
            200,
            html(&format!("Guide {index}"), &body),
            Duration::ZERO,
        );
    }
    let audit = run(&host, ACCOUNT, json!({"site": SITE})).await?;
    assert_eq!(report(&audit)["listed"], 50_000);
    assert_eq!(report(&audit)["checked"], 1_000);
    assert_eq!(report(&audit)["audited"], 1_000);
    within_budget("large", &audit);
    Ok(())
}

/// What each call of `audit` used; the host fails a call past its budget.
fn within_budget(scenario: &str, audit: &Audit) {
    let total = audit
        .calls
        .iter()
        .fold(Meter::default(), |mut total, call| {
            total += *call;
            total
        });
    println!(
        "{scenario} calls={} cpu_us={} rows_read={} rows_written={}",
        audit.calls.len(),
        total.cpu,
        total.read,
        total.written
    );
    for (index, call) in audit.calls.iter().enumerate() {
        println!(
            "{scenario} call={index} cpu_us={} rows_read={} rows_written={}",
            call.cpu, call.read, call.written
        );
    }
}
