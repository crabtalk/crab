//! Libraries for CrabTalk services, each behind the feature of its name.

#![cfg_attr(not(feature = "webpage"), no_std)]

extern crate alloc;

#[cfg(feature = "auth")]
pub mod auth;
#[cfg(feature = "cloudflare-analytics")]
pub mod cloudflare_analytics;
#[cfg(feature = "crawl")]
pub mod crawl;
#[cfg(feature = "github")]
pub mod github;
#[cfg(feature = "lake")]
pub mod lake;
#[cfg(feature = "neon")]
pub mod neon;
#[cfg(feature = "search-console")]
pub mod search_console;
#[cfg(feature = "stripe")]
pub mod stripe;
#[cfg(feature = "supabase")]
pub mod supabase;
#[cfg(feature = "upstash")]
pub mod upstash;
#[cfg(feature = "webpage")]
pub mod webpage;
