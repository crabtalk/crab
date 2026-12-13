#![cfg_attr(target_arch = "wasm32", no_std)]

extern crate alloc;

use alloc::{string::String, vec::Vec};
use berm_lang::{Result, Schema, tool};

#[used]
static SERVICE_SALT: [u8; 32] = *b"CRABTALK_BENCH_SERVICE_SALT_0000";

/// Document input record.
#[derive(Schema)]
pub struct Doc {
    pub id: u64,
    pub title: String,
    pub body: String,
    pub tags: Vec<String>,
    pub priority: u64,
}

/// Ranked search result returned to the caller.
#[derive(Schema)]
pub struct RankResult {
    pub service: String,
    pub matched: u64,
    pub top_ids: Vec<u64>,
    pub checksum: u64,
}

/// Rank documents against a query
///
/// Parse documents, score token and tag matches, and return top results.
#[tool(query, access = "anonymous", budget(cpu = 5_000_000, memory = 4))]
pub fn rank(
    /// Space-separated search terms.
    query: String,
    /// Maximum number of top results to return.
    top_k: u64,
    /// Minimum score threshold.
    min_score: u64,
    /// Candidate documents to score.
    docs: Vec<Doc>,
) -> Result<RankResult> {
    let salt = core::hint::black_box(&SERVICE_SALT);
    let mut salt_sum: u64 = 0;
    for &b in salt {
        salt_sum += b as u64;
    }
    let service = core::str::from_utf8(salt).unwrap_or("unknown");

    let q_tokens: Vec<String> = query
        .split_ascii_whitespace()
        .map(|s| s.to_ascii_lowercase())
        .collect();

    let mut scored: Vec<(u64, u64)> = Vec::with_capacity(docs.len());
    for doc in &docs {
        let mut score: u64 = doc.priority * 10;
        for token in doc.title.split_ascii_whitespace() {
            for qt in &q_tokens {
                if token.eq_ignore_ascii_case(qt) {
                    score += 25;
                }
            }
        }
        for token in doc.body.split_ascii_whitespace() {
            for qt in &q_tokens {
                if token.eq_ignore_ascii_case(qt) {
                    score += 5;
                }
            }
        }
        for tag in &doc.tags {
            for qt in &q_tokens {
                if tag.eq_ignore_ascii_case(qt) {
                    score += 15;
                }
            }
        }
        score += (salt_sum + doc.id) % 7;
        if score >= min_score {
            scored.push((doc.id, score));
        }
    }

    scored.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let matched = scored.len() as u64;
    let take = (top_k as usize).min(scored.len());
    let mut top_ids = Vec::with_capacity(take);
    let mut checksum = salt_sum;
    for (idx, &(id, score)) in scored.iter().take(take).enumerate() {
        top_ids.push(id);
        checksum += ((idx as u64) + 1) * (id * 31 + score);
    }

    Ok(RankResult {
        service: String::from(service),
        matched,
        top_ids,
        checksum,
    })
}
