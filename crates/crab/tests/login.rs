use axum::{
    Json, Router,
    http::StatusCode,
    routing::{get, post},
};
use crab_agent::context::{CONFIG, Contexts, TOKEN};
use serde_json::{Value, json};
use std::{
    fs,
    process::{Command, Output},
    sync::{Arc, Mutex},
};
use tokio::{net::TcpListener, task};

/// Run `crab auth login --device --key-name grok-bot` where the context
/// `cloud` is kept and its credential answers `status`: how it ended, what it
/// asked for and the contexts it left.
async fn login_again(status: StatusCode) -> (Output, Vec<Value>, Contexts) {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let app = Router::new()
        .route(
            "/auth/status",
            get(move || async move {
                let key = json!({"kind":"api_key","key":{
                    "id":"key-1","label":"grok-bot","owner_id":"u_acme","scope":[],
                    "expires_at":null,"budget":0,"spent":0,"services":[]
                }});
                (status, Json(key))
            }),
        )
        .route(
            "/requests/login",
            post({
                let asked = asked.clone();
                move |Json(body): Json<Value>| async move {
                    asked.lock().unwrap().push(body);
                    Json(json!({
                        "device_code":"device","user_code":"WDJB-MJHT",
                        "verification_uri":"https://cloud.example/device",
                        "verification_uri_complete":"https://cloud.example/device/WDJB-MJHT",
                        "expires_in":1800,"interval":0
                    }))
                }
            }),
        )
        .route(
            "/requests/login/token",
            post(|| async {
                Json(json!({"token":"ck_new","account":{
                    "id":"u_acme","handle":"acme","name":"Acme","avatar":null,"bio":null,"links":[],
                    "type":"user","created_at":0
                }}))
            }),
        );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let host = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let home = tempfile::tempdir().unwrap();
    fs::write(
        home.path().join("contexts.toml"),
        format!(
            "[contexts.cloud]\nhost = \"{host}\"\ntoken = \"ck_old\"\n[contexts.cloud.owner]\nuser = \"acme\"\n"
        ),
    )
    .unwrap();
    let mut crab = Command::new(env!("CARGO_BIN_EXE_crab"));
    crab.args(["auth", "login", &host, "--device", "--key-name", "grok-bot"])
        .env(CONFIG, home.path())
        .env_remove(TOKEN);
    let output = task::spawn_blocking(move || crab.output().unwrap())
        .await
        .unwrap();
    server.abort();
    let asked = asked.lock().unwrap().clone();
    let kept = fs::read_to_string(home.path().join("contexts.toml")).unwrap();
    (output, asked, toml::from_str(&kept).unwrap())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_computer_already_signed_in_keeps_its_key_and_uses_it() {
    let (output, asked, kept) = login_again(StatusCode::OK).await;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(asked.is_empty());
    assert_eq!(kept.current.as_deref(), Some("cloud"));
    assert_eq!(kept.contexts["cloud"].token.as_deref(), Some("ck_old"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_computer_whose_key_was_revoked_asks_for_another_under_the_name_given() {
    let (output, asked, kept) = login_again(StatusCode::UNAUTHORIZED).await;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(asked, [json!({"client_name":"grok-bot"})]);
    assert_eq!(kept.contexts["cloud"].token.as_deref(), Some("ck_new"));
}
