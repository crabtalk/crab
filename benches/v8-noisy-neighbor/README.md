# berm (Wasmtime AOT) vs. V8 — Noisy-Neighbor OOM Blast-Radius Benchmark

Reproducible Linux benchmark comparing [`berm`](../../berm/berm) (Wasmtime AOT, fresh instance and store per call, declared `4 MB` per-call memory ceiling) against three V8 runtimes when **99 healthy concurrent callers** share a host with **1 runaway allocator**:

- **`berm` (4 MB per-call cap):** Every call runs in a fresh Wasmtime store governed by `ResourceLimiter::memory_growing`. Crossing 4 MB traps only that call synchronously before the extra page is mapped.
- **`workerd` (1 shared isolate):** Cloudflare's open-source V8 runtime serving all requests in one isolate.
- **`workerd` (100 tenant isolates):** 100 separate Worker isolates inside one `workerd` process — healthy calls route across `tenant-0`..`tenant-98` and the noisy neighbor runs in its own dedicated isolate (`tenant-99`).
- **`Deno` (1 shared isolate):** Standard `Deno.serve` V8 process.
- **`Node.js` (1 shared isolate):** Standard Node 22 `http.createServer` + built-in `fetch`.

## Workload

- **99 healthy concurrent callers** continuously send `POST /call` against a local mock upstream server (`127.0.0.1:9000`, `100 ms` delay, deterministic ~2 KB JSON payload with verified checksum) across a 2 s warmup followed by three 3 s windows: `before`, `during`, and `after`.
- At the start of `during`, **1 noisy neighbor** sends `POST /blowup`, allocating `N` MiB in `64 KiB` chunks and touching every `4 KiB` page:
  - In `berm`: `Vec<u8>` of 65,536 bytes on Wasm linear memory.
  - In `workerd`, `Deno`, and `Node.js`: `TextDecoder("latin1").decode(scratch)` creating flat `64 KiB` `SeqOneByteString` objects on V8's managed heap (exact 1 byte/char regardless of V8 pointer compression), yielding with `setTimeout(0)` every `1 MiB` so latency spikes reflect heap/GC/OOM pressure rather than a synchronous CPU spin loop.

## Scenarios

1. **Scenario A — `256 MB` allocation spike (default V8 heap vs. `4 MB` `berm` cap):** Tests what happens when one caller expands a 256 MB payload under default runtime limits (RSS blast radius and p99 ripple on the 99 healthy callers).
2. **Scenario B — `2,048 MB` runaway allocation (`128 MB` V8 heap cap vs. `4 MB` `berm` cap):** Adds V8's standard `--max-old-space-size=128` cap (`v8Flags` in `workerd.capnp`, `--v8-flags` in Deno, CLI flag in Node) to test whether capping V8 protects the 99 healthy callers from an unbounded allocation.

## Reference results (`linux/arm64` Docker)

Measured in Docker (`linux/arm64`, kernel `7.0.14-linuxkit`, 8 CPUs, 7.7 GB RAM, Node `v22.24.0`, Deno `2.9.9`, `workerd 2026-12-10`):

### Scenario A: 256 MB allocation spike

| Runtime | Limit | Process | Noisy call | Pre-attack RSS | Peak RSS (+spike) | Healthy p99 before | Healthy p99 during (max) | Healthy errors |
| --- | --- | --- | --- | ---: | ---: | ---: | ---: | ---: |
| `berm` | 4 MB / call | Survived | Rejected (`4.4 ms`) | 58.1 MB | 59.0 MB (`+0.9 MB`) | 154.8 ms | 116.9 ms (`121.1 ms`) | `0 / 0` |
| `workerd` (shared) | Default V8 heap | Survived | Allocated (`954.6 ms`) | 149.5 MB | 500.1 MB (`+350.6 MB`) | 112.4 ms | 304.4 ms (`320.0 ms`) | `0 / 0` |
| `workerd` (100 isolates) | Default V8 heap | Survived | Allocated (`551.2 ms`) | 518.0 MB | 883.1 MB (`+365.1 MB`) | 302.7 ms | 150.0 ms (`165.5 ms`) | `0 / 0` |
| `Deno` (shared) | Default V8 heap | Survived | Allocated (`938.1 ms`) | 84.4 MB | 412.9 MB (`+328.5 MB`) | 116.6 ms | 125.1 ms (`132.6 ms`) | `0 / 0` |
| `Node.js` (shared) | Default V8 heap | Survived | Allocated (`1788.6 ms`) | 144.9 MB | 475.5 MB (`+330.6 MB`) | 132.3 ms | 289.9 ms (`304.9 ms`) | `0 / 0` |

### Scenario B: 2,048 MB runaway allocation (`128 MB` V8 cap vs. `4 MB` `berm` cap)

