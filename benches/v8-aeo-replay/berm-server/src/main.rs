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
    Berm, Calls, Config, Engine, Output, abi,
    syscall::{
        http::{self, Response as HttpResponse},
        sql,
    },
};
use std::{
    env, fs,
    net::SocketAddr,
    path::PathBuf,
    sync::Arc,
    time::Duration,
};
use url::Url;

struct App {
    berm: Arc<Berm>,
}

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = env::args().collect();

    if let Some(pos) = args.iter().position(|a| a == "--build") {
        let dir = PathBuf::from(args.get(pos + 1).context("--build <service-dir>")?);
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
    let replay_port: u16 = arg_value(&args, "--replay-port")
        .unwrap_or_else(|| "9000".into())
        .parse()?;
    let instances: u32 = arg_value(&args, "--instances")
        .unwrap_or_else(|| "128".into())
        .parse()?;

    let wasm = fs::read(&wasm_path).with_context(|| format!("read {wasm_path}"))?;

    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .pool_max_idle_per_host(256)
        .timeout(Duration::from_secs(15))
        .build()?;

    let send_one = {
        let client = client.clone();
        move |_at, req: http::Request| {
            let client = client.clone();
            async move {
                let parsed = Url::parse(&req.url)?;
                let host = parsed.host_str().unwrap_or_default().to_owned();
                let mut target = format!("http://127.0.0.1:{replay_port}{}", parsed.path());
                if let Some(q) = parsed.query() {
                    target.push('?');
                    target.push_str(q);
                }
                let method = reqwest::Method::from_bytes(req.method.as_bytes())?;
                let mut builder = client.request(method, &target);
                builder = builder.header("x-replay-host", &host);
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
                let mut body = resp.bytes().await?.to_vec();
                if let Some(limit) = req.limit {
                    body.truncate(limit);
                }
                Ok(HttpResponse {
                    status,
                    headers,
                    body,
                })
            }
        }
    };

    let fetch_all_syscall = http::fetch_all(send_one, |_at, _name, _host| async { Ok(None) });
    // Pure replay mode: SQL cache lookup always answers empty so every audit executes in full.
    let sql_syscall = sql::services(abi::SQL, |_at, _stmt| async {
        Ok("{\"rows\":[]}".to_owned())
    });

    let config = Config {
        instances,
        code_cache: 128 << 20,
        ..Config::default()
    };
    let engine = Engine::new(&config)?;
    let berm = Berm::new(
        &engine,
        Calls::by_name(Calls::DEFAULT_DEPTH),
        vec![fetch_all_syscall, sql_syscall],
    );
    berm.deploy("crabtalk/aeo", &wasm)?;

    let state = Arc::new(App { berm });
    let app = Router::new()
        .route("/health", get(|| async { "ok" }))
        .route("/audit", post(handle_audit))
        .with_state(state);

    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let listener = tokio::net::TcpListener::bind(addr).await?;
    eprintln!("berm-aeo-server listening on http://{addr} (replay=127.0.0.1:{replay_port}, instances={instances})");
    axum::serve(listener, app).await?;
    Ok(())
}

async fn handle_audit(State(app): State<Arc<App>>, body: Bytes) -> impl IntoResponse {
    match app.berm.call(None, "crabtalk/aeo", "audit", body.to_vec()).await {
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
