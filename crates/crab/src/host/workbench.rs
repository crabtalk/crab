//! Embedded SEP-1865 MCP App Host Workbench served by `crab dev` at `/__ui`.

use crate::host::Dev;
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderValue, StatusCode, header},
    response::{Html, IntoResponse, Response},
    routing::get,
};
use berm_api::ui::{self, Csp};
use berm_host::{Denied, deny};
use crabtalk_sdk::mcp::ui as mcp_ui;
use serde::Serialize;
use std::{fs, sync::Arc};

const WORKBENCH_HTML: &str = include_str!("workbench.html");

pub fn router(dev: Arc<Dev>) -> Router {
    Router::new()
        .route("/__ui", get(page))
        .route("/__ui/", get(page))
        .route("/__ui/api/services", get(services))
        .route("/__ui/raw/{service}/{name}", get(raw))
        .route("/__ui/{service}", get(page))
        .route("/__ui/{service}/{name}", get(page))
        .with_state(dev)
}

async fn page() -> impl IntoResponse {
    (
        [(header::CACHE_CONTROL, HeaderValue::from_static("no-store"))],
        Html(WORKBENCH_HTML),
    )
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WorkbenchService {
    name: String,
    digest: String,
    description: String,
    ui: Vec<WorkbenchUi>,
    tools: Vec<WorkbenchTool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    live_dir: Option<String>,
}

#[derive(Serialize)]
struct WorkbenchUi {
    name: String,
    digest: String,
    size: u64,
    tools: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    csp: Csp,
    uri: String,
}

#[derive(Serialize)]
struct WorkbenchTool {
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    description: String,
    query: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    ui: Option<String>,
    parameters: serde_json::Value,
}

async fn services(State(dev): State<Arc<Dev>>) -> Json<Vec<WorkbenchService>> {
    let list = dev
        .node
        .list()
        .into_iter()
        .filter(|deployed| !dev.node.host.stopped(&deployed.name))
        .map(|deployed| {
            let service = deployed.idl(&deployed.name);
            let live_dir = dev
                .ui_dirs
                .get(&service.name)
                .map(|dir| dir.display().to_string());
            let ui_entries = service.ui;
            let tools = service
                .tools
                .into_iter()
                .filter(|tool| tool.public && !tool.socket)
                .map(|tool| {
                    let linked_ui = ui::entry_for_tool(&ui_entries, &tool.name)
                        .map(|entry| entry.name.clone());
                    WorkbenchTool {
                        name: tool.name,
                        title: tool.title,
                        description: tool.description,
                        query: tool.query,
                        ui: linked_ui,
                        parameters: tool.parameters,
                    }
                })
                .collect();
            let ui = ui_entries
                .into_iter()
                .map(|entry| WorkbenchUi {
                    uri: mcp_ui::uri(&service.name, &service.digest, &entry.name),
                    name: entry.name,
                    digest: entry.digest,
                    size: entry.size,
                    tools: entry.tools,
                    title: entry.title,
                    description: entry.description,
                    csp: entry.csp,
                })
                .collect();
            WorkbenchService {
                name: service.name,
                digest: service.digest,
                description: service.description,
                ui,
                tools,
                live_dir,
            }
        })
        .collect();
    Json(list)
}

async fn raw(
    State(dev): State<Arc<Dev>>,
    Path((service, name)): Path<(String, String)>,
) -> Result<Response, Denied> {
    ui::check_name(&name).map_err(|_| deny(StatusCode::NOT_FOUND, "no such ui view"))?;
    let csp = dev
        .node
        .host
        .idl(&service)
        .ok()
        .and_then(|idl| idl.ui.into_iter().find(|entry| entry.name == name))
        .map(|entry| entry.csp)
        .unwrap_or_default();
    let bytes = if let Some(dir) = dev.ui_dirs.get(&service) {
        let file = dir.join(format!("{name}.html"));
        fs::read(&file).map_err(|_| deny(StatusCode::NOT_FOUND, "no such ui view"))?
    } else {
        dev.node.host.ui_file(&service, &name)?
    };
    let csp_header = HeaderValue::from_str(&csp.header())
        .map_err(|_| deny(StatusCode::INTERNAL_SERVER_ERROR, "invalid ui csp"))?;
    Ok((
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/html; charset=utf-8"),
            ),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
            (header::CONTENT_SECURITY_POLICY, csp_header),
        ],
        bytes,
    )
        .into_response())
}
