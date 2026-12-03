//! A guest whose `room` tool keeps every open connection in one room: it
//! greets each connection, sends every message to the whole room, and closes
//! the connection that sends `close`.

#![cfg_attr(target_arch = "wasm32", no_std)]

extern crate alloc;

use alloc::{string::String, vec::Vec};
use berm_lang::{
    Result,
    socket::{self, Event},
    tool,
};

/// The key holding the room's connections.
const ROOM: &str = "room";

/// Keeps a room of connections
///
/// Keeps a room of connections, sending each message to all of them.
#[tool(socket, access = "public")]
pub fn room(event: Event) -> Result<()> {
    let mut room: Vec<String> = berm_lang::get(ROOM)?.unwrap_or_default();
    match event {
        Event::Open { connection } => {
            socket::send(&connection, "welcome")?;
            room.push(connection);
        }
        Event::Message { connection, data } if data == "close" => {
            socket::close(&connection, 1000)?;
        }
        Event::Message { data, .. } => {
            let all: Vec<&str> = room.iter().map(String::as_str).collect();
            socket::send_all(&all, &data)?;
        }
        Event::Close { connection, .. } => room.retain(|held| *held != connection),
    }
    Ok(berm_lang::set(ROOM, &room)?)
}

/// Sends `poke` to a connection
///
/// Sends `poke` to `connection`, which may be another service's.
#[tool(access = "public")]
pub fn poke(connection: String) -> Result<()> {
    Ok(socket::send(&connection, "poke")?)
}
