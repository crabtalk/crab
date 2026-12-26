use alloc::{format, string::String, vec::Vec};
use berm_lang::{
    Result, Schema, http,
    serde::{Deserialize, Serialize},
    serde_json::{self, json},
    time,
};
use url::Host;

pub const HOST: &str = "api.cloudflare.com";

const API: &str = "https://api.cloudflare.com/client/v4/graphql";
const ZONES: &str = "https://api.cloudflare.com/client/v4/zones";
const MAX_TIMESTAMP: i64 = 253_402_300_799;
const MAX_WINDOW: i64 = 31 * 24 * 60 * 60;
const QUERY: &str = r#"
query WebsiteTraffic($zone: string!, $filter: ZoneHttpRequestsAdaptiveGroupsFilter_InputObject!) {
  viewer {
    zones(filter: {zoneTag: $zone}) {
      totals: httpRequestsAdaptiveGroups(filter: $filter, limit: 1) {
        ...TrafficMetrics
      }
      days: httpRequestsAdaptiveGroups(filter: $filter, limit: 32, orderBy: [date_ASC]) {
        dimensions { label: date }
        ...TrafficMetrics
      }
      paths: httpRequestsAdaptiveGroups(filter: $filter, limit: 10, orderBy: [count_DESC]) {
        dimensions { label: clientRequestPath }
        ...TrafficMetrics
      }
      referrers: httpRequestsAdaptiveGroups(filter: $filter, limit: 10, orderBy: [sum_visits_DESC]) {
        dimensions { label: clientRefererHost }
        ...TrafficMetrics
      }
    }
  }
}
fragment TrafficMetrics on ZoneHttpRequestsAdaptiveGroups {
  count
  sum { visits }
  avg { sampleInterval }
}
"#;

#[derive(Deserialize, Serialize)]
#[serde(crate = "berm_lang::serde")]
pub struct Site {
    zone_id: String,
    hostname: String,
}

#[derive(Schema)]
pub struct Traffic {
    pub hostname: String,
    pub since: i64,
    pub until: i64,
    pub totals: Counts,
    pub days: Vec<Bucket>,
    pub paths: Vec<Bucket>,
    pub referrers: Vec<Bucket>,
}

#[derive(Schema, Default)]
pub struct Counts {
    pub page_views: u64,
    pub visits: u64,
    pub sampled: bool,
}

#[derive(Schema)]
pub struct Bucket {
    pub label: String,
    pub counts: Counts,
}

#[derive(Deserialize)]
#[serde(crate = "berm_lang::serde")]
struct Zones {
    result: Vec<Listed>,
}

#[derive(Deserialize)]
#[serde(crate = "berm_lang::serde")]
struct Listed {
    id: String,
}

impl Site {
    /// The zone that serves `hostname`, found with the token `secret` names:
    /// the zone named `hostname`, else the one named by its parent domain,
    /// else `None`. The token needs Zone Read access.
    pub fn find(secret: &str, hostname: &str) -> Result<Option<Self>> {
        let auth = format!("Bearer {{secret:{secret}}}");
        let client = http::Client {
            name: "Cloudflare",
            headers: &[("Authorization", &auth)],
        };
        let hostname =
            self::hostname(hostname).ok_or("Use a Cloudflare hostname such as example.com")?;
        let mut name = hostname.as_str();
        loop {
            let url = format!("{ZONES}?name={name}");
            let zones: Zones = client.json("GET", &url, b"")?;
            if let Some(zone) = zones.result.first() {
                return Self::new(&zone.id, &hostname).map(Some);
            }
            match name.split_once('.') {
                Some((_, parent)) if parent.contains('.') => name = parent,
                _ => return Ok(None),
            }
        }
    }

    /// The zone's id.
    pub fn zone_id(&self) -> &str {
        &self.zone_id
    }

