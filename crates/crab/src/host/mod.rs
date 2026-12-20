//! The local node — deploys services and serves their tools over MCP.
//!
//! A thin daemon over [`Host`], run by `crab node start`, with one flat namespace of services,
//! every one reached through one MCP endpoint.

use crate::{host::secrets::Grants, node};
use anyhow::{Context, Result};
use berm::Service;
use berm_host::{Alone, Config, Edges, Host, Layers, Stored, System};
use std::{io::IsTerminal, path::PathBuf, sync::Arc, time::Duration};

pub use daemon::{Daemon, STATUS, STOP, Status};
pub use env::Local;
pub use fetch::Fetch;

mod api;
mod daemon;
mod env;
mod fetch;
mod mcp;
mod secret_resources;
pub mod secrets;
mod service;
mod workbench;

/// Write the host's log lines to stderr, `info` and up of `crab` and `berm` unless
/// `RUST_LOG` says otherwise.
pub fn trace() {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_ansi(std::io::stderr().is_terminal())
        .with_env_filter(
            tracing_subscriber::EnvFilter::from_default_env()
                .add_directive(
                    "crab_agent=info"
                        .parse()
                        .expect("the default directive parses"),
                )
                // The runtime restores its own images, so its target has to
                // be on by default or coming back says nothing.
                .add_directive("berm=info".parse().expect("the default directive parses")),
        )
        .init();
}

pub struct Node {
    pub host: Host<Local>,
    /// Each service's secrets, which the host reads and the control API sets.
    pub secrets: Grants,
    /// Where uploaded images are kept for the host to pull.
    images: Stored,
}

impl Node {
    /// Open `root`, restoring whatever was deployed before this process, its
    /// services' secrets read from the file at `secrets`. Chains of services
    /// calling services nest at most `depth` deep, and a call spends at most
    /// `cpu` of CPU and runs at most `deadline`.
    pub async fn new(
        root: PathBuf,
        secrets: PathBuf,
        depth: u32,
        cpu: Duration,
        deadline: Duration,
    ) -> Result<Arc<Self>> {
        let images = Stored::open(&root);
        let grants = Grants::open(secrets);
        let fetch = Fetch::new()?;
        let config = Config {
            depth,
            cpu,
            deadline,
            cache_dir: Some(root.join("cache")),
            databases: root.join("databases"),
            ..Config::default()
        };
        let host = Host::open(
            &root.join(node::DB),
            &config,
            Edges {
                fetch,
                images: images.clone(),
                peers: Alone,
                secrets: grants.clone(),
                layers: Layers::new(tower::layer::util::Identity::new()),
                enter: None,
                observe: (),
                clock: System,
            },
        )
        .await
        .context("failed to open the host")?;
        host.reconcile().await;
        host.boot();
        Ok(Arc::new(Self {
            host,
            secrets: grants,
            images,
        }))
    }

    /// Every deployed service, as a snapshot the caller can hold across awaits.
    pub fn list(&self) -> Vec<Arc<Service>> {
        let mut services: Vec<Arc<Service>> = self
            .host
            .list("")
            .into_iter()
            .map(|(_, service)| service)
            .collect();
        services.sort_by(|a, b| a.name.cmp(&b.name));
        services
    }

    pub fn get(&self, name: &str) -> Option<Arc<Service>> {
        self.host.get(name)
    }
}
