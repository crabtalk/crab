//! `crab update` — replace this `crab` with the latest release.

use crate::{cmd::node, terminal};
use anyhow::{Context, Result};
use self_update::{
    backends::github::{Update, UpdateBuilder},
    cargo_crate_version,
};
use std::io::{self, IsTerminal};

/// Update to the newest release when it is newer than this `crab`.
pub fn run(yes: bool) -> Result<()> {
    let current = cargo_crate_version!();
    let mut updater = updater();
    let newer = updater.build()?.get_newer_releases()?;
    let Some(latest) = newer.latest() else {
        eprintln!("no release is newer than crab {current}");
        return Ok(());
    };
    let version = latest.version().to_owned();
    terminal::confirm(yes, &format!("update crab {current} to {version}"))?;
    // Pinned to the release just confirmed, not whichever is latest by now.
    updater
        .release_tag(format!("v{version}"))
        .build()?
        .update()?;
    eprintln!("updated crab to {version}");
    node::updated(&version);
    Ok(())
}

/// The latest release's version.
pub fn latest() -> Result<String> {
    let releases = updater().build()?.get_latest_release()?;
    let latest = releases.latest().context("no release")?;
    Ok(latest.version().to_owned())
}

fn updater() -> UpdateBuilder {
    let mut updater = Update::configure();
    updater
        .repo_owner("crabtalk")
        .repo_name("crab")
        .bin_name("crab")
        .current_version(cargo_crate_version!())
        .show_output(false)
        .show_download_progress(io::stderr().is_terminal())
        .no_confirm(true);
    updater
}
