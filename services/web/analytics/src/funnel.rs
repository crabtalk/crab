use crate::period::{self, Window};
use alloc::{format, string::String, vec, vec::Vec};
use berm_lang::{Result, Schema, rows};

/// The character standing for no step matched, past those JSON escapes.
const MASK: u32 = 0x100;

#[derive(Schema)]
pub struct Funnel {
    pub steps: Vec<Step>,
}

#[derive(Schema)]
pub struct Step {
    pub step: String,
    pub visitors: u64,
    /// Fraction of visitors from the previous step, when it had any visitors.
    pub conversion: Option<f64>,
}

impl Funnel {
    /// `domain`, normalized, keeps one site's hits; `None` follows visitors
    /// across every site.
    pub(crate) fn report(steps: Vec<String>, window: Window, domain: Option<&str>) -> Result<Self> {
        if !(2..=8).contains(&steps.len()) {
            return Err("Supply between two and eight funnel steps".into());
        }
        if steps
            .iter()
            .any(|step| step.is_empty() || step.len() > 2049)
        {
            return Err("Funnel steps must be 1 to 2049 bytes".into());
        }

        // Each hit as the set of steps it matches, a visitor's in time order as
        // one string, and how many visitors share each string.
        let matches: Vec<(bool, &str)> = steps
            .iter()
            .map(|step| match step.strip_suffix('*') {
                Some(prefix) if step.starts_with('/') => (true, prefix),
                _ => (false, step.as_str()),
            })
            .collect();
        let masks = matches
            .iter()
            .enumerate()
            .map(|(idx, (prefix, text))| {
                let matched = match (*prefix, text.starts_with('/')) {
                    (true, _) => format!(
                        "kind = 'view' AND substr(path, 1, {}) = ?4 ->> {idx}",
                        text.chars().count()
                    ),
                    (_, true) => format!("kind = 'view' AND path = ?4 ->> {idx}"),
                    _ => format!("kind = 'event' AND name = ?4 ->> {idx}"),
                };
                format!("(COALESCE({matched}, 0) << {idx})")
            })
            .collect::<Vec<_>>()
            .join(" | ");
        let texts: Vec<&str> = matches.iter().map(|(_, text)| *text).collect();
        let (days, edges) = window.split();
        let trails = rows::<(Option<String>, u64)>(
            &format!(
                "SELECT (SELECT group_concat(char({MASK} + mask), '') FROM (
                           SELECT {masks} AS mask FROM hits
                           WHERE visitor = v.visitor AND at >= ?5 AND at < ?6
                             AND (?1 IS NULL OR domain = ?1)
                           ORDER BY at, id
                         ) WHERE mask <> 0) AS trail, count(*)
                 FROM (SELECT DISTINCT visitor FROM ({})) v GROUP BY trail",
                period::spans("?2", "?3")
            ),
            &(domain, &days, &edges, &texts, window.since, window.until),
        )?;
        let mut counts = vec![0; steps.len()];
        for (trail, visitors) in trails {
            let mut reached = 0;
            for mask in trail
                .iter()
                .flat_map(|trail| trail.chars())
                .map(|hit| u32::from(hit) - MASK)
            {
                if reached < counts.len() && mask & (1 << reached) != 0 {
                    counts[reached] += visitors;
                    reached += 1;
                }
            }
        }
        let mut previous = 0;
        let steps = steps
            .into_iter()
            .zip(counts)
            .map(|(step, visitors)| {
                let conversion = (previous > 0).then_some(visitors as f64 / previous as f64);
                previous = visitors;
                Step {
                    step,
                    visitors,
                    conversion,
                }
            })
            .collect();
        Ok(Self { steps })
    }
}
