//! How a host is sized.

use berm::{Budget, Calls, database::wal::CommitHook};
use serde::Deserialize;
use std::{path::PathBuf, time::Duration};

/// A missing field takes its default.
#[derive(Debug, Clone, Deserialize)]
pub struct Config {
    /// Guests live at once across every service, nested calls included.
    #[serde(default = "instances")]
    pub instances: u32,
    /// The largest linear memory one guest may grow to, in bytes.
    #[serde(default = "memory")]
    pub memory: usize,
    /// Bytes the invocations running at once may reserve between them, each
    /// its tool's budget of memory; `0` is no limit.
    #[serde(default)]
    pub reserved: u64,
    /// The most CPU time one invocation may spend, the calls it makes included, as a
    /// duration like `"50ms"`.
    #[serde(default = "cpu", with = "humantime_serde")]
    pub cpu: Duration,
    /// The most rows one invocation may read.
    #[serde(default = "read")]
    pub read: u64,
    /// The most rows one invocation may write.
    #[serde(default = "written")]
    pub written: u64,
    /// What one invocation of a tool with no declared budget is held
    /// to: `cpu` in microseconds, `read`, `written`, and `memory` in bytes.
    #[serde(default = "budget")]
    pub budget: Budget,
    /// How long a chain of calls runs before it is stopped, as a duration like
    /// `"60s"`.
    #[serde(default = "deadline", with = "humantime_serde")]
    pub deadline: Duration,
    /// How deep a chain of services calling services may go.
    #[serde(default = "depth")]
    pub depth: u32,
    /// Bytes of memory a scope's services may hold at once, their images and
    /// their invocations running, until its daemon limits it; omitted is no
    /// limit.
    #[serde(default)]
    pub held: Option<u64>,
    /// Disk compilation cache; omitted uses `cache` beside the host state file.
    #[serde(default)]
    pub cache_dir: Option<PathBuf>,
    /// Accounted bytes of cached executable images; `0` disables retention.
    #[serde(default = "code_cache")]
    pub code_cache: u64,
    /// Idle time before executable code expires.
    #[serde(default = "code_idle", with = "humantime_serde")]
    pub code_idle: Duration,
    /// Where the databases of the services that keep one live.
    #[serde(default = "databases")]
    pub databases: PathBuf,
    /// Optional WAL capture callback for the service writers.
    #[serde(skip)]
    pub commit_hook: Option<CommitHook>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            instances: instances(),
            memory: memory(),
            reserved: 0,
            cpu: cpu(),
            read: read(),
            written: written(),
            budget: budget(),
            deadline: deadline(),
            depth: depth(),
            held: None,
            cache_dir: None,
            code_cache: code_cache(),
            code_idle: code_idle(),
            databases: databases(),
            commit_hook: None,
        }
    }
}

fn instances() -> u32 {
    berm::Config::default().instances
}

fn memory() -> usize {
    berm::Config::default().memory
}

fn deadline() -> Duration {
    berm::Config::default().deadline
}

fn cpu() -> Duration {
    berm::Config::default().cpu
}

fn read() -> u64 {
    berm::Config::default().read
}

fn written() -> u64 {
    berm::Config::default().written
}

fn budget() -> Budget {
    berm::Config::default().budget
}

fn depth() -> u32 {
    Calls::DEFAULT_DEPTH
}

fn databases() -> PathBuf {
    PathBuf::from("databases")
}

fn code_cache() -> u64 {
    berm::Config::default().code_cache
}
fn code_idle() -> Duration {
    berm::Config::default().code_idle
}
