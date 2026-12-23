use anyhow::Result;
use axum::{
    Json, Router,
    http::{StatusCode, header::RETRY_AFTER},
    response::IntoResponse,
};
use berm_api::Output;
use clap::{Parser, error::ErrorKind};
use crab_agent::{cmd::call::Call, context::Contexts};
use crabtalk_sdk::client::{Client, Error, Owner};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use tokio::net::TcpListener;

#[derive(Parser)]
struct Command {
    #[command(flatten)]
    call: Call,
}

#[test]
fn local_calls_default_to_local_but_cloud_uses_its_credential() -> Result<()> {
    let call = Command::try_parse_from(["call", "notes", "list", "{}"])?.call;
    let local = Client::new("http://127.0.0.1:7777");
    let caller = call
        .identity
        .resolve(&local, &Contexts::default())?
        .unwrap();
    assert_eq!(caller.id, "local");
    assert!(caller.user.is_none());

    let cloud = local
        .owner(Owner::User("alice".to_owned()))
        .token("session");
    assert!(
        call.identity
            .resolve(&cloud, &Contexts::default())?
            .is_none()
    );
    Ok(())
}

#[test]
fn local_caller_can_be_overridden() -> Result<()> {
    let call = Command::try_parse_from(["call", "notes", "list", "{}", "--caller", "alice"])?.call;
    let client = Client::new("http://127.0.0.1:7777");
    assert_eq!(
        call.identity
            .resolve(&client, &Contexts::default())?
            .unwrap()
            .id,
        "alice"
    );
    Ok(())
}

#[test]
fn anonymous_calls_have_no_caller() -> Result<()> {
    let call = Command::try_parse_from(["call", "notes", "list", "{}", "--anonymous"])?.call;
    let local = Client::new("http://127.0.0.1:7777");
    assert!(
        call.identity
            .resolve(&local, &Contexts::default())?
            .is_none()
    );

    Ok(())
}

#[test]
fn end_users_can_use_the_default_local_caller() -> Result<()> {
    let call = Command::try_parse_from([
        "call",
        "notes",
        "list",
        "{}",
        "--issuer",
        "https://id.example",
        "--user",
        "42",
    ])?
    .call;
    let client = Client::new("http://127.0.0.1:7777");
    let caller = call
        .identity
        .resolve(&client, &Contexts::default())?
        .unwrap();
    assert_eq!(caller.id, "local");
    let user = caller.user.unwrap();
    assert_eq!(user.issuer, "https://id.example");
    assert_eq!(user.subject, "42");
    Ok(())
}

#[test]
fn anonymous_conflicts_with_identity_flags() {
    for identity in [
        vec!["--caller", "alice"],
        vec!["--issuer", "https://id.example", "--user", "42"],
    ] {
        let error = Command::try_parse_from(
            ["call", "notes", "list", "{}", "--anonymous"]
                .into_iter()
                .chain(identity),
        )
        .err()
        .unwrap();
        assert_eq!(error.kind(), ErrorKind::ArgumentConflict);
    }
}

#[test]
fn cloud_rejects_local_identity_flags() -> Result<()> {
    let cloud = Client::new("https://api.example")
        .owner(Owner::User("alice".to_owned()))
        .token("session");
    for identity in [
        vec!["--anonymous"],
        vec!["--caller", "alice"],
        vec!["--issuer", "https://id.example", "--user", "42"],
    ] {
        let call =
            Command::try_parse_from(["call", "notes", "list", "{}"].into_iter().chain(identity))?
                .call;
        assert_eq!(
            call.identity
                .resolve(&cloud, &Contexts::default())
                .unwrap_err()
                .to_string(),
            "caller identity flags are only available on the local node; Cloud uses your credential"
        );
    }
    Ok(())
}

/// A local node whose first answer is a `429` asking to wait `wait`
/// seconds, and every later one a result; and how many requests it got.
async fn throttled(wait: &'static str) -> Result<(Client, Arc<AtomicUsize>)> {
    let sent = Arc::new(AtomicUsize::new(0));
    let app = Router::new().fallback({
        let sent = sent.clone();
        move || async move {
            match sent.fetch_add(1, Ordering::SeqCst) {
                0 => (StatusCode::TOO_MANY_REQUESTS, [(RETRY_AFTER, wait)]).into_response(),
                _ => Json(Output::Done("{}".to_owned())).into_response(),
            }
        }
    });
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let client = Client::new(format!("http://{}", listener.local_addr()?));
    tokio::spawn(async move { axum::serve(listener, app).await });
    Ok((client, sent))
}

#[tokio::test]
async fn calls_wait_out_a_short_retry_after_and_return_a_long_one() -> Result<()> {
    let (client, sent) = throttled("0").await?;
    let (output, _) = client.call("notes", "list", b"{}".to_vec(), None).await?;
    assert_eq!(output, Output::Done("{}".to_owned()));
    assert_eq!(sent.load(Ordering::SeqCst), 2);

    let (client, sent) = throttled("3600").await?;
    let refused = client.call("notes", "list", b"{}".to_vec(), None).await;
    assert!(matches!(refused, Err(Error::Api { status: 429, .. })));
    assert_eq!(sent.load(Ordering::SeqCst), 1);
    Ok(())
}
