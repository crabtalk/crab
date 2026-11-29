//! `crab cron` — a service's cron tools: listed, their schedules set, or one
//! run now.

use crate::{format, runtime, terminal};
use anyhow::Result;
use berm_api::host::CronJob;
use crabtalk_sdk::client::Client;

pub fn ls(client: &Client, name: &str, json: bool) -> Result<()> {
    let crons = runtime::wait(client.crons(name))?;
    if json {
        return terminal::json(&crons);
    }
    if crons.held {
        println!("held: its account is refused, so nothing fires");
    }
    for job in &crons.crons {
        print(job);
    }
    Ok(())
}

/// One cron tool: its expression, when it next runs, and its default when its
/// owners set another.
fn print(job: &CronJob) {
    let next = job.due.map_or_else(|| "-".to_owned(), format::instant);
    let set = match (&job.cron, &job.default) {
        (Some(cron), Some(default)) if cron != default => format!("  (default {default})"),
        _ => String::new(),
    };
    println!(
        "{:<24}  {:<16}  next {next}{set}",
        job.tool,
        job.cron.as_deref().unwrap_or("stopped")
    );
}

pub fn set(client: &Client, name: &str, tool: &str, cron: Option<&str>, json: bool) -> Result<()> {
    let job = runtime::wait(client.set_cron(name, tool, cron))?;
    if json {
        return terminal::json(&job);
    }
    print(&job);
    Ok(())
}

pub fn run(client: &Client, name: &str, tool: &str, json: bool) -> Result<()> {
    let job = runtime::wait(client.run_cron(name, tool))?;
    if json {
        return terminal::json(&job);
    }
    let next = job.due.map_or_else(|| "-".to_owned(), format::instant);
    match &job.last {
        Some(last) => println!("{tool}: {} in {} ms, next {next}", last.outcome, last.ms),
        None => println!("{tool}: ran, next {next}"),
    }
    Ok(())
}
