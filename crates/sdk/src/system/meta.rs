//! What `/meta` says about the deployment.

use crate::{
    account::billing::Unit,
    services::service::{MeteredDay, Resource},
};
use berm_api::{Budget, Meter};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Billionths of one USD micro in the billing numerator.
pub const RATE_SCALE: u128 = 1_000_000_000;

/// MiB-microseconds of memory held in a GB-hour.
pub const GB_HOUR: u64 = 1024 * 3_600_000_000;

/// MiB-microseconds of memory held in a GB-second.
pub const GB_SECOND: u64 = 1024 * 1_000_000;

/// `GET /meta/errors/{code}`: what an error code means and what to do about
/// it.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Explanation {
    /// As `E0001`.
    pub code: String,
    /// Markdown: a summary line, then the rest.
    pub text: String,
}

/// What is deployed, served unauthenticated at `GET /meta/version`.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VersionInfo {
    /// The running build's crate version, e.g. `0.1.1`, plain semver. It moves
    /// only when someone bumps it, not every deploy; `commit` identifies a
    /// build.
    pub version: String,
    /// The commit this binary was built from — the full 40-character SHA, e.g.
    /// `9bb4d4f11e60a4da6c8ca91a9dba2c5e874d2035`; truncate for display.
    /// `unknown` outside a git tree.
    pub commit: String,
    /// The database schema this deployment is on — the highest migration
    /// applied, matching the number a migration filename starts with. What the
    /// database holds, not merely what the binary ships.
    pub schema: i64,
}

/// `GET /meta/rates`: what metering costs a service's owner.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Metering {
    pub rates: Rates,
    /// CPU microseconds of each run `overage` does not count.
    pub included_cpu: u64,
    /// Bytes one log holds at most.
    pub max_log: usize,
    /// What a tool that declares no budget may use; a plan's memory at once
    /// divided by its `memory` is how many such calls run at once.
    #[serde(default)]
    pub budget: Option<Budget>,
    /// The largest budget a tool may declare on the deployment's hosts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ceiling: Option<Budget>,
    /// USD micros per custom domain held a whole period, when the deployment
    /// serves custom domains.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain: Option<u64>,
}

impl Metering {
    /// The most one run of a tool held to `budget` costs to run, as a decimal
    /// of USD micros, on a host whose chains run at most `deadline`
    /// milliseconds: its CPU, rows read and rows written budgets spent, and
    /// its memory held to the deadline. The tool's calls to
    /// other services are left out.
    pub fn most(&self, budget: &Budget, deadline: u64) -> String {
        decimal(self.maximum(budget, deadline))
    }

    /// The same bound as `most`, in billionths of a USD micro.
    pub fn maximum(&self, budget: &Budget, deadline: u64) -> u128 {
        let meter = budget.maximum(deadline);
        self.rates
            .call_charge(&meter, budget.cpu.saturating_sub(self.included_cpu))
    }
}

/// What an owner is charged for its services' meters, each in USD micros per
/// billion units unless otherwise specified.
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Rates {
    pub runs: u64,
    /// CPU microseconds past each run's first [`Metering::included_cpu`].
    pub overage: u64,
    pub read: u64,
    pub written: u64,
    /// MiB-milliseconds of memory a call held, waiting included.
    pub held: u64,
    /// USD micros per GB of hosted rotating traffic.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotating: Option<u64>,
}

/// The resources charged by the unit, as their rates are named, in the order
/// [`Rates::metered`] takes them.
const UNITS: [&str; 6] = ["runs", "overage", "read", "written", "held", "rotating"];

/// The [`Unit`] each rate in [`UNITS`] is charged as; rotating traffic has none.
pub const CHARGED: [Option<Unit>; 6] = [
    Some(Unit::Runs),
    Some(Unit::Cpu),
    Some(Unit::Read),
    Some(Unit::Written),
    Some(Unit::Held),
    None,
];

impl Rates {
    /// What `day` costs in USD micros, rounded down.
    pub fn cost(&self, day: &MeteredDay) -> i64 {
        self.price(day_units(day))
    }

