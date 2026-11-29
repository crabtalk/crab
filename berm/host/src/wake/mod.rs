//! Time as a source of calls: `service_wakes` holds the one wake each service
//! arms through `berm.call.after` and one for each cron tool of its manifest,
//! and the timer calls each when it is due.

use crate::{
    Denied, deny,
    env::{Env, Peers},
    execution::Invoked,
    host::{self, Host, Inner},
    record::calls,
    state::caller::SCHEDULED,
};
use anyhow::{Error, Result, bail};
use axum::http::StatusCode;
use berm::{
    Callsite, Meter, Refused, Syscall,
    syscall::after,
    tape::{Recorder, Taping},
};
use berm_api::{
    Output,
    host::{CronJob, Kind, Link, Outcome, Reply, Source},
    schedule,
    workflow::{run::Failure, spend::Context},
};
use std::{sync::Weak, time::Duration};

pub(crate) mod table;

/// Milliseconds a claimed wake is held before the timer may take it again.
const LEASE: i64 = 5 * 60_000;
/// Milliseconds after a failed wake before it fires again.
const RETRY: i64 = 60_000;
/// Wakes claimed at once.
const CLAIM: i64 = 32;
/// Milliseconds a wake fired on a peer has to finish in.
const TIMEOUT: u64 = 60_000;

/// `berm.call.after`: hold the wake for the service arming it, once its target
/// is one of its own tools or a public tool of a deployed service in its
/// scope, metering the row it writes. A target on a peer is checked there when
/// the wake fires.
pub(crate) fn syscall<E: Env>(host: &Weak<Inner<E>>) -> Syscall {
    let host = host.clone();
    after::services(move |at: Callsite, wake: after::Wake| {
        let host = host::alive(&host);
        async move {
            let host = host?;
            if at
                .workflow
                .as_ref()
                .is_some_and(|context| context.owner == host::split(&at.service).0)
            {
                let failure = Failure::from(
                    &deny(
                        StatusCode::FORBIDDEN,
                        "workflow spend authorization does not cover deferred service calls",
                    )
                    .explained(Context::DEFERRED),
                );
                return Err(Error::from(Refused(failure.to_string())).context(failure));
            }
            if wake.service.contains('/') {
                bail!("a service wakes services in its own scope, by name");
            }
            let (scope, name) = host::split(&at.service);
            let service = if wake.service.is_empty() {
                name
            } else {
                &wake.service
            };
            let key = host::join(scope, service);
            let target = host.berm.get(&key);
            let own = service == name;
            let wakeable = match target {
                Some(target) => target
                    .manifest
                    .tools
                    .iter()
                    .any(|spec| spec.name == wake.tool && (own || spec.public)),
                None if host.routes.peer(&key).is_some() => true,
                None => bail!("no service named {service:?} is deployed"),
            };
            if !wakeable {
                bail!(
                    "{} has no tool named {:?} this service may wake",
                    service,
                    wake.tool
                );
            }
            let due =
                ((host.now)() as i64).saturating_add(i64::try_from(wake.delay).unwrap_or(i64::MAX));
            table::arm(
                &host.store,
                scope,
                name,
                service,
                &wake.tool,
                &wake.args,
                due,
            )
            .await?;
            at.meter(Meter {
                written: 1,
                ..Meter::default()
            });
            host.waking.notify_one();
            Ok(())
        }
    })
}

impl<E: Env> Host<E> {
    /// Fire due wakes until the process ends, sleeping until the next is due or
    /// one is armed.
    pub(crate) async fn wakes(&self) {
        loop {
            match self.due().await {
                Ok(due) => {
                    for wake in due {
                        let host = self.clone();
                        tokio::spawn(async move { host.fire(wake).await });
                    }
                }
                Err(e) => tracing::error!("claiming wakes failed: {e:#}"),
            }
            let wait = match table::next(&self.store).await {
                Ok(Some(due)) => Some((due - (self.now)() as i64).max(0)),
                Ok(None) => None,
                Err(e) => {
                    tracing::error!("reading wakes failed: {e:#}");
                    Some(RETRY)
                }
            };
            match wait {
                Some(wait) => tokio::select! {
                    _ = tokio::time::sleep(Duration::from_millis(wait as u64)) => {}
                    _ = self.waking.notified() => {}
                },
                None => self.waking.notified().await,
            }
        }
    }