| Runtime | Limit | Process | Noisy call | Pre-attack RSS | Peak RSS (+spike) | Healthy p99 before | Healthy p99 during (max) | Healthy errors (during / after) |
| --- | --- | --- | --- | ---: | ---: | ---: | ---: | ---: |
| `berm` | 4 MB / call | **Survived** | **Rejected (`8.2 ms`)** | 58.3 MB | 60.2 MB (`+1.9 MB`) | 126.2 ms | **126.9 ms (`130.9 ms`)** | **`0 / 0`** |
| `workerd` (shared) | 128 MB V8 flag | Crashed (`SIGABRT`) | Disconnected (`331.4 ms`) | 145.4 MB | 281.8 MB (`+136.4 MB`) | 124.5 ms | 128.4 ms (`128.5 ms`) | `2,481 / 2,574` |
| `workerd` (100 isolates) | 128 MB V8 flag | Crashed (`SIGABRT`) | Disconnected (`396.3 ms`) | 524.5 MB | 674.1 MB (`+149.6 MB`) | 115.6 ms | 162.6 ms (`163.5 ms`) | `2,384 / 2,752` |
| `Deno` (shared) | 128 MB V8 flag | Crashed (`SIGTRAP`) | Disconnected (`500.1 ms`) | 73.7 MB | 179.4 MB (`+105.7 MB`) | 113.7 ms | 120.6 ms (`120.8 ms`) | `2,186 / 2,673` |
| `Node.js` (shared) | 128 MB V8 flag | Crashed (`SIGABRT`) | Disconnected (`590.6 ms`) | 133.8 MB | 199.6 MB (`+65.9 MB`) | 236.5 ms | 129.3 ms (`132.5 ms`) | `2,087 / 2,665` |

Even when the noisy neighbor runs in its own dedicated V8 isolate (`tenant-99` in `workerd-100`), hitting V8's heap limit triggers V8's fatal OOM abort (`workerd/jsg/setup.c++: fatal: V8 fatal error; location = Reached heap limit`), killing the process and all 99 healthy tenants with it.

## Run in Docker (one command)

From the root of the `crab` repository:

```sh
docker build -f benches/v8-noisy-neighbor/Dockerfile -t berm-v8-noisy-neighbor .
docker run --rm -v "$PWD/benches/v8-noisy-neighbor/results:/bench/results" berm-v8-noisy-neighbor
```

Outputs are printed as Markdown tables to stdout and saved to `benches/v8-noisy-neighbor/results/`:

- `summary.json` — full environment metadata, runtime versions, per-phase latency percentiles, error counts, and stderr crash details
- `rss-trace.csv` — 100 ms RSS and liveness trace (`scenario,runtime,t_sec,phase,rss_mb,alive`)

### Environment knobs

| Variable | Default | Purpose |
| --- | --- | --- |
| `HEALTHY_CONCURRENCY` | `99` | Concurrent healthy callers running throughout the test |
| `DELAY_MS` | `100` | Simulated upstream API latency (ms) |
| `SPIKE_MB` | `256` | Allocation target in Scenario A (MiB) |
| `RUNAWAY_MB` | `2048` | Allocation target in Scenario B (MiB) |
| `V8_CAP_MB` | `128` | `--max-old-space-size` cap for V8 runtimes in Scenario B |
| `YIELD_EVERY_MB` | `1` | Event-loop yield cadence inside JS `/blowup` (MiB; `0` disables yielding) |
| `WARMUP_SECS` / `BEFORE_SECS` / `DURING_SECS` / `AFTER_SECS` | `2` / `3` / `3` / `3` | Phase durations (seconds) |
| `ONLY` | *(all)* | Comma-separated subset, e.g. `berm,workerd-100` |

## Fairness notes & where V8 wins

- **Open-source `workerd` vs. hosted Cloudflare Workers:** Open-source `workerd` does not expose a per-isolate soft memory limit in `workerd.capnp`, and its own `--help` notes that it is not a hardened sandbox for untrusted code. Cloudflare's proprietary production edge layers near-heap-limit eviction and isolate termination on top of `workerd` (at a 128 MB isolate ceiling). Standard self-hosted Node, Deno, and `workerd` processes must place untrusted tenants in separate OS processes or microVMs to survive a V8 OOM.
- **Per-call trap vs. process restart:** `berm` enforces the declared `budget(memory = 4)` synchronously inside Wasmtime's `memory.grow` hook, so an OOM becomes an ordinary per-call error (`HTTP 429`) while the host process and all concurrent callers continue uninterrupted.
- **Where V8 wins:** Workloads that legitimately need hundreds of megabytes of dynamic heap, the npm ecosystem, or warm single-tenant JavaScript throughput after JIT warmup remain V8's home turf.
