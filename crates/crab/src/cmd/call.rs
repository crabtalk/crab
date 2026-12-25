//! `crab call` — call one of a service's tools.

use crate::{caller::Identity, context::Contexts, format, runtime, terminal};
use anyhow::Result;
use berm_api::{Output, host::Caller};
use clap::Args;
use crabtalk_sdk::client::Client;
use std::{process::ExitCode, time::Duration};

/// A service that ran and said no, which is not berm failing to run it — the
/// two leave by different doors so a script can tell them apart.
const FAILED: u8 = 2;

/// The longest a call's result waits on Cloud's rates to price it.
const RATES: Duration = Duration::from_secs(2);

/// What `crab call` is given.
#[derive(Args)]
#[group(id = "invocation")]
pub struct Call {
    /// The service: a name on the context's account, or `owner/name` on
    /// Cloud for another account's public service.
    #[arg(required = true)]
    pub service: Option<String>,
    #[arg(required = true)]
    pub tool: Option<String>,
    /// The argument object. Read from stdin when omitted.
    pub arguments: Option<String>,
    #[command(flatten)]
    pub identity: Identity,
}

/// Call the tool `call` names, priced at `cloud`'s rates.
pub fn run(client: &Client, cloud: &Client, contexts: &Contexts, call: &Call) -> Result<ExitCode> {
    let caller = call.identity.resolve(client, contexts)?;
    tool(
        client,
        cloud,
        call.service.as_deref().unwrap_or_default(),
        call.tool.as_deref().unwrap_or_default(),
        call.arguments.as_deref(),
        caller.as_ref(),
    )
}

/// Call `tool` of `service`, and print what its run used and, when `cloud`
/// answers with its rates within [`RATES`], what it cost to run.
pub fn tool(
    client: &Client,
    cloud: &Client,
    service: &str,
    tool: &str,
    inline: Option<&str>,
    caller: Option<&Caller>,
) -> Result<ExitCode> {
    let arguments = terminal::arguments(inline)?;
    let (called, metering) = runtime::wait(async {
        tokio::join!(
            client.call(service, tool, arguments, caller),
            tokio::time::timeout(RATES, cloud.rates())
        )
    });
    let (output, meter) = called?;
    if let Some(meter) = meter {
        let cost = metering
            .ok()
            .and_then(Result::ok)
            .map_or_else(String::new, |metering| {
                let overage = meter.cpu.saturating_sub(metering.included_cpu);
                let micros = metering.rates.cost_decimal(&meter, overage);
                format!(", {} to run", format::usd(micros.parse().unwrap_or(0.0)))
            });
        eprintln!(
            "{}µs CPU, {}µs of it in SQL, {} rows read, {} written, {} KiB memory{cost}",
            meter.cpu,
            meter.sql_cpu,
            meter.read,
            meter.written,
            meter.memory / 1024,
        );
    }
    match output {
        Output::Done(result) => {
            println!("{result}");
            Ok(ExitCode::SUCCESS)
        }
        Output::Failed(failure) => {
            eprintln!("{service}.{tool} failed: {failure}");
            Ok(ExitCode::from(FAILED))
        }
    }
}
