//! Fixture that links several of crabkit's libraries into one service.
#![no_std]
extern crate alloc;
use alloc::{format, string::String};
use berm_lang::{Result, tool};
use crabkit::{github::api as github_api, upstash::api::Redis};

/// Read provider data through linked library APIs
///
/// Read provider data through linked library APIs.
#[tool(access = "public")]
pub fn inspect(
    /// GitHub repository owner.
    owner: String,
    /// GitHub repository name.
    repo: String,
    /// Upstash database HTTPS origin.
    redis_url: String,
) -> Result<String> {
    let repository = github_api::repository(&owner, &repo)?;
    let cache = Redis::new(&redis_url)?.get("status")?;
    Ok(format!("{}: cache={cache:?}", repository.full_name))
}
