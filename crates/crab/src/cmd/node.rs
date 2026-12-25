//! `crab node` — the local node: deploy services to it and serve their tools
//! over HTTP and MCP, in the foreground until Ctrl-C or `crab node stop`, or
//! in the background with `-d`. One per machine.

use crate::{
    format,
    host::{self, Daemon, Node, Status, secrets},
    node::{self, Config},
    project, runtime, terminal,
    watch::Watch,
};
use anyhow::{Context, Result, bail};
use berm::{Calls, clock};
use berm_api::project::Project;
use clap::Args;
use reqwest::StatusCode;
use self_update::{cargo_crate_version, version};
use std::{
    env,
    ffi::OsString,
    fs::File,
    net::SocketAddr,
    path::PathBuf,
    process::{self, Command, Stdio},
    sync::LazyLock,
    thread,
    time::{Duration, Instant},
};
use tokio::net::TcpListener;

/// How often a node started in the background is asked whether it is up.
const POLL: Duration = Duration::from_millis(250);

/// How long a node started in the background has to answer.
const STARTING: Duration = Duration::from_secs(15);

/// The one HTTP client `crab node`'s probes share.
static HTTP: LazyLock<reqwest::Client> = LazyLock::new(reqwest::Client::new);

/// How the node runs. A flag given here wins over its key in `node.toml` for
/// this run and is never written anywhere.
#[derive(Args)]
pub struct Start {
    /// The settings file in place of `~/.config/crab/node.toml`.
    #[arg(long)]
    pub config_file: Option<PathBuf>,
    /// Address to listen on; `127.0.0.1:7777` by default. Loopback keeps it
    /// private: the MCP endpoint carries no authorization yet.
    #[arg(long)]
    pub addr: Option<SocketAddr>,
    /// Where the node keeps its database, images and services' databases;
    /// `~/.local/share/crab` by default.
    #[arg(long)]
    pub data_root: Option<PathBuf>,
    /// Where the node keeps what lasts only while it runs;
    /// `$XDG_RUNTIME_DIR/crab` by default.
    #[arg(long)]
    pub exec_root: Option<PathBuf>,
    /// How deep a chain of services calling services may go. `0` refuses
    /// the first one, which is composition off.
    ///
    /// The bound is on runaway composition, not on the stack: a level
    /// costs ~720 bytes of it, and 64 MiB of guest address space.
    #[arg(long)]
    pub max_call_depth: Option<u32>,
    /// How many milliseconds of CPU one call may spend, with the calls
    /// it makes.
    #[arg(long)]
    pub max_cpu_millis: Option<u64>,
    /// How many seconds a call may run before it is stopped.
    #[arg(long)]
    pub max_call_seconds: Option<u64>,
    /// Serve a service's MCP App pages live from disk in the `/__ui`
    /// workbench, `DIR` holding its `crab.toml`, and run its `[ui] watch`
    /// beside the node (`SERVICE=DIR`, repeatable).
    #[arg(long = "ui-dir", value_name = "SERVICE=DIR")]
    pub ui_dirs: Vec<String>,
    /// Run it in the background and return once it answers.
    #[arg(short, long)]
    pub detach: bool,
}

impl Start {
    /// `node.toml`, or the file `--config-file` names, with this run's flags
    /// over it.
    fn config(&self) -> Result<Config> {
        let file = match &self.config_file {
            Some(file) => Config::read(file)?,
            None => Config::load()?,
        };
        Ok(Config {
            addr: self.addr.or(file.addr),
            data_root: self.data_root.clone().or(file.data_root),
            exec_root: self.exec_root.clone().or(file.exec_root),
            max_call_depth: self.max_call_depth.or(file.max_call_depth),
            max_cpu_millis: self.max_cpu_millis.or(file.max_cpu_millis),
            max_call_seconds: self.max_call_seconds.or(file.max_call_seconds),
        })
    }

