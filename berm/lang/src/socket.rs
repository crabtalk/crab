//! WebSocket connections a client opens on a socket tool, `#[tool(socket)]`.
//!
//! The host holds each connection and calls the socket tool once for each
//! [`Event`] on it, in order, as the caller who opened it. Between events the
//! service holds nothing; whatever it needs to remember about a connection,
//! such as the room it joined, it keeps in its own storage under the
//! connection's ID. Messages are text.

use crate::{
    abi::wire,
    host::{self, CallError},
    sys,
};
use alloc::{format, string::String, vec::Vec};

/// One thing that happened on a connection.
#[derive(crate::Schema, Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// A client opened the connection. A failing tool refuses it, and the
    /// host closes it.
    Open {
        /// The connection's ID, unique on its host.
        connection: String,
    },
    /// The client sent a text message.
    Message { connection: String, data: String },
    /// The connection closed, from either end. Nothing more can be sent to it.
    Close {
        connection: String,
        /// The WebSocket close code, `1005` when none was given.
        code: u16,
    },
}

impl Event {
    /// The connection it happened on.
    pub fn connection(&self) -> &str {
        match self {
            Event::Open { connection }
            | Event::Message { connection, .. }
            | Event::Close { connection, .. } => connection,
        }
    }
}

/// Send `message` to `connection`. A connection that closed is skipped.
pub fn send(connection: &str, message: &str) -> Result<(), CallError> {
    send_all(&[connection], message)
}

/// Send `message` to each of `connections` at once. Those that closed are
/// skipped.
pub fn send_all(connections: &[&str], message: &str) -> Result<(), CallError> {
    let mut fields: Vec<&[u8]> = Vec::with_capacity(connections.len() + 1);
    fields.push(message.as_bytes());
    fields.extend(connections.iter().map(|connection| connection.as_bytes()));
    host::call(sys::SOCKET_SEND, &wire::request(&fields)).map(drop)
}

/// Close `connection` with the WebSocket close `code`, such as `1000` for a
/// normal close. Its tool is called once more with [`Event::Close`].
pub fn close(connection: &str, code: u16) -> Result<(), CallError> {
    let code = format!("{code}");
    host::call(
        sys::SOCKET_CLOSE,
        &wire::request(&[connection.as_bytes(), code.as_bytes()]),
    )
    .map(drop)
}
