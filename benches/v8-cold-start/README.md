# berm (Wasmtime AOT) vs. V8 — Call #1 vs. Call #1,000 & Long-Tail Services Benchmark

Reproducible Linux benchmark comparing [`berm`](../../berm/berm) (Wasmtime AOT, fresh instance and store per call, declared `4 MB` per-call memory cap) against three V8 runtimes on the **long-tail MCP workload**: thousands of distinct user-deployed services where most calls hit a cold service on Call #1 rather than a warmed 10,000-iteration loop.

- **`berm` (Wasmtime AOT, per-call instance):** 1,000 distinct `.wasm` binaries (unique data-segment salt and SHA-256 digest, compiled individually at deploy time). Every call runs in a fresh Wasmtime store with a 4 MB memory cap.
- **`workerd` (1 shared isolate):** One Worker isolate embedding all 1,000 distinct ES modules, lazily imported on first call (no per-tenant isolation).
- **`workerd` (1,000 tenant isolates):** 1,000 separate Worker isolates inside one `workerd` process, each embedding its own distinct module.
- **`Deno` (1 shared isolate):** Standard `Deno.serve` dynamically importing each distinct `.mjs` module on first call (no per-tenant isolation).
- **`Node.js` (1 shared isolate):** Standard Node 22 `http.createServer` dynamically importing each distinct `.mjs` module on first call (no per-tenant isolation).

## Workload

Every `POST /svc/{id}` request sends a deterministic ~27.6 KB JSON payload containing 120 structured documents and a 4-term query. Each service:

1. Parses the JSON request body.
2. Tokenizes document titles, bodies, and tags, scoring matches and folding in its unique per-service salt (`CRABTALK_BENCH_SERVICE_SALT_XXXX`).
3. Filters by minimum score, sorts by `(score DESC, id ASC)`, takes top 10, computes a deterministic checksum, and serializes the JSON response.

The driver verifies the exact service salt, match count, and checksum across all runtimes. Because every runtime runs the exact same pure JSON + compute algorithm with zero external network or database I/O, the difference isolates cold-start compilation, V8 JIT warmup, and per-service residency overhead.

## Scenarios

