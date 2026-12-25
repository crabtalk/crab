use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};
use berm_lang::{
    Result, Schema, get, http, now, rows,
    serde::{Deserialize, Serialize, de::DeserializeOwned},
    set,
};
use url::Url;

const STRIPE_API: &str = "https://api.stripe.com/v1";
// This version exposes the payment intent on an invoice.
const STRIPE_VERSION: &str = "2024-10-28.acacia";
// The deployment's Stripe credential, as its `crab.toml` declares it.
const AUTHORIZATION: &str = "Bearer {secret:STRIPE_KEY}";
const CHECKOUT_SESSIONS: &str = "checkout/sessions";
const PAYMENT_INTENTS: &str = "payment_intents";
const INVOICES: &str = "invoices";
const WINDOW_SECS: u64 = 365 * 24 * 60 * 60;
const REQUESTS_PER_ENDPOINT: usize = 6;
const PAGES_PER_WINDOW: usize = 2;
const PAGE_SIZE: usize = 100;
/// Rows a run writes before it leaves the rest of Stripe's history to the next.
const ROWS: usize = 900;
/// Rows written for a customer and for a payment, their index entries included.
const CUSTOMER_ROWS: usize = 2;
const PAYMENT_ROWS: usize = 4;
const PAGE_TIMEOUT_MS: u64 = 2_500;
const SETUP: &str = "Set the deployment's Stripe credential to sync revenue";

#[derive(Schema, Default)]
pub struct Synced {
    pub checkout_sessions: u64,
    pub payment_intents: u64,
    pub renewal_invoices: u64,
    /// Oldest completed Stripe endpoint cursor, in Unix seconds.
    pub synced_through: u64,
    pub has_more: bool,
    pub error: Option<String>,
}

#[derive(Default)]
struct Imported {
    count: u64,
    error: Option<String>,
}

#[derive(Deserialize)]
#[serde(crate = "berm_lang::serde")]
struct List<T> {
    data: Vec<Record<T>>,
    has_more: bool,
}

#[derive(Deserialize)]
#[serde(crate = "berm_lang::serde")]
struct Record<T> {
    id: String,
    created: u64,
    customer: Option<String>,
    #[serde(flatten)]
    fields: T,
}

#[derive(Deserialize, Default)]
#[serde(crate = "berm_lang::serde")]
struct Metadata {
    crabtalk_visitor_id: Option<String>,
    crabtalk_session_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(crate = "berm_lang::serde")]
struct Checkout {
    metadata: Option<Metadata>,
}

#[derive(Deserialize)]
#[serde(crate = "berm_lang::serde")]
struct Intent {
    status: String,
    amount_received: u64,
    currency: String,
    #[serde(default)]
    metadata: Metadata,
}

#[derive(Deserialize)]
#[serde(crate = "berm_lang::serde")]
struct Invoice {
    billing_reason: Option<String>,
    payment_intent: Option<String>,
    amount_paid: u64,
    currency: String,
    status_transitions: StatusTransitions,
}

#[derive(Deserialize)]
#[serde(crate = "berm_lang::serde")]
struct StatusTransitions {
    paid_at: Option<u64>,
}

#[derive(Serialize)]
#[serde(crate = "berm_lang::serde")]
struct Payment<'a> {
    id: &'a str,
    customer: Option<&'a str>,
    visitor: Option<&'a str>,
    session: Option<&'a str>,
    amount: u64,
    currency: &'a str,
    at: u64,
}

pub(crate) struct Stripe;

