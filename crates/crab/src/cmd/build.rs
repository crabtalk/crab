//! `crab build` — build a service's image, and its plugin bundle when
//! `crab.toml` has `[listing]`.

use crate::{
    bundle::{self, Bundle},
    project,
};
use anyhow::{Context, Result};
use berm_api::Manifest;
use std::{fs, path::Path};

/// Build the service in `dir` and print the path of its finished image.
pub fn run(dir: &Path) -> Result<()> {
    let project = project::read(dir)?;
    let image = project::build(dir)?;
    let bytes = fs::read(&image).context("cannot read the built service image")?;
    let manifest = Manifest::try_from(bytes.as_slice()).context("invalid service image")?;
    if let (Some(listing), Some(target)) = (&project.listing, &project.image) {
        let bundle = Bundle::new(&target.name, &manifest, listing, &bytes)?;
        let out = image.with_file_name(bundle::DIR).join(&target.name.name);
        bundle.write(&out)?;
        eprintln!("bundle {}", out.display());
        for (marketplace, missing) in bundle.missing() {
            if missing.is_empty() {
                eprintln!("  {marketplace}: ready");
            } else {
                eprintln!("  {marketplace}: needs {}", missing.join(", "));
            }
        }
    }
    println!("{}", image.display());
    Ok(())
}
