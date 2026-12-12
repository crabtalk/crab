# berm (Wasmtime AOT) vs. V8 — Memory Density & Reclamation Benchmark

Reproducible Linux benchmark comparing [`berm`](../../berm/berm) (Wasmtime AOT, fresh instance and store per call, async host-call suspension, 4 MB declared memory budget) against three V8 runtimes:

- **`workerd` (shared isolate):** Cloudflare's open-source V8 runtime handling all requests in one isolate (no per-call isolation).
- **`workerd` (100 tenant isolates):** 100 separate Worker isolates inside one `workerd` process, routed by `id % 100`.
- **`Deno` (shared isolate):** Standard `Deno.serve` V8 process (no per-call isolation).
- **`Node.js` (shared isolate):** Standard Node 22 `http.createServer` + built-in `fetch` (no per-call isolation).

## Workload

Every `POST /call` request executes the same agent-tool pattern:

1. Parse `{ "id", "url" }` JSON input.
2. Send one outbound HTTP `GET` to a local mock upstream server (`127.0.0.1:9000`) that waits **300 ms** (simulating an upstream API call) and returns a deterministic ~2 KB JSON payload with 20 structured items.
3. Parse the upstream JSON, compute a deterministic checksum over every title, item, and tag, and return `{ "id", "count", "checksum" }`.

The driver verifies the exact checksum on every response across all runtimes and samples the runtime PID's `/proc/<pid>/smaps_rollup` (`Rss`, `Pss`, `Private_Dirty`) from an external Node process.

## Scenarios

1. **Scenario A — Concurrent I/O-waiting calls (`100`, `500`, `1,000`):** Measures baseline RSS, peak RSS/PSS during each wave, delta RSS, KB per concurrent call, and p50/p99 latency.
2. **Scenario B — Burst then idle (`500` concurrent for `10s` → `60s` idle):** Sustains 500 in-flight calls for 10 seconds, then stops traffic and samples RSS every 250 ms for 60 seconds to measure memory reclamation.

## Run in Docker (one command)

From the root of the `crab` repository:

```sh
docker build -f benches/v8-memory/Dockerfile -t berm-v8-memory .
docker run --rm -v "$PWD/benches/v8-memory/results:/bench/results" berm-v8-memory
```

Outputs are printed as Markdown tables to stdout and saved to `benches/v8-memory/results/`:

- `summary.json` — full environment metadata, runtime versions, and metrics
- `burst-trace.csv` — 250 ms time-series (`runtime,t_sec,phase,in_flight,rss_mb,pss_mb`) for plotting

### Environment knobs

| Variable | Default | Purpose |
| --- | --- | --- |
| `LEVELS` | `100,500,1000` | Concurrency waves in Scenario A |
| `DELAY_MS` | `300` | Simulated upstream API latency (ms) |
| `BURST_CONCURRENCY` | `500` | Sustained in-flight calls in Scenario B |
| `BURST_SECS` | `10` | Burst duration (seconds) |
| `IDLE_SECS` | `60` | Post-burst idle observation window (seconds) |
| `TENANTS` | `100` | Isolate count for multi-isolate `workerd` |
| `ONLY` | *(all)* | Comma-separated subset, e.g. `berm,workerd-shared` |

## Fairness notes & where V8 wins

- `berm` instantiates a **fresh Wasmtime instance and store on every call**, providing strict per-call memory isolation and a hard 4 MB linear memory cap. Shared-isolate V8 rows (`workerd-shared`, `deno`, `node`) carry **no per-call isolation** and are shown alongside `workerd-100` so both ends of the tradeoff are visible.
- V8 excels on warm, single-tenant JavaScript CPU throughput after JIT warmup, workloads requiring the npm ecosystem, and large dynamic heaps. This benchmark targets multi-tenant I/O-bound tool execution and memory density.
- When running Docker on macOS, ensure native `linux/arm64` (no Rosetta emulation). For published latency numbers, run the same container image on a dedicated Linux host.