impl Stripe {
    /// Import a bounded part of Stripe history with the deployment's key.
    pub fn sync() -> Result<Synced> {
        let through = (now() / 1000).saturating_sub(1);
        let synced_through = Self::synced_through()?;
        if synced_through >= through {
            return Ok(Synced {
                synced_through,
                ..Synced::default()
            });
        }
        let mut room = ROWS;
        let checkout_sessions = Self::import(
            CHECKOUT_SESSIONS,
            Some("complete"),
            through,
            CUSTOMER_ROWS,
            &mut room,
            |records: &[Record<Checkout>]| {
                let customers: Vec<(&str, &str)> = records
                    .iter()
                    .filter_map(|row| {
                        Some((
                            row.customer.as_deref()?,
                            row.fields.metadata.as_ref().and_then(Metadata::visitor)?,
                        ))
                    })
                    .collect();
                if !customers.is_empty() {
                    rows::<()>(
                        "INSERT OR IGNORE INTO customers (id, visitor)
                         SELECT value ->> 0, value ->> 1 FROM json_each(?1) ORDER BY key",
                        &(&customers,),
                    )?;
                }
                Ok(customers.len() as u64)
            },
        )?;
        let payment_intents = Self::import(
            PAYMENT_INTENTS,
            None,
            through,
            PAYMENT_ROWS,
            &mut room,
            |records: &[Record<Intent>]| {
                Payment::save(
                    &records
                        .iter()
                        .filter(|row| row.fields.status == "succeeded")
                        .map(|row| {
                            let intent = &row.fields;
                            Payment {
                                id: &row.id,
                                customer: row.customer.as_deref(),
                                visitor: intent.metadata.visitor(),
                                session: intent
                                    .metadata
                                    .crabtalk_session_id
                                    .as_deref()
                                    .filter(|id| !id.is_empty()),
                                amount: intent.amount_received,
                                currency: &intent.currency,
                                at: row.created,
                            }
                        })
                        .collect::<Vec<_>>(),
                )
            },
        )?;
        let renewal_invoices = Self::import(
            INVOICES,
            Some("paid"),
            through,
            PAYMENT_ROWS,
            &mut room,
            |records: &[Record<Invoice>]| {
                Payment::save(
                    &records
                        .iter()
                        .filter(|row| {
                            row.fields.billing_reason.as_deref() == Some("subscription_cycle")
                                && row.fields.amount_paid != 0
                        })
                        .map(|row| {
                            let invoice = &row.fields;
                            Payment {
                                id: invoice.payment_intent.as_deref().unwrap_or(&row.id),
                                customer: row.customer.as_deref(),
                                visitor: None,
                                session: None,
                                amount: invoice.amount_paid,
                                currency: &invoice.currency,
                                at: invoice.status_transitions.paid_at.unwrap_or(row.created),
                            }
                        })
                        .collect::<Vec<_>>(),
                )
            },
        )?;
        let synced_through = Self::synced_through()?;
        Ok(Synced {
            checkout_sessions: checkout_sessions.count,
            payment_intents: payment_intents.count,
            renewal_invoices: renewal_invoices.count,
            synced_through,
            has_more: synced_through < through,
            error: checkout_sessions
                .error
                .or(payment_intents.error)
                .or(renewal_invoices.error),
        })
    }

    /// The oldest completed Stripe endpoint cursor, in Unix seconds; 0 before
    /// every endpoint was read once.
    pub fn synced_through() -> Result<u64> {
        let rows = rows::<(u64,)>(
            "SELECT CASE WHEN count(*) = 3 THEN min(created) ELSE 0 END
             FROM cursors WHERE kind IN (?1, ?2, ?3)",
            &(CHECKOUT_SESSIONS, PAYMENT_INTENTS, INVOICES),
        )?;
        Ok(rows.first().map_or(0, |(created,)| *created))
    }

    fn import<T: DeserializeOwned>(
        kind: &str,
        status: Option<&str>,
        through: u64,
        rows_each: usize,
        room: &mut usize,
        mut keep: impl FnMut(&[Record<T>]) -> Result<u64>,
    ) -> Result<Imported> {
        let mut cursor = rows::<(u64,)>("SELECT created FROM cursors WHERE kind = ?1", &(kind,))?
            .pop()
            .map_or(0, |(created,)| created);
        if cursor >= through {
            return Ok(Imported::default());
        }

        let headers = &[
            ("Authorization", AUTHORIZATION),
            ("Stripe-Version", STRIPE_VERSION),
        ];
        let mut base = Url::parse(&format!("{STRIPE_API}/{kind}")).expect("valid Stripe endpoint");
        if let Some(status) = status {
            base.query_pairs_mut().append_pair("status", status);
        }

        // Remember reductions when a dense range takes several calls to split.
        let key = format!("stripe_window/{kind}");
        let previous_width = get::<u64>(&key)?.unwrap_or(WINDOW_SECS);
        let mut width = previous_width;
        let mut requests_left = REQUESTS_PER_ENDPOINT;
        let mut imported = Imported::default();
        while cursor < through && requests_left > 0 {
            let upper = cursor + width.min(through - cursor);
            let can_check_full_window = requests_left >= PAGES_PER_WINDOW;
            match Self::window(&base, headers, cursor, upper, &mut requests_left) {
                // The next run reads this window again, with all its rows left.
                Ok(Some(records)) if records.len() * rows_each > *room => break,
                Ok(Some(records)) => {
                    *room -= records.len() * rows_each;
                    if records.len() < PAGE_SIZE {
                        width = width.saturating_mul(2);
                    }
                    imported.count += keep(&records)?;
                    cursor = upper;
                    rows::<()>(
                        "INSERT INTO cursors (kind, created) VALUES (?1, ?2)
                         ON CONFLICT (kind) DO UPDATE SET created = excluded.created",
                        &(kind, cursor),
                    )?;
                }
                // The call can run out of requests before a window hits its own page cap.
                Ok(None) if !can_check_full_window => break,
                Ok(None) if upper - cursor > 1 => width = (upper - cursor) / 2,
                Ok(None) => {
                    imported.error = Some(format!(
                        "Stripe {kind} has more than {PAGES_PER_WINDOW} pages in one second at {upper}"
                    ));
                    break;
                }
                Err(error) => {
                    imported.error = Some(format!("Stripe {kind}: {error}"));
                    break;
                }
            }
        }
        if width != previous_width {
            set(&key, &width)?;
        }
        Ok(imported)
    }

