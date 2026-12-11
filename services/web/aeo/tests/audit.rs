use aeo::report::{CheckName, Code, Level, Report, State};
use berm_lang::{http::Response, test};

fn respond(method: &str, url: &str, status: u16, headers: &[(&str, &str)], body: &str) {
    test::respond_with(
        method,
        url,
        Response {
            status,
            headers: headers
                .iter()
                .map(|(name, value)| ((*name).into(), (*value).into()))
                .collect(),
            body: body.as_bytes().to_vec(),
        },
    );
}

fn html(url: &str, body: &str) {
    respond("GET", url, 200, &[("content-type", "text/html")], body);
}

fn missing(method: &str, url: &str) {
    respond(method, url, 404, &[("content-type", "text/plain")], "");
}

fn site(robots: (u16, &str)) {
    test::forget();
    let words = "Text a crawler reads without running scripts. ".repeat(10);
    respond(
        "GET",
        "https://example.com/",
        200,
        &[
            ("content-type", "text/html"),
            ("link", r#"</.well-known/api-catalog>; rel="api-catalog""#),
        ],
        &format!(
            r#"<html><head><link rel="icon" href="/favicon.svg" sizes="any"><link rel="apple-touch-icon" href="/touch.png"></head><body><p>{words}</p><script>app()</script></body></html>"#
        ),
    );
    html("https://example.com/a", &format!("<p>{words}</p>"));
    html("https://example.com/later", &format!("<p>{words}</p>"));
    html(
        "https://example.com/shell",
        r#"<div id="root"></div><script src="/app.js"></script><svg><text>Logo</text></svg>"#,
    );
    respond(
        "GET",
        "https://example.com/private/x",
        301,
        &[("location", "https://example.com/a")],
        "",
    );
    respond(
        "GET",
        "https://example.com/robots.txt",
        robots.0,
        &[("content-type", "text/plain")],
        robots.1,
    );
    respond(
        "GET",
        "https://example.com/sitemap.xml",
        200,
        &[("content-type", "application/xml")],
        "<urlset><url><loc>https://example.com/</loc></url><url><loc>https://example.com/a</loc></url><url><loc>https://example.com/private/x</loc></url><url><loc>https://example.com/shell</loc></url><url><loc>https://example.com/later</loc></url></urlset>",
    );
    respond(
        "GET",
        "https://example.com/llms.txt",
        200,
        &[("content-type", "text/plain")],
        "# Example\n\n- [A](/a)\n- [Gone](/gone)\n- [API](https://example.com/mcp)\n",
    );
    missing("GET", "https://example.com/gone");
    respond(
        "GET",
        "https://example.com/mcp",
        405,
        &[("content-type", "text/plain")],
        "",
    );
    respond(
        "GET",
        "https://example.com/.well-known/api-catalog",
        200,
        &[("content-type", "application/linkset+json")],
        r#"{"linkset":[]}"#,
    );
    respond(
        "GET",
        "https://example.com/.well-known/mcp/server-card.json",
        200,
        &[("content-type", "application/json")],
        r#"{"remotes":[{"type":"streamable-http","url":"https://mcp.example.com/mcp"}]}"#,
    );
    missing(
        "GET",
        "https://example.com/.well-known/agent-skills/index.json",
    );
    missing("GET", "https://example.com/.well-known/agent-card.json");
    missing(
        "GET",
        "https://example.com/.well-known/oauth-protected-resource",
    );
    html("https://example.com/auth.md", "<p>Not found</p>");
    respond(
        "GET",
        "https://example.com/.well-known/ai-catalog.json",
        200,
        &[("content-type", "application/json")],
        "not json",
    );
    missing("POST", "https://mcp.example.com/");
    respond(
        "POST",
        "https://mcp.example.com/mcp",
        401,
        &[(
            "www-authenticate",
            r#"Bearer resource_metadata="https://mcp.example.com/.well-known/oauth-protected-resource""#,
        )],
        "",
    );
    missing("POST", "https://example.com/mcp");
}

fn codes(report: &Report) -> Vec<(Code, Level, Option<&str>, usize)> {
    report
        .checks
        .iter()
        .flat_map(|check| &check.issues)
        .map(|issue| {
            (
                issue.code,
                issue.level,
                issue.subject.as_deref(),
                issue.pages,
            )
        })
        .collect()
}

#[test]
fn reports_what_keeps_agents_out_first() {
    site((
        200,
        "User-agent: GPTBot\nDisallow: /private\n\nUser-agent: *\nAllow: /\nContent-Signal: ai-input=no\n",
    ));
    let report = Report::audit("example.com", 0).unwrap();
    assert_eq!(report.site, "https://example.com/");
    assert_eq!(
        report.evidence.icon.as_deref(),
        Some("https://example.com/touch.png")
    );
    assert_eq!(report.evidence.pages, 5);
    assert_eq!(
        codes(&report),
        [
            (
                Code::CrawlerBlocked,
                Level::KeepsAgentsOut,
                Some("GPTBot"),
                1
            ),
            (
                Code::ContentSignal,
                Level::KeepsAgentsOut,
                Some("ai-input"),
                0
            ),
            (Code::ContentNeedsJavaScript, Level::KeepsAgentsOut, None, 1),
            (Code::PageNotOk, Level::KeepsAgentsOut, None, 1),
            (Code::SitemapNotInRobots, Level::Info, None, 0),
            (Code::DeadLlmsTxtLinks, Level::Fix, None, 1),
            (Code::NoMarkdown, Level::Info, None, 3),
            (
                Code::InvalidDiscoveryFile,
                Level::Fix,
                Some("AI catalog"),
                0
            ),
        ]
    );
    let passed: Vec<CheckName> = report
        .checks
        .iter()
        .filter(|check| check.passed)
        .map(|check| check.check)
        .collect();
    assert_eq!(passed, [CheckName::LinkHeaders, CheckName::McpServer]);
    assert_eq!((report.score.passed, report.score.of), (2, 9));
    assert_eq!(report.checks[0].severity, Some(Level::KeepsAgentsOut));
    let blocked = &report.checks[0].issues[0];
    assert_eq!(blocked.samples, ["https://example.com/private/x"]);
    assert_eq!(report.evidence.llms.broken, ["https://example.com/gone"]);
    let states: Vec<_> = report
        .evidence
        .discovery
        .iter()
        .map(|file| &file.state)
        .collect();
    assert_eq!(
        states,
        [
            &State::Found,
            &State::Found,
            &State::Absent,
            &State::Absent,
            &State::Absent,
            &State::Absent,
            &State::Invalid,
        ]
    );
    let mcp = report.evidence.mcp.unwrap();
    assert_eq!(mcp.url, "https://mcp.example.com/mcp");
    assert!(mcp.sign_in);
    let shell = &report.evidence.samples[3];
    assert_eq!(
        (shell.url.as_str(), shell.scripts, shell.text),
        ("https://example.com/shell", Some(1), Some(0))
    );
}

#[test]
fn a_robots_txt_server_error_disallows_everything() {
    site((503, ""));
    let report = Report::audit("https://example.com/a", 0).unwrap();
    let robots = &report.checks[0].issues[0];
    assert_eq!(
        (robots.code, robots.level),
        (Code::RobotsUnreachable, Level::KeepsAgentsOut)
    );
    assert!(
        !report
            .checks
            .iter()
            .flat_map(|check| &check.issues)
            .any(|issue| issue.code == Code::CrawlerBlocked)
    );
}

#[test]
fn reads_no_sample_page_robots_txt_keeps_crabtalk_aeo_from() {
    site((200, "User-agent: CrabTalk-AEO\nDisallow: /shell\n"));
    let report = Report::audit("example.com", 0).unwrap();
    assert!(
        report
            .evidence
            .samples
            .iter()
            .all(|sample| sample.url != "https://example.com/shell")
    );
    assert!(
        !test::fetched()
            .iter()
            .any(|request| request.url == "https://example.com/shell")
    );
}

#[test]
fn names_the_largest_icon_or_favicon_ico() {
    site((200, "User-agent: *\nAllow: /\n"));
    let home = |head: &str| {
        html(
            "https://example.com/",
            &format!("<html><head>{head}</head><body><p>Home</p></body></html>"),
        )
    };
    home(
        r#"<link rel="shortcut icon" href="/32.png" sizes="32x32"><link rel="icon" href="https://cdn.example.net/192.png" sizes="192x192"><link rel="mask-icon" href="/mask.svg">"#,
    );
    let report = Report::audit("example.com", 0).unwrap();
    assert_eq!(
        report.evidence.icon.as_deref(),
        Some("https://cdn.example.net/192.png")
    );
    home("");
    let report = Report::audit("example.com", 0).unwrap();
    assert_eq!(
        report.evidence.icon.as_deref(),
        Some("https://example.com/favicon.ico")
    );
}
