//! The memory each scope's services may hold at once, as one [`Pool`] a scope.
//! A service draws from its own scope's pool, whichever chain called it.

use berm::Pool;
use parking_lot::{Mutex, RwLock};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

pub(crate) struct Pools {
    /// The limit of a scope none was set for, in bytes; `None` is no limit.
    default: Option<u64>,
    set: RwLock<HashMap<String, u64>>,
    /// Each scope's pool, made the first time it is asked for and kept.
    pools: Mutex<HashMap<String, Arc<Pool>>>,
    sharing: Mutex<Sharing>,
}

/// The scopes held together to one limit, beside their own.
#[derive(Default)]
struct Sharing {
    scopes: HashSet<String>,
    pool: Arc<Pool>,
}

impl Pools {
    pub(crate) fn new(default: Option<u64>) -> Self {
        Self {
            default,
            set: RwLock::default(),
            pools: Mutex::default(),
            sharing: Mutex::default(),
        }
    }

    /// Limit each of `limits`, and every other scope at the default.
    pub(crate) fn replace(&self, limits: HashMap<String, u64>) {
        *self.set.write() = limits;
        for (scope, pool) in self.pools.lock().iter() {
            pool.limit(self.limit(scope));
        }
    }

    /// Hold `scopes` together to `bytes`, beside each one's own limit, in
    /// place of the scopes held so before.
    pub(crate) fn share(&self, scopes: HashSet<String>, bytes: u64) {
        let pools = self.pools.lock();
        let mut sharing = self.sharing.lock();
        let members: Vec<_> = pools
            .iter()
            .filter(|(scope, _)| scopes.contains(*scope))
            .map(|(_, pool)| pool.clone())
            .collect();
        sharing.scopes = scopes;
        sharing.pool.limit(bytes);
        sharing.pool.share(&members);
    }

    /// `scope`'s pool.
    pub(crate) fn pool(&self, scope: &str) -> Arc<Pool> {
        let mut pools = self.pools.lock();
        if let Some(pool) = pools.get(scope) {
            return pool.clone();
        }
        let pool = Arc::new(Pool::default());
        pool.limit(self.limit(scope));
        pools.insert(scope.to_owned(), pool.clone());
        let sharing = self.sharing.lock();
        if sharing.scopes.contains(scope) {
            sharing.pool.join(&pool);
        }
        pool
    }

    fn limit(&self, scope: &str) -> u64 {
        self.set
            .read()
            .get(scope)
            .copied()
            .or(self.default)
            .unwrap_or(0)
    }
}
