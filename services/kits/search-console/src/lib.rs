//! A Google Search Console property's search performance, index status and
//! sitemaps, read with the OAuth refresh token in the service's secrets.
#![no_std]

extern crate alloc;

use alloc::{format, string::String, vec::Vec};
use berm_lang::{
    Result, Schema, http,
    serde::{Deserialize, de::DeserializeOwned},
    serde_json::{self, Value, json},
};

const API: &str = "https://searchconsole.googleapis.com";
const PROVIDER: &str = "Search Console";
/// A refresh grant; the host fills in the secrets.
const REFRESH: &str = "grant_type=refresh_token&refresh_token={secret:SEARCH_CONSOLE_REFRESH_TOKEN}&client_id={secret:SEARCH_CONSOLE_CLIENT_ID}&client_secret={secret:SEARCH_CONSOLE_CLIENT_SECRET}";

/// A Search Console property: `sc-domain:example.com` for a domain property,
/// or a URL-prefix property's URL, `https://example.com/`.
pub struct Property(pub String);

/// A search performance report: one row per value of `by` from `start` to
/// `end`, both `YYYY-MM-DD` and inclusive, most clicked first.
pub struct Search {
    pub by: Dimension,
    pub start: String,
    pub end: String,
    /// Only rows whose `Dimension` equals the text.
    pub filter: Option<(Dimension, String)>,
    /// 1 to 25,000.
    pub limit: u32,
}

#[derive(Clone, Copy)]
pub enum Dimension {
    Query,
    Page,
    Country,
    Device,
    Date,
}

/// One row of a search performance report.
#[derive(Debug, Clone, Schema)]
pub struct Performance {
    /// The row's value of the report's dimension: a query, a page URL, a
    /// country code, a device or a date.
    pub key: String,
    pub clicks: u64,
    pub impressions: u64,
    /// Clicks per impression, 0 to 1.
    pub ctr: f64,
    /// Average position in results, 1 the top.
    pub position: f64,
}

/// Google's index status of one URL, in Google's terms.
#[derive(Debug, Clone, Schema)]
pub struct Inspection {
    /// The URL's report in Search Console.
    pub link: String,
    /// `PASS`, `PARTIAL`, `FAIL` or `NEUTRAL`.
    pub verdict: String,
    /// Why the URL is or isn't indexed, as Search Console words it.
    pub coverage_state: Option<String>,
    pub robots_txt_state: Option<String>,
    pub indexing_state: Option<String>,
    pub page_fetch_state: Option<String>,
    /// RFC 3339.
    pub last_crawl_time: Option<String>,
    pub crawled_as: Option<String>,
    pub google_canonical: Option<String>,
    pub user_canonical: Option<String>,
    /// Sitemaps that list the URL.
    pub sitemap: Vec<String>,
    /// Pages Google found linking to the URL.
    pub referring_urls: Vec<String>,
}

/// A sitemap submitted for the property.
#[derive(Debug, Clone, Schema)]
pub struct Sitemap {
    pub path: String,
    /// RFC 3339.
    pub last_submitted: Option<String>,
    /// When Google last read it, RFC 3339.
    pub last_downloaded: Option<String>,
    /// Google has not read it yet.
    pub pending: bool,
    /// It lists other sitemaps.
    pub index: bool,
    /// URLs it lists, across its content types.
    pub submitted: u64,
    pub errors: u64,
    pub warnings: u64,
}

impl Search {
    /// The last `days` days up to `now`, in Unix milliseconds, by `by`.
    pub fn last(days: u32, now: u64, by: Dimension) -> Self {
        let today = now / 86_400_000;
        Self {
            by,
            start: civil(today.saturating_sub(u64::from(days.max(1) - 1))),
            end: civil(today),
            filter: None,
            limit: 100,
        }
    }
}

