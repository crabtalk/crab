use crab_agent::context::{CONFIG, Context, Contexts, NODE, ORG, TOKEN, USER};
use crabtalk_sdk::client::Owner;
use std::collections::HashMap;

fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
    let map: HashMap<String, String> = pairs
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect();
    move |key| map.get(key).cloned()
}

fn named() -> Contexts {
    let mut contexts = Contexts::default();
    contexts.contexts.insert(
        "staging".into(),
        Context {
            host: "https://staging.example".into(),
            token: Some("ck_staging".into()),
            account_id: None,
            owner: Some(Owner::Org("acme".into())),
        },
    );
    contexts.current = Some("staging".into());
    contexts
}

#[test]
fn a_token_in_the_environment_is_the_context_in_use() {
    let context = named()
        .get_from(None, env(&[(TOKEN, "ck_ci"), (ORG, "acme")]))
        .unwrap();
    assert_eq!(context.host, "https://api.crabtalk.ai");
    assert_eq!(context.token.as_deref(), Some("ck_ci"));
    assert!(matches!(context.owner, Some(Owner::Org(org)) if org == "acme"));

    let user = named()
        .get_from(None, env(&[(TOKEN, "ck_ci"), (USER, "ada")]))
        .unwrap();
    assert!(matches!(user.owner, Some(Owner::User(handle)) if handle == "ada"));
}

#[test]
fn a_named_context_wins_over_the_environment() {
    let context = named()
        .get_from(Some("staging"), env(&[(TOKEN, "ck_ci"), (ORG, "acme")]))
        .unwrap();
    assert_eq!(context.host, "https://staging.example");
    assert_eq!(context.token.as_deref(), Some("ck_staging"));
}

#[test]
fn a_chosen_local_node_wins_over_the_environment() {
    let mut contexts = named();
    contexts.contexts.insert(
        "lab".into(),
        Context {
            host: "http://lab.local:7777".into(),
            token: None,
            account_id: None,
            owner: None,
        },
    );
    for local in [NODE, "lab"] {
        contexts.current = Some(local.into());
        let vars = || env(&[(TOKEN, "ck_ci"), (ORG, "acme")]);
        assert_eq!(contexts.chosen_from(None, vars()), Some(local));
        let context = contexts.get_from(None, vars()).unwrap();
        assert!(context.owner.is_none() && context.token.is_none());
    }
}

#[test]
fn with_nothing_chosen_a_token_is_the_context_in_use() {
    let contexts = Contexts::default();
    let vars = || env(&[(TOKEN, "ck_ci"), (ORG, "acme")]);
    assert_eq!(contexts.chosen_from(None, vars()), None);
    let context = contexts.get_from(None, vars()).unwrap();
    assert_eq!(context.token.as_deref(), Some("ck_ci"));
    assert_eq!(contexts.chosen_from(None, env(&[])), Some(NODE));
}

#[test]
fn a_token_without_an_account_is_refused() {
    assert!(named().get_from(None, env(&[(TOKEN, "ck_ci")])).is_err());
}

#[test]
fn an_image_owner_is_the_contexts_own_account_or_an_org() {
    let context = Context {
        host: "https://api.crabtalk.ai".into(),
        token: Some("session".into()),
        account_id: Some("u_ada".into()),
        owner: Some(Owner::User("ada".into())),
    };
    assert!(matches!(context.account("ada"), Owner::User(handle) if handle == "ada"));
    assert!(matches!(context.account("u_ada"), Owner::User(handle) if handle == "ada"));
    assert!(matches!(context.account("crabtalk"), Owner::Org(org) if org == "crabtalk"));
}

#[test]
fn with_no_context_in_use_the_local_node_is_and_cloud_explains() {
    let contexts = Contexts::default();
    let node = contexts.get_from(None, env(&[])).unwrap();
    assert!(node.owner.is_none() && node.token.is_none());
    if std::env::var(TOKEN).is_err() {
        assert_eq!(
            contexts.cloud(None).unwrap().base,
            "https://api.crabtalk.ai"
        );
    }
}

#[test]
fn a_renamed_context_stays_in_use() {
    let mut contexts = named();
    contexts.rename("staging", "prod").unwrap();
    assert_eq!(contexts.current.as_deref(), Some("prod"));
    assert_eq!(
        contexts.get_from(None, env(&[])).unwrap().host,
        "https://staging.example"
    );
    assert!(contexts.rename("staging", "other").is_err());
    contexts
        .contexts
        .insert("dev".into(), contexts.contexts["prod"].clone());
    assert!(contexts.rename("prod", "dev").is_err());
}

#[test]
fn the_built_in_context_cannot_be_added_renamed_or_removed() {
    let mut contexts = named();
    let local = contexts.contexts["staging"].clone();
    assert!(contexts.insert(NODE, local).is_err());
    assert!(contexts.rename("staging", NODE).is_err());
    assert!(contexts.rename(NODE, "local").is_err());
    assert!(contexts.remove(NODE).is_err());
}

#[cfg(unix)]
#[test]
fn the_contexts_file_is_readable_by_its_owner_alone() {
    use std::{os::unix::fs::PermissionsExt, process::Command};
    let home = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_crab"))
        .args(["context", "add", "cloud", "https://cloud.example"])
        .args(["--token", "ck_secret", "--user", "alice"])
        .env(CONFIG, home.path())
        .env_remove(TOKEN)
        .output()
        .unwrap();
    assert!(output.status.success());
    let file = home.path().join("contexts.toml");
    let mode = std::fs::metadata(file).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}
