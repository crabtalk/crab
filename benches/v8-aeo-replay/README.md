# berm (unmodified `crabtalk/aeo` Wasm AOT) vs. V8 — 1,018-Site YC Audit Replay

Reproducible Linux end-to-end benchmark running the **unmodified production [`services/web/aeo`](../../services/web/aeo)** Rust Wasm service on [`berm`](../../berm/berm) against a faithful 1:1 JS port on `workerd`, `Deno`, and `Node.js` over a local deterministic **1,018-site HTTP replay corpus** modeled on the December 10, 2026 YC startup agent-readiness audit (`avg 4.3 / 9`, `15` sites scoring `9 / 9`, `~22,275` HTTP requests per full run).

Every runtime executes all **9 agent-readiness checks** on all **1,018 sites** with zero public-network variance, and the driver verifies **1,018 / 1,018 exact score and 9-check bitmask parity** against `berm`'s unmodified `crabtalk/aeo` output.

## Workload

Each `POST /audit` call audits one site from its home page across multiple concurrent HTTP rounds:

1. Fetch home page HTML (`Accept: text/html`) and resolve redirects.
2. Fetch in parallel: `/robots.txt`, `/llms.txt`, `/sitemap.xml`, home page `Accept: text/markdown`, all 7 agent discovery files (`/.well-known/api-catalog`, `/.well-known/mcp/server-card.json`, `/.well-known/agent-skills/index.json`, `/.well-known/agent-card.json`, `/.well-known/oauth-protected-resource`, `/auth.md`, `/.well-known/ai-catalog.json`), and 3 MCP `initialize` JSON-RPC probes (`mcp.<host>/`, `mcp.<host>/mcp`, `<host>/mcp`).
3. Parse RFC 9309 `robots.txt` rules (22 AI/search crawlers + `Content-Signal`), XML sitemaps and nested sitemap indexes, `/llms.txt` H1 title + links, and RFC 8288 `Link` headers.
4. Fetch child sitemaps, check up to 10 `/llms.txt` links for 404/410, and sample up to 4 additional sitemap pages (both HTML and `Accept: text/markdown` + `Vary: Accept`).
5. Inspect each sampled page for visible body text without JavaScript (`< 200` chars + `<script>`), `noindex` (`<meta>` / `X-Robots-Tag`), and canonical URLs.

The local replay server (`127.0.0.1:9000`) serves 1,018 deterministic multi-page company sites (`site-0000` .. `site-1017`, ~18 KB structured HTML per server-rendered page, ~12% JS-only SPA shells) matching the observed pass-rate distribution of the YC audit (`avg 4.3 / 9`, `15` sites at `9 / 9`). Outbound HTTP calls from all four runtimes are rewritten to `127.0.0.1:9000` with an `x-replay-host` header.

## Reference results (`linux/arm64` Docker)

Measured in Docker (`linux/arm64`, kernel `7.0.14-linuxkit`, 8 CPUs, 7.7 GB RAM, Node `v22.24.0`, Deno `2.9.9`, `workerd 2026-12-10`):

### Scenario A: Local replay (`0 ms` upstream delay · concurrency `32` · `~22,275` HTTP requests/run)

| Runtime | Isolation | Wall time | Process CPU | CPU / site | Peak RSS | p50 / site | p99 / site | Score parity |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `berm` (unmodified `crabtalk/aeo` Wasm AOT) | Fresh Wasm store per call | **1.35 s** | 4.59 s | 4.51 ms | **158.7 MB** | **35.5 ms** | 324.7 ms | 1,018/1,018 exact |
| `workerd` (V8, 1 shared isolate) | Shared isolate (JS port) | 2.07 s | **2.18 s** | **2.14 ms** | 252.8 MB | 63.5 ms | **117.0 ms** | 1,018/1,018 exact |
| `Deno` (V8, 1 shared isolate) | Shared isolate (JS port) | 2.33 s | 2.81 s | 2.76 ms | 174.7 MB | 69.6 ms | 143.5 ms | 1,018/1,018 exact |
| `Node.js` (V8, 1 shared isolate) | Shared isolate (JS port) | 3.67 s | 5.80 s | 5.70 ms | 213.5 MB | 109.8 ms | 313.7 ms | 1,018/1,018 exact |

