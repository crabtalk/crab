/// The `User-Agent` every request aeo sends carries. robots.txt groups name
/// it by `CrabTalk-AEO`, the part before the `/`.
pub const AGENT: &str = "CrabTalk-AEO/1.0 (+https://crabtalk.ai/docs/reference/crawlers)";

pub mod access;
#[cfg(feature = "tools")]
mod audit;
pub mod canonical;
#[cfg(feature = "tools")]
mod console;
pub mod crawlers;
pub mod hreflang;
pub mod llms;
pub mod report;
pub mod robots;
pub mod social;
pub mod structured;
#[cfg(feature = "tools")]
pub mod tools;
#[cfg(feature = "tools")]
mod volumes;