    fn window<T: DeserializeOwned>(
        base: &Url,
        headers: &[(&str, &str)],
        cursor: u64,
        upper: u64,
        requests_left: &mut usize,
    ) -> Result<Option<Vec<Record<T>>>> {
        let mut range = base.clone();
        range
            .query_pairs_mut()
            .append_pair("created[gt]", &cursor.to_string())
            .append_pair("created[lte]", &upper.to_string())
            .append_pair("limit", &PAGE_SIZE.to_string());

        let mut url = range.clone();
        let mut records = Vec::<Record<T>>::new();
        for _ in 0..PAGES_PER_WINDOW.min(*requests_left) {
            *requests_left -= 1;
            let response = http::fetch_all(&[http::Request {
                method: "GET",
                url: url.as_str(),
                headers,
                body: b"",
                timeout: Some(PAGE_TIMEOUT_MS),
                limit: None,
            }])?
            .pop()
            .ok_or("Missing response")??;
            // Stripe answers an unset key, left off the request, with 401.
            if response.status == 401 {
                return Err(SETUP.into());
            }
            if !response.is_success() {
                return Err(response.failure("HTTP"));
            }
            let page: List<T> = response.read("Stripe")?;
            let next = page.data.last().map(|record| &record.id);
            if page.has_more && (next.is_none() || next == records.last().map(|record| &record.id))
            {
                return Err("Pagination did not advance".into());
            }
            if let Some(next) = next {
                url = range.clone();
                url.query_pairs_mut().append_pair("starting_after", next);
            }
            records.extend(page.data);
            if !page.has_more {
                return Ok(Some(records));
            }
        }
        // Stripe lists newest first. Save a range only after its last page.
        Ok(None)
    }
}

impl Metadata {
    fn visitor(&self) -> Option<&str> {
        self.crabtalk_visitor_id
            .as_deref()
            .filter(|id| !id.is_empty())
    }
}

impl Payment<'_> {
    /// Store each of `payments` in order, over the one stored under its id: its
    /// own visitor first, then the one stored, then its customer's. Answers how
    /// many were stored.
    fn save(payments: &[Self]) -> Result<u64> {
        if payments.is_empty() {
            return Ok(0);
        }
        rows::<()>(
            "INSERT INTO payments (id, customer, visitor, session, amount, currency, at)
             SELECT j.value ->> 'id', j.value ->> 'customer',
                    COALESCE(j.value ->> 'visitor',
                             (SELECT visitor FROM customers WHERE id = j.value ->> 'customer')),
                    j.value ->> 'session', j.value ->> 'amount', j.value ->> 'currency',
                    j.value ->> 'at'
               FROM json_each(?1) AS j WHERE true ORDER BY j.key
             ON CONFLICT (id) DO UPDATE SET
               customer = COALESCE(excluded.customer, payments.customer),
               visitor = COALESCE(payments.visitor, excluded.visitor),
               session = COALESCE(excluded.session, payments.session),
               amount = excluded.amount, currency = excluded.currency, at = MAX(payments.at, excluded.at)",
            &(payments,),
        )?;
        rows::<()>(
            "UPDATE payments SET visitor = v.visitor
               FROM (SELECT value ->> 'id' AS id, value ->> 'visitor' AS visitor, max(key)
                       FROM json_each(?1) WHERE value ->> 'visitor' IS NOT NULL GROUP BY 1) AS v
              WHERE payments.id = v.id AND payments.visitor IS NOT v.visitor",
            &(payments,),
        )?;
        Ok(payments.len() as u64)
    }
}
