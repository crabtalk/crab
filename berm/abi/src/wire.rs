//! How a syscall request is laid out.
//!
//! Every request is a sequence of length-prefixed byte fields, a single-field
//! one included. A reply that carries more than one blob uses the same layout.

use alloc::vec::Vec;
use core::fmt;

/// Append one length-prefixed field.
pub fn field(request: &mut Vec<u8>, bytes: &[u8]) {
    request.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    request.extend_from_slice(bytes);
}

/// Append one length-prefixed field whose bytes `write` appends.
pub fn nested(request: &mut Vec<u8>, write: impl FnOnce(&mut Vec<u8>)) {
    let header = request.len();
    request.extend_from_slice(&[0; 4]);
    write(request);
    let length = (request.len() - header - 4) as u32;
    request[header..header + 4].copy_from_slice(&length.to_le_bytes());
}

/// Build a request from its fields.
pub fn request(fields: &[&[u8]]) -> Vec<u8> {
    let mut request = Vec::with_capacity(fields.iter().map(|bytes| 4 + bytes.len()).sum());
    for bytes in fields {
        field(&mut request, bytes);
    }
    request
}

/// An HTTP batch refusal is its tag, message, and optional explanation code.
pub fn http_refusal(message: &str, explanation: Option<&str>) -> Vec<u8> {
    let mut framed = request(&[b"refused", message.as_bytes()]);
    if let Some(code) = explanation {
        field(&mut framed, code.as_bytes());
    }
    framed
}

/// Split framed bytes back into their fields.
pub fn fields(mut framed: &[u8]) -> Result<Vec<&[u8]>, Malformed> {
    let mut fields = Vec::new();
    while !framed.is_empty() {
        let (header, rest) = framed.split_at_checked(4).ok_or(Malformed)?;
        let length = u32::from_le_bytes(header.try_into().map_err(|_| Malformed)?) as usize;
        let (field, rest) = rest.split_at_checked(length).ok_or(Malformed)?;
        fields.push(field);
        framed = rest;
    }
    Ok(fields)
}

/// Framed bytes whose last field's length header or bytes run past their end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Malformed;

impl fmt::Display for Malformed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a field runs past the end of the framed bytes")
    }
}

impl core::error::Error for Malformed {}
