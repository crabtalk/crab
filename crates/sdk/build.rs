//! Packs crab's skills, linked beside this crate as `skills`, for
//! `mcp::skill::own`.

use berm_api::skill::Skills;
use std::{env, fs, path::PathBuf};

fn main() {
    let dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("skills");
    println!("cargo::rerun-if-changed={}", dir.display());
    let skills = Skills::read(&dir).unwrap_or_else(|error| panic!("crab's skills: {error:#}"));
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(
        out.join("skills.json"),
        serde_json::to_vec(&skills.index).unwrap(),
    )
    .unwrap();
    fs::write(out.join("skills.bin"), &skills.content).unwrap();
}
