//! Deploying a set of services together.

use crate::{
    Denied, deny,
    env::Env,
    host::{self, Host, Installed},
    state::service,
};
use axum::http::StatusCode;
use berm_api::{
    Manifest,
    host::{Breaking, Deploy, Plan, SetFailed, SetRefused},
};
use std::collections::BTreeMap;

/// A member of a set that passed its check.
struct Member {
    service: String,
    deploy: Deploy,
    /// The image and manifest it runs, from [`Host::prepare`].
    prepared: (Vec<u8>, Manifest),
}

/// A set checked member by member as [`Host::check`] checks each.
struct Checks {
    /// Those that passed, by name.
    passed: BTreeMap<String, Member>,
    plan: Plan,
    /// Those refused, as each one's service and its refusal, in set order.
    refused: Vec<(String, Denied)>,
}

impl Checks {
    /// The names of those that passed and break what a caller used, unforced,
    /// with the refusal those breaks carry.
    fn breaking(&self) -> Vec<(String, String)> {
        self.plan
            .breaks
            .iter()
            .filter(|(name, breaks)| !breaks.is_empty() && !self.passed[*name].deploy.force)
            .map(|(name, breaks)| (name.clone(), Breaking(breaks).to_string()))
            .collect()
    }
}

impl<E: Env> Host<E> {
    /// Deploy `members`, services of one scope, together. Each is checked as
    /// [`Host::check`] checks it, and one refused refuses the set, naming each
    /// one's reasons. Then each switches in name order; a failure puts those switched before
    /// it back on what they ran, removing one that ran nothing. Migrations
    /// they applied stay applied.
    pub async fn deploy_set(
        &self,
        members: Vec<(String, Deploy)>,
    ) -> Result<Vec<(String, Installed)>, Denied> {
        let checks = self.check_set(members).await?;
        let mut status = StatusCode::CONFLICT;
        let mut explain = None;
        let mut refused = BTreeMap::new();
        for (service, denied) in checks.refused.iter() {
            status = denied.status;
            explain = denied.explain.or(explain);
            refused.insert(host::split(service).1.to_owned(), denied.message.clone());
        }
        if refused.is_empty() {
            refused.extend(checks.breaking());
            if refused.is_empty() {
                return self.install_set(checks).await;
            }
        }
        Err(Denied {
            explain,
            ..deny(status, SetRefused(&refused).to_string())
        })
    }

    /// Switch those `checks` passed in its plan's order, putting those
    /// switched back when one fails.
    async fn install_set(&self, checks: Checks) -> Result<Vec<(String, Installed)>, Denied> {
        let Checks {
            mut passed, plan, ..
        } = checks;
        let mut switched: Vec<(String, Option<Deploy>)> = Vec::new();
        let mut installed = Vec::new();
        for name in &plan.order {
            let Member {
                service,
                deploy,
                prepared,
            } = passed.remove(name).ok_or_else(|| {
                deny(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "a planned service is not in the set",
                )
            })?;
            let scope = host::split(&service).0;
            let before = service::row(&self.store, scope, name)
                .await?
                .map(|row| Deploy {
                    storage_id: None,
                    reference: row.reference,
                    digest: row.digest,
                    force: true,
                    size: row.size,
                    stopped: self.stops.stopped(&service),
                    check_secrets: false,
                    project: row.project,
                    exempt: Vec::new(),
                    vars: row.vars,
                    text: row.text,
                    schedules: row.schedules,
                    rollback: true,
                });
            match self.install(&service, deploy, None, prepared).await {
                Ok(one) => {
                    installed.push((service.clone(), one));
                    switched.push((service, before));
                }
                Err(denied) => {
                    for (service, before) in switched.into_iter().rev() {
                        let restored = match before {
                            Some(before) => self.deploy(&service, before, None).await.map(drop),
                            None => self.remove(&service).await.map(drop).map_err(|e| {
                                deny(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}"))
                            }),
                        };
                        if let Err(e) = restored {
                            tracing::error!(service, error = %e, "a set's service was not put back");
                        }
                    }
                    return Err(Denied {
                        message: SetFailed {
                            name,
                            reason: &denied.message,
                        }
                        .to_string(),
                        ..denied
                    });
                }
            }
        }
        Ok(installed)
    }

    /// Check a set together and keep each successful switch independently.
    pub async fn deploy_partial(
        &self,
        members: Vec<(String, Deploy)>,
    ) -> Result<Vec<(String, Result<Installed, Denied>)>, Denied> {
        let mut checks = self.check_set(members).await?;
        let mut results = std::mem::take(&mut checks.refused)
            .into_iter()
            .map(|(service, denied)| (service, Err(denied)))
            .collect::<Vec<_>>();
        for (name, reason) in checks.breaking() {
            let member = checks.passed.remove(&name).expect("a checked service");
            results.push((member.service, Err(deny(StatusCode::CONFLICT, reason))));
        }
        for name in &checks.plan.order {
            let Some(Member {
                service,
                deploy,
                prepared,
            }) = checks.passed.remove(name)
            else {
                continue;
            };
            let result = self.install(&service, deploy, None, prepared).await;
            results.push((service, result));
        }
        Ok(results)
    }

    /// Check each of `members`, services of one scope, as [`Host::check`]
    /// does, keeping the image and manifest of each that passes.
    async fn check_set(&self, members: Vec<(String, Deploy)>) -> Result<Checks, Denied> {
        if let Some((first, _)) = members.first()
            && members
                .iter()
                .any(|(service, _)| host::split(service).0 != host::split(first).0)
        {
            return Err(deny(
                StatusCode::BAD_REQUEST,
                "a set's services are of one scope",
            ));
        }
        let mut checked = BTreeMap::new();
        let mut passed = BTreeMap::new();
        let mut refused = Vec::new();
        for (service, deploy) in members {
            let check = match self.prepare(&service, &deploy).await {
                Ok(prepared) => self
                    .rehearse(&service, &deploy, false, &prepared.1)
                    .await
                    .map(|check| (check, prepared)),
                Err(denied) => Err(denied),
            };
            match check {
                Ok((check, prepared)) => {
                    let name = host::split(&service).1.to_owned();
                    checked.insert(name.clone(), check);
                    passed.insert(
                        name,
                        Member {
                            service,
                            deploy,
                            prepared,
                        },
                    );
                }
                Err(denied) => refused.push((service, denied)),
            }
        }
        Ok(Checks {
            passed,
            plan: Plan::new(&checked),
            refused,
        })
    }
}
