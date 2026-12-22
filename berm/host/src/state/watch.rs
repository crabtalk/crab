//! The data event subscriptions read, as the daemon last set it, and which of
//! it was saved since the daemon was told.

use crate::{
    env::{Env, Peers},
    host::Host,
    state::{caller, store::Store},
};
use anyhow::Result;
use berm::Callsite;
use berm_api::host::Watch;
use parking_lot::{Mutex, RwLock};
use rusqlite::{Connection, params};
use std::{collections::BTreeSet, sync::Arc, time::Duration};
use tokio::{sync::Notify, time};

/// The most watches the daemon is told of at once.
const BATCH: i64 = 1000;
/// How long saves gather after the daemon was told of some.
const GATHER: Duration = Duration::from_millis(100);
/// How long until the daemon is told again after telling it failed.
const RETRY: Duration = Duration::from_secs(5);

/// The data the invocations of one chain on this host read.
pub(crate) type Reads = Arc<Mutex<BTreeSet<Watch>>>;

tokio::task_local! {
    pub(crate) static READS: Reads;
}

/// Note that `at` reads its service's data, shared by every caller.
pub(crate) fn read_shared(at: &Callsite) {
    note(at, || Some(None));
}

/// Note that `at` reads its caller's storage.
pub(crate) fn read_own(at: &Callsite) {
    note(at, || caller::watched(at).map(Some));
}

fn note(at: &Callsite, whose: impl FnOnce() -> Option<Option<String>>) {
    let _ = READS.try_with(|reads| {
        if let Some(whose) = whose() {
            reads.lock().insert(Watch {
                service: at.service.to_string(),
                whose,
            });
        }
    });
}

#[derive(Clone)]
pub(crate) struct Watches {
    store: Store,
    watched: Arc<RwLock<BTreeSet<Watch>>>,
    saved: Arc<Notify>,
}

impl Watches {
    pub(crate) async fn open(store: Store) -> Result<Self> {
        let watched = store
            .read(|conn| {
                let mut statement = conn.prepare("SELECT service, whose FROM service_watches")?;
                let rows = statement.query_map([], row)?;
                rows.collect::<rusqlite::Result<BTreeSet<_>>>()
            })
            .await?;
        Ok(Self {
            store,
            watched: Arc::new(RwLock::new(watched)),
            saved: Arc::default(),
        })
    }

    /// Watch `watches` in place of what was watched. One not watched before
    /// counts as saved: what it held until now went unseen.
    async fn replace(&self, watches: BTreeSet<Watch>) -> Result<()> {
        if *self.watched.read() == watches {
            return Ok(());
        }
        // Set before its rows, so that a save committed after a row is written
        // finds it watched.
        *self.watched.write() = watches.clone();
        self.store
            .run(move |conn| {
                let tx = conn.transaction()?;
                let before: BTreeSet<Watch> = {
                    let mut statement = tx.prepare("SELECT service, whose FROM service_watches")?;
                    let rows = statement.query_map([], row)?;
                    rows.collect::<rusqlite::Result<_>>()?
                };
                for watch in before.difference(&watches) {
                    tx.prepare_cached(
                        "DELETE FROM service_watches WHERE service = ?1 AND whose = ?2",
                    )?
                    .execute(params![watch.service, whose(watch)])?;
                }
                for watch in watches.difference(&before) {
                    tx.prepare_cached(
                        "INSERT INTO service_watches (service, whose, saves) VALUES (?1, ?2, 1)",
                    )?
                    .execute(params![watch.service, whose(watch)])?;
                }
                tx.commit()
            })
            .await?;
        self.saved.notify_one();
        Ok(())
    }

    /// Those of `saves` that are watched.
    pub(crate) fn of(&self, saves: impl IntoIterator<Item = Watch>) -> Vec<Watch> {
        let watched = self.watched.read();
        if watched.is_empty() {
            return Vec::new();
        }
        saves
            .into_iter()
            .filter(|save| watched.contains(save))
            .collect()
    }

