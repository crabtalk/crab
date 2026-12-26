//! Neon's SQL over HTTP, through `berm.http.fetch`, with the password in the
//! secret `NEON_PASSWORD`.
//!
//! A service using it declares its project's
//! endpoint under `[http] fetch`: `api.` and the connection string's host
//! after its first label. Declare that endpoint in the credential's `hosts` too.

mod answer;
mod database;
mod statement;

pub use answer::{Answer, Field};
pub use database::Neon;
pub use statement::Statement;
