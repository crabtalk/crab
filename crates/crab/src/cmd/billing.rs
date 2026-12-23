//! `crab billing` — the account's plan, credit and payments. A purchase is a
//! payment request: a code whose page the person paying opens; so is verifying
//! on GitHub, when it cannot be done from here.

use crate::{cmd::request, format, runtime, terminal};
use anyhow::{Result, bail};
use crabtalk_sdk::{
    account::{
        auth::Client as Surface,
        billing::{PortalFlow, RefillRequest},
        org::Kind,
        request::Purchase,
    },
    client::Client,
    format as display,
    system::meta,
};
use serde::Serialize;

/// Where the account stands: its plan and period, credit, refill and card.
pub fn status(client: &Client, json: bool) -> Result<()> {
    let (period, credit, card) = runtime::wait(async {
        tokio::try_join!(client.period(), client.credit(), client.payment_method())
    })?;
    if json {
        #[derive(Serialize)]
        struct Status<'a, P, C, M> {
            period: &'a P,
            credit: &'a C,
            card: &'a M,
        }
        return terminal::json(&Status {
            period: &period,
            credit: &credit,
            card: &card,
        });
    }
    println!(
        "plan    {}, {} through {}",
        period.plan,
        format::day(period.since.into()),
        format::day(i64::from(period.until) - 1)
    );
    match period.included.uses {
        0 => println!("uses    {}", period.used.uses),
        uses => println!(
            "uses    {} of {uses}, {} left",
            period.used.uses,
            uses.saturating_sub(period.used.uses)
        ),
    }
    println!(
        "usage   {} of {}",
        format::usd(period.compute_micros as f64),
        format::usd(period.included_micros as f64)
    );
    if period.overage_micros > 0 {
        println!(
            "overage {}, {} collected",
            format::usd(period.overage_micros as f64),
            format::usd(period.collected_micros as f64)
        );
    }
    println!("prepaid {}", format::usd(credit.micros as f64));
    if credit.expiring_micros > 0 {
        println!(
            "        {} expires in the next 30 days",
            format::usd(credit.expiring_micros as f64)
        );
    }
    if let Some(until) = credit.recovery_until {
        println!(
            "held    services retired {} unless the account fits Free's limits; use `crab storage export OWNER/NAME` or Download in service Settings",
            format::date(until)
        );
    }
    match credit.refill_cap_micros {
        0 => println!("refill  off"),
        cap => println!(
            "refill  {} when under {}, at most {} a month",
            format::usd(credit.refill_micros as f64),
            format::usd(credit.refill_below_micros as f64),
            format::usd(cap as f64)
        ),
    }
    match card {
        Some(card) => println!(
            "card    {} ending {}, expires {:02}/{}",
            card.brand, card.last4, card.exp_month, card.exp_year
        ),
        None => println!("card    none"),
    }
    println!("`crab usage` shows how much of the plan is used");
    Ok(())
}

/// Ask a person to pay for `purchase`, of `plan` when it is one, with
/// `context` shown to them: print its page, and how to wait for it.
pub fn ask(
    client: &Client,
    purchase: Purchase,
    plan: Option<&str>,
    context: &str,
    json: bool,
) -> Result<()> {
    let asked = runtime::wait(client.ask_payment(purchase, plan, context))?;
    request::asked(&asked, json)
}

/// Refill `amount` USD when prepaid falls under `below` USD, at most `cap` USD
/// a month; a cap of 0 turns it off.
pub fn refill(client: &Client, amount: u32, below: u32, cap: u32) -> Result<()> {
    if cap > 0 && amount < 20 {
        bail!("a refill buys $20 or more");
    }
    let set = runtime::wait(client.set_refill(&RefillRequest {
        cap_micros: i64::from(cap) * 1_000_000,
        amount_micros: i64::from(amount) * 1_000_000,
        below_micros: i64::from(below) * 1_000_000,
    }));
    request::approved(client, set)?;
    match cap {
        0 => eprintln!("refill off"),
        cap => eprintln!("refill ${amount} when under ${below}, at most ${cap} a month"),
    }
    Ok(())
}

