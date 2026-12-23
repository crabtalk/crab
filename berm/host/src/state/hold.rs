//! The scopes and services this host holds, as its daemon last set them: a held
//! service, or one in a held scope, fires no wakes and takes no calls from
//! services.

use crate::state::store::Store;
use anyhow::Result;
use berm_api::host;
use parking_lot::RwLock;
use rusqlite::params;
use std::collections::BTreeSet;

pub(crate) struct Holds {
    store: Store,
    held: RwLock<BTreeSet<String>>,
}

impl Holds {
    /// The scopes and services `store` holds from the last time they were set.
    pub(crate) async fn open(store: Store) -> Result<Self> {
        let held = store
            .read(|conn| {
                let mut statement = conn.prepare("SELECT scope FROM held_scopes")?;
                let rows = statement.query_map([], |row| row.get(0))?;
                rows.collect::<rusqlite::Result<BTreeSet<String>>>()
            })
            .await?;
        Ok(Self {
            store,
            held: RwLock::new(held),
        })
    }

    /// Whether `service` is held, alone or with its scope.
    pub(crate) fn holds(&self, service: &str) -> bool {
        let held = self.held.read();
        held.contains(service) || held.contains(host::split(service).0)
    }

    /// Every held scope and service.
    pub(crate) fn list(&self) -> Vec<String> {
        self.held.read().iter().cloned().collect()
    }

    /// Hold `scopes`, each a scope or a service, in place of what was held.
    pub(crate) async fn replace(&self, scopes: BTreeSet<String>) -> Result<()> {
        let rows: Vec<String> = scopes.iter().cloned().collect();
        self.store
            .run(move |conn| {
                let tx = conn.transaction()?;
                tx.execute("DELETE FROM held_scopes", [])?;
                for scope in &rows {
                    tx.execute(
                        "INSERT INTO held_scopes (scope) VALUES (?1)",
                        params![scope],
                    )?;
                }
                tx.commit()
            })
            .await?;
        *self.held.write() = scopes;
        Ok(())
    }
}
