//! `crab call replay` — run a call that failed again: from its tape, or against
//! another host's state.

use crate::{cmd::call, project, runtime};
use anyhow::{Result, bail};
use berm::{
    Berm, Calls, Client as OutsideClient, Config, Engine, Output, User, abi, chain,
    syscall::emit,
    tape::{Tape, Taping},
};
use berm_api::{digest, host::Caller};
use crabtalk_sdk::client::Client;
use std::{fs, path::Path, process::ExitCode, sync::Arc};

/// Leaves by the door `crab call` takes for a tool that failed.
const FAILED: u8 = 2;

/// Run `service`'s call `id`, as `from` recorded it, in this process: the
/// image it ran, its arguments and caller, each syscall answered from its
/// tape. Its logs are printed here.
pub fn tape(from: &Client, service: &str, id: u64, build: Option<&Path>) -> Result<ExitCode> {
    let (input, tape) = runtime::wait(async {
        tokio::try_join!(from.call_input(service, id), from.call_tape(service, id))
    })?;
    let tape = Tape::try_from(&tape[..])?;
    let bytes = if let Some(dir) = build {
        project::read(dir)?;
        let image = fs::read(berm_build::build(dir, None)?)?;
        eprintln!("recorded {}; built {}", input.digest, digest::of(&image));
        image
    } else {
        let image = runtime::wait(from.call_image(service, id))?;
        if input.digest != digest::of(&image) {
            bail!(
                "the host served an image of another digest than {}",
                input.digest
            );
        }
        image
    };
    if !tape.complete {
        eprintln!("the tape was cut short; the replay stops where it ends");
    }

    let engine = Engine::new(&Config::default())?;
    let logs = emit::services(|_, log| async move {
        eprintln!("{} {}", log.topics.join(" "), log.data);
        Ok(true)
    });
    let berm = Berm::new(&engine, Calls::by_name(Calls::DEFAULT_DEPTH), vec![logs]);
    let deployed = berm.deploy(service, &bytes)?;
    let caller = input.caller.as_ref();
    let replayed = runtime::wait(
        deployed.call_as(
            Some(berm::Caller::outside(caller, service)),
            caller
                .and_then(|caller| caller.key.as_deref())
                .map(Into::into),
            caller
                .and_then(|caller| caller.user.as_ref())
                .map(|user| User {
                    issuer: user.issuer.as_str().into(),
                    subject: user.subject.as_str().into(),
                }),
            OutsideClient {
                key: input.client_key.as_deref().map(Into::into),
                ip: caller.and_then(Caller::client_ip),
            },
            &input.tool,
            input.args.into_bytes(),
            Arc::default(),
            chain::next(),
            Taping::Replay {
                tape,
                through: vec![abi::EMIT.to_owned()],
            },
            true,
        ),
    );
    match replayed {
        Ok(outcome) => match outcome.result {
            Output::Done(result) => {
                println!("{result}");
                eprintln!(
                    "{service}.{} answered; the call it replays failed",
                    input.tool
                );
                Ok(ExitCode::SUCCESS)
            }
            Output::Failed(failure) => {
                eprintln!("{service}.{} failed: {failure}", input.tool);
                Ok(ExitCode::from(FAILED))
            }
        },
        Err(error) => {
            eprintln!("{service}.{} trapped: {error:#}", input.tool);
            Ok(ExitCode::from(FAILED))
        }
    }
}

/// Run `service`'s call `id`, as `from` recorded it, on `on`: its tool, its
/// arguments and its caller, against `on`'s own state, priced at `cloud`'s
/// rates.
pub fn on(from: &Client, on: &Client, cloud: &Client, service: &str, id: u64) -> Result<ExitCode> {
    let (input, running) = runtime::wait(async {
        tokio::try_join!(from.call_input(service, id), on.inspect(service))
    })?;
    let running = running.digest;
    let running = digest::prefixed(running.trim_start_matches(digest::PREFIX));
    if input.digest != running {
        eprintln!(
            "the call ran {}; {service} here runs {running}",
            input.digest
        );
    }
    call::tool(
        on,
        cloud,
        service,
        &input.tool,
        Some(&input.args),
        input.caller.as_ref(),
    )
}
