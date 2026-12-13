use anyhow::{Context, Result, bail};
use axum::{
    Router,
    body::Bytes,
    extract::{Path, State},
    http::{HeaderValue, StatusCode, header},
    response::IntoResponse,
    routing::{get, post},
};
use berm::{Berm, Calls, Config, Engine, Output};
use std::{
    env, fs,
    net::SocketAddr,
    path::PathBuf,
    sync::Arc,
    time::Instant,
};

const NEEDLE: &[u8; 32] = b"CRABTALK_BENCH_SERVICE_SALT_0000";

struct App {
    berm: Arc<Berm>,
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
    let services: usize = arg_value(&args, "--services")
        .unwrap_or_else(|| "1000".into())
        .parse()?;
    let code_cache_mb: u64 = arg_value(&args, "--code-cache-mb")
        .unwrap_or_else(|| "1024".into())
        .parse()?;

    let template = fs::read(&wasm_path).with_context(|| format!("read {wasm_path}"))?;
    let positions: Vec<usize> = template
        .windows(NEEDLE.len())
        .enumerate()
        .filter_map(|(i, w)| (w == NEEDLE).then_some(i))
        .collect();
    if positions.len() != 1 {
        bail!(
            "expected exactly 1 occurrence of SERVICE_SALT needle in {}, found {}",
            wasm_path,
            positions.len()
        );
    }
    let offset = positions[0];

    let config = Config {
        instances: 64,
        code_cache: code_cache_mb << 20,
        ..Config::default()
    };
    let engine = Engine::new(&config)?;
    let berm = Berm::new(&engine, Calls::by_name(Calls::DEFAULT_DEPTH), vec![]);

    // Deploy `services` distinct Wasm images (unique bytes + unique SHA-256 digest),
    // compiling each service's AOT native code in parallel once at deploy time.
    let t_deploy = Instant::now();
    let concurrency = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);
    let template = Arc::new(template);
    let mut handles = Vec::with_capacity(concurrency);
    for worker in 0..concurrency {
        let berm = berm.clone();
        let template = template.clone();
        handles.push(tokio::task::spawn_blocking(move || -> Result<()> {
            let mut idx = worker;
            while idx < services {
                let mut patched = (*template).clone();
                let replacement = format!("CRABTALK_BENCH_SERVICE_SALT_{idx:04}");
                patched[offset..offset + 32].copy_from_slice(replacement.as_bytes());
                berm.deploy(&format!("svc-{idx}"), &patched)?;
                idx += concurrency;
            }
            Ok(())
        }));
    }
    for h in handles {
        h.await??;
    }
    let deploy_ms = t_deploy.elapsed().as_millis();

    let state = Arc::new(App { berm });
    let app = Router::new()
        .route("/health", get(|| async { "ok" }))
        .route("/svc/{id}", post(handle_call))
        .with_state(state);

    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let listener = tokio::net::TcpListener::bind(addr).await?;
    eprintln!(
        "berm-cold-server listening on http://{addr} (services={services}, code_cache={code_cache_mb}MB, deployed in {deploy_ms}ms)"
    );
    axum::serve(listener, app).await?;
    Ok(())
}

async fn handle_call(
    State(app): State<Arc<App>>,
    Path(id): Path<usize>,
    body: Bytes,
) -> impl IntoResponse {
    let service = format!("svc-{id}");
    match app.berm.call(None, &service, "rank", body.to_vec()).await {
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
