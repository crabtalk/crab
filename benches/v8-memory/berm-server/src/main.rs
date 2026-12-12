use anyhow::{Context, Result};
use axum::{
    Router,
    body::Bytes,
    extract::State,
    http::{HeaderValue, StatusCode, header},
    response::IntoResponse,
    routing::{get, post},
};
use berm::{
    Berm, Calls, Config, Engine, Output,
    syscall::http::{self, Response as HttpResponse},
};
use std::{
    env, fs,
    net::SocketAddr,
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

struct App {
    berm: Arc<Berm>,
    tenants: usize,
}

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = env::args().collect();

    if let Some(pos) = args.iter().position(|a| a == "--build") {
        let dir = PathBuf::from(args.get(pos + 1).context("--build <guest-dir>")?);
        let out = args
            .iter()
            .position(|a| a == "--out")
            .and_then(|i| args.get(i + 1))
            .map(PathBuf::from)
            .context("--out <wasm-path>")?;
        let built = berm_build::build(&dir, None)?;
        fs::copy(&built, &out)
            .with_context(|| format!("copy {} to {}", built.display(), out.display()))?;
        println!("{}", out.display());
        return Ok(());
    }

    let wasm_path = arg_value(&args, "--wasm").context("--wasm <path>")?;
    let port: u16 = arg_value(&args, "--port")
        .unwrap_or_else(|| "8081".into())
        .parse()?;
    let tenants: usize = arg_value(&args, "--tenants")
        .unwrap_or_else(|| "1".into())
        .parse()?;
    let instances: u32 = arg_value(&args, "--instances")
        .unwrap_or_else(|| "1200".into())
        .parse()?;

    let wasm = fs::read(&wasm_path).with_context(|| format!("read {wasm_path}"))?;

    let client = reqwest::Client::builder()
        .pool_max_idle_per_host(instances as usize)
        .timeout(Duration::from_secs(15))
        .build()?;

    let http_syscall = http::fetch(
        move |_at, req| {
            let client = client.clone();
            async move {
                let method = reqwest::Method::from_bytes(req.method.as_bytes())?;
                let mut builder = client.request(method, &req.url);
                for (k, v) in req.headers {
                    builder = builder.header(k, v);
                }
                if !req.body.is_empty() {
                    builder = builder.body(req.body);
                }
                if let Some(timeout) = req.timeout {
                    builder = builder.timeout(timeout);
                }
                let resp = builder.send().await?;
                let status = resp.status().as_u16();
                let headers = resp
                    .headers()
                    .iter()
                    .filter_map(|(k, v)| Some((k.as_str().to_owned(), v.to_str().ok()?.to_owned())))
                    .collect();
                let body = resp.bytes().await?.to_vec();
                Ok(HttpResponse {
                    status,
                    headers,
                    body,
                })
            }
        },
        |_at, _name, _host| async { Ok(None) },
    );

    let config = Config {
        instances,
        code_cache: 512 << 20,
        ..Config::default()
    };
    let engine = Engine::new(&config)?;
    let berm = Berm::new(&engine, Calls::by_name(Calls::DEFAULT_DEPTH), vec![http_syscall]);

    for i in 0..tenants {
        let name = if tenants == 1 {
            "guest".to_owned()
        } else {
            format!("tenant-{i}")
        };
        berm.deploy(&name, &wasm)?;
    }

    let state = Arc::new(App { berm, tenants });
    let app = Router::new()
        .route("/health", get(|| async { "ok" }))
        .route("/call", post(handle_call))
        .with_state(state);

    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let listener = tokio::net::TcpListener::bind(addr).await?;
    eprintln!("berm-server listening on http://{addr} (tenants={tenants}, instances={instances})");
    axum::serve(listener, app).await?;
    Ok(())
}

async fn handle_call(State(app): State<Arc<App>>, body: Bytes) -> impl IntoResponse {
    let service = if app.tenants == 1 {
        "guest".to_owned()
    } else {
        let id = serde_json::from_slice::<serde_json::Value>(&body)
            .ok()
            .and_then(|v| v.get("id")?.as_u64())
            .unwrap_or(0) as usize;
        format!("tenant-{}", id % app.tenants)
    };

    match app.berm.call(None, &service, "summarize", body.to_vec()).await {
        Ok(outcome) => match outcome.result {
            Output::Done(json) => (
                StatusCode::OK,
                [(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))],
                json,
            )
                .into_response(),
            Output::Failed(err) => (StatusCode::BAD_GATEWAY, err).into_response(),
        },
        Err(err) => (StatusCode::INTERNAL_SERVER_ERROR, format!("{err:#}")).into_response(),
    }
}

fn arg_value(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .cloned()
}
