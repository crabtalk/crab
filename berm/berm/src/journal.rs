//! What a chain wrote, emitted and armed, held until its first call returns.
//!
//! `berm.set`, `berm.delete`, `berm.emit` and `berm.call.after` land here, not in the host. A chain whose first
//! call returns a result hands the whole of it back from [`crate::Service::call`]
//! as [`Changes`]; one that fails, traps or runs past its deadline hands back
//! nothing. A nested call that fails takes its own entries with it, and the
//! caller carries on from where it was.
//!
//! What lands here is what the host leaves to it: [`crate::syscall::store`]
//! and [`crate::syscall::emit`] ask the host first.

use crate::Refused;
use anyhow::Result;
use parking_lot::Mutex;
use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};

/// Bytes of keys, values, topics, data and wakes one chain may hold before the next
/// entry is refused.
pub const LIMIT: usize = 16 << 20;

/// What a chain left behind, for the host to commit as one.
#[derive(Debug, Default)]
pub struct Changes {
    /// The last value each service wrote under each key.
    pub writes: Vec<Write>,
    /// Every log, in the order the chain emitted it.
    pub logs: Vec<Log>,
    /// The last wake each service armed.
    pub wakes: Vec<Armed>,
}

/// One key a service wrote, or removed when `value` is `None`.
#[derive(Debug, Clone)]
pub struct Write {
    pub service: Arc<str>,
    pub key: String,
    pub value: Option<Vec<u8>>,
}

/// One log a service emitted.
#[derive(Debug, Clone)]
pub struct Log {
    pub service: Arc<str>,
    pub topics: Vec<String>,
    pub data: String,
}

/// A wake one service armed.
#[derive(Debug, Clone)]
pub struct Armed {
    /// The service that armed it.
    pub by: Arc<str>,
    /// When it is due, on the host's clock.
    pub due: u64,
    pub service: String,
    pub tool: String,
    pub args: String,
}

/// Where in a [`Journal`] a nested call began.
#[derive(Clone, Copy)]
pub(crate) struct Mark {
    entries: usize,
    bytes: usize,
}

/// One chain's entries. Shared by every invocation in it.
#[derive(Debug, Default)]
pub(crate) struct Journal(Mutex<Entries>);

#[derive(Debug, Default)]
struct Entries {
    list: Vec<Entry>,
    bytes: usize,
    /// Where in `list` each service's key was last written.
    last: HashMap<Arc<str>, HashMap<String, usize>>,
}

#[derive(Debug)]
enum Entry {
    Write(Write),
    Log(Log),
    Wake(Armed),
}

impl Journal {
    /// Hold `value` under `service`'s `key`, or its removal for `None`.
    pub(crate) fn write(&self, service: &Arc<str>, key: &str, value: Option<&[u8]>) -> Result<()> {
        self.push(
            key.len() + value.map_or(0, <[u8]>::len),
            Entry::Write(Write {
                service: service.clone(),
                key: key.to_owned(),
                value: value.map(<[u8]>::to_vec),
            }),
        )
    }

    /// Hold one log.
    pub(crate) fn emit(&self, log: Log) -> Result<()> {
        let size = log.data.len() + log.topics.iter().map(String::len).sum::<usize>();
        self.push(size, Entry::Log(log))
    }

    /// Hold one wake.
    pub(crate) fn arm(&self, wake: Armed) -> Result<()> {
        let size = wake.service.len() + wake.tool.len() + wake.args.len();
        self.push(size, Entry::Wake(wake))
    }

    /// What `service` last wrote under `key` in this chain, if it has:
    /// `Some(None)` when it removed the key.
    pub(crate) fn read(&self, service: &str, key: &str) -> Option<Option<Vec<u8>>> {
        let entries = self.0.lock();
        let at = *entries.last.get(service)?.get(key)?;
        match &entries.list[at] {
            Entry::Write(write) => Some(write.value.clone()),
            Entry::Log(_) | Entry::Wake(_) => None,
        }
    }

    /// Hold what a call that kept a journal of its own left behind.
    pub(crate) fn extend(&self, changes: Changes) -> Result<()> {
        for write in changes.writes {
            let size = write.key.len() + write.value.as_ref().map_or(0, Vec::len);
            self.push(size, Entry::Write(write))?;
        }
        for log in changes.logs {
            self.emit(log)?;
        }
        for wake in changes.wakes {
            self.arm(wake)?;
        }
        Ok(())
    }

    pub(crate) fn mark(&self) -> Mark {
        let entries = self.0.lock();
        Mark {
            entries: entries.list.len(),
            bytes: entries.bytes,
        }
    }

    /// Drop everything held since `mark`.
    pub(crate) fn revert(&self, mark: Mark) {
        let mut entries = self.0.lock();
        entries.bytes = mark.bytes;
        if entries.list.len() <= mark.entries {
            return;
        }
        entries.list.truncate(mark.entries);
        let Entries { list, last, .. } = &mut *entries;
        last.clear();
        for (at, entry) in list.iter().enumerate() {
            if let Entry::Write(write) = entry {
                last.entry(write.service.clone())
                    .or_default()
                    .insert(write.key.clone(), at);
            }
        }
    }

    /// Everything held, with each key's writes and each service's
    /// wakes collapsed to the last.
    pub(crate) fn take(&self) -> Changes {
        let list = {
            let mut entries = self.0.lock();
            entries.last.clear();
            std::mem::take(&mut entries.list)
        };
        let mut writes = BTreeMap::new();
        let mut logs = Vec::new();
        let mut wakes = BTreeMap::new();
        for entry in list {
            match entry {
                Entry::Write(write) => {
                    writes.insert((write.service.clone(), write.key.clone()), write);
                }
                Entry::Log(log) => logs.push(log),
                Entry::Wake(wake) => {
                    wakes.insert(wake.by.clone(), wake);
                }
            }
        }
        Changes {
            writes: writes.into_values().collect(),
            logs,
            wakes: wakes.into_values().collect(),
        }
    }

    fn push(&self, size: usize, entry: Entry) -> Result<()> {
        let mut entries = self.0.lock();
        if entries.bytes + size > LIMIT {
            return Err(Refused(format!(
                "the chain already holds {} bytes of writes, logs and wakes, of {LIMIT}",
                entries.bytes
            ))
            .into());
        }
        entries.bytes += size;
        if let Entry::Write(write) = &entry {
            let at = entries.list.len();
            entries
                .last
                .entry(write.service.clone())
                .or_default()
                .insert(write.key.clone(), at);
        }
        entries.list.push(entry);
        Ok(())
    }
}
