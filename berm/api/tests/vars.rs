//! `[vars]` in `crab.toml`: checked by name, size and count, and refused in a kit.

use berm_api::{Deps, project::Project};
use std::fs;

fn read(toml: &str) -> anyhow::Result<Project> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("crab.toml");
    fs::write(&path, toml).unwrap();
    Project::read(&path)
}

const WATCH: &str = r#"
[image]
name = "fixtures/watch"

[vars]
keywords = "rust, wasm"
"#;

#[test]
fn vars_join_the_deps() {
    let deps = read(WATCH).unwrap().deps();
    assert_eq!(deps.vars["keywords"], "rust, wasm");
}

#[test]
fn a_service_with_no_vars_has_none_in_its_deps() {
    let deps = read("[image]\nname = \"fixtures/plain\"\n").unwrap().deps();
    assert!(deps.vars.is_empty());
}

#[test]
fn a_var_name_past_letters_digits_and_underscores_is_refused() {
    let error = read(&WATCH.replace("keywords =", "\"key-words\" =")).unwrap_err();
    assert!(error.to_string().contains("vars.key-words"), "{error}");
}

#[test]
fn a_value_past_its_bytes_is_refused() {
    let long = WATCH.replace("rust, wasm", &"x".repeat(Deps::VAR_BYTES + 1));
    let error = read(&long).unwrap_err();
    assert!(error.to_string().contains("value is past"), "{error}");
}

#[test]
fn more_vars_than_the_most_are_refused() {
    let mut toml = String::from("[image]\nname = \"fixtures/many\"\n[vars]\n");
    for at in 0..=Deps::VARS {
        toml.push_str(&format!("v{at} = \"\"\n"));
    }
    let error = read(&toml).unwrap_err();
    assert!(error.to_string().contains("vars, past the"), "{error}");
}

#[test]
fn a_kit_declaring_vars_is_refused() {
    let kit = read("[vars]\nkeywords = \"\"\n").unwrap();
    let error = kit
        .check_kit(std::path::Path::new("/nonexistent"))
        .unwrap_err();
    assert!(error.to_string().contains("not vars"), "{error}");
}

#[test]
fn settable_refuses_an_undeclared_var_and_a_long_value() {
    let deps = read(WATCH).unwrap().deps();
    deps.settable("keywords", "go").unwrap();
    assert!(deps.settable("missing", "go").is_err());
    assert!(
        deps.settable("keywords", &"x".repeat(Deps::VAR_BYTES + 1))
            .is_err()
    );
}
