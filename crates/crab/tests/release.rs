use axum::{Json, Router, routing::get};
use crab_agent::release::{FILE, OFF, Seen};
use serde_json::json;
use std::{fs, path::Path, process::Command};
use tokio::{net::TcpListener, task};

const HOUR: u64 = 60 * 60 * 1000;

/// `crab` with every directory it keeps files in under `root`.
fn crab(root: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_crab"));
    command
        .env_remove("CI")
        .env_remove(OFF)
        .env("HOME", root)
        .env("CRAB_CONFIG", root)
        .env("XDG_CONFIG_HOME", root)
        .env("XDG_CACHE_HOME", root)
        .env("APPDATA", root)
        .env("LOCALAPPDATA", root)
        .current_dir(root);
    command
}

fn stderr(command: &mut Command) -> String {
    String::from_utf8(command.output().unwrap().stderr).unwrap()
}

#[test]
fn a_check_is_due_a_day_after_an_answer_and_an_hour_after_an_unanswered_one() {
    let seen = |asked, answered| Seen {
        asked,
        answered,
        latest: None,
    };
    let now = 100 * HOUR;
    assert!(Seen::default().due(now));
    assert!(!seen(now - HOUR / 2, 0).due(now));
    assert!(seen(now - HOUR, 0).due(now));
    assert!(!seen(now - 23 * HOUR, now - 23 * HOUR).due(now));
    assert!(seen(now - 24 * HOUR, now - 24 * HOUR).due(now));
    assert!(seen(now + HOUR, now + HOUR).due(now));
}

#[test]
fn a_failure_a_newer_crab_may_know_names_the_release_seen_unless_checks_are_off() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    fs::create_dir(root.join("crab")).unwrap();
    let see = |latest: &str| {
        fs::write(
            root.join("crab").join(FILE),
            json!({ "latest": latest }).to_string(),
        )
        .unwrap()
    };

    see("99.0.0");
    for project in ["later = true\n", "[storage]\nlater = true\n"] {
        fs::write(root.join("crab.toml"), project).unwrap();
        assert!(
            stderr(crab(root).arg("build")).contains("99.0.0"),
            "{project}"
        );
    }
    assert!(stderr(crab(root).arg("later")).contains("99.0.0"));
    assert!(!stderr(crab(root).args(["build", "missing"])).contains("99.0.0"));
    for off in ["CI", OFF] {
        assert!(!stderr(crab(root).arg("build").env(off, "1")).contains("99.0.0"));
    }
    see("0.0.1");
    assert!(!stderr(crab(root).arg("build")).contains("0.0.1"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_older_than_crab_is_said_to_need_a_restart() {
    for (version, stale) in [
        (None, true),
        (Some("0.0.1"), true),
        (Some(env!("CARGO_PKG_VERSION")), false),
    ] {
        let mut status = json!({ "pid": 1, "data_root": "/", "since": 0 });
        if let Some(version) = version {
            status["version"] = version.into();
        }
        let app = Router::new().route("/node", get(move || async move { Json(status) }));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join("crab")).unwrap();
        fs::write(
            root.path().join("crab/node.toml"),
            format!("addr = \"{address}\"\n"),
        )
        .unwrap();
        let said = task::spawn_blocking(move || stderr(crab(root.path()).args(["node", "status"])))
            .await
            .unwrap();
        server.abort();
        assert_eq!(
            said.contains("crab node stop"),
            stale,
            "{version:?}: {said}"
        );
    }
}
