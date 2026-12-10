/// The `User-Agent` every request aeo sends carries.
pub const AGENT: &str = "CrabTalk-AEO/1.0 (+https://crabtalk.ai/docs/reference/crawlers)";

mod agents;
mod audit;
pub mod crawlers;
mod fetch;
mod icon;
pub mod llms;
pub mod report;
mod sample;
mod sitemaps;
#[cfg(feature = "tools")]
pub mod tools;
