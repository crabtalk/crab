//! Whether a newer `crab` is released, asked beside a command and never
//! waited for.

use crate::{cmd::update, node};
use berm::clock;
use self_update::{cargo_crate_version, version};
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    path::PathBuf,
    sync::mpsc::{self, Receiver},
    thread,
    time::Duration,
};

/// The environment variable that turns the check off.
pub const OFF: &str = "CRAB_NO_UPDATE_CHECK";

/// The file the last answer is kept in, under the cache directory.
pub const FILE: &str = "release.json";

/// How long an answer stands before the next check.
const FRESH: Duration = Duration::from_secs(24 * 60 * 60);

/// How long after a check the command outran before the next one.
const RETRY: Duration = Duration::from_secs(60 * 60);

/// The last check, as [`FILE`] holds it. Times are epoch milliseconds.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Seen {
    pub asked: u64,
    pub answered: u64,
    pub latest: Option<String>,
}

impl Seen {
    /// Whether to ask again at `now`.
    pub fn due(&self, now: u64) -> bool {
        let past =
            |since: u64, wait: Duration| since > now || u128::from(now - since) >= wait.as_millis();
        past(self.answered, FRESH) && past(self.asked, RETRY)
    }
}

/// This run's check.
#[derive(Default)]
pub struct Release {
    /// `None` when the check is off.
    path: Option<PathBuf>,
    seen: Seen,
    answer: Option<Receiver<String>>,
}

impl Release {
    /// The last answer. Off in CI, under [`OFF`], and with no directory to
    /// keep it in.
    pub fn load() -> Self {
        let set = |var| env::var_os(var).is_some_and(|value| !value.is_empty());
        if set("CI") || set(OFF) {
            return Self::default();
        }
        let path = node::cache_dir().ok().map(|dir| dir.join(FILE));
        let seen = path
            .as_ref()
            .and_then(|path| fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self {
            path,
            seen,
            answer: None,
        }
    }

    /// Ask for the latest release when the last answer is old, on a thread
    /// the process ends without. A debug build never asks.
    pub fn ask(&mut self) {
        let now = clock::now();
        if cfg!(debug_assertions) || self.path.is_none() || !self.seen.due(now) {
            return;
        }
        self.seen.asked = now;
        // Unkept, every run would ask.
        if !self.keep() {
            return;
        }
        let (send, answer) = mpsc::channel();
        thread::spawn(move || {
            if let Ok(latest) = update::latest() {
                let _ = send.send(latest);
            }
        });
        self.answer = Some(answer);
    }

    /// Print that a newer release is out: once an answer, or when `failed`,
    /// the command having met something a newer `crab` may know, every time.
    pub fn notice(&mut self, failed: bool) {
        let answered = self.answer.take().and_then(|answer| answer.try_recv().ok());
        let fresh = answered.is_some();
        if fresh {
            self.seen.latest = answered;
            self.seen.answered = clock::now();
            self.keep();
        }
        let current = cargo_crate_version!();
        let Some(latest) = self
            .seen
            .latest
            .as_deref()
            .filter(|latest| version::bump_is_greater(current, latest).unwrap_or(false))
        else {
            return;
        };
        if failed {
            eprintln!(
                "\nThis may be fixed in a newer version of crab: {current} → {latest}\nTo update, run `crab update`, then try again"
            );
        } else if fresh {
            eprintln!(
                "\nA new version of crab is available: {current} → {latest}\nTo update, run `crab update`"
            );
        }
    }

    /// Write what was seen, answering whether it was.
    fn keep(&self) -> bool {
        let Some(path) = &self.path else {
            return false;
        };
        path.parent()
            .is_some_and(|dir| node::create_private(dir).is_ok())
            && serde_json::to_vec(&self.seen).is_ok_and(|bytes| fs::write(path, bytes).is_ok())
    }
}
