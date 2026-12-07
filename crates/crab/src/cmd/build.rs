//! `crab build` — build a service's image.

use crate::project;
use anyhow::{Context, Result};
use berm_api::Manifest;
use std::{fs, path::Path};

/// Build the service in `dir` and print the path of its finished image.
pub fn run(dir: &Path) -> Result<()> {
    project::read(dir)?;
    let image = berm_build::build(dir, None)?;
    let bytes = fs::read(&image).context("cannot read the built service image")?;
    Manifest::try_from(bytes.as_slice()).context("invalid service image")?;
    println!("{}", image.display());
    Ok(())
}
