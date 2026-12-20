//! The local host's own routes, at `/dev`: what is running, and stopping it.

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

/// The running host, as `GET /dev` answers it.
#[derive(Clone, Serialize, Deserialize)]
pub struct Status {
    pub pid: u32,
    pub root: PathBuf,
    /// When it started, in epoch milliseconds.
    pub since: u64,
}

pub struct Dev {
    pub node: Arc<Node>,
    pub status: Status,
    /// Optional `service -> local ui/ directory` overrides for live-disk reload
    /// in the `/__ui` workbench.
    pub ui_dirs: BTreeMap<String, PathBuf>,
    /// Set once the host is asked to stop, so the server can drain.
    stop: Sender<bool>,
}

impl Dev {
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

    /// The host's routes, with the dev and `/__ui` workbench routes beside them.
    pub fn router(self: Arc<Self>) -> Router {
        self.node
            .clone()
            .router()
            .merge(workbench::router(self.clone()))
            .merge(
                Router::new()
                    .route("/dev", get(status))
                    .route("/dev/stop", post(stop))
                    .with_state(self),
            )
    }

    /// Resolves once the host is asked to stop.
    pub async fn stopped(&self) {
        let _ = self.stop.subscribe().wait_for(|stopped| *stopped).await;
    }
}

async fn status(State(dev): State<Arc<Dev>>) -> Json<Status> {
    Json(dev.status.clone())
}

async fn stop(State(dev): State<Arc<Dev>>) -> StatusCode {
    dev.stop.send_replace(true);
    StatusCode::NO_CONTENT
}
