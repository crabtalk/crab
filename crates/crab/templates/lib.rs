//! __NAME__ — a berm service.

#![cfg_attr(target_arch = "wasm32", no_std)]

extern crate alloc;

use alloc::string::String;
use berm_lang::{Result, Schema, tool};

/// Echo a query
///
/// Answers its argument back.
#[tool(access = "public", prompt = "echo back hello world")]
pub fn echo(
    /// The text to echo back.
    query: String,
) -> Result<Echo> {
    Ok(Echo { query })
}

/// What `echo` answers.
#[derive(Schema)]
pub struct Echo {
    pub query: String,
}

const MESSAGE: &str = "message";

/// Store a message
///
/// Survives calls and restarts, shared by all callers.
#[tool(access = "public", prompt = "remember that standup moved to 10am")]
pub fn remember(message: String) -> Result<()> {
    berm_lang::set(MESSAGE, &message)?;
    Ok(())
}

/// Read a saved message
///
/// Returns null if none has been saved.
#[tool(access = "public", query, prompt = "what message did I save last")]
pub fn recall() -> Result<Option<String>> {
    Ok(berm_lang::get(MESSAGE)?)
}
