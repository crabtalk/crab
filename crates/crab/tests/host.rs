use anyhow::Result;
use axum::{
    body::Body,
    http::{Method, Request, StatusCode},
};
use berm_api::digest;
use crab_agent::{
    cmd::billing,
    host::{Daemon, Node, Status},
};
use crabtalk_sdk::client::Client;
use std::{process, time::Duration};
use tokio::net::TcpListener;
use tower::ServiceExt;

#[tokio::test]
async fn local_host_answers_the_status_probe_without_deployed_services() -> Result<()> {
    let root = tempfile::tempdir()?;
    let node = Node::new(
        root.path().into(),
        root.path().join("secrets.toml"),
        4,
        Duration::from_millis(100),
        Duration::from_secs(60),
    )
    .await?;
    let dev = Daemon::new(
        node,
        Status {
            pid: process::id(),
            data_root: root.path().into(),
            since: 0,
            version: None,
        },
    );
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let client = Client::new(format!("http://{}", listener.local_addr()?));
    let server = tokio::spawn(async move { axum::serve(listener, dev.router()).await });
    let serving = client.health().await;
    server.abort();
    assert!(serving?);
    Ok(())
}

#[test]
fn local_plans_explain_how_to_sign_in_before_contacting_the_host() {
    let client = Client::new("http://127.0.0.1:0");
    for json in [false, true] {
        let error = billing::plans(&client, json).unwrap_err();
        assert_eq!(
            error.to_string(),
            "plans require logging in to crab Cloud; run `crab auth login`"
        );
    }
}

#[tokio::test]
async fn an_upload_that_misses_its_digest_is_refused_and_not_kept() -> Result<()> {
    let root = tempfile::tempdir()?;
    let node = Node::new(
        root.path().into(),
        root.path().join("secrets.toml"),
        4,
        Duration::from_millis(100),
        Duration::from_secs(60),
    )
    .await?;
    let image = b"not the named image";
    let named = "0".repeat(64);
    let response = node
        .clone()
        .router()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri(format!("/services/local/notes/image/{named}"))
                .body(Body::from(&image[..]))?,
        )
        .await?;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert!(!node.holds(&digest::of(image)).await);
    Ok(())
}
