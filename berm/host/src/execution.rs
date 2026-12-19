//! Running a tool as the first link of a chain.

use crate::{Denied, InRunLogs, env::Env, host::Host};
use anyhow::{Context, Result};
use berm::{
    ByTool, Client, Ended, Meter, Meters, Outcome, Service, User, bound::cpu::Overrun, chain,
    tape::Taping,
};
use berm_api::{Output, host::NestedCall};
use std::sync::Arc;

impl<E: Env> Host<E> {
    /// Direct execution bypasses outside-call admission and retains runtime errors.
    /// The embedder supplies and verifies the caller identity.
    pub async fn execute(
        &self,
        service: &str,
        tool: &str,
        args: Vec<u8>,
        caller: Option<berm::Caller>,
        user: Option<User>,
        client: Client,
    ) -> Result<Invoked> {
        let deployed = self
            .get(service)
            .with_context(|| format!("no service named {service:?} is deployed"))?;
        self.invoke(
            &deployed,
            self.calls.start().id,
            caller,
            None,
            user,
            client,
            tool,
            args,
            Taping::Off,
            true,
        )
        .await
    }

    /// Run `tool` on `service` as the first link of a chain, as call `call`,
    /// and commit what it wrote. A writing call into a service with a database
    /// commits that database when it returns. What the chain emits is kept
    /// beside `call` whatever it returns. `run` is whether it counts a run.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn invoke(
        &self,
        deployed: &Service,
        call: u64,
        caller: Option<berm::Caller>,
        key: Option<&str>,
        user: Option<User>,
        client: Client,
        tool: &str,
        args: Vec<u8>,
        taping: Taping,
        run: bool,
    ) -> Result<Invoked> {
        let meters = Arc::new(Meters::default());
        let nesting = self.calls.nesting(call);
        let outcome = deployed
            .call_as(
                caller,
                key.map(Into::into),
                user,
                client,
                tool,
                args,
                meters.clone(),
                chain::Id::recorded(call),
                taping,
                run,
            )
            .await;
        let nested = nesting.take();
        let meters = meters.take();
        let own = meters
            .iter()
            .filter(|((service, _), _)| *service == deployed.name)
            .fold(Meter::default(), |mut own, (_, used)| {
                own += *used;
                own
            });
        let meter = self.metered(&meters);
        let ended = match outcome {
            Ok(outcome) => self.commit_outcome(outcome).await,
            Err(error) => Err(error),
        };
        let outcome = ended.map_err(|error| {
            if !(Denied::internal(&error) || error.is::<Overrun>()) {
                return error;
            }
            self.logs.failed(&deployed.name, call, &error);
            error.context(InRunLogs)
        })?;
        Ok(Invoked {
            result: outcome.result,
            denied: outcome.denied,
            meter,
            own,
            nested,
        })
    }

    pub(crate) async fn commit_outcome(&self, outcome: Outcome) -> Result<Ended> {
        if matches!(outcome.result, Output::Done(_)) {
            self.commits.commit(outcome.changes, None).await?;
        }
        Ok(Ended {
            result: outcome.result,
            denied: outcome.denied,
        })
    }

    /// Count a chain's `meters` against the tools of the services this host
    /// runs, and answer their sum over every service the chain reached.
    pub(crate) fn metered(&self, meters: &ByTool) -> Meter {
        let mut total = Meter::default();
        for ((service, tool), used) in meters {
            if self.berm.get(service).is_some() {
                self.meters.record(service, tool, *used);
            }
            total += *used;
        }
        total
    }
}

/// How a call ended.
pub struct Invoked {
    pub result: Output,
    /// The tool refused the call; `result` is then [`Output::Failed`].
    pub denied: bool,
    /// What the chain used, over every service it reached.
    pub meter: Meter,
    /// This service's usage across its invocations in the chain.
    pub own: Meter,
    /// The calls the run made past its first, on this host.
    pub nested: Arc<[NestedCall]>,
}
