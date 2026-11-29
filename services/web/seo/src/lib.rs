/// The `User-Agent` every request seo sends carries. robots.txt groups name
/// it by `CrabTalk-SEO`, the part before the `/`.
pub const AGENT: &str = "CrabTalk-SEO/1.0 (+https://crabtalk.ai/docs/reference/crawlers)";

pub mod access;
#[cfg(feature = "tools")]
mod audit;
pub mod canonical;
pub mod crawlers;
pub mod hreflang;
pub mod llms;
pub mod report;
pub mod robots;
pub mod social;
pub mod structured;
#[cfg(feature = "tools")]
pub mod tools;
