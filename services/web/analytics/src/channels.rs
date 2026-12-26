use crate::period::{self, Window};
use alloc::{collections::BTreeMap, format, string::String, vec::Vec};
use berm_lang::{Result, Schema, rows};

#[derive(Schema)]
pub enum Model {
    First,
    Last,
}

#[derive(Schema, Default)]
pub enum By {
    #[default]
    Channel,
    Source,
    Medium,
    Campaign,
    Landing,
}

#[derive(Schema, Default)]
pub struct Channels {
    pub channels: Vec<Channel>,
    /// How far Stripe revenue is synced, in Unix seconds; none before it was
    /// read once.
    pub revenue_synced_through: Option<u64>,
}

#[derive(Schema, Default)]
pub struct Channel {
    /// Value of the requested grouping.
    pub channel: String,
    pub visitors: u64,
    pub paying_customers: u64,
    /// Minor currency units, keyed by currency code.
    pub revenue: BTreeMap<String, u64>,
}

impl Channels {
    /// `domain`, normalized, keeps one site's hits and the payments of its
    /// visitors; `None` keeps every site.
    pub(crate) fn report(
        window: Window,
        model: Model,
        by: By,
        domain: Option<&str>,
    ) -> Result<Self> {
        let dimension = match by {
            By::Channel => "h.channel",
            By::Source => "NULLIF(h.source, '')",
            By::Medium => "NULLIF(h.medium, '')",
            By::Campaign => "NULLIF(h.campaign, '')",
            By::Landing => "h.path",
        };
        // Each visitor's touch, `before` the start of their first payment's
        // second when they paid in the window.
        let touch = match (matches!(by, By::Landing), matches!(model, Model::Last)) {
            (false, false) => "first",
            (true, false) => "landing",
            (true, true) => "CASE WHEN before IS NULL OR landing < before THEN landing END",
            (false, true) => {
                "CASE WHEN before IS NULL OR last < before THEN last ELSE (
                   SELECT (h.at << 31) + h.id FROM hits h
                   WHERE h.visitor = people.visitor AND h.at >= ?4 AND h.at < before >> 31
                     AND (?1 IS NULL OR h.domain = ?1)
                   ORDER BY h.at DESC, h.id DESC LIMIT 1) END"
            }
        };
        let (days, edges) = window.split();
        let spans = period::spans("?2", "?3");
        let breakdown = rows::<(String, u64, u64, Option<String>, u64)>(
            &format!(
                "WITH sales AS MATERIALIZED (
                   SELECT visitor, at, payer, currency, amount
                   FROM analytics_sales s WHERE at >= ?4 AND at < ?5 AND (?1 IS NULL OR EXISTS (
                     SELECT 1 FROM hits h WHERE h.visitor = s.visitor AND h.domain = ?1))
                 ),
                 people AS (
                   SELECT visitor, min(first) AS first, max(last) AS last,
                          min(landing) AS landing, min(before) AS before
                   FROM (
                     SELECT NULL AS domain, visitor, NULL AS session, NULL AS first, NULL AS last,
                            NULL AS landing, at << 31 AS before
                     FROM sales WHERE visitor IS NOT NULL
                     UNION ALL
                     SELECT *, NULL FROM ({spans})
                   ) GROUP BY visitor
                 ),
                 attributed AS MATERIALIZED (
                   SELECT p.visitor, COALESCE({dimension}, 'unattributed') AS channel
                   FROM (SELECT visitor, {touch} AS touch FROM people WHERE first IS NOT NULL) p
                   LEFT JOIN hits h ON h.id = p.touch & 0x7fffffff
                 ),
                 sold AS MATERIALIZED (
                   SELECT payer, currency, amount, COALESCE(channel, 'unattributed') AS channel
                   FROM sales LEFT JOIN attributed USING (visitor)
                 )
                 SELECT channel, count(*), 0, NULL, 0 FROM attributed GROUP BY channel
                 UNION ALL
                 SELECT channel, 0, count(DISTINCT payer), NULL, 0 FROM sold GROUP BY channel
                 UNION ALL
                 SELECT channel, 0, 0, currency, sum(amount) FROM sold GROUP BY channel, currency"
            ),
            &(domain, &days, &edges, window.since, window.until),
        )?;
        let mut channels = BTreeMap::<String, Channel>::new();
        for (name, visitors, paying_customers, currency, amount) in breakdown {
            let channel = channels.entry(name).or_default();
            channel.visitors += visitors;
            channel.paying_customers += paying_customers;
            if let Some(currency) = currency {
                channel.revenue.insert(currency, amount);
            }
        }
        Ok(Self {
            channels: channels
                .into_iter()
                .map(|(name, channel)| Channel {
                    channel: name,
                    ..channel
                })
                .collect(),
            ..Self::default()
        })
    }
}