    /// Claim up to [`CLAIM`] wakes due now.
    pub(crate) async fn due(&self) -> Result<Vec<table::Wake>> {
        let now = (self.now)() as i64;
        table::claim(&self.store, now, now + LEASE, CLAIM).await
    }

    /// Run `service`'s cron tool `tool` now, with no caller, as its schedule
    /// would, and answer it as [`Host::crons`] lists it once the run ended. Its
    /// next scheduled run is its expression's next firing after this one.
    pub async fn run_cron(&self, service: &str, tool: &str) -> Result<CronJob, Denied> {
        self.deployed(service)?;
        let (scope, name) = host::split(service);
        let paused = if self.holds.holds(scope) {
            Some("held")
        } else if self.stops.stopped(service) {
            Some("stopped")
        } else {
            None
        };
        if let Some(paused) = paused {
            return Err(
                deny(StatusCode::FORBIDDEN, format!("{service} is {paused}"))
                    .explained(Denied::PAUSED),
            );
        }
        let Some(_running) = self.running(service, tool) else {
            return Err(
                deny(StatusCode::CONFLICT, format!("{service}.{tool} is running"))
                    .explained(CronJob::RUNNING),
            );
        };
        let lease = (self.now)() as i64 + LEASE;
        let Some(wake) = table::take(&self.store, scope, name, tool, lease).await? else {
            return Err(deny(
                StatusCode::NOT_FOUND,
                format!("{service} has no cron tool named {tool:?}"),
            ));
        };
        self.wake(wake).await;
        self.crons(service)
            .await?
            .crons
            .into_iter()
            .find(|job| job.tool == tool)
            .ok_or_else(|| {
                deny(
                    StatusCode::NOT_FOUND,
                    format!("{service} has no cron tool named {tool:?}"),
                )
            })
    }

    /// Run `service`'s cron tool `tool` on `cron`, five fields in UTC, or on its
    /// default when `None`, and answer it as [`Host::crons`] lists it. A
    /// deploy of an image that still schedules the tool keeps `cron`.
    pub async fn set_cron(
        &self,
        service: &str,
        tool: &str,
        cron: Option<String>,
    ) -> Result<CronJob, Denied> {
        self.deployed(service)?;
        if let Some(cron) = &cron {
            schedule::parse(cron)
                .map_err(|error| deny(StatusCode::BAD_REQUEST, format!("{tool}: {error:#}")))?;
        }
        let (scope, name) = host::split(service);
        let missing = || {
            deny(
                StatusCode::NOT_FOUND,
                format!("{service} has no cron tool named {tool:?}"),
            )
        };
        if !table::set(&self.store, scope, name, tool, cron, (self.now)() as i64).await? {
            return Err(missing());
        }
        self.waking.notify_one();
        self.crons(service)
            .await?
            .crons
            .into_iter()
            .find(|job| job.tool == tool)
            .ok_or_else(missing)
    }

    /// `service`'s cron tool `tool` marked running until the answer is
    /// dropped; `None` while it is running already.
    fn running(&self, service: &str, tool: &str) -> Option<Running<E>> {
        let key = (service.to_owned(), tool.to_owned());
        self.firing.lock().insert(key.clone()).then(|| Running {
            host: self.clone(),
            key,
        })
    }

    /// [`Host::wake`] one wake, a cron tool's only while it is not running
    /// already: then it is put off by [`RETRY`].
    pub(crate) async fn fire(&self, wake: table::Wake) -> Option<Invoked> {
        if wake.slot.is_empty() {
            return self.wake(wake).await;
        }
        let service = host::join(&wake.scope, &wake.name);
        let Some(_running) = self.running(&service, &wake.slot) else {
            let due = (self.now)() as i64 + RETRY;
            if let Err(error) = table::defer(&self.store, &wake, due).await {
                tracing::error!(service = wake.name, %error, "putting off a running cron failed");
            }
            return None;
        };
        self.wake(wake).await
    }