    pub fn new(zone_id: &str, hostname: &str) -> Result<Self> {
        let zone_id = zone_id.trim();
        if zone_id.len() != 32 || !zone_id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err("Use a 32-character hexadecimal Cloudflare zone ID".into());
        }
        let hostname =
            self::hostname(hostname).ok_or("Use a Cloudflare hostname such as example.com")?;
        Ok(Self {
            zone_id: zone_id.to_ascii_lowercase(),
            hostname,
        })
    }

    /// Reads proxied HTML page views and visits during the half-open UTC window.
    /// `secret` names the token in the request, as a declared secret's name or
    /// a granted secret resource's id.
    pub fn traffic(&self, secret: &str, since: i64, until: i64) -> Result<Traffic> {
        if since < 0 || until <= since || until - since > MAX_WINDOW {
            return Err("Use an increasing time window of at most 31 days".into());
        }
        if until > MAX_TIMESTAMP {
            return Err("until exceeds the supported timestamp range".into());
        }
        let body = serde_json::to_vec(&json!({
            "query": QUERY,
            "variables": {
                "zone": self.zone_id,
                "filter": {
                    "clientRequestHTTPHost": self.hostname,
                    "datetime_geq": time::rfc3339(since as u64 * 1000),
                    "datetime_lt": time::rfc3339(until as u64 * 1000),
                    "requestSource": "eyeball",
                    "edgeResponseContentTypeName": "html",
                    "edgeResponseStatus_geq": 200,
                    "edgeResponseStatus_lt": 300,
                },
            },
        }))?;
        let auth = format!("Bearer {{secret:{secret}}}");
        let answer: Answer = http::Client {
            name: "Cloudflare Analytics",
            headers: &[
                ("Authorization", &auth),
                ("Content-Type", "application/json"),
            ],
        }
        .json("POST", API, &body)?;
        if let Some(error) = answer.errors.iter().flatten().next() {
            return Err(format!("Cloudflare Analytics: {}", error.message).into());
        }
        let data = answer.data.ok_or("Cloudflare Analytics returned no data")?;
        let zone = data
            .viewer
            .zones
            .into_iter()
            .next()
            .ok_or("Cloudflare Analytics did not return the connected zone")?;
        Ok(Traffic {
            hostname: self.hostname.clone(),
            since,
            until,
            totals: zone
                .totals
                .into_iter()
                .next()
                .map(Into::into)
                .unwrap_or_default(),
            days: zone.days.into_iter().map(Into::into).collect(),
            paths: zone.paths.into_iter().map(Into::into).collect(),
            referrers: zone
                .referrers
                .into_iter()
                .filter(|group| group.metrics.sum.visits > 0)
                .map(|mut group| {
                    if group.dimensions.label.is_empty() {
                        group.dimensions.label = String::from("direct");
                    }
                    group.into()
                })
                .collect(),
        })
    }
}

/// `hostname` as an ASCII domain name: trimmed, lowercased, without trailing
/// dots, its Unicode labels in Punycode. `None` when it is not a domain name of
/// letters, digits and inner hyphens, at most 63 bytes a label and 253 in all.
pub fn hostname(hostname: &str) -> Option<String> {
    let Ok(Host::Domain(hostname)) = Host::parse(hostname.trim().trim_end_matches('.')) else {
        return None;
    };
    let valid = hostname.len() <= 253
        && hostname.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        });
    valid.then_some(hostname)
}

#[derive(Deserialize)]
#[serde(crate = "berm_lang::serde")]
struct Answer {
    data: Option<Data>,
    errors: Option<Vec<GraphqlError>>,
}

#[derive(Deserialize)]
#[serde(crate = "berm_lang::serde")]
struct GraphqlError {
    message: String,
}

#[derive(Deserialize)]
#[serde(crate = "berm_lang::serde")]
struct Data {
    viewer: Viewer,
}

#[derive(Deserialize)]
#[serde(crate = "berm_lang::serde")]
struct Viewer {
    zones: Vec<Zone>,
}

#[derive(Deserialize)]
#[serde(crate = "berm_lang::serde")]
struct Zone {
    totals: Vec<Metrics>,
    days: Vec<Group>,
    paths: Vec<Group>,
    referrers: Vec<Group>,
}

#[derive(Deserialize)]
#[serde(crate = "berm_lang::serde")]
struct Group {
    dimensions: Dimension,
    #[serde(flatten)]
    metrics: Metrics,
}

#[derive(Deserialize)]
#[serde(crate = "berm_lang::serde")]
struct Dimension {
    label: String,
}

#[derive(Deserialize)]
#[serde(crate = "berm_lang::serde")]
struct Metrics {
    count: u64,
    sum: Sum,
    avg: Average,
}

#[derive(Deserialize)]
#[serde(crate = "berm_lang::serde")]
struct Sum {
    visits: u64,
}

#[derive(Deserialize)]
#[serde(crate = "berm_lang::serde", rename_all = "camelCase")]
struct Average {
    sample_interval: f64,
}

impl From<Metrics> for Counts {
    fn from(metrics: Metrics) -> Self {
        Self {
            page_views: metrics.count,
            visits: metrics.sum.visits,
            sampled: metrics.avg.sample_interval > 1.0,
        }
    }
}

impl From<Group> for Bucket {
    fn from(group: Group) -> Self {
        Self {
            label: group.dimensions.label,
            counts: group.metrics.into(),
        }
    }
}
