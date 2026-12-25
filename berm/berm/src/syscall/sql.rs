//! `berm.sql` — one statement against the asking service's own database.
//!
//! berm reads the request; running it is the host's, and arrives as the
//! closure below. [`crate::database`] is one, over SQLite.

use crate::{Callsite, Syscall, abi, bound::cpu::Share, wire};
use anyhow::Result;
use std::{future::Future, sync::Arc, time::Instant};

/// One statement, as the host is handed it.
#[derive(Debug, Clone)]
pub struct Statement {
    pub sql: String,
    pub deadline: Instant,
    /// A JSON array bound to the statement's `?` placeholders.
    pub params: String,
    /// `None` for a statement no invocation makes.
    pub(crate) cpu: Option<Share>,
}

impl Statement {
    /// A statement of the embedder's own, bounded by `deadline` alone.
    pub fn new(sql: impl Into<String>, params: impl Into<String>, deadline: Instant) -> Self {
        Self {
            sql: sql.into(),
            deadline,
            params: params.into(),
            cpu: None,
        }
    }
}

/// Serve `berm.sql` against `exec`, handed the callsite and the statement and
/// answering the reply's JSON. A statement under a `query` ([`Callsite::query`])
/// may only read.
pub fn services<E, Ran>(name: &'static str, exec: E) -> Syscall
where
    E: Fn(Callsite, Statement) -> Ran + Send + Sync + 'static,
    Ran: Future<Output = Result<String>> + Send + 'static,
{
    let exec = Arc::new(exec);
    Syscall {
        name: name.to_owned(),
        call: Arc::new(move |at: Callsite, request: Vec<u8>| {
            let exec = exec.clone();
            Box::pin(async move {
                let fields = abi::wire::fields(&request)?;
                at.rows_left()?;
                let statement = Statement {
                    deadline: at.deadline,
                    sql: wire::text(&fields, 0, "statement")?.to_owned(),
                    params: wire::text(&fields, 1, "parameters")?.to_owned(),
                    cpu: Some(Share::of(&at.clock)),
                };
                Ok(exec(at, statement).await?.into_bytes())
            })
        }),
    }
}
