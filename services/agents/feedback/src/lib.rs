//! Feedback agents and people send to a deployment's owner: the text and when
//! it arrived, nothing about the sender.
#![no_std]

extern crate alloc;

use alloc::{format, string::String, vec::Vec};
use berm_lang::{Caller, Result, Schema, serde_json, tool};

/// The longest message `send` takes, in characters.
const LIMIT: usize = 4_000;

/// A message as it arrived.
#[derive(Debug, Schema)]
pub struct Feedback {
    pub id: u64,
    pub text: String,
    /// When it arrived, in Unix milliseconds.
    pub at: u64,
}

/// Send feedback
///
/// Tell the owner of this service about a problem, something unclear or
/// missing, or what worked. Nothing about the sender is kept: only the text
/// and when it arrived.
#[tool(
    access = "anonymous",
    catalog = "feedback.send",
    prompt = "tell the CrabTalk team the deploy failed with E0042 and what I tried",
    budget(cpu = 10000, read = 1, written = 1, memory = 8)
)]
pub fn send(
    /// What to say, up to 4,000 characters.
    text: String,
) -> Result<()> {
    let text = text.trim();
    if text.is_empty() {
        return Err("the feedback is empty".into());
    }
    let length = text.chars().count();
    if length > LIMIT {
        return Err(format!("the feedback is {length} characters; at most {LIMIT}").into());
    }
    berm_lang::sql(
        "INSERT INTO feedback (text, at) VALUES (?, ?)",
        &serde_json::to_string(&(text, berm_lang::now()))?,
    )?;
    Ok(())
}

/// Read feedback
///
/// The feedback sent to this deployment, newest first. Its owner alone may
/// read it.
#[tool(
    query,
    access = "public",
    catalog = "feedback.read",
    prompt = "what feedback came in this week",
    budget(cpu = 10000, read = 100, written = 1, memory = 8)
)]
pub fn feedback(
    /// Most messages, 1 to 100. Defaults to 50.
    limit: Option<u32>,
    /// Only messages older than this id, to page back.
    before: Option<u64>,
) -> Result<Vec<Feedback>> {
    if !matches!(berm_lang::caller()?, Caller::Account { owner: true, .. }) {
        return Err(berm_lang::deny(
            "Only the deployment's owner reads its feedback",
        ));
    }
    let rows = berm_lang::rows::<(u64, String, u64)>(
        "SELECT id, text, at FROM feedback WHERE id < ? ORDER BY id DESC LIMIT ?",
        &(
            before.unwrap_or(i64::MAX as u64),
            limit.unwrap_or(50).clamp(1, 100),
        ),
    )?;
    Ok(rows
        .into_iter()
        .map(|(id, text, at)| Feedback { id, text, at })
        .collect())
}
