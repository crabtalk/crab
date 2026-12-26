//! What a chain used, by service.

use crate::{
    Refused,
    bound::cpu::{Of, Overrun, Used},
    code::Code,
};
use anyhow::{Result, bail};
use berm_api::{
    Meter,
    host::{Busy, Failure, Memory, Share},
};
use parking_lot::{Mutex, RwLock};
use std::{
    collections::{BTreeMap, HashSet},
    error, fmt,
    sync::{
        Arc, Weak,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};
use tokio::sync::Notify;
use wasmtime::ToWasmtimeResult;

/// Meters by service and the tool of it that ran.
pub type ByTool = BTreeMap<(Arc<str>, Arc<str>), Meter>;

/// One chain's meters, shared by every invocation in it. Filled whether the
/// chain returns, fails or traps.
#[derive(Debug, Default)]
pub struct Meters(Mutex<ByTool>);

impl Meters {
    pub fn add(&self, service: Arc<str>, tool: Arc<str>, used: Meter) {
        *self.0.lock().entry((service, tool)).or_default() += used;
    }

    /// CPU microseconds over every service.
    pub(crate) fn cpu(&self) -> u64 {
        self.0.lock().values().map(|meter| meter.cpu).sum()
    }

    /// MiB-microseconds of memory held over every service.
    pub(crate) fn held(&self) -> u64 {
        self.0.lock().values().map(|meter| meter.held).sum()
    }

    pub fn take(&self) -> ByTool {
        std::mem::take(&mut *self.0.lock())
    }
}

/// A service's retained code and active invocations, across deployment generations.
#[derive(Debug, Default)]
pub struct Running {
    /// Accounted bytes of retained executable images, not process RSS.
    pub loaded: AtomicU64,
    calls: AtomicU64,
    memory: AtomicU64,
}

impl Running {
    /// Its invocations running now, and the bytes of linear memory they hold.
    pub fn now(&self) -> (u64, u64) {
        (
            self.calls.load(Ordering::Relaxed),
            self.memory.load(Ordering::Relaxed),
        )
    }
}

/// The memory the services drawing from it hold at once: their images and
/// compiled code while retained, and the linear memory of their invocations
/// while they run. Loaded bytes are estimates, not measured process RSS.
#[derive(Debug, Default)]
pub struct Pool {
    /// Bytes; `0` is no limit.
    limit: AtomicU64,
    loaded: AtomicU64,
    running: AtomicU64,
    pub(crate) codes: Mutex<Vec<Weak<Code>>>,
    /// Woken whenever an invocation gives memory back.
    freed: Notify,
    /// The pool it shares with others, held to a limit of its own.
    share: RwLock<Option<Arc<Pool>>>,
    /// The pools sharing it, whose loaded code counts toward its limit.
    members: RwLock<Vec<Weak<Pool>>>,
}

/// Retained code and running guests exceed a scope's memory allowance.
#[derive(Debug)]
pub struct MemoryLimit {
    pub held: u64,
    pub limit: u64,
}

impl fmt::Display for MemoryLimit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "a scope would hold {} bytes of memory, past its limit of {}",
            self.held, self.limit
        )
    }
}

impl error::Error for MemoryLimit {}

impl Pool {
    /// Hold it to `bytes` from the next growth on; `0` is no limit.
    pub fn limit(&self, bytes: u64) {
        self.limit.store(bytes, Ordering::Relaxed);
    }

    /// Have `members`, in place of its earlier ones, share it: their loaded
    /// code and their invocations' budgets draw from it too. Invocations
    /// running keep the pool they started in.
    pub fn share(self: &Arc<Self>, members: &[Arc<Pool>]) {
        let mut sharing = self.members.write();
        let kept: HashSet<_> = members.iter().map(Arc::as_ptr).collect();
        for member in sharing.iter().filter_map(Weak::upgrade) {
            if !kept.contains(&Arc::as_ptr(&member)) {
                *member.share.write() = None;
            }
        }
        for member in members {
            *member.share.write() = Some(self.clone());
        }
        *sharing = members.iter().map(Arc::downgrade).collect();
    }

