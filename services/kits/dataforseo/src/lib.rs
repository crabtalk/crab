//! Monthly Google search volumes of keywords, from DataForSEO's Google Ads
//! endpoint, sent with the `dataforseo` credential. Every request spends the
//! account's DataForSEO balance: one request for up to [`KEYWORDS`] keywords
//! costs the same as for one.
#![no_std]

extern crate alloc;

use alloc::{format, string::String, vec::Vec};
use berm_lang::{
    Result, Schema, http,
    serde::Deserialize,
    serde_json::{self, json},
};

const API: &str = "https://api.dataforseo.com/v3/keywords_data/google_ads/search_volume/live";
const DONE: u64 = 20_000;

/// The most keywords one request takes.
pub const KEYWORDS: usize = 1_000;

/// Where searches are counted: a DataForSEO location code, 2840 the United
/// States, and a language code, `en`.
pub struct Market {
    pub location: u32,
    pub language: String,
}

/// A keyword's searches a month in a market.
#[derive(Debug, Clone, Schema)]
pub struct Volume {
    /// The keyword as Google counted it, lowercased.
    pub keyword: String,
    /// The average of the last 12 months; none when Google has no figure.
    pub volume: Option<u64>,
    /// Each of the last 12 months, newest first.
    pub monthly: Vec<Month>,
}

#[derive(Debug, Clone, Schema)]
pub struct Month {
    pub year: u16,
    /// 1 to 12.
    pub month: u8,
    pub volume: Option<u64>,
}

impl Market {
    /// The search volumes of `keywords`, at most [`KEYWORDS`] of them, in one
    /// request. Google merges near-identical phrasings into one figure, and
    /// answers no row for a keyword it refuses.
    pub fn volumes(&self, keywords: &[String]) -> Result<Vec<Volume>> {
        #[derive(Deserialize)]
        #[serde(crate = "berm_lang::serde")]
        struct Answer {
            status_code: u64,
            status_message: String,
            #[serde(default)]
            tasks: Vec<Task>,
        }
        #[derive(Deserialize)]
        #[serde(crate = "berm_lang::serde")]
        struct Task {
            status_code: u64,
            status_message: String,
            result: Option<Vec<Row>>,
        }
        #[derive(Deserialize)]
        #[serde(crate = "berm_lang::serde")]
        struct Row {
            keyword: String,
            search_volume: Option<u64>,
            monthly_searches: Option<Vec<Searches>>,
        }
        #[derive(Deserialize)]
        #[serde(crate = "berm_lang::serde")]
        struct Searches {
            year: u16,
            month: u8,
            search_volume: Option<u64>,
        }
        if keywords.len() > KEYWORDS {
            return Err(format!(
                "{} keywords is past the {KEYWORDS} one request takes",
                keywords.len()
            )
            .into());
        }
        let body = serde_json::to_vec(&json!([{
            "keywords": keywords,
            "location_code": self.location,
            "language_code": self.language,
        }]))?;
        let answer: Answer = http::Client {
            name: "DataForSEO",
            headers: &[
                ("Authorization", "Basic {secret:DATAFORSEO_AUTH_TOKEN}"),
                ("Content-Type", "application/json"),
            ],
        }
        .json("POST", API, &body)?;
        if answer.status_code != DONE {
            return Err(format!(
                "DataForSEO {}: {}",
                answer.status_code, answer.status_message
            )
            .into());
        }
        let task = answer
            .tasks
            .into_iter()
            .next()
            .ok_or("DataForSEO answered no task")?;
        if task.status_code != DONE {
            return Err(format!("DataForSEO {}: {}", task.status_code, task.status_message).into());
        }
        Ok(task
            .result
            .unwrap_or_default()
            .into_iter()
            .map(|row| Volume {
                keyword: row.keyword,
                volume: row.search_volume,
                monthly: row
                    .monthly_searches
                    .unwrap_or_default()
                    .into_iter()
                    .map(|searches| Month {
                        year: searches.year,
                        month: searches.month,
                        volume: searches.search_volume,
                    })
                    .collect(),
            })
            .collect())
    }
}
