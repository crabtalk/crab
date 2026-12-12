#![cfg_attr(target_arch = "wasm32", no_std)]

extern crate alloc;

use alloc::{string::String, vec::Vec};
use berm_lang::{Result, Schema, http, tool};
use serde::Deserialize;

#[derive(Deserialize)]
struct Upstream {
    id: u64,
    title: String,
    items: Vec<Item>,
}

#[derive(Deserialize)]
struct Item {
    name: String,
    score: u64,
    tags: Vec<String>,
}

/// Summarize an upstream item (healthy caller workload)
#[tool(query, access = "anonymous", budget(cpu = 5_000_000, memory = 4))]
pub fn summarize(
    /// Request identifier.
    id: u64,
    /// Upstream URL to fetch.
    url: String,
) -> Result<Summary> {
    let response = http::fetch("GET", &url, &[], &[])?;
    if !response.is_success() {
        return Err(response.failure("upstream"));
    }
    let data: Upstream = response.read("upstream")?;
    let mut checksum: u64 = (data.title.len() as u64).wrapping_add(id);
    for item in &data.items {
        checksum = checksum
            .wrapping_add(item.score)
            .wrapping_add(item.name.len() as u64);
        for tag in &item.tags {
            checksum = checksum.wrapping_add(tag.len() as u64);
        }
    }
    Ok(Summary {
        id: data.id,
        count: data.items.len() as u64,
        checksum,
    })
}

/// Allocate memory in a loop
///
/// Attempt to allocate `mb` MiB in 64 KiB chunks under the 4 MB call cap.
#[tool(query, access = "anonymous", budget(cpu = 5_000_000, memory = 4))]
pub fn blowup(
    /// Request identifier.
    id: u64,
    /// Target MiB to allocate.
    mb: u64,
) -> Result<BlowupResult> {
    let steps = mb.saturating_mul(16) as usize;
    let mut chunks: Vec<Vec<u8>> = Vec::new();
    let mut checksum: u64 = id;
    for i in 0..steps {
        let mut buf = alloc::vec![0u8; 65_536];
        let mut off = 0;
        while off < buf.len() {
            let b = ((i.wrapping_add(off)) & 0xff) as u8;
            buf[off] = b;
            checksum = checksum.wrapping_add(b as u64);
            off += 4096;
        }
        chunks.push(buf);
    }
    Ok(BlowupResult {
        allocated_mb: mb,
        checksum,
    })
}

/// Summary returned to the caller.
#[derive(Schema)]
pub struct Summary {
    pub id: u64,
    pub count: u64,
    pub checksum: u64,
}

/// Blowup result returned only if allocation completes within budget.
#[derive(Schema)]
pub struct BlowupResult {
    pub allocated_mb: u64,
    pub checksum: u64,
}