    /// Have `member` share it beside those that do.
    pub fn join(self: &Arc<Self>, member: &Arc<Pool>) {
        self.members.write().push(Arc::downgrade(member));
        *member.share.write() = Some(self.clone());
    }

    /// The pool it shares, if any.
    pub fn shared(&self) -> Option<Arc<Pool>> {
        self.share.read().clone()
    }

    fn members(&self) -> Vec<Arc<Pool>> {
        self.members
            .read()
            .iter()
            .filter_map(Weak::upgrade)
            .collect()
    }

    /// Accounted bytes of code it and the pools sharing it retain.
    fn loaded(&self) -> u64 {
        self.loaded.load(Ordering::Relaxed)
            + self
                .members()
                .iter()
                .map(|member| member.loaded.load(Ordering::Relaxed))
                .sum::<u64>()
    }

    /// What it holds now, and its limit.
    pub fn now(&self) -> Memory {
        Memory {
            limit: self.limit.load(Ordering::Relaxed),
            loaded: self.loaded(),
            running: self.running.load(Ordering::Relaxed),
            services: BTreeMap::new(),
        }
    }

    /// Whether it holds its limit already.
    pub fn full(&self) -> bool {
        let Memory {
            limit,
            loaded,
            running,
            ..
        } = self.now();
        if limit == 0 || loaded + running < limit {
            return false;
        }
        self.reclaim();
        let Memory {
            loaded, running, ..
        } = self.now();
        loaded + running >= limit
    }

    pub(crate) fn load(&self, bytes: u64) {
        self.loaded.fetch_add(bytes, Ordering::Relaxed);
    }

    pub(crate) fn unload(&self, bytes: u64) {
        self.loaded.fetch_sub(bytes, Ordering::Relaxed);
    }

    /// Refused when an image or retained code exceeds the limit after reclamation.
    pub(crate) fn fits(&self, incoming: u64) -> Result<()> {
        let Memory {
            limit, mut loaded, ..
        } = self.now();
        if limit != 0 && incoming > limit {
            return Err(MemoryLimit {
                held: incoming,
                limit,
            }
            .into());
        }
        if limit != 0 && loaded > limit {
            self.reclaim();
            loaded = self.now().loaded;
        }
        if limit != 0 && loaded > limit {
            return Err(MemoryLimit {
                held: loaded,
                limit,
            }
            .into());
        }
        Ok(())
    }

    fn reclaim(&self) {
        let codes: Vec<_> = self.codes.lock().iter().filter_map(Weak::upgrade).collect();
        for code in codes {
            code.reclaim(self);
        }
        for member in self.members() {
            member.reclaim();
        }
    }

    /// Give `bytes` of an invocation's back, waking those waiting for room.
    pub(crate) fn release(&self, bytes: u64) {
        self.running.fetch_sub(bytes, Ordering::Relaxed);
        self.freed.notify_waiters();
    }

    /// Take `bytes` more for an invocation, refused past its limit.
    pub(crate) fn grow(&self, bytes: u64) -> Result<()> {
        let running = self.running.fetch_add(bytes, Ordering::Relaxed) + bytes;
        let mut held = running + self.loaded();
        let limit = self.limit.load(Ordering::Relaxed);
        if limit != 0 && held > limit {
            self.reclaim();
            let now = self.now();
            held = now.loaded + now.running;
        }
        if limit != 0 && held > limit {
            self.running.fetch_sub(bytes, Ordering::Relaxed);
            return Err(MemoryLimit { held, limit }.into());
        }
        Ok(())
    }
}

/// One invocation's part of its service's [`Running`] and of its [`Pool`],
/// and its budget of memory reserved from the engine's, from when it is built
/// until it is dropped. Its store's limiter, so the memory it holds is counted
/// as it grows and held to its budget.
#[derive(Debug)]
pub(crate) struct Held {
    running: Arc<Running>,
    pool: Arc<Pool>,
    memory: u64,
    reserve: Reserve,
    /// Bytes of linear memory it may grow to, reserved from `reserve`.
    budget: u64,
    /// When `budget` was last set.
    since: Instant,
    /// Byte-microseconds of budget held before `since`.
    spent: u128,
    /// The budget it gave back to wait on a host call, taken again before it
    /// runs.
    waiting: Option<u64>,
}