1. **Scenario A — Warmup curve (`Call #1 → #1,000`):** Invokes 10 distinct never-called services 1,000 times each and reports the median latency at Call #1, #10, #100, and #1,000 (plus all checkpoints in `warmup-curve.csv`).
2. **Scenario B — 1,000 distinct long-tail services (all Call #1 + RSS):** Boots a fresh server with 1,000 distinct services, invokes every service once (Call #1 × 1,000), and measures Call #1 p50/p99 latency, total wall time, and process RSS via `/proc/<pid>/smaps_rollup`.

## Reference results (`linux/arm64` Docker)

Measured in Docker (`linux/arm64`, kernel `7.0.14-linuxkit`, 8 CPUs, 7.7 GB RAM, Node `v22.24.0`, Deno `2.9.9`, `workerd 2026-12-10`):

### Scenario A: Warmup curve — Call #1 to Call #1,000 (median of 10 distinct services)

| Runtime | Isolation | Call #1 | Call #10 | Call #100 | Call #1,000 | Cold / warm |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| `berm` (Wasmtime AOT) | Fresh Wasm store per call (4 MB cap) | **0.95 ms** | **0.46 ms** | **0.43 ms** | **0.41 ms** | 2.32× |
| `workerd` (shared) | Shared isolate (no isolation) | 1.39 ms | 0.74 ms | 0.56 ms | 0.53 ms | 2.62× |
| `workerd` (10 isolates) | 10 separate V8 isolates | 2.23 ms | 1.27 ms | 1.02 ms | 0.68 ms | 3.28× |
| `Deno` (shared) | Shared isolate (no isolation) | 2.60 ms | 0.50 ms | 0.46 ms | 0.44 ms | 5.91× |
| `Node.js` (shared) | Shared isolate (no isolation) | 2.68 ms | 0.60 ms | 0.57 ms | 0.52 ms | 5.15× |

In `warmup-curve.csv`, `berm` settles to steady-state latency by Call #3 (`0.46 ms`, with Call #1 at `0.95 ms` from first page/instruction-cache touch rather than JIT compilation). Separate V8 isolates in `workerd` do not reach steady-state TurboFan throughput until Call #500 (`0.66 ms`), because each isolate warms up its own JIT tiers independently.

### Scenario B: 1,000 distinct services invoked once each (all Call #1)

| Runtime | Isolation | Completed | Call #1 p50 | Call #1 p99 | Total wall | Startup RSS | Peak / Post RSS | KB / service |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `berm` (Wasmtime AOT) | Fresh Wasm store per call (4 MB cap) | **1,000 / 1,000** | **0.83 ms** | 3.60 ms | **1.44 s** | 497.5 MB | **498.0 MB** | **510 KB** |
| `workerd` (1,000 isolates) | 1,000 separate V8 isolates | **511 / 1,000 (OOM)** | 3.32 ms | 8.33 ms | — | 2,723.5 MB | **3,301.7 MB** | **6,616 KB** |
| `workerd` (shared) | Shared isolate (no isolation) | 1,000 / 1,000 | 1.65 ms | 3.19 ms | 2.00 s | 85.3 MB | 149.6 MB | 153 KB |
| `Deno` (shared) | Shared isolate (no isolation) | 1,000 / 1,000 | 3.12 ms | 5.42 ms | 3.47 s | 33.4 MB | 96.5 MB | 99 KB |
| `Node.js` (shared) | Shared isolate (no isolation) | 1,000 / 1,000 | 2.22 ms | 3.80 ms | 2.55 s | 55.5 MB | 98.4 MB | 101 KB |

With 1,000 isolated services in one process, `workerd` starts at `2.72 GB` RSS and crashes at service `511/1,000` (`3.30 GB` RSS, `6.6 MB / isolate`) with `V8 fatal error; location = CALL_AND_RETRY_LAST; message = : allocation failed: JavaScript heap out of memory` inside V8's shared 4 GB pointer-compression cage. `berm` serves all 1,000 isolated services in `498 MB` RSS (`510 KB / service`, `+0.5 MB` total growth across all 1,000 calls) at `0.83 ms` Call #1 median (`4.0×` faster than isolated `workerd`, `3.8×` faster than Deno, `2.7×` faster than Node.js).

## Run in Docker (one command)

From the root of the `crab` repository:

```sh
docker build -f benches/v8-cold-start/Dockerfile -t berm-v8-cold-start .
docker run --rm -v "$PWD/benches/v8-cold-start/results:/bench/results" berm-v8-cold-start
```

Outputs are printed as Markdown tables to stdout and saved to `benches/v8-cold-start/results/`:

- `summary.json` — full environment metadata, runtime versions, warmup curves, and 1,000-service long-tail metrics
- `warmup-curve.csv` — median and p90 latency across checkpoints `[1, 2, 3, 5, 10, 20, 50, 100, 250, 500, 1000]`

### Environment knobs

| Variable | Default | Purpose |
| --- | --- | --- |
| `SERVICES` | `1000` | Distinct services loaded in Scenario B |
| `CURVE_SERVICES` | `10` | Distinct cold services averaged in Scenario A |
| `CURVE_CALLS` | `1000` | Sequential calls per service in Scenario A |
| `DOCS_COUNT` | `120` | Documents per JSON request payload |
| `ONLY` | *(all)* | Comma-separated subset, e.g. `berm,workerd-multi` |

## Fairness notes & where V8 wins

- **Deploy-time AOT compilation cost:** `berm` compiles all 1,000 distinct Wasm images ahead of time at deploy (`24.9 s` across 8 cores = ~25 ms/service amortized at deploy time), keeping Call #1 fast. In production, `berm` can also cap `code_cache` (default 64 MiB) and evict idle compiled code at the cost of a ~25 ms recompile on cache miss.
- **Where shared-isolate V8 wins:** When all 1,000 modules are trusted and share one V8 isolate (no per-tenant memory isolation), Node (`98 MB`) and Deno (`96 MB`) hold 1,000 small JS modules in ~5× less RAM than 1,000 distinct compiled Wasm binaries (`498 MB`). And once a single service warms up to Call #1,000, V8's TurboFan JIT (`0.44–0.53 ms` shared) closes most of the gap with Wasmtime AOT (`0.41 ms`).
- **Hosted Cloudflare Workers vs. open-source `workerd`:** Production Cloudflare Workers dynamically evict idle isolates and shard tenants across machines rather than keeping 1,000 live isolates pinned in one `workerd` process. The `workerd` 1,000-isolate row shows the per-isolate footprint (`6.6 MB / isolate`) and V8 4 GB shared-cage ceiling you hit when self-hosting `workerd` directly.
