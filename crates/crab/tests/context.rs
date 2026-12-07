use crab_agent::context::{Context, Contexts, ORG, TOKEN, USER};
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
