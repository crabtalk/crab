//! Analytics for one owner's websites: page views and named events from each
//! site's snippet, Stripe revenue tied to the visits that led to it,
//! Cloudflare's own count of visits, and Google Search Console's data. A remix
//! measures its owner's sites.

#![no_std]

extern crate alloc;

use berm_lang::{Caller, Result, caller, deny};

pub mod channels;
mod cloudflare;
pub mod funnel;
pub mod journey;
mod period;
pub mod search;
pub mod site;
pub mod stats;
pub mod stripe;
#[cfg(feature = "tools")]
pub mod tools;
pub mod track;

/// Refuse a caller that is not the deployment's owner.
pub(crate) fn owner() -> Result<()> {
    match caller()? {
        Caller::Account { owner: true, .. }
        | Caller::App { owner: true, .. }
        | Caller::Service { owner: true, .. } => Ok(()),
        _ => Err(deny("Only the deployment's owner may do this")),
    }
}