/// What an invocation's budget is reserved from: the engine's memory, and the
/// pool its scope shares when it started.
#[derive(Debug)]
struct Reserve {
    engine: Arc<Pool>,
    share: Option<Arc<Pool>>,
}

impl Reserve {
    /// Take `bytes` of both, or of neither.
    fn grow(&self, bytes: u64) -> Result<(), Busy> {
        if let Some(share) = &self.share {
            share.grow(bytes).map_err(|_| Busy::Shared)?;
        }
        self.engine.grow(bytes).map_err(|_| {
            if let Some(share) = &self.share {
                share.release(bytes);
            }
            Busy::Memory
        })
    }

    /// The engine's last: [`Held::resume`] waits on it for room in both.
    fn release(&self, bytes: u64) {
        if let Some(share) = &self.share {
            share.release(bytes);
        }
        self.engine.release(bytes);
    }
}

impl Held {
    /// Refused when `reserve` cannot spare `budget` bytes.
    pub(crate) fn new(
        running: Arc<Running>,
        pool: Arc<Pool>,
        reserve: Arc<Pool>,
        budget: u64,
    ) -> Result<Self> {
        let reserve = Reserve {
            engine: reserve,
            share: pool.shared(),
        };
        reserve.grow(budget).map_err(|busy| {
            anyhow::Error::new(Refused(busy.message().to_owned())).context(Failure::from(busy))
        })?;
        running.calls.fetch_add(1, Ordering::Relaxed);
        Ok(Self {
            running,
            pool,
            memory: 0,
            reserve,
            budget,
            since: Instant::now(),
            spent: 0,
            waiting: None,
        })
    }

    /// Hold it to `budget` from now on, releasing the rest of its reservation.
    /// Refused past its budget, and below the memory it holds already.
    pub(crate) fn lower(&mut self, budget: u64) -> Result<()> {
        if budget > self.budget {
            bail!(Refused(format!(
                "{budget} bytes of memory is past this call's budget of {}",
                self.budget
            )));
        }
        if budget < self.memory {
            bail!(Refused(format!(
                "this call holds {} bytes of memory already",
                self.memory
            )));
        }
        self.set(budget);
        Ok(())
    }

    /// Hold only the memory it has grown to while it waits on a host call: a
    /// suspended guest cannot grow. [`Self::resume`] takes the rest back.
    pub(crate) fn wait(&mut self) {
        if self.waiting.is_none() {
            self.waiting = Some(self.budget);
            self.set(self.memory.min(self.budget));
        }
    }

    /// Take back the budget it gave up in [`Self::wait`] before it runs again,
    /// waiting for room in its reserve until `deadline`.
    pub(crate) async fn resume(&mut self, deadline: Instant) -> Result<()> {
        let Some(budget) = self.waiting.take() else {
            return Ok(());
        };
        let more = budget - self.budget;
        if more > 0 {
            loop {
                let freed = self.reserve.engine.freed.notified();
                tokio::pin!(freed);
                freed.as_mut().enable();
                let Err(busy) = self.reserve.grow(more) else {
                    break;
                };
                if tokio::time::timeout_at(deadline.into(), freed)
                    .await
                    .is_err()
                {
                    return Err(anyhow::Error::new(Refused(busy.message().to_owned()))
                        .context(Failure::from(busy)));
                }
            }
        }
        self.spent = self.held_until_now();
        self.since = Instant::now();
        self.budget = budget;
        Ok(())
    }

    /// Hold `budget` from now on, at most what it holds, giving the rest of
    /// its reservation back.
    fn set(&mut self, budget: u64) {
        self.spent = self.held_until_now();
        self.since = Instant::now();
        self.reserve.release(self.budget - budget);
        self.budget = budget;
    }

    /// Its budget held over its wall-clock time so far, each budget for as
    /// long as it was set, in MiB-microseconds.
    pub(crate) fn held(&self) -> u64 {
        (self.held_until_now() >> 20).min(u128::from(u64::MAX)) as u64
    }