    /// The flags that run the same node again in the background.
    fn args(&self) -> Vec<OsString> {
        let mut args: Vec<OsString> = Vec::new();
        let mut flag = |name: &str, value: Option<OsString>| {
            if let Some(value) = value {
                args.extend([name.into(), value]);
            }
        };
        flag("--config-file", self.config_file.clone().map(Into::into));
        flag("--addr", self.addr.map(|addr| addr.to_string().into()));
        flag("--data-root", self.data_root.clone().map(Into::into));
        flag("--exec-root", self.exec_root.clone().map(Into::into));
        flag(
            "--max-call-depth",
            self.max_call_depth.map(|depth| depth.to_string().into()),
        );
        flag(
            "--max-cpu-millis",
            self.max_cpu_millis.map(|millis| millis.to_string().into()),
        );
        flag(
            "--max-call-seconds",
            self.max_call_seconds
                .map(|seconds| seconds.to_string().into()),
        );
        for ui_dir in &self.ui_dirs {
            args.extend(["--ui-dir".into(), ui_dir.into()]);
        }
        args
    }

    /// Each `--ui-dir`'s service, the directory of its `crab.toml`, and that
    /// file.
    fn live(&self) -> Result<Vec<(String, PathBuf, Project)>> {
        self.ui_dirs
            .iter()
            .map(|entry| {
                let Some((service, dir)) = entry
                    .split_once('=')
                    .filter(|(service, dir)| !service.is_empty() && !dir.is_empty())
                else {
                    bail!("--ui-dir expects SERVICE=DIR, got {entry:?}");
                };
                let dir = PathBuf::from(dir);
                let project = project::read(&dir)?;
                Ok((service.to_owned(), dir, project))
            })
            .collect()
    }
}

/// Run the node: in the foreground until Ctrl-C or `crab node stop`, or with
/// `-d` in the background, returning once it answers.
pub fn start(start: &Start) -> Result<()> {
    let config = start.config()?;
    if start.detach {
        let at = config.url();
        return match runtime::wait(ask(&at)) {
            Ok(Some(status)) => {
                eprintln!("the node is already running on {at}");
                stale(&status, cargo_crate_version!());
                Ok(())
            }
            Ok(None) => bail!("something other than the node answers on {at}"),
            Err(_) => spawn(&config, start.args()),
        };
    }
    run(&config, start.live()?)
}

/// Serve the node in this process.
fn run(config: &Config, live: Vec<(String, PathBuf, Project)>) -> Result<()> {
    host::trace();
    let data_root = config.data_root()?;
    let exec_root = config.exec_root()?;
    node::create_private(&data_root)?;
    node::create_private(&exec_root)?;
    let defaults = berm::Config::default();
    runtime::wait(async {
        let node = Node::new(
            data_root.clone(),
            data_root.join(secrets::FILE),
            config.max_call_depth.unwrap_or(Calls::DEFAULT_DEPTH),
            config
                .max_cpu_millis
                .map_or(defaults.cpu, Duration::from_millis),
            config
                .max_call_seconds
                .map_or(defaults.deadline, Duration::from_secs),
        )
        .await?;
        let addr = config.addr();
        let listener = TcpListener::bind(addr)
            .await
            .with_context(|| format!("failed to bind {addr}"))?;
        if addr != Config::load()?.addr() {
            eprintln!(
                "the context `node` names the address in node.toml; reach this node with `crab context add <name> http://{addr}`"
            );
        }
        let _watch = Watch::start(&exec_root, &live)?;
        let daemon = Daemon::with_ui_dirs(
            node,
            Status {
                pid: process::id(),
                data_root,
                since: clock::now(),
                version: Some(cargo_crate_version!().to_owned()),
            },
            live.iter()
                .map(|(service, dir, project)| (service.clone(), project.ui.dist(dir)))
                .collect(),
        );
        tracing::info!(
            "listening on http://{addr}, mcp at http://{addr}/mcp, ui workbench at http://{addr}/__ui"
        );
        axum::serve(listener, daemon.clone().router())
            .with_graceful_shutdown(async move {
                tokio::select! {
                    _ = tokio::signal::ctrl_c() => {}
                    _ = daemon.stopped() => {}
                }
            })
            .await
            .context("server failed")
    })
}

