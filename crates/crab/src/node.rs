//! The local node's settings and directories. `node.toml` is written by hand
//! and never by `crab`; the node writes only its data root and exec root.

use anyhow::{Context, Result};
use serde::Deserialize;
use std::{
    env, fs,
    net::SocketAddr,
    path::{Path, PathBuf},
};

/// The node's settings file, under the config directory.
pub const FILE: &str = "node.toml";

/// The node's database, under its data root.
pub const DB: &str = "node.db";

/// The file a node started in the background writes to, under its data root.
pub const LOG: &str = "node.log";

/// Where a node listens unless told otherwise.
pub const ADDR: &str = "127.0.0.1:7777";

/// `node.toml`. Every key is optional, and a flag given to `crab node start`
/// wins over its key for that run.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub addr: Option<SocketAddr>,
    pub data_root: Option<PathBuf>,
    pub exec_root: Option<PathBuf>,
    pub max_call_depth: Option<u32>,
    pub max_cpu_millis: Option<u64>,
    pub max_call_seconds: Option<u64>,
}

impl Config {
    /// `node.toml` in the config directory: `$XDG_CONFIG_HOME/crab`,
    /// `~/.config/crab` without it, `%APPDATA%\crab` on Windows.
    pub fn path() -> Result<PathBuf> {
        Ok(config_dir()?.join(FILE))
    }

    /// The file at `path`, or every default when there is none.
    pub fn read(path: &Path) -> Result<Self> {
        match fs::read_to_string(path) {
            Ok(text) => {
                toml::from_str(&text).with_context(|| format!("{} is not valid", path.display()))
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error).with_context(|| format!("cannot read {}", path.display())),
        }
    }

    /// [`Config::read`] at [`Config::path`].
    pub fn load() -> Result<Self> {
        Self::read(&Self::path()?)
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
            .unwrap_or_else(|| ADDR.parse().expect("the default address parses"))
    }

    /// The node's URL, as a context names it.
    pub fn url(&self) -> String {
        format!("http://{}", self.addr())
    }

    /// Where the node keeps its database, images and services' databases:
    /// `$XDG_DATA_HOME/crab`, `~/.local/share/crab` without it,
    /// `%LOCALAPPDATA%\crab` on Windows.
    pub fn data_root(&self) -> Result<PathBuf> {
        match &self.data_root {
            Some(root) => Ok(root.clone()),
            None => data_dir(),
        }
    }

    /// Where the node keeps what lasts only while it runs:
    /// `$XDG_RUNTIME_DIR/crab`, `$TMPDIR/crab-<uid>` without it, `%TEMP%\crab`
    /// on Windows.
    pub fn exec_root(&self) -> Result<PathBuf> {
        match &self.exec_root {
            Some(root) => Ok(root.clone()),
            None => runtime_dir(),
        }
    }
}

/// Create `dir` and its missing parents, readable by its owner alone.
pub fn create_private(dir: &Path) -> Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder
        .create(dir)
        .with_context(|| format!("cannot create {}", dir.display()))
}

/// The absolute path the environment variable `var` holds; a relative one is
/// ignored, as the XDG base directory spec asks.
#[cfg(not(windows))]
fn xdg(var: &str) -> Option<PathBuf> {
    env::var_os(var)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

#[cfg(not(windows))]
fn home() -> Result<PathBuf> {
    env::home_dir().context("cannot find the home directory")
}

#[cfg(not(windows))]
fn config_dir() -> Result<PathBuf> {
    Ok(match xdg("XDG_CONFIG_HOME") {
        Some(dir) => dir,
        None => home()?.join(".config"),
    }
    .join("crab"))
}

/// Where `crab` keeps what it can fetch again: `$XDG_CACHE_HOME/crab`,
/// `~/.cache/crab` without it, `%LOCALAPPDATA%\crab` on Windows.
#[cfg(not(windows))]
pub fn cache_dir() -> Result<PathBuf> {
    Ok(match xdg("XDG_CACHE_HOME") {
        Some(dir) => dir,
        None => home()?.join(".cache"),
    }
    .join("crab"))
}

#[cfg(not(windows))]
fn data_dir() -> Result<PathBuf> {
    Ok(match xdg("XDG_DATA_HOME") {
        Some(dir) => dir,
        None => home()?.join(".local/share"),
    }
    .join("crab"))
}

#[cfg(not(windows))]
fn runtime_dir() -> Result<PathBuf> {
    Ok(match xdg("XDG_RUNTIME_DIR") {
        Some(dir) => dir.join("crab"),
        // SAFETY: `getuid` cannot fail and touches no memory.
        None => env::temp_dir().join(format!("crab-{}", unsafe { libc::getuid() })),
    })
}

#[cfg(windows)]
fn known(var: &str) -> Result<PathBuf> {
    env::var_os(var)
        .map(PathBuf::from)
        .with_context(|| format!("{var} is not set"))
}

#[cfg(windows)]
fn config_dir() -> Result<PathBuf> {
    Ok(known("APPDATA")?.join("crab"))
}

#[cfg(windows)]
pub fn cache_dir() -> Result<PathBuf> {
    data_dir()
}

#[cfg(windows)]
fn data_dir() -> Result<PathBuf> {
    Ok(known("LOCALAPPDATA")?.join("crab"))
}

#[cfg(windows)]
fn runtime_dir() -> Result<PathBuf> {
    Ok(env::temp_dir().join("crab"))
}
