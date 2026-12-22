use crate::{
    Denied, deny,
    env::Peers,
    host,
    record::logs,
    state::{
        caller::call::{Call, Session},
        store::Store,
    },
};
use anyhow::{Context, Result};
use axum::http::StatusCode;
use berm::{
    Caller, Callsite,
    bound::watchdog::Expired,
    database::{Database, Databases},
};
use berm_api::{
    Database as Migrations, Sequence,
    host::User,
    storage::{Grant, GrantRequest, Identity, Key},
};
use futures_util::future::BoxFuture;
use parking_lot::Mutex;
use std::{
    collections::HashMap,
    fs,
    hash::Hash,
    path::PathBuf,
    ptr,
    sync::{Arc, Weak},
};
use tempfile::NamedTempFile;
use tokio::{
    sync::{Mutex as AsyncMutex, RwLock},
    task, time,
};

pub(crate) mod call;
mod report;

tokio::task_local! {
    pub(crate) static ACCOUNT: Option<String>;
    pub(crate) static SCHEDULED: bool;
}

const CALLERS: &str = "callers";
const RETAINED: &str = "retained";
/// The fewest entries a [`Swept`] map sweeps at.
const SWEPT: usize = 64;

pub(crate) fn authenticated_account() -> Option<String> {
    ACCOUNT.try_with(Clone::clone).ok().flatten()
}

pub(crate) fn scheduled() -> bool {
    SCHEDULED.try_with(|scheduled| *scheduled).unwrap_or(false)
}

pub(crate) fn account(at: &Callsite) -> Option<String> {
    match &at.caller {
        Some(Caller::Account { id: account, .. } | Caller::App { account, .. }) => ACCOUNT
            .try_with(Clone::clone)
            .unwrap_or_else(|_| Some(account.to_string())),
        Some(Caller::Anonymous) => None,
        Some(Caller::Service(service)) => {
            let owner = host::split(service).0;
            if owner.is_empty() {
                ACCOUNT.try_with(Clone::clone).ok().flatten()
            } else {
                Some(owner.to_owned())
            }
        }
        None => None,
    }
}

/// The account whose data the caller storage `at` reaches is watched as:
/// `None` for an end user's, and when no account stands behind the call.
pub(crate) fn watched(at: &Callsite) -> Option<String> {
    match at.user {
        Some(_) => None,
        None => account(at).filter(|account| !account.is_empty()),
    }
}

type Invocation = (u64, u32);
type Allowance = dyn Fn(GrantRequest) -> BoxFuture<'static, Result<Option<Grant>>> + Send + Sync;

/// Entries that lapse on their own, swept out each time the map doubles.
struct Swept<K, V> {
    map: HashMap<K, V>,
    /// The size the next sweep runs at.
    at: usize,
}

impl<K, V> Default for Swept<K, V> {
    fn default() -> Self {
        Self {
            map: HashMap::new(),
            at: SWEPT,
        }
    }
}

impl<K: Eq + Hash, V> Swept<K, V> {
    /// The map, first swept of the entries `lapsed` names once it reached
    /// the size the last sweep set.
    fn swept(&mut self, lapsed: impl Fn(&V) -> bool) -> &mut HashMap<K, V> {
        if self.map.len() >= self.at {
            self.map.retain(|_, value| !lapsed(value));
            self.at = (self.map.len() * 2).max(SWEPT);
        }
        &mut self.map
    }
}

/// What one open instance of a caller database was last brought to here.
#[derive(Default)]
pub(super) struct Applied {
    database: Weak<Database>,
    pub(super) limit: Option<u64>,
    pub(super) migrations: Option<Vec<Sequence>>,
}

pub(crate) struct Storage {
    databases: Arc<Databases>,
    logs: Arc<logs::Pending>,
    now: berm::Now,
    allowance: Box<Allowance>,
    services: Mutex<Swept<String, Weak<RwLock<()>>>>,
    files: Mutex<Swept<Key, Weak<AsyncMutex<()>>>>,
    calls: Mutex<HashMap<Invocation, Arc<AsyncMutex<Call>>>>,
    /// By database name, read and set under the file's lock or the service's
    /// write lock.
    applied: Mutex<Swept<String, Applied>>,
    /// Where each storage id's caller files are, once looked up or moved.
    locations: Mutex<HashMap<String, &'static str>>,
    store: Store,
}

impl Storage {
    pub(crate) fn new(
        databases: Arc<Databases>,
        store: Store,
        logs: Arc<logs::Pending>,
        now: berm::Now,
        peers: Arc<impl Peers>,
    ) -> Self {
        Self {
            databases,
            logs,
            now,
            allowance: Box::new(move |request| {
                let peers = peers.clone();
                Box::pin(async move { peers.caller_allowance(&request).await })
            }),
            services: Mutex::default(),
            files: Mutex::default(),
            calls: Mutex::default(),
            applied: Mutex::default(),
            locations: Mutex::default(),
            store,
        }
    }

