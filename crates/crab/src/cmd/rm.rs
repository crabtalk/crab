//! `crab rm` — take services out of service.

use crate::{cmd::request, project, runtime};
use anyhow::Result;
use crabtalk_sdk::client::Client;

/// Remove the services `names`, or with none, the services the current
/// directory selects. On Cloud a CLI session's removal waits for an owner to
/// approve it in the browser.
pub fn run(client: &Client, names: &[String]) -> Result<()> {
    let names = project::selected(names)?;
    for name in &names {
        request::approved(client, runtime::wait(client.undeploy(name)))?;
        eprintln!("removed {name}");
    }
    Ok(())
}