### Scenario B: Edge replay (`20 ms` upstream delay · concurrency `64` · `~22,275` HTTP requests/run)

| Runtime | Isolation | Wall time | Process CPU | CPU / site | Peak RSS | p50 / site | p99 / site | Score parity |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `berm` (unmodified `crabtalk/aeo` Wasm AOT) | Fresh Wasm store per call | **1.62 s** | 4.44 s | 4.36 ms | **191.1 MB** | **95.1 ms** | 275.9 ms | 1,018/1,018 exact |
| `workerd` (V8, 1 shared isolate) | Shared isolate (JS port) | 2.28 s | **2.37 s** | **2.33 ms** | 276.0 MB | 139.3 ms | **229.4 ms** | 1,018/1,018 exact |
| `Deno` (V8, 1 shared isolate) | Shared isolate (JS port) | 2.42 s | 2.95 s | 2.90 ms | 221.1 MB | 142.8 ms | 288.2 ms | 1,018/1,018 exact |
| `Node.js` (V8, 1 shared isolate) | Shared isolate (JS port) | 3.95 s | 6.24 s | 6.13 ms | 268.0 MB | 237.4 ms | 530.6 ms | 1,018/1,018 exact |

## Run in Docker (one command)

From the root of the `crab` repository:

```sh
docker build -f benches/v8-aeo-replay/Dockerfile -t berm-v8-aeo-replay .
docker run --rm -v "$PWD/benches/v8-aeo-replay/results:/bench/results" berm-v8-aeo-replay
```

Outputs are printed as Markdown tables to stdout and saved to `benches/v8-aeo-replay/results/summary.json`.

### Environment knobs

| Variable | Default | Purpose |
| --- | --- | --- |
| `SITES` | `1018` | Number of deterministic YC-profile sites audited per run |
| `CONCURRENCY` | `32` | Concurrent site audits in Scenario A (`0 ms` delay) |
| `IO_DELAY_MS` | `20` | Simulated per-request upstream latency in Scenario B (ms) |
| `IO_CONCURRENCY` | `64` | Concurrent site audits in Scenario B |
| `ONLY` | *(all)* | Comma-separated subset, e.g. `berm,workerd` |

## Fairness notes & where V8 wins

- **HTML parser parity (`html5ever` vs. regex):** `berm` runs the literal unmodified `services/web/aeo` binary, which parses every sampled page with a full WHATWG spec `html5ever` DOM tree builder (`scraper` + `webpage`) and instantiates a fresh Wasm store per audit. The JS port (`handlers/aeo-core.mjs`) uses zero-dependency regex HTML scanning so it runs identically across `workerd`, `Deno`, and `Node.js` — giving the V8 runtimes a lighter HTML parser, yet `berm` still finishes with the lowest wall time (`1.35 s` / `1.62 s`) and lowest peak RSS (`158.7 MB` / `191.1 MB`).
- **Multi-core execution vs. single-threaded V8 CPU:** `berm` runs on a multi-threaded Tokio + Wasmtime host (spending `4.44–4.59 s` total CPU across 8 cores to finish in `1.35–1.62 s` wall time), whereas `workerd` (`2.18–2.37 s` CPU) and `Deno` (`2.81–2.95 s` CPU) run a single-threaded V8 event loop with lower total CPU seconds and tighter p99 (`117–229 ms` on `workerd`), but slower end-to-end wall time and higher peak RSS (`253–276 MB` on `workerd`).
- **Real production cost note:** In CrabTalk's actual December 10, 2026 run against the live internet (1,026 YC sites, median `29 ms` metered CPU per site over real-world TLS and varied multi-hundred-KB pages), all 1,026 audits cost `$0.0013`.