/// Verify the account on GitHub and print when it was verified; when the check
/// fails, ask the person to verify at a code's page instead, with `context`
/// shown to them.
pub fn verify(client: &Client, context: &str, json: bool) -> Result<()> {
    let verification = runtime::wait(async {
        let verification = client.verification().await?;
        match verification.verified_at.is_none() && verification.reason.is_none() {
            true => client.verify().await,
            false => Ok(verification),
        }
    })?;
    let Some(at) = verification.verified_at else {
        let asked = runtime::wait(client.ask_verify(context))?;
        return request::asked(&asked, json);
    };
    if json {
        return terminal::json(&verification);
    }
    println!("verified {}", format::date(at));
    Ok(())
}

pub fn invoices(client: &Client, json: bool) -> Result<()> {
    let invoices = runtime::wait(client.invoices())?;
    if json {
        return terminal::json(&invoices);
    }
    if invoices.is_empty() {
        println!("no invoices");
    }
    for invoice in &invoices {
        println!(
            "{}  {:<14}  {:<13}  {:>10} {}  {}",
            format::date(invoice.created),
            invoice.number.as_deref().unwrap_or("draft"),
            invoice.status,
            format::usd((invoice.amount_paid * 10_000) as f64),
            invoice.currency.to_uppercase(),
            invoice.hosted_invoice_url.as_deref().unwrap_or_default()
        );
    }
    Ok(())
}

/// Open the Stripe portal, on `flow` when one is given.
pub fn portal(client: &Client, flow: Option<PortalFlow>) -> Result<()> {
    if !terminal::open(&runtime::wait(client.portal(Surface::Terminal, flow))?.url) {
        eprintln!("open the URL above in a browser");
    }
    Ok(())
}

/// The plans the deployment sells and their allowances, then the rates every
/// plan pays.
pub fn plans(client: &Client, json: bool) -> Result<()> {
    let (plans, metering) =
        runtime::wait(async { tokio::try_join!(client.plans(), client.rates()) })?;
    if json {
        return terminal::json(&serde_json::json!({ "plans": plans, "rates": metering }));
    }
    for plan in &plans {
        let price = plan.price_micros.map_or_else(
            || "not sold".to_owned(),
            |micros| format!("{}/month", format::usd(micros as f64)),
        );
        let audience = plan
            .accounts
            .iter()
            .map(|kind| match kind {
                Kind::User => "individuals",
                Kind::Org => "organizations",
            })
            .collect::<Vec<_>>()
            .join(" and ");
        println!("{}  {price}  for {audience}", plan.slug);
        if plan.usage_micros > 0 {
            println!(
                "  {} of compute included a period, at the rates below",
                format::usd(plan.usage_micros as f64)
            );
        }
        if plan.included.uses > 0 {
            println!("  {} uses a period", plan.included.uses);
        }
        println!(
            "  {} storage, {} outbound data a period",
            display::bytes(plan.included.stored),
            display::bytes(plan.included.sent)
        );
        match plan.memory {
            0 => println!("  no limit on memory held"),
            memory => println!("  {} of memory held at once", display::bytes(memory)),
        }
        if let Some(most) = &plan.ceiling {
            println!(
                "  a tool may use {} ms of CPU and {} of memory a call",
                most.cpu / 1000,
                display::bytes(most.memory)
            );
        }
        if let Some(terms) = &plan.verification {
            println!(
                "  deploys after GitHub verification: an account {} days old or more, with {} stars or more on its own public repositories",
                terms.days, terms.stars
            );
        }
    }
    println!();
    let rates = &metering.rates;
    println!("runs          {}", per_million(rates.runs));
    println!(
        "compute       ${} per million CPU-ms past each run's first {}µs",
        rates.overage as f64 / 1e6,
        metering.included_cpu
    );
    println!("rows read     {}", per_million(rates.read));
    println!("rows written  {}", per_million(rates.written));
    println!(
        "memory held   ${} per million GB-s, waiting included",
        rates.held as f64 * meta::GB_SECOND as f64 / 1e9
    );
    if let Some(rotating) = rates.rotating {
        println!(
            "rotating IPs  ${} per GB, paid from credit",
            rotating as f64 / 1e6
        );
    }
    if let Some(domain) = metering.domain {
        println!("custom domain ${} per month", domain as f64 / 1e6);
    }
    Ok(())
}

/// USD micros per billion units, as USD per million.
fn per_million(rate: u64) -> String {
    format!("${} per million", rate as f64 / 1e9)
}