    fn service(&self, id: &str) -> Arc<RwLock<()>> {
        let mut services = self.services.lock();
        let entry = services
            .swept(|lock| lock.strong_count() == 0)
            .entry(id.to_owned())
            .or_default();
        let lock = entry.upgrade().unwrap_or_default();
        *entry = Arc::downgrade(&lock);
        lock
    }

    fn file(&self, key: &Key) -> Arc<AsyncMutex<()>> {
        let mut files = self.files.lock();
        let entry = files
            .swept(|lock| lock.strong_count() == 0)
            .entry(key.clone())
            .or_default();
        let lock = entry.upgrade().unwrap_or_default();
        *entry = Arc::downgrade(&lock);
        lock
    }

    /// `read` of what `database`, open as `name`, was last brought to here.
    pub(super) fn applied<T>(
        &self,
        name: &str,
        database: &Arc<Database>,
        read: impl FnOnce(&mut Applied) -> T,
    ) -> T {
        let mut applied = self.applied.lock();
        let entry = applied
            .swept(|applied| applied.database.strong_count() == 0)
            .entry(name.to_owned())
            .or_default();
        if !ptr::eq(entry.database.as_ptr(), Arc::as_ptr(database)) {
            *entry = Applied {
                database: Arc::downgrade(database),
                ..Applied::default()
            };
        }
        read(entry)
    }

    pub(crate) async fn enter(
        self: &Arc<Self>,
        at: &Callsite,
        id: Option<&str>,
        migrations: Migrations,
    ) -> Result<Session> {
        let id = id.context("caller storage has no service identity")?;
        validate(id)?;
        let key = account(at)
            .filter(|account| !account.is_empty())
            .map(|account| Key {
                storage_id: id.to_owned(),
                identity: Identity {
                    account,
                    user: at.user.as_ref().map(|user| User {
                        issuer: user.issuer.to_string(),
                        subject: user.subject.to_string(),
                    }),
                },
            });
        let deadline = time::Instant::from_std(at.deadline);
        let service = time::timeout_at(deadline, self.service(id).read_owned())
            .await
            .map_err(|_| Expired)?;
        let cached = self.locations.lock().get(id).copied();
        let location = match cached {
            Some(location) => location,
            None => {
                let (storage, id) = (self.clone(), id.to_owned());
                task::spawn_blocking(move || storage.location(&id)).await?
            }
        };
        anyhow::ensure!(location == CALLERS, "service caller storage was retired");
        let file = match &key {
            Some(key) => Some(
                time::timeout_at(deadline, self.file(key).lock_owned())
                    .await
                    .map_err(|_| Expired)?,
            ),
            None => None,
        };
        let invocation = (at.chain, at.span);
        let session = Session::new(
            self.clone(),
            invocation,
            key,
            migrations,
            (self.now)() as i64 / 1000,
            (service, file),
        );
        {
            let mut call = session.call.lock().await;
            if let Some(path) = call.name.as_ref().map(|name| self.databases.path(name))
                && task::spawn_blocking(move || path.exists()).await?
            {
                call.open(self, at, false).await?;
            }
        }
        Ok(session)
    }

    fn directory(&self, root: &str, id: &str) -> PathBuf {
        self.databases.root().join(root).join(id)
    }