    /// Call one wake's tool with no caller and commit what it did, here or on
    /// the peer its target runs on. A wake that fails fires again after
    /// [`RETRY`]. Answers how the call ended when it ran here.
    async fn wake(&self, wake: table::Wake) -> Option<Invoked> {
        let mut ran = None;
        let mut deferred = false;
        let fired = async {
            let key = host::join(&wake.scope, &wake.service);
            let from = host::join(&wake.scope, &wake.name);
            let Some(target) = self.berm.get(&key) else {
                let Some(peer) = self.routes.peer(&key) else {
                    bail!("no service named {:?} is deployed", wake.service);
                };
                let link = Link {
                    account: None,
                    scheduled: true,
                    retained_until: None,
                    replay: None,
                    accepted: None,
                    run: None,
                    workflow: None,
                    operation: None,
                    caller: None,
                    key: None,
                    from,
                    user: None,
                    client: None,
                    client_ip: None,
                    depth: 1,
                    query: false,
                    timeout: TIMEOUT,
                    stack: vec![key.clone()],
                };
                let Reply { result, .. } = self
                    .peers
                    .link(
                        &peer,
                        &key,
                        &wake.tool,
                        wake.args.clone().into_bytes(),
                        link,
                    )
                    .await?;
                if let Output::Failed(failure) = result {
                    bail!("{}: {failure}", wake.tool);
                }
                return Ok(());
            };
            let _slot = self.gate.acquire().await?;
            if self.stopped(&key) || self.stopped(&from) || self.holds.holds(&wake.scope) {
                deferred = true;
                return Ok(());
            }
            if self.pools.pool(&wake.scope).full() {
                bail!("{} holds as much memory as it may", wake.scope);
            }
            let started = self.calls.start();
            let recorder = Recorder::default();
            let invoked = SCHEDULED
                .scope(
                    true,
                    self.invoke(
                        &target,
                        started.id,
                        None,
                        None,
                        None,
                        Default::default(),
                        &wake.tool,
                        wake.args.clone().into_bytes(),
                        Taping::Record(recorder.clone()),
                        true,
                    ),
                )
                .await;
            let outcome = match &invoked {
                Ok(invoked) => Outcome::of(&invoked.result, invoked.denied),
                Err(_) => Outcome::Failed,
            };
            self.usage.record(
                &target.name,
                Kind::Tool,
                &wake.tool,
                Source::Service,
                &from,
                outcome,
            );
            self.calls.record(
                &target.name,
                started,
                &wake.tool,
                Source::Service,
                &from,
                outcome,
                invoked.as_ref().ok(),
                (outcome == Outcome::Failed).then(|| {
                    calls::ran_with(
                        &wake.tool,
                        wake.args.clone().into_bytes(),
                        None,
                        None,
                        &target.digest,
                    )
                }),
                (outcome == Outcome::Failed)
                    .then(|| recorder.tape())
                    .as_ref(),
            );
            let invoked = invoked?;
            let failed = match &invoked.result {
                Output::Failed(failure) => Some(failure.clone()),
                Output::Done(_) => None,
            };
            ran = Some(invoked);
            if let Some(failure) = failed {
                bail!("{}: {failure}", wake.tool);
            }
            Result::<()>::Ok(())
        };
        let result = fired.await;
        if deferred {
            if let Err(error) = table::defer(&self.store, &wake, (self.now)() as i64).await {
                tracing::error!(service = wake.name, %error, "deferring a stopped wake failed");
            }
            return None;
        }
        let failed = match result {
            Ok(()) => false,
            Err(e) => {
                tracing::warn!(
                    service = wake.name,
                    service = wake.service,
                    "wake failed: {e:#}"
                );
                true
            }
        };
        let now = (self.now)() as i64;
        if let Err(e) = table::settle(&self.store, &wake, failed, now, now + RETRY).await {
            tracing::error!(service = wake.name, "settling a wake failed: {e:#}");
        }
        self.waking.notify_one();
        ran
    }
}

/// A cron tool marked running in [`Inner::firing`], until dropped.
struct Running<E: Env> {
    host: Host<E>,
    key: (String, String),
}

impl<E: Env> Drop for Running<E> {
    fn drop(&mut self) {
        self.host.firing.lock().remove(&self.key);
    }
}
