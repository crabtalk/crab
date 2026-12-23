//! The scopes and services this host holds, as its daemon last set them: a held
//! service, or one in a held scope, fires no wakes and, unless only its wakes
//! are held, takes no calls from services.

use crate::state::store::Store;
use anyhow::Result;
use berm_api::host;
use parking_lot::RwLock;
use rusqlite::params;
use std::collections::BTreeMap;

pub(crate) struct Holds {
    store: Store,
    /// Each held scope or service, and whether calls to it are held too.
    held: RwLock<BTreeMap<String, bool>>,
}

impl Holds {
    /// The scopes and services `store` holds from the last time they were set.
    pub(crate) async fn open(store: Store) -> Result<Self> {
        let held = store
            .read(|conn| {
                let mut statement = conn.prepare("SELECT scope, calls FROM held_scopes")?;
                let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
                rows.collect::<rusqlite::Result<BTreeMap<String, bool>>>()
            })
            .await?;
        Ok(Self {
            store,
            held: RwLock::new(held),
        })
    }

    /// Whether calls to `service` are held, alone or with its scope.
    pub(crate) fn holds(&self, service: &str) -> bool {
        let held = self.held.read();
        [service, host::split(service).0]
            .into_iter()
            .any(|scope| held.get(scope).is_some_and(|calls| *calls))
    }

    /// Whether `service`'s wakes are held, alone or with its scope.
    pub(crate) fn holds_wakes(&self, service: &str) -> bool {
        let held = self.held.read();
        held.contains_key(service) || held.contains_key(host::split(service).0)
    }

    /// Every held scope and service.
    pub(crate) fn list(&self) -> Vec<String> {
        self.held.read().keys().cloned().collect()
    }

    /// Hold `scopes`, each a scope or a service and whether calls to it are
    /// held too, in place of what was held.
    pub(crate) async fn replace(&self, scopes: BTreeMap<String, bool>) -> Result<()> {
        let rows = scopes.clone();
        self.store
            .run(move |conn| {
                let tx = conn.transaction()?;
                tx.execute("DELETE FROM held_scopes", [])?;
                for (scope, calls) in &rows {
                    tx.execute(
                        "INSERT INTO held_scopes (scope, calls) VALUES (?1, ?2)",
                        params![scope, calls],
                    )?;
                }
                tx.commit()
            })
            .await?;
        *self.held.write() = scopes;
        Ok(())
    }
}