    fn location(&self, storage_id: &str) -> &'static str {
        if let Some(location) = self.locations.lock().get(storage_id).copied() {
            return location;
        }
        let location = if self.directory(RETAINED, storage_id).exists() {
            RETAINED
        } else {
            CALLERS
        };
        let mut locations = self.locations.lock();
        let kept: &'static str = locations.entry(storage_id.to_owned()).or_insert(location);
        kept
    }

    fn located(&self, key: &Key) -> String {
        name(self.location(&key.storage_id), key)
    }

    pub(crate) async fn inventory(self: &Arc<Self>) -> Result<Vec<(String, String)>> {
        let files: Vec<(String, String)> = self
            .store
            .read(|conn| {
                conn.prepare_cached("SELECT name, id FROM caller_files")?
                    .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                    .collect()
            })
            .await?;
        let storage = self.clone();
        task::spawn_blocking(move || {
            files
                .iter()
                .map(|(name, id)| {
                    let (root, relative) =
                        name.split_once('/').context("invalid caller filename")?;
                    let (storage_id, _) = relative
                        .split_once('/')
                        .filter(|_| root == CALLERS)
                        .context("invalid caller filename")?;
                    let location = storage.location(storage_id);
                    Ok((format!("{location}/{relative}"), id.clone()))
                })
                .collect()
        })
        .await?
    }

    /// Rehearse `migrations` on every caller file the service `id` holds and,
    /// when `apply`, then apply them to each, as a deploy does. Nothing is
    /// applied when one fails to rehearse. The service's calls wait while it
    /// runs.
    pub(crate) async fn migrate(
        &self,
        id: &str,
        migrations: &Migrations,
        apply: bool,
    ) -> Result<()> {
        validate(id)?;
        let _service = self.service(id).write_owned().await;
        let (dir, id) = (self.directory(CALLERS, id), id.to_owned());
        let names: Vec<String> = task::spawn_blocking(move || -> Result<Vec<String>> {
            let Ok(entries) = fs::read_dir(&dir) else {
                return Ok(Vec::new());
            };
            let mut names = Vec::new();
            for entry in entries {
                let file = entry?.file_name();
                if let Some(digest) = file.to_str().and_then(|file| file.strip_suffix(".sqlite")) {
                    names.push(format!("{CALLERS}/{id}/{digest}"));
                }
            }
            Ok(names)
        })
        .await??;
        let sequences = vec![Sequence {
            kit: String::new(),
            migrations: migrations.migrations.clone(),
        }];
        for commit in [false, true].into_iter().filter(|commit| apply || !commit) {
            for name in &names {
                let database = self.databases.get(name)?;
                let migrated = match commit {
                    false => database.rehearse(sequences.clone()).await,
                    true => database.migrate(sequences.clone()).await,
                };
                drop(database);
                self.applied.lock().map.remove(name);
                let _ = self.databases.close(name);
                migrated
                    .context("a caller's storage cannot take this image's caller migrations")?;
            }
        }
        Ok(())
    }

    pub(crate) async fn retain(&self, id: &str) -> Result<()> {
        validate(id)?;
        let _service = self
            .service(id)
            .try_write_owned()
            .context("caller storage is in use")?;
        let from = self.directory(CALLERS, id);
        let to = self.directory(RETAINED, id);
        let (databases, under) = (self.databases.clone(), format!("{CALLERS}/{id}"));
        task::spawn_blocking(move || -> Result<()> {
            databases.close_under(&under)?;
            if from.exists() {
                fs::create_dir_all(to.parent().expect("retained directory"))?;
                fs::rename(from, to)?;
            } else if !to.exists() {
                fs::create_dir_all(to)?;
            }
            Ok(())
        })
        .await??;
        self.locations.lock().insert(id.to_owned(), RETAINED);
        Ok(())
    }

    pub(crate) async fn export(&self, id: &str) -> Result<NamedTempFile, Denied> {
        validate(id)?;
        let missing = || deny(StatusCode::NOT_FOUND, "No such caller storage");
        let key = self.key(id).await?.ok_or_else(missing)?;
        let _service = self.service(&key.storage_id).read_owned().await;
        let _file = self.file(&key).lock_owned().await;
        let caller_name = name("callers", &key);
        let name = self.located(&key);
        let Some((grant, _, _)) = self.file_state(&caller_name).await? else {
            return Err(missing());
        };
        if grant.id != id {
            return Err(missing());
        }
        let database = self.databases.path(&name);
        let Some(file) =
            task::spawn_blocking(move || database.exists().then(NamedTempFile::new).transpose())
                .await
                .map_err(anyhow::Error::from)?
                .map_err(anyhow::Error::from)?
        else {
            return Err(missing());
        };
        self.databases
            .get_with_limit(&name, Some(grant.bytes))?
            .export(file.path().to_owned())
            .await?;
        Ok(file)
    }

    pub(crate) async fn delete(&self, id: &str) -> Result<()> {
        validate(id)?;
        let Some(key) = self.key(id).await? else {
            return Ok(());
        };
        let _service = self.service(&key.storage_id).read_owned().await;
        let _file = self.file(&key).lock_owned().await;
        let name = name("callers", &key);
        if self
            .file_state(&name)
            .await?
            .is_some_and(|(grant, _, _)| grant.id == id)
        {
            self.databases.remove(&self.located(&key))?;
            self.store
                .run(move |conn| conn.execute("DELETE FROM caller_files WHERE name = ?1", [name]))
                .await?;
        }
        Ok(())
    }

    fn call(&self, at: &Callsite) -> Result<Arc<AsyncMutex<Call>>> {
        self.calls
            .lock()
            .get(&(at.chain, at.span))
            .cloned()
            .with_context(|| {
                if scheduled() {
                    "scheduled runs have no caller storage"
                } else {
                    "this service has no caller storage declaration"
                }
            })
    }
}

fn validate(id: &str) -> Result<()> {
    uuid::Uuid::parse_str(id).context("invalid caller storage identity")?;
    Ok(())
}

fn name(root: &str, key: &Key) -> String {
    format!("{root}/{}/{}", key.storage_id, key.identity.digest())
}
