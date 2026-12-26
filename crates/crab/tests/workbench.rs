use anyhow::Result;
use axum::{
    body::{self, Body},
    http::{Request, StatusCode, header},
};
use berm::abi::{ABI_SECTION, SERVICE_SECTION, UI_SECTION};
use berm_api::{
    Image, ServiceRecord,
    host::Deploy,
    ui::{Bundle, Csp, Meta},
};
use berm_build::fixture;
use crab_agent::host::{Daemon, Node, Status};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs, time::Duration};
use tower::ServiceExt;

fn fixture_with_ui(html: &str, connect_domain: &str) -> Result<Vec<u8>> {
    let base = fixture::image("berm-fixture")?;
    let mut meta = BTreeMap::new();
    meta.insert(
        "inbox".into(),
        Meta {
            title: Some("Fixture UI".into()),
            description: Some("Interactive fixture view".into()),
            csp: Csp {
                connect_domains: vec![connect_domain.into()],
                ..Default::default()
            },
        },
    );
    let bundle = Bundle::new([("inbox".into(), html.as_bytes().to_vec())], &meta)?;

    // `echo` names the page, as `#[tool(ui = "inbox")]` compiles it.
    let mut abi = Vec::new();
    for record in serde_json::Deserializer::from_slice(
        Image(&base).section(ABI_SECTION)?.expect("abi section"),
    )
    .into_iter::<Value>()
    {
        let mut record = record?;
        if record["tool"]["name"] == "echo" {
            record["tool"]["ui"] = json!("inbox");
        }
        abi.extend(serde_json::to_vec(&record)?);
    }
    let image = Image(&base).replace_section(ABI_SECTION, &abi)?;

    let service_bytes = Image(&image)
        .section(SERVICE_SECTION)?
        .expect("service section");
    let mut service: ServiceRecord = serde_json::from_slice(service_bytes)?;
    service.ui = bundle.index;

    let image = Image(&image).replace_section(SERVICE_SECTION, &serde_json::to_vec(&service)?)?;
    Image(&image).with_section(UI_SECTION, &bundle.content)
}

#[tokio::test(flavor = "multi_thread")]
async fn ui_bundle_serves_via_host_and_crab_dev_workbench() -> Result<()> {
    let html = "<!doctype html><html><body><h1>Hello MCP App</h1></body></html>";
    let image = fixture_with_ui(html, "https://api.example.com")?;

    let root = tempfile::tempdir()?;
    let node = Node::new(
        root.path().into(),
        root.path().join("secrets.toml"),
        8,
        Duration::from_secs(1),
        Duration::from_secs(30),
    )
    .await?;
    let digest = node.keep(&image).await?;
    let deploy: Deploy =
        serde_json::from_value(json!({"reference": digest, "digest": digest, "force": true}))?;
    let (installed, _) = node.deploy("fixture", deploy).await?;
    assert_eq!(installed.service.manifest.ui.len(), 1);
    assert_eq!(installed.service.manifest.ui[0].name, "inbox");
    let echo = installed
        .service
        .manifest
        .tools
        .iter()
        .find(|tool| tool.name == "echo")
        .expect("echo");
    assert_eq!(echo.ui.as_deref(), Some("inbox"));

    let dev = Daemon::new(
        node.clone(),
        Status {
            pid: 1,
            data_root: root.path().into(),
            since: 0,
            version: None,
        },
    );
    let router = dev.router();

    // Bundled UI view served directly through berm-host route (no .html extension).
    let res = router
        .clone()
        .oneshot(Request::get("/services/local/fixture/ui/inbox").body(Body::empty())?)
        .await?;
    assert_eq!(res.status(), StatusCode::OK);
    let bytes = body::to_bytes(res.into_body(), 1 << 20).await?;
    assert_eq!(bytes.as_ref(), html.as_bytes());

    let missing = router
        .clone()
        .oneshot(Request::get("/services/local/fixture/ui/nope").body(Body::empty())?)
        .await?;
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);

    // Workbench page at /__ui.
    let page = router
        .clone()
        .oneshot(Request::get("/__ui").body(Body::empty())?)
        .await?;
    assert_eq!(page.status(), StatusCode::OK);
    let page_body = body::to_bytes(page.into_body(), 1 << 20).await?;
    assert!(String::from_utf8_lossy(&page_body).contains("SEP-1865 Workbench"));

    // Services API lists digest-versioned ui:// URI and linked tool.
    let api = router
        .clone()
        .oneshot(Request::get("/__ui/api/services").body(Body::empty())?)
        .await?;
    assert_eq!(api.status(), StatusCode::OK);
    let list: Value = serde_json::from_slice(&body::to_bytes(api.into_body(), 1 << 20).await?)?;
    assert_eq!(list[0]["name"], "fixture");
    assert_eq!(list[0]["ui"][0]["name"], "inbox");
    assert_eq!(list[0]["ui"][0]["tools"], json!(["echo"]));
    assert!(
        list[0]["ui"][0]["uri"]
            .as_str()
            .unwrap()
            .ends_with("/inbox")
    );
    assert!(
        list[0]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|tool| tool["name"] == "echo" && tool["ui"] == "inbox")
    );

    // Sandboxed raw UI route enforces declared CSP and no-store cache control.
    let raw = router
        .clone()
        .oneshot(Request::get("/__ui/raw/fixture/inbox").body(Body::empty())?)
        .await?;
    assert_eq!(raw.status(), StatusCode::OK);
    assert_eq!(raw.headers()[header::CACHE_CONTROL], "no-store");
    let csp = raw.headers()[header::CONTENT_SECURITY_POLICY].to_str()?;
    assert!(csp.contains("connect-src https://api.example.com"), "{csp}");
    let raw_bytes = body::to_bytes(raw.into_body(), 1 << 20).await?;
    assert_eq!(raw_bytes.as_ref(), html.as_bytes());

    // Live-from-disk --ui-dir override reads {name}.html on every request.
    let live = tempfile::tempdir()?;
    fs::write(live.path().join("inbox.html"), "<h1>Live v1</h1>")?;
    let mut dirs = BTreeMap::new();
    dirs.insert("fixture".into(), live.path().to_path_buf());
    let live_router = Daemon::with_ui_dirs(
        node,
        Status {
            pid: 1,
            data_root: root.path().into(),
            since: 0,
            version: None,
        },
        dirs,
    )
    .router();
    let v1 = live_router
        .clone()
        .oneshot(Request::get("/__ui/raw/fixture/inbox").body(Body::empty())?)
        .await?;
    assert_eq!(
        body::to_bytes(v1.into_body(), 1 << 20).await?.as_ref(),
        b"<h1>Live v1</h1>"
    );
    fs::write(live.path().join("inbox.html"), "<h1>Live v2</h1>")?;
    let v2 = live_router
        .oneshot(Request::get("/__ui/raw/fixture/inbox").body(Body::empty())?)
        .await?;
    assert_eq!(
        body::to_bytes(v2.into_body(), 1 << 20).await?.as_ref(),
        b"<h1>Live v2</h1>"
    );
    Ok(())
}
