//! `berm.call.after` — a tool called later, by the service's own arming.
//!
//! berm reads the request and holds the wake on the chain's journal, which
//! hands it back in [`crate::Changes`]. The host checks it and says when it is
//! due through the closure below, then writes it down and fires it. The host
//! meters the row it writes for each wake held.

use crate::{Armed, Callsite, Refused, Syscall, abi, wire};
use anyhow::{Context, Result};
use std::{future::Future, sync::Arc};

/// One wake a service asked for.
#[derive(Debug)]
pub struct Wake {
    /// Milliseconds from the call.
    pub delay: u64,
    pub service: String,
    pub tool: String,
    pub args: String,
}

/// Serve `berm.call.after` against `check`, handed the callsite and the wake,
/// which answers the wake to hold.
///
/// One wake per service that arms it: arming again replaces what that service
/// had pending. An `Err` reaches the guest, which is still running and can act
/// on it.
pub fn services<C, Checked>(check: C) -> Syscall
where
    C: Fn(Callsite, Wake) -> Checked + Send + Sync + 'static,
    Checked: Future<Output = Result<Armed>> + Send + 'static,
{
    Syscall {
        name: abi::CALL_AFTER.to_owned(),
        call: Arc::new(move |at: Callsite, request: Vec<u8>| match read(&request) {
            Ok(_) if at.query => Box::pin(std::future::ready(Err(Refused(
                "a query cannot arm a wake".to_owned(),
            )
            .into()))),
            Ok(wake) => {
                if let Err(error) = at.rows_left() {
                    return Box::pin(std::future::ready(Err(error)));
                }
                let checked = check(at.clone(), wake);
                Box::pin(async move {
                    at.journal.arm(checked.await?)?;
                    Ok(Vec::new())
                })
            }
            Err(error) => Box::pin(std::future::ready(Err(error))),
        }),
    }
}

fn read(request: &[u8]) -> Result<Wake> {
    let fields = abi::wire::fields(request)?;
    Ok(Wake {
        delay: wire::text(&fields, 0, "delay")?
            .parse()
            .context("a delay is milliseconds")?,
        service: wire::text(&fields, 1, "service")?.to_owned(),
        tool: wire::text(&fields, 2, "tool")?.to_owned(),
        args: wire::text(&fields, 3, "arguments")?.to_owned(),
    })
}
