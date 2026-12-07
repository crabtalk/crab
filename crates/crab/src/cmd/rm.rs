//! `crab rm` — take services out of service.

use crate::{cmd::request, project, runtime, terminal};
use anyhow::Result;
use crabtalk_sdk::client::Client;

/// Delete the services `names` permanently, or with none, the services the
/// current directory selects, once confirmed. On Cloud a CLI session's
/// removal waits for an owner to approve it in the browser.
pub fn run(client: &Client, names: &[String], yes: bool) -> Result<()> {
    let names = project::selected(names)?;
    terminal::confirm(
        yes,
        &format!(
            "delete {} permanently, with no undo; a new service under the same name starts empty",
            names.join(", ")
        ),
    )?;
    for name in &names {
        request::approved(client, runtime::wait(client.undeploy(name)))?;
        eprintln!("removed {name}");
    }
    Ok(())
}
