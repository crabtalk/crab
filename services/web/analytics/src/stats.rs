use crate::period::{self, DAY, Window};
use alloc::{collections::BTreeMap, format, string::String, vec::Vec};
use berm_lang::{Result, Schema, json, rows};

const WEEK: i64 = 7 * DAY;
const PREVIOUS: i64 = -2;
const CURRENT: i64 = -1;

#[derive(Schema, Default)]
pub enum Interval {
    #[default]
    Day,
    Week,
}

#[derive(Schema)]
pub struct Stats {
    pub since: i64,
    pub until: i64,
    pub totals: Totals,
    pub previous: Period,
    /// Chronological UTC buckets that had activity, clipped to the reporting window.
    pub series: Vec<Period>,
}

#[derive(Schema)]
pub struct Period {
    pub since: i64,
    pub until: i64,
    pub totals: Totals,
}

#[derive(Schema, Default)]
pub struct Totals {
    pub visitors: u64,
    pub paying_customers: u64,
    /// Minor currency units, keyed by currency code.
    pub revenue: BTreeMap<String, u64>,
    /// Paying customers divided by visitors, when there were visitors.
    pub conversion_rate: Option<f64>,
    /// Minor currency units per visitor, keyed by currency code.
    pub revenue_per_visitor: BTreeMap<String, f64>,
    /// Fraction of sessions started in the period with exactly one recorded page view.
    pub bounce_rate: Option<f64>,
}

impl Totals {
    fn bounce_rate(sessions: u64, bounces: u64) -> Option<f64> {
        (sessions > 0).then_some(bounces as f64 / sessions as f64)
    }
}

impl Stats {
    /// `domain`, normalized, keeps one site's hits and the payments of its
    /// visitors; `None` keeps every site.
    pub(crate) fn report(window: Window, interval: Interval, domain: Option<&str>) -> Result<Self> {
        let previous = window.previous();
        let (width, offset) = match interval {
            Interval::Day => (DAY, 0),
            Interval::Week => (WEEK, 3 * DAY),
        };
        let bucket = |at: i64| at - (at % width + offset) % width;
        let mut starts: Vec<i64> = rows::<(i64,)>(
            "WITH RECURSIVE days(day) AS (
               SELECT min(day) FROM spans WHERE day >= ?1 AND day < ?2
               UNION ALL
               SELECT (SELECT min(day) FROM spans WHERE day > days.day AND day < ?2)
               FROM days WHERE day IS NOT NULL
             )
             SELECT day FROM days WHERE day IS NOT NULL",
            &(window.since - window.since % DAY, window.until),
        )?
        .into_iter()
        .map(|(day,)| bucket(day))
        .collect();
        starts.dedup();
        let buckets = starts.into_iter().map(|from| {
            let clipped = Window {
                since: from.max(window.since),
                until: from.saturating_add(width).min(window.until),
            };
            (from, clipped.split())
        });
        let slots: Vec<_> = [(PREVIOUS, previous.split()), (CURRENT, window.split())]
            .into_iter()
            .chain(buckets)
            .collect();
        // A session starts at its first view ever, and bounced when it has no
        // second. The current period's sessions are those of its buckets.
        let traffic = rows::<(i64, String)>(
            &format!(
                "SELECT j.value ->> 0, (
                   SELECT json_array(count(DISTINCT visitor), sum(started & 1), sum(started >> 1))
                   FROM (SELECT visitor, CASE WHEN landing IS NOT NULL AND j.value ->> 0 <> ?3 THEN (
                           SELECT CASE WHEN min(view) <> s.landing THEN 0
                                       WHEN count(*) > 1 THEN 1 ELSE 3 END
                           FROM (SELECT (h.at << 31) + h.id AS view FROM hits h
                                 WHERE h.kind = 'view' AND h.visitor = s.visitor
                                   AND h.domain = s.domain AND h.session = s.session
                                 ORDER BY h.at, h.id LIMIT 2)
                         ) ELSE 0 END AS started
                         FROM ({}) s LIMIT -1)
                 ) FROM json_each(?2) j",
                period::spans("j.value -> 1 -> 0", "j.value -> 1 -> 1")
            ),
            &(domain, &slots, CURRENT),
        )?;
        let sales = rows::<(i64, u64, Option<String>, u64)>(
            "WITH scopes(series) AS (VALUES (0), (1)),
             sales AS MATERIALIZED (
               SELECT payer, currency, amount, CASE WHEN at < ?2 THEN ?6 ELSE ?7 END AS period,
                      at - (at % ?4 + ?5) % ?4 AS bucket
               FROM analytics_sales s WHERE at >= ?1 AND at < ?3 AND (?8 IS NULL OR EXISTS (
                 SELECT 1 FROM hits h WHERE h.visitor = s.visitor AND h.domain = ?8))
             )
             SELECT CASE WHEN series THEN bucket ELSE period END AS slot,
                    count(DISTINCT payer), NULL, 0
             FROM sales CROSS JOIN scopes WHERE NOT series OR period = ?7 GROUP BY slot
             UNION ALL
             SELECT CASE WHEN series THEN bucket ELSE period END AS slot, 0, currency, sum(amount)
             FROM sales CROSS JOIN scopes WHERE NOT series OR period = ?7 GROUP BY slot, currency",
            &(
                previous.since,
                window.since,
                window.until.max(window.since),
                width,
                offset,
                PREVIOUS,
                CURRENT,
                domain,
            ),
        )?;
        let mut buckets = BTreeMap::<i64, Totals>::new();
        let mut current = (0, 0);
        for (slot, counts) in traffic {
            let (visitors, sessions, bounces): (u64, Option<u64>, Option<u64>) =
                json::from(&counts)?;
            if visitors == 0 {
                continue;
            }
            let (sessions, bounces) = (sessions.unwrap_or_default(), bounces.unwrap_or_default());
            if slot != PREVIOUS {
                current = (current.0 + sessions, current.1 + bounces);
            }
            let totals = buckets.entry(slot).or_default();
            totals.visitors = visitors;
            totals.bounce_rate = Totals::bounce_rate(sessions, bounces);
        }
        if let Some(totals) = buckets.get_mut(&CURRENT) {
            totals.bounce_rate = Totals::bounce_rate(current.0, current.1);
        }
        for (slot, payers, currency, amount) in sales {
            let totals = buckets.entry(slot).or_default();
            match currency {
                Some(currency) => {
                    totals.revenue.insert(currency, amount);
                }
                None => totals.paying_customers = payers,
            }
        }
        for totals in buckets.values_mut().filter(|t| t.visitors > 0) {
            totals.conversion_rate = Some(totals.paying_customers as f64 / totals.visitors as f64);
            totals.revenue_per_visitor = totals
                .revenue
                .iter()
                .map(|(currency, amount)| {
                    (currency.clone(), *amount as f64 / totals.visitors as f64)
                })
                .collect();
        }

        Ok(Self {
            since: window.since,
            until: window.until,
            totals: buckets.remove(&CURRENT).unwrap_or_default(),
            previous: Period {
                since: previous.since,
                until: previous.until,
                totals: buckets.remove(&PREVIOUS).unwrap_or_default(),
            },
            series: buckets
                .into_iter()
                .map(|(bucket, totals)| Period {
                    since: bucket.max(window.since),
                    until: bucket.saturating_add(width).min(window.until),
                    totals,
                })
                .collect(),
        })
    }
}
