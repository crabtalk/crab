use alloc::{format, string::String, vec::Vec};
use berm_lang::{Result, host};

/// One UTC day, in seconds.
pub(crate) const DAY: i64 = 86_400;

/// A query for the `spans` of the days `days` and, as one span each, the hits
/// in the ranges `edges`, both JSON from [`Window::split`], of the site `?1`
/// or of every site.
pub(crate) fn spans(days: &str, edges: &str) -> String {
    format!(
        "SELECT s.domain, s.visitor, s.session, s.first, s.last, s.landing
         FROM json_each({days}) d CROSS JOIN spans s
         WHERE s.day >= d.value ->> 0 AND s.day < d.value ->> 1 AND (?1 IS NULL OR s.domain = ?1)
         UNION ALL
         SELECT h.domain, h.visitor, h.session, (h.at << 31) + h.id, (h.at << 31) + h.id,
                CASE WHEN h.kind = 'view' THEN (h.at << 31) + h.id END
         FROM json_each({edges}) e CROSS JOIN hits h
         WHERE h.at >= e.value ->> 0 AND h.at < e.value ->> 1 AND (?1 IS NULL OR h.domain = ?1)"
    )
}

/// Half-open ranges of Unix seconds.
pub(crate) type Ranges = Vec<(i64, i64)>;

#[derive(Clone, Copy)]
pub(crate) struct Window {
    pub since: i64,
    pub until: i64,
}

impl Window {
    pub fn new(since: u64, until: Option<u64>) -> Result<Self> {
        let since =
            i64::try_from(since).map_err(|_| "since exceeds the supported timestamp range")?;
        let until = i64::try_from(until.unwrap_or_else(|| host::now().div_ceil(1000)))
            .map_err(|_| "until exceeds the supported timestamp range")?;
        Ok(Self { since, until })
    }

    pub fn previous(self) -> Self {
        Self {
            since: self.since - (self.until - self.since).max(0),
            until: self.since,
        }
    }

    /// Its whole UTC days, as one range, and the parts of a day at its ends.
    pub fn split(self) -> (Ranges, Ranges) {
        let past = self.since.rem_euclid(DAY);
        let start = match past {
            0 => self.since,
            _ => self.since.saturating_add(DAY - past),
        }
        .min(self.until);
        let end = (self.until - self.until.rem_euclid(DAY)).max(start);
        let ranges = |ranges: &[(i64, i64)]| {
            ranges
                .iter()
                .copied()
                .filter(|(since, until)| since < until)
                .collect()
        };
        (
            ranges(&[(start, end)]),
            ranges(&[(self.since, start), (end, self.until)]),
        )
    }
}
