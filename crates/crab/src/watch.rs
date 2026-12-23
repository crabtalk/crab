//! The `[ui] watch` commands `crab node start --ui-dir` runs beside the node.
//! Each running one is recorded under the node's exec root, in `watch/`, by
//! the canonical directory of its service's `crab.toml`, holding its pid.

use anyhow::{Context, Result};
use berm_api::{digest, project::Project};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Child, Stdio},
};

/// The `[ui] watch` commands running, each in its own process group, with
/// their records; stopped and removed when dropped.
pub struct Watch(Vec<(Child, PathBuf)>);

impl Watch {
    /// Start `[ui] watch` for each `(service, crab.toml directory, project)`
    /// that declares one, recording it under `exec_root`.
    pub fn start(exec_root: &Path, live: &[(String, PathBuf, Project)]) -> Result<Self> {
        let mut watch = Self(Vec::new());
        for (service, dir, project) in live {
            let Some(script) = &project.ui.watch else {
                continue;
            };
            let record = record(exec_root, dir)?;
            let mut command = project.ui.command(dir, script);
            command.stdin(Stdio::null());
            #[cfg(unix)]
            std::os::unix::process::CommandExt::process_group(&mut command, 0);
            let child = command.spawn().with_context(|| {
                format!("cannot run `{script}` in {}", project.ui.dir(dir).display())
            })?;
            let pid = child.id();
            watch.0.push((child, record.clone()));
            if let Some(parent) = record.parent() {
                fs::create_dir_all(parent)
                    .with_context(|| format!("cannot create {}", parent.display()))?;
            }
            fs::write(&record, pid.to_string())
                .with_context(|| format!("cannot write {}", record.display()))?;
            tracing::info!(
                "{service}: running `{script}` in {}",
                project.ui.dir(dir).display()
            );
        }
        Ok(watch)
    }

    /// The pid of the `[ui] watch` recorded under `exec_root` for the service
    /// whose `crab.toml` is in `dir`; `None` when none is recorded or its
    /// process is gone.
    pub fn running(exec_root: &Path, dir: &Path) -> Option<u32> {
        let pid = fs::read_to_string(record(exec_root, dir).ok()?)
            .ok()?
            .trim()
            .parse()
            .ok()?;
        alive(pid).then_some(pid)
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        for (child, record) in &mut self.0 {
            #[cfg(unix)]
            if let Ok(group) = i32::try_from(child.id()) {
                // SAFETY: `kill` takes any pid and signal; a group that is gone answers an error.
                unsafe { libc::kill(-group, libc::SIGTERM) };
            }
            #[cfg(windows)]
            let _ = std::process::Command::new("taskkill")
                .args(["/T", "/F", "/PID", &child.id().to_string()])
                .status();
            let _ = child.wait();
            let _ = fs::remove_file(record);
        }
    }
}

/// Where the watch of the service whose `crab.toml` is in `dir` is recorded
/// under `exec_root`.
fn record(exec_root: &Path, dir: &Path) -> Result<PathBuf> {
    let dir = dir
        .canonicalize()
        .with_context(|| format!("cannot resolve {}", dir.display()))?;
    Ok(exec_root
        .join("watch")
        .join(digest::hex(dir.as_os_str().as_encoded_bytes())))
}

/// Whether the process `pid` runs. Always `false` on Windows.
fn alive(pid: u32) -> bool {
    #[cfg(unix)]
    {
        let Ok(pid) = i32::try_from(pid) else {
            return false;
        };
        // SAFETY: signal 0 checks the process exists and sends nothing.
        let sent = unsafe { libc::kill(pid, 0) };
        sent == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        false
    }
}