/// Make sure the node answers when `base` is its URL, starting it in the
/// background with `node.toml`'s settings when nothing does.
pub fn up(base: &str) -> Result<()> {
    let config = Config::load()?;
    let at = config.url();
    if base != at {
        return Ok(());
    }
    match runtime::wait(ask(&at)) {
        Ok(Some(status)) => {
            stale(&status, cargo_crate_version!());
            Ok(())
        }
        Ok(None) => bail!("something other than the node answers on {at}"),
        Err(_) => spawn(&config, Vec::new()),
    }
}

/// Run `crab node start` with `args` out of this terminal, writing to the log
/// under the data root, and wait until it answers.
fn spawn(config: &Config, args: Vec<OsString>) -> Result<()> {
    let at = config.url();
    let data_root = config.data_root()?;
    node::create_private(&data_root)?;
    let path = data_root.join(node::LOG);
    let log = File::options()
        .create(true)
        .append(true)
        .open(&path)
        .with_context(|| format!("cannot write {}", path.display()))?;
    let mut command = Command::new(env::current_exe().context("cannot find crab itself")?);
    command
        .args(["node", "start"])
        .args(args)
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log);
    // Out of the terminal's process group, so its Ctrl-C and hangup pass it by.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(
        &mut command,
        DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP,
    );
    let mut child = command.spawn().context("cannot start the node")?;
    let started = Instant::now();
    loop {
        if let Some(exit) = child.try_wait()? {
            bail!("the node {exit}; {} says why", path.display());
        }
        if let Ok(Some(_)) = runtime::wait(ask(&at)) {
            eprintln!("started the node on {at}, writing to {}", path.display());
            return Ok(());
        }
        if started.elapsed() > STARTING {
            bail!("the node did not answer; {} says why", path.display());
        }
        thread::sleep(POLL);
    }
}

#[cfg(windows)]
const DETACHED_PROCESS: u32 = 0x0000_0008;
#[cfg(windows)]
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

/// Print the state of the node at `node.toml`'s address. Fails when none
/// answers.
pub fn status(json: bool) -> Result<()> {
    let at = Config::load()?.url();
    let status = match runtime::wait(ask(&at)) {
        Ok(Some(status)) => status,
        Ok(None) => bail!("something other than the node answers on {at}"),
        Err(_) => bail!("no node on {at}"),
    };
    stale(&status, cargo_crate_version!());
    if json {
        return terminal::json(&status);
    }
    println!(
        "node       {at}  pid {}  since {}",
        status.pid,
        format::instant(status.since)
    );
    println!("data root  {}", status.data_root.display());
    Ok(())
}

/// Say to restart the node at `node.toml`'s address when it runs a `crab`
/// older than `version`.
pub fn updated(version: &str) {
    if let Ok(config) = Config::load()
        && let Ok(Some(status)) = runtime::wait(ask(&config.url()))
    {
        stale(&status, version);
    }
}

/// Say to restart the node `status` describes when it is older than `current`.
fn stale(status: &Status, current: &str) {
    let running = match &status.version {
        Some(version) if !version::bump_is_greater(version, current).unwrap_or(false) => return,
        Some(version) => format!("crab {version}"),
        None => "an older crab".to_owned(),
    };
    eprintln!(
        "the local node still runs {running}; restart it with `crab node stop`, then `crab node start -d`"
    );
}

/// Stop the node at `node.toml`'s address.
pub fn stop() -> Result<()> {
    let at = Config::load()?.url();
    let response = runtime::wait(HTTP.post(format!("{at}{}", host::STOP)).send())
        .with_context(|| format!("no node on {at}"))?;
    if response.status() == StatusCode::NOT_FOUND {
        bail!("something other than the node answers on {at}");
    }
    response.error_for_status()?;
    println!("stopped");
    Ok(())
}

/// The state of the node at `at`; `None` when something else answers there.
async fn ask(at: &str) -> reqwest::Result<Option<Status>> {
    let response = HTTP.get(format!("{at}{}", host::STATUS)).send().await?;
    if response.status() == StatusCode::NOT_FOUND {
        return Ok(None);
    }
    Ok(response.error_for_status()?.json().await.ok())
}
