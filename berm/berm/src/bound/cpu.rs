//! A bound on the CPU time one invocation may spend.
//!
//! Measured on the thread's own CPU clock across each poll of the invocation,
//! less what nested invocations polled inside it spent, so a call is charged
//! for its own work and not for a callee's. The time its SQL statements take on
//! the database's threads is added. Every invocation in a chain also draws on
//! what the chain's first call may use. Both are checked at engine ticks and
//! inside each statement; clock resolution is platform-dependent.

use crate::meter::Chain;
use cpu_time::ThreadTime;
use std::{
    cell::Cell,
    future::Future,
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    task::{Context, Poll},
};

const IDLE: u64 = u64::MAX;

/// An invocation ran past what it may use of CPU, rows read or rows written.
#[derive(Debug)]
pub struct Overrun {
    pub used: Used,
    /// The most it may use: microseconds of CPU, or rows.
    pub budget: u64,
    pub of: Of,
}

/// What an [`Overrun`] ran past a budget of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Used {
    Cpu,
    Read,
    Written,
}

/// Whose budget an [`Overrun`] ran past.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Of {
    /// The tool's.
    Tool,
    /// The first call's, which the calls inside it share.
    Chain,
    /// The most the account's [`Allowance`](berm_api::host::Allowance) lets a
    /// call use.
    Account,
}

impl Overrun {
    pub const EXPLANATION: &str = "E0120";
    /// Explains one past the account's allowance.
    pub const ACCOUNT: &str = "E0131";

    pub fn explanation(&self) -> &'static str {
        match self.of {
            Of::Account => Self::ACCOUNT,
            Of::Tool | Of::Chain => Self::EXPLANATION,
        }
    }
}

impl std::fmt::Display for Overrun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let budget = self.budget;
        let used = match self.used {
            Used::Cpu => "µs of CPU",
            Used::Read => " rows read",
            Used::Written => " rows written",
        };
        match self.of {
            Of::Tool => write!(f, "ran past its budget of {budget}{used}"),
            Of::Chain => write!(
                f,
                "ran past the {budget}{used} the first call shares with the calls inside it"
            ),
            Of::Account => write!(
                f,
                "ran past the {budget}{used} the app's plan includes in one call"
            ),
        }
    }
}

impl std::error::Error for Overrun {}

thread_local! {
    /// CPU nanoseconds the invocations polled inside the current poll spent,
    /// theirs and their own callees' together.
    static NESTED: Cell<u64> = const { Cell::new(0) };
}

/// Nanoseconds of CPU this thread has used.
pub(crate) fn now() -> u64 {
    ThreadTime::now().as_duration().as_nanos() as u64
}

/// The CPU time one invocation has spent on its own, against its budget.
#[derive(Debug)]
pub(crate) struct Clock {
    /// The budget, in microseconds.
    budget: AtomicU64,
    /// Nanoseconds its SQL statements spent.
    sql: AtomicU64,
    /// Nanoseconds spent in the polls that have returned.
    spent: AtomicU64,
    /// The thread's CPU clock when the poll running now began.
    since: AtomicU64,
    /// What its chain shares.
    chain: Arc<Chain>,
}

impl Clock {
    /// A clock held to `budget` microseconds and to what `chain` has left.
    pub(crate) fn new(budget: u64, chain: Arc<Chain>) -> Self {
        Self {
            budget: AtomicU64::new(budget),
            sql: AtomicU64::new(0),
            spent: AtomicU64::new(0),
            since: AtomicU64::new(IDLE),
            chain,
        }
    }

    pub(crate) fn budget(&self) -> u64 {
        self.budget.load(Ordering::Relaxed)
    }

    pub(crate) fn lower(&self, budget: u64) {
        self.budget.store(budget, Ordering::Relaxed);
    }

    /// Nanoseconds its SQL statements spent so far.
    pub(crate) fn sql(&self) -> u64 {
        self.sql.load(Ordering::Relaxed)
    }

    /// Nanoseconds left of its budget or of its chain's, whichever is less.
    /// Read where [`Clock::spent`] is.
    pub(crate) fn left(&self) -> u64 {
        self.own_left()
            .min(self.chain.cpu_left().saturating_sub(self.running()))
    }

    fn own_left(&self) -> u64 {
        self.budget()
            .saturating_mul(1_000)
            .saturating_sub(self.spent())
    }

    /// The budget it ran past.
    pub(crate) fn overrun(&self) -> Overrun {
        let spent = self.chain.cpu_left() <= self.running();
        self.chain
            .overrun(Used::Cpu, spent, (self.own_left() == 0, self.budget()))
    }

    /// Nanoseconds spent so far, its SQL and the poll running now included.
    /// Read on the thread polling the invocation, between its polls or inside
    /// one.
    pub(crate) fn spent(&self) -> u64 {
        self.spent.load(Ordering::Relaxed) + self.sql() + self.running()
    }

    /// Nanoseconds the poll running now has spent.
    fn running(&self) -> u64 {
        match self.since.load(Ordering::Relaxed) {
            IDLE => 0,
            since => now().saturating_sub(since).saturating_sub(NESTED.get()),
        }
    }

    /// `future`, its polls timed on this clock.
    pub(crate) fn time<F: Future>(self: &Arc<Self>, future: F) -> Timed<F> {
        Timed {
            clock: self.clone(),
            future: Box::pin(future),
        }
    }
}

/// What a statement may spend of its invocation's budget.
#[derive(Clone, Debug)]
pub(crate) struct Share {
    clock: Arc<Clock>,
    /// Nanoseconds left when the statement was made.
    pub(crate) left: u64,
}

impl Share {
    /// What `clock` has left. Made where [`Clock::spent`] is read.
    pub(crate) fn of(clock: &Arc<Clock>) -> Self {
        Self {
            clock: clock.clone(),
            left: clock.left(),
        }
    }

    /// Charge the `spent` nanoseconds one statement took, refused when they
    /// used up what was left.
    pub(crate) fn charge(&self, spent: u64) -> Result<(), Overrun> {
        self.clock.sql.fetch_add(spent, Ordering::Relaxed);
        self.clock.chain.spend_cpu(spent);
        match spent < self.left {
            true => Ok(()),
            false => Err(self.clock.overrun()),
        }
    }
}

/// A future whose polls are timed on a [`Clock`].
pub(crate) struct Timed<F> {
    clock: Arc<Clock>,
    future: Pin<Box<F>>,
}

impl<F: Future> Future for Timed<F> {
    type Output = F::Output;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<F::Output> {
        let outer = NESTED.replace(0);
        let start = now();
        self.clock.since.store(start, Ordering::Relaxed);
        let poll = self.future.as_mut().poll(cx);
        let elapsed = now().saturating_sub(start);
        let own = elapsed.saturating_sub(NESTED.get());
        self.clock.since.store(IDLE, Ordering::Relaxed);
        self.clock.spent.fetch_add(own, Ordering::Relaxed);
        self.clock.chain.spend_cpu(own);
        NESTED.set(outer + elapsed);
        poll
    }
}