/// Day `days` since 1970-01-01 as `YYYY-MM-DD`, after Howard Hinnant's
/// `civil_from_days`.
fn civil(days: u64) -> String {
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let mp = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// `ms`, Unix milliseconds, as RFC 3339 in UTC, the form Google's times take.
pub fn rfc3339(ms: u64) -> String {
    let seconds = ms / 1000 % 86_400;
    format!(
        "{}T{:02}:{:02}:{:02}Z",
        civil(ms / 86_400_000),
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

impl Dimension {
    fn key(self) -> &'static str {
        match self {
            Self::Query => "query",
            Self::Page => "page",
            Self::Country => "country",
            Self::Device => "device",
            Self::Date => "date",
        }
    }
}

impl Property {
    pub fn search(&self, search: &Search) -> Result<Vec<Performance>> {
        #[derive(Deserialize)]
        #[serde(crate = "berm_lang::serde")]
        struct Report {
            #[serde(default)]
            rows: Vec<Row>,
        }
        #[derive(Deserialize)]
        #[serde(crate = "berm_lang::serde")]
        struct Row {
            keys: Vec<String>,
            clicks: f64,
            impressions: f64,
            ctr: f64,
            position: f64,
        }
        let mut body = json!({
            "startDate": search.start,
            "endDate": search.end,
            "dimensions": [search.by.key()],
            "rowLimit": search.limit.clamp(1, 25_000),
        });
        if let Some((dimension, expression)) = &search.filter {
            body["dimensionFilterGroups"] = json!([{"filters": [{
                "dimension": dimension.key(),
                "operator": "equals",
                "expression": expression,
            }]}]);
        }
        let report: Report = self.call(
            "POST",
            &format!(
                "{API}/webmasters/v3/sites/{}/searchAnalytics/query",
                http::encode(&self.0)
            ),
            Some(&body),
        )?;
        Ok(report
            .rows
            .into_iter()
            .map(|row| Performance {
                key: row.keys.into_iter().next().unwrap_or_default(),
                clicks: row.clicks as u64,
                impressions: row.impressions as u64,
                ctr: row.ctr,
                position: row.position,
            })
            .collect())
    }

    /// Google's index status of `url`, a URL within the property.
    pub fn inspect(&self, url: &str) -> Result<Inspection> {
        #[derive(Deserialize)]
        #[serde(crate = "berm_lang::serde", rename_all = "camelCase")]
        struct Inspected {
            inspection_result: Outcome,
        }
        #[derive(Deserialize)]
        #[serde(crate = "berm_lang::serde", rename_all = "camelCase")]
        struct Outcome {
            inspection_result_link: String,
            index_status_result: Status,
        }
        #[derive(Deserialize)]
        #[serde(crate = "berm_lang::serde", rename_all = "camelCase")]
        struct Status {
            verdict: String,
            coverage_state: Option<String>,
            robots_txt_state: Option<String>,
            indexing_state: Option<String>,
            page_fetch_state: Option<String>,
            last_crawl_time: Option<String>,
            crawled_as: Option<String>,
            google_canonical: Option<String>,
            user_canonical: Option<String>,
            #[serde(default)]
            sitemap: Vec<String>,
            #[serde(default)]
            referring_urls: Vec<String>,
        }
        let Inspected {
            inspection_result:
                Outcome {
                    inspection_result_link: link,
                    index_status_result: status,
                },
        } = self.call(
            "POST",
            &format!("{API}/v1/urlInspection/index:inspect"),
            Some(&json!({"inspectionUrl": url, "siteUrl": self.0})),
        )?;
        Ok(Inspection {
            link,
            verdict: status.verdict,
            coverage_state: status.coverage_state,
            robots_txt_state: status.robots_txt_state,
            indexing_state: status.indexing_state,
            page_fetch_state: status.page_fetch_state,
            last_crawl_time: status.last_crawl_time,
            crawled_as: status.crawled_as,
            google_canonical: status.google_canonical,
            user_canonical: status.user_canonical,
            sitemap: status.sitemap,
            referring_urls: status.referring_urls,
        })
    }

    pub fn sitemaps(&self) -> Result<Vec<Sitemap>> {
        #[derive(Deserialize)]
        #[serde(crate = "berm_lang::serde")]
        struct Listed {
            #[serde(default)]
            sitemap: Vec<Submitted>,
        }
        // Google spells its int64 counts as strings.
        #[derive(Deserialize)]
        #[serde(crate = "berm_lang::serde", rename_all = "camelCase")]
        struct Submitted {
            path: String,
            last_submitted: Option<String>,
            last_downloaded: Option<String>,
            #[serde(default)]
            is_pending: bool,
            #[serde(default)]
            is_sitemaps_index: bool,
            #[serde(default)]
            errors: Option<String>,
            #[serde(default)]
            warnings: Option<String>,
            #[serde(default)]
            contents: Vec<Content>,
        }
        #[derive(Deserialize)]
        #[serde(crate = "berm_lang::serde")]
        struct Content {
            submitted: Option<String>,
        }
        let count = |text: Option<String>| text.and_then(|t| t.parse().ok()).unwrap_or(0);
        let listed: Listed = self.call(
            "GET",
            &format!(
                "{API}/webmasters/v3/sites/{}/sitemaps",
                http::encode(&self.0)
            ),
            None,
        )?;
        Ok(listed
            .sitemap
            .into_iter()
            .map(|sitemap| Sitemap {
                path: sitemap.path,
                last_submitted: sitemap.last_submitted,
                last_downloaded: sitemap.last_downloaded,
                pending: sitemap.is_pending,
                index: sitemap.is_sitemaps_index,
                submitted: sitemap
                    .contents
                    .into_iter()
                    .map(|content| count(content.submitted))
                    .sum(),
                errors: count(sitemap.errors),
                warnings: count(sitemap.warnings),
            })
            .collect())
    }

    /// One Search Console API call, with an access token the refresh grant
    /// gets first.
    fn call<T: DeserializeOwned>(
        &self,
        method: &str,
        url: &str,
        body: Option<&Value>,
    ) -> Result<T> {
        let access = http::token("Google", "https://oauth2.googleapis.com/token", REFRESH)?;
        let authorization = format!("Bearer {access}");
        let body = body
            .map(serde_json::to_vec)
            .transpose()?
            .unwrap_or_default();
        http::Client {
            name: PROVIDER,
            headers: &[
                ("Authorization", &authorization),
                ("Accept", "application/json"),
                ("Content-Type", "application/json"),
            ],
        }
        .json(method, url, &body)
    }
}
