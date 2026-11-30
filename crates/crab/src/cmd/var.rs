//! `crab var` — a service's vars and the values its deployment holds.

use crate::{runtime, terminal};
use anyhow::Result;
use crabtalk_sdk::client::Client;

pub fn ls(client: &Client, name: &str, json: bool) -> Result<()> {
    let vars = runtime::wait(client.vars(name))?;
    if json {
        return terminal::json(&vars);
    }
    if vars.is_empty() {
        println!("{name} declares no [vars]");
    }
    for var in &vars {
        match &var.value {
            Some(value) => println!("{}  {value}", var.name),
            None => println!("{}  {}  (its image's)", var.name, var.declared),
        }
        if !var.description.is_empty() {
            println!("    {}", var.description);
        }
    }
    Ok(())
}