    /// Count a save of each of `watches`.
    pub(crate) async fn count(&self, watches: &[Watch]) -> Result<()> {
        if watches.is_empty() {
            return Ok(());
        }
        let watches = watches.to_vec();
        self.store.run(move |conn| count(conn, &watches)).await
    }

    /// Count a save of all of `service`'s watched data, which another version
    /// of it may read differently, and have the daemon told.
    pub(crate) async fn deployed(&self, service: &str) -> Result<()> {
        let service = service.to_owned();
        self.store
            .run(move |conn| {
                conn.execute(
                    "UPDATE service_watches SET saves = saves + 1 WHERE service = ?1",
                    [service],
                )
            })
            .await?;
        self.tell();
        Ok(())
    }

    /// Have the daemon told of what was counted.
    pub(crate) fn tell(&self) {
        self.saved.notify_one();
    }

    async fn saved(&self) -> Result<Vec<(Watch, i64)>> {
        self.store
            .read(|conn| {
                conn.prepare_cached(
                    "SELECT service, whose, saves FROM service_watches WHERE saves > 0 LIMIT ?1",
                )?
                .query_map([BATCH], |found| Ok((row(found)?, found.get(2)?)))?
                .collect()
            })
            .await
    }

    /// Drop the counts of `told`, but for what was saved again since.
    async fn confirm(&self, told: Vec<(Watch, i64)>) -> Result<()> {
        self.store
            .run(move |conn| {
                let tx = conn.transaction()?;
                for (watch, saves) in &told {
                    tx.prepare_cached(
                        "UPDATE service_watches SET saves = 0
                          WHERE service = ?1 AND whose = ?2 AND saves = ?3",
                    )?
                    .execute(params![watch.service, whose(watch), saves])?;
                }
                tx.commit()
            })
            .await
    }
}

/// Count a save of each of `watches` on `conn`.
pub(crate) fn count(conn: &Connection, watches: &[Watch]) -> rusqlite::Result<()> {
    for watch in watches {
        conn.prepare_cached(
            "UPDATE service_watches SET saves = saves + 1 WHERE service = ?1 AND whose = ?2",
        )?
        .execute(params![watch.service, whose(watch)])?;
    }
    Ok(())
}

fn whose(watch: &Watch) -> &str {
    watch.whose.as_deref().unwrap_or_default()
}

fn row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Watch> {
    Ok(Watch {
        service: row.get(0)?,
        whose: Some(row.get::<_, String>(1)?).filter(|whose| !whose.is_empty()),
    })
}

impl<E: Env> Host<E> {
    /// Tell [`Peers::saved`] of each save to `watches`' data from now on, in
    /// place of what was watched. It is told of each newly watched one once,
    /// saved or not.
    pub async fn watch(&self, watches: BTreeSet<Watch>) -> Result<()> {
        self.commits.watches.replace(watches).await
    }

    /// Tell the daemon of saves until the process ends.
    pub(crate) async fn tell_saves(&self) {
        loop {
            match self.tell_saved().await {
                Ok(told) if told.is_empty() => self.commits.watches.saved.notified().await,
                Ok(_) => time::sleep(GATHER).await,
                Err(error) => {
                    tracing::warn!("telling of saved data failed: {error:#}");
                    time::sleep(RETRY).await;
                }
            }
        }
    }

    /// Tell the daemon of what was saved since it was last told, and answer it.
    pub(crate) async fn tell_saved(&self) -> Result<Vec<Watch>> {
        let saved = self.commits.watches.saved().await?;
        let told: Vec<Watch> = saved.iter().map(|(watch, _)| watch.clone()).collect();
        if !told.is_empty() {
            self.peers.saved(&told).await?;
            self.commits.watches.confirm(saved).await?;
        }
        Ok(told)
    }
}