    fn held_until_now(&self) -> u128 {
        self.spent + u128::from(self.budget) * self.since.elapsed().as_micros()
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        self.reserve.release(self.budget);
        self.running.calls.fetch_sub(1, Ordering::Relaxed);
        self.running
            .memory
            .fetch_sub(self.memory, Ordering::Relaxed);
        self.pool.running.fetch_sub(self.memory, Ordering::Relaxed);
    }
}

impl wasmtime::ResourceLimiter for Held {
    /// Asked for an instance's first memory as well as each growth. An `Err`
    /// traps the growth, or fails the instantiation.
    fn memory_growing(
        &mut self,
        current: usize,
        desired: usize,
        maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        if maximum.is_some_and(|maximum| desired > maximum) {
            return Ok(false);
        }
        if desired as u64 > self.budget {
            return Err(wasmtime::Error::msg(format!(
                "growing to {desired} bytes of memory would pass this call's budget of {}",
                self.budget
            )));
        }
        let grown = (desired - current) as u64;
        self.pool.grow(grown).to_wasmtime_result()?;
        self.memory += grown;
        self.running.memory.fetch_add(grown, Ordering::Relaxed);
        Ok(true)
    }

    fn table_growing(
        &mut self,
        _current: usize,
        desired: usize,
        maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        Ok(maximum.is_none_or(|maximum| desired <= maximum))
    }
}

/// What a chain's invocations use together of the budget they share: the first
/// call's, or what a chain begun on another runtime had left.
#[derive(Debug)]
pub(crate) struct Chain {
    /// Microseconds.
    cpu: AtomicU64,
    read: AtomicU64,
    written: AtomicU64,
    /// Nanoseconds.
    used_cpu: AtomicU64,
    used_read: AtomicU64,
    used_written: AtomicU64,
    /// The most the account lets a call use.
    most: Option<Share>,
}

impl Chain {
    /// A chain sharing `budget`, held to `most`.
    pub(crate) fn new(budget: Share, most: Option<Share>) -> Self {
        let Share { cpu, read, written } = most.map_or(budget, |most| budget.under(most));
        Self {
            most,
            cpu: AtomicU64::new(cpu),
            read: AtomicU64::new(read),
            written: AtomicU64::new(written),
            used_cpu: AtomicU64::new(0),
            used_read: AtomicU64::new(0),
            used_written: AtomicU64::new(0),
        }
    }

    pub(crate) fn budget(&self) -> Share {
        Share {
            cpu: self.cpu.load(Ordering::Relaxed),
            read: self.read.load(Ordering::Relaxed),
            written: self.written.load(Ordering::Relaxed),
        }
    }

    /// Hold it to `to` from now on, `0` keeping each.
    pub(crate) fn lower(&self, to: Share) {
        for (held, to) in [
            (&self.cpu, to.cpu),
            (&self.read, to.read),
            (&self.written, to.written),
        ] {
            if to != 0 {
                held.fetch_min(to, Ordering::Relaxed);
            }
        }
    }

    /// What it used so far, the polls running now left out.
    pub(crate) fn used(&self) -> Share {
        Share {
            cpu: self.used_cpu.load(Ordering::Relaxed) / 1_000,
            read: self.used_read.load(Ordering::Relaxed),
            written: self.used_written.load(Ordering::Relaxed),
        }
    }

    /// The budget of `used` an invocation ran past: the account's when the
    /// chain spent all of that, its own when `own` says it spent it, and
    /// otherwise the chain's.
    pub(crate) fn overrun(&self, used: Used, spent: bool, own: (bool, u64)) -> Overrun {
        let of = |share: Share| match used {
            Used::Cpu => share.cpu,
            Used::Read => share.read,
            Used::Written => share.written,
        };
        let budget = of(self.budget());
        let (of, budget) = match own {
            _ if spent && self.most.is_some_and(|most| budget >= of(most)) => (Of::Account, budget),
            (true, own) => (Of::Tool, own),
            (false, _) => (Of::Chain, budget),
        };
        Overrun { used, budget, of }
    }

