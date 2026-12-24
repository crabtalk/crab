//! The local node's own routes, at [`STATUS`] and [`STOP`]: what is running,
//! and stopping it.

use crate::host::{Node, workbench};
use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf, sync::Arc};
use tokio::sync::watch::Sender;

/// Where the node answers what is running.
pub const STATUS: &str = "/node";

/// Where the node is asked to stop.
pub const STOP: &str = "/node/stop";

/// The running node, as `GET` [`STATUS`] answers it.
#[derive(Clone, Serialize, Deserialize)]
pub struct Status {
    pub pid: u32,
    pub data_root: PathBuf,
    /// When it started, in epoch milliseconds.
    pub since: u64,
    /// The `crab` it runs; `None` from one that doesn't say, 0.2.4 or older.
    #[serde(default)]
    pub version: Option<String>,
}

pub struct Daemon {
    pub node: Arc<Node>,
    pub status: Status,
    /// Each service's built MCP App pages, which the `/__ui` workbench reads
    /// from disk on every request in place of its image's.
    pub ui_dirs: BTreeMap<String, PathBuf>,
    /// Set once the node is asked to stop, so the server can drain.
    stop: Sender<bool>,
}

impl Daemon {
    pub fn new(node: Arc<Node>, status: Status) -> Arc<Self> {
        Self::with_ui_dirs(node, status, BTreeMap::new())
    }

    pub fn with_ui_dirs(
        node: Arc<Node>,
        status: Status,
        ui_dirs: BTreeMap<String, PathBuf>,
    ) -> Arc<Self> {
        Arc::new(Self {
            node,
            status,
            ui_dirs,
            stop: Sender::new(false),
        })
    }

    /// The host's routes, with the node's own and the `/__ui` workbench's
    /// beside them.
    pub fn router(self: Arc<Self>) -> Router {
        self.node
            .clone()
            .router()
            .merge(workbench::router(self.clone()))
            .merge(
                Router::new()
                    .route(STATUS, get(status))
                    .route(STOP, post(stop))
                    .with_state(self),
            )
    }

    /// Resolves once the node is asked to stop.
    pub async fn stopped(&self) {
        let _ = self.stop.subscribe().wait_for(|stopped| *stopped).await;
    }
}

async fn status(State(daemon): State<Arc<Daemon>>) -> Json<Status> {
    Json(daemon.status.clone())
}

async fn stop(State(daemon): State<Arc<Daemon>>) -> StatusCode {
    daemon.stop.send_replace(true);
    StatusCode::NO_CONTENT
}