    /// What `units` of [`UNITS`] cost in USD micros, rounded down.
    pub fn price(&self, units: [u64; 6]) -> i64 {
        (self.metered(units) / RATE_SCALE).min(i64::MAX as u128) as i64
    }

    /// What `units` of [`UNITS`] cost, by the [`Unit`] each is charged as, in
    /// USD micros, each rounded down; a unit costing nothing is left out.
    pub fn costs(&self, units: [u64; 6]) -> BTreeMap<Unit, i64> {
        CHARGED
            .into_iter()
            .zip(self.charges(units))
            .filter_map(|(unit, charge)| {
                let micros = (charge / RATE_SCALE) as i64;
                (micros > 0).then_some((unit?, micros))
            })
            .collect()
    }

    /// What `meter` costs with `overage`, exactly, as a decimal of USD micros:
    /// `0.120000005`.
    pub fn cost_decimal(&self, meter: &Meter, overage: u64) -> String {
        decimal(self.call_charge(meter, overage))
    }

    /// What `meter` costs with `overage`, in USD micros, rounded down.
    pub fn call_cost(&self, meter: &Meter, overage: u64) -> i64 {
        (self.call_charge(meter, overage) / RATE_SCALE).min(i64::MAX as u128) as i64
    }

    /// What `meter` costs with `overage`, in billionths of a USD micro.
    pub fn call_charge(&self, meter: &Meter, overage: u64) -> u128 {
        self.metered(called(meter, overage))
    }

    /// Each charged resource over `days`: its units, its rate, and what they
    /// cost.
    pub fn resources<'a>(&self, days: impl IntoIterator<Item = &'a MeteredDay>) -> Vec<Resource> {
        let mut counted = [0u64; 6];
        for day in days {
            for (sum, units) in counted.iter_mut().zip(day_units(day)) {
                *sum += units;
            }
        }
        UNITS
            .into_iter()
            .zip(counted)
            .zip(self.rates().into_iter().zip(self.charges(counted)))
            .filter(|((resource, units), (rate, _))| {
                *resource != "rotating" || *units > 0 || *rate > 0
            })
            .map(|((resource, units), (rate, charge))| Resource {
                resource: resource.to_owned(),
                units,
                rate,
                cost_micros_decimal: decimal(charge),
            })
            .collect()
    }

    /// The rates of [`UNITS`], in its order.
    fn rates(&self) -> [u64; 6] {
        [
            self.runs,
            self.overage,
            self.read,
            self.written,
            self.held,
            self.rotating.unwrap_or_default(),
        ]
    }

    /// What `units` of [`UNITS`] cost, in billionths of a USD micro.
    pub fn metered(&self, units: [u64; 6]) -> u128 {
        self.charges(units).into_iter().sum()
    }

    /// What each of `units` of [`UNITS`] costs, in billionths of a USD micro.
    /// Memory is metered in microseconds and charged by the millisecond.
    fn charges(&self, units: [u64; 6]) -> [u128; 6] {
        let rates = self.rates();
        let mut charges: [u128; 6] =
            std::array::from_fn(|index| units[index] as u128 * rates[index] as u128);
        charges[4] /= 1000;
        charges
    }
}

/// `day`'s units of [`UNITS`], in its order.
fn day_units(day: &MeteredDay) -> [u64; 6] {
    [
        day.used.runs,
        day.overage,
        day.used.read,
        day.used.written,
        day.used.held,
        day.used.proxied,
    ]
}

/// `meter`'s units of [`UNITS`] with `overage`, in its order.
pub fn called(meter: &Meter, overage: u64) -> [u64; 6] {
    [
        meter.runs,
        overage,
        meter.read,
        meter.written,
        meter.held,
        meter.proxied,
    ]
}

/// `billionths` of a USD micro as a decimal of USD micros: `0.120000005`.
pub fn decimal(billionths: u128) -> String {
    let fraction = format!("{:09}", billionths % RATE_SCALE);
    match fraction.trim_end_matches('0') {
        "" => (billionths / RATE_SCALE).to_string(),
        fraction => format!("{}.{fraction}", billionths / RATE_SCALE),
    }
}