    pub(crate) fn left(&self) -> Share {
        let budget = self.budget();
        Share {
            cpu: self.cpu_left() / 1_000,
            read: budget
                .read
                .saturating_sub(self.used_read.load(Ordering::Relaxed)),
            written: budget
                .written
                .saturating_sub(self.used_written.load(Ordering::Relaxed)),
        }
    }

    /// Nanoseconds left, the polls running now left out.
    pub(crate) fn cpu_left(&self) -> u64 {
        self.budget()
            .cpu
            .saturating_mul(1_000)
            .saturating_sub(self.used_cpu.load(Ordering::Relaxed))
    }

    pub(crate) fn spend_cpu(&self, nanos: u64) {
        self.used_cpu.fetch_add(nanos, Ordering::Relaxed);
    }

    fn spend_rows(&self, read: u64, written: u64) {
        self.used_read.fetch_add(read, Ordering::Relaxed);
        self.used_written.fetch_add(written, Ordering::Relaxed);
    }

    /// Take off what a call on another runtime used of it.
    pub(crate) fn spend(&self, used: Share) {
        self.spend_cpu(used.cpu.saturating_mul(1_000));
        self.spend_rows(used.read, used.written);
    }
}

/// What one invocation used itself, the services it called left out, its
/// budgets of rows read and rows written, and what its chain shares.
#[derive(Debug)]
pub(crate) struct Own {
    used: Mutex<Meter>,
    read: AtomicU64,
    written: AtomicU64,
    pub(crate) chain: Arc<Chain>,
}

impl Own {
    pub(crate) fn new(read: u64, written: u64, chain: Arc<Chain>) -> Self {
        Self {
            used: Mutex::default(),
            read: AtomicU64::new(read),
            written: AtomicU64::new(written),
            chain,
        }
    }

    /// Its budgets of rows read and rows written.
    pub(crate) fn budget(&self) -> (u64, u64) {
        (
            self.read.load(Ordering::Relaxed),
            self.written.load(Ordering::Relaxed),
        )
    }

    /// Hold it to `read` and `written` from now on, `0` keeping each.
    pub(crate) fn lower(&self, read: u64, written: u64) {
        if read != 0 {
            self.read.fetch_min(read, Ordering::Relaxed);
        }
        if written != 0 {
            self.written.fetch_min(written, Ordering::Relaxed);
        }
    }

    pub(crate) fn add(&self, used: Meter) {
        *self.used.lock() += used;
        self.chain.spend_rows(used.read, used.written);
    }

    pub(crate) fn take(&self) -> Meter {
        std::mem::take(&mut *self.used.lock())
    }

    /// The budget of rows it or its chain is past.
    pub(crate) fn overrun(&self) -> Option<Overrun> {
        let used = *self.used.lock();
        let (read, written) = self.budget();
        let (chain, budget) = (self.chain.used(), self.chain.budget());
        [
            (Used::Read, used.read, read, chain.read, budget.read),
            (
                Used::Written,
                used.written,
                written,
                chain.written,
                budget.written,
            ),
        ]
        .into_iter()
        .find(|(_, own, most, chain, shared)| own > most || chain > shared)
        .map(|(used, own, most, chain, shared)| {
            self.chain.overrun(used, chain > shared, (own > most, most))
        })
    }

    /// Refused once its rows read or its rows written are used, or its chain's.
    pub(crate) fn left(&self) -> Result<()> {
        let used = *self.used.lock();
        let (read, written) = self.budget();
        let left = self.chain.left();
        for (what, own, most, chain) in [
            (Used::Read, used.read, read, left.read),
            (Used::Written, used.written, written, left.written),
        ] {
            if own >= most || chain == 0 {
                let overrun = self.chain.overrun(what, chain == 0, (own >= most, most));
                let explained = overrun.explanation();
                return Err(Refused(format!(
                    "another statement would have the call {} ({explained})",
                    overrun.to_string().replacen("ran", "run", 1)
                ))
                .into());
            }
        }
        Ok(())
    }
}
