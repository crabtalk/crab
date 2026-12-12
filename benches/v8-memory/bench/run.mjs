import { spawn, execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import os from "node:os";

const ROOT = resolve(dirname(new URL(import.meta.url).pathname), "..");
const RESULTS_DIR = process.env.RESULTS_DIR ?? join(ROOT, "results");
const UPSTREAM_PORT = Number(process.env.UPSTREAM_PORT ?? "9000");
const DELAY_MS = Number(process.env.DELAY_MS ?? "300");
const LEVELS = (process.env.LEVELS ?? "100,500,1000").split(",").map(Number);
const BURST_CONCURRENCY = Number(process.env.BURST_CONCURRENCY ?? "500");
const BURST_SECS = Number(process.env.BURST_SECS ?? "10");
const IDLE_SECS = Number(process.env.IDLE_SECS ?? "60");
const TENANTS = Number(process.env.TENANTS ?? "100");
const ONLY = process.env.ONLY ? new Set(process.env.ONLY.split(",")) : null;

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function expectedSummary(id) {
  const title = `Upstream report for request ${id}`;
  let checksum = title.length + id;
  for (let i = 0; i < 20; i++) {
    const name = `record-${id}-item-${i}-payload`;
    const score = (id * 31 + i * 17) % 1000;
    const tags = [`tier-${i % 4}`, `region-${id % 3}`, "agent-tool"];
    checksum += score + name.length;
    for (const tag of tags) checksum += tag.length;
  }
  return { id, count: 20, checksum };
}

function readProcMemKb(pid) {
  // Prefer /proc/<pid>/smaps_rollup on Linux for exact RSS + PSS + Private_Dirty.
  const rollup = `/proc/${pid}/smaps_rollup`;
  if (existsSync(rollup)) {
    const text = readFileSync(rollup, "utf8");
    const get = (key) => {
      const m = text.match(new RegExp(`^${key}:\\s+(\\d+)\\s+kB`, "m"));
      return m ? Number(m[1]) : 0;
    };
    return {
      rssKb: get("Rss"),
      pssKb: get("Pss"),
      privateDirtyKb: get("Private_Dirty"),
    };
  }
  const status = `/proc/${pid}/status`;
  if (existsSync(status)) {
    const text = readFileSync(status, "utf8");
    const m = text.match(/^VmRSS:\s+(\d+)\s+kB/m);
    const rssKb = m ? Number(m[1]) : 0;
    return { rssKb, pssKb: rssKb, privateDirtyKb: rssKb };
  }
  // Fallback for macOS local runs (ps RSS in KiB).
  try {
    const out = execFileSync("ps", ["-o", "rss=", "-p", String(pid)], { encoding: "utf8" }).trim();
    const rssKb = Number(out) || 0;
    return { rssKb, pssKb: rssKb, privateDirtyKb: rssKb };
  } catch {
    return { rssKb: 0, pssKb: 0, privateDirtyKb: 0 };
  }
}

function kbToMb(kb) {
  return Number((kb / 1024).toFixed(2));
}

function percentile(sorted, p) {
  if (!sorted.length) return 0;
  const idx = Math.min(sorted.length - 1, Math.floor((sorted.length - 1) * p));
  return Number(sorted[idx].toFixed(1));
}

async function waitForHealth(url, timeoutMs = 15_000) {
  const start = Date.now();
  while (Date.now() - start < timeoutMs) {
    try {
      const res = await fetch(url);
      if (res.ok) return;
    } catch {}
    await sleep(100);
  }
  throw new Error(`Timed out waiting for ${url}`);
}

async function callOne(baseUrl, id, delay = DELAY_MS) {
  const t0 = performance.now();
  const res = await fetch(`${baseUrl}/call`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    signal: AbortSignal.timeout(15_000),
    body: JSON.stringify({
      id,
      url: `http://127.0.0.1:${UPSTREAM_PORT}/item/${id}?delay=${delay}`,
    }),
  });
  const text = await res.text();
  const ms = performance.now() - t0;
  if (!res.ok) {
    throw new Error(`HTTP ${res.status}: ${text.slice(0, 160)}`);
  }
  const json = JSON.parse(text);
  const exp = expectedSummary(id);
  if (json.id !== exp.id || json.count !== exp.count || json.checksum !== exp.checksum) {
    throw new Error(`Checksum mismatch for id=${id}: got ${text}, expected ${JSON.stringify(exp)}`);
  }
  return ms;
}

function versionOf(cmd, args) {
  try {
    return execFileSync(cmd, args, { encoding: "utf8" }).trim().split("\n")[0];
  } catch {
    return "unknown";
  }
}

function startProcess(cmd, args, opts = {}) {
  const child = spawn(cmd, args, {
    stdio: ["ignore", "pipe", "pipe"],
    ...opts,
  });
  let stderr = "";
  child.stderr.on("data", (d) => {
    stderr += d.toString();
  });
  child.on("exit", (code) => {
    if (code && code !== 0 && !child.killed) {
      console.error(`[${cmd}] exited ${code}: ${stderr.slice(-400)}`);
    }
  });
  return child;
}

async function stopProcess(child) {
  if (!child || child.exitCode !== null || child.signalCode !== null) return;
  const exited = new Promise((r) => child.once("exit", r));
  child.kill("SIGTERM");
  await Promise.race([exited, sleep(3000)]);
  if (child.exitCode === null && child.signalCode === null) {
    child.kill("SIGKILL");
    await Promise.race([exited, sleep(3000)]);
  }
}

function buildRuntimeSpecs() {
  const workerdDir = join(ROOT, "handlers/workerd");
  const sharedCapnp = join(workerdDir, "workerd-shared.capnp");
  const multiCapnp = join(workerdDir, `workerd-${TENANTS}.capnp`);
  execFileSync(process.execPath, [join(workerdDir, "gen-config.mjs"), "shared", "8082", "1", sharedCapnp]);
  execFileSync(process.execPath, [join(workerdDir, "gen-config.mjs"), "multi", "8083", String(TENANTS), multiCapnp]);

  const bermBin = process.env.BERM_SERVER_BIN ?? join(ROOT, "berm-server/target/release/berm-bench-server");
  const wasmPath = process.env.BERM_WASM_PATH ?? join(ROOT, "guest.wasm");

  return [
    {
      id: "berm",
      label: "berm (Wasmtime AOT, per-call instance)",
      isolation: "Fresh Wasm instance + store per call (4 MB cap)",
      port: 8081,
      cmd: bermBin,
      args: ["--wasm", wasmPath, "--port", "8081", "--tenants", "1", "--instances", "1200"],
    },
    {
      id: "workerd-shared",
      label: "workerd (V8, 1 shared isolate)",
      isolation: "Shared isolate (no per-call isolation)",
      port: 8082,
      cmd: "workerd",
      args: ["serve", sharedCapnp],
    },
    {
      id: `workerd-${TENANTS}`,
      label: `workerd (V8, ${TENANTS} tenant isolates)`,
      isolation: `${TENANTS} separate V8 isolates`,
      port: 8083,
      cmd: "workerd",
      args: ["serve", multiCapnp],
    },
    {
      id: "deno",
      label: "Deno (V8, 1 shared isolate)",
      isolation: "Shared isolate (no per-call isolation)",
      port: 8084,
      cmd: "deno",
      args: ["run", "--allow-net", join(ROOT, "handlers/deno/server.ts"), "8084"],
    },
    {
      id: "node",
      label: "Node.js (V8, 1 shared isolate)",
      isolation: "Shared isolate (no per-call isolation)",
      port: 8085,
      cmd: process.execPath,
      args: [join(ROOT, "handlers/node/server.mjs"), "8085"],
    },
  ];
}

async function runConcurrencyScenario(spec) {
  const baseUrl = `http://127.0.0.1:${spec.port}`;
  const proc = startProcess(spec.cmd, spec.args);
  try {
    await waitForHealth(`${baseUrl}/health`);

    // Warmup: touch all tenants for multi-isolate workerd, or 10 calls otherwise.
    const warmupCount = spec.id.startsWith("workerd-") && spec.id !== "workerd-shared" ? TENANTS : 10;
    for (let i = 0; i < warmupCount; i++) {
      await callOne(baseUrl, i, 5);
    }
    await sleep(1000);

    const baseline = readProcMemKb(proc.pid);
    const waves = [];

    for (const n of LEVELS) {
      let peakRssKb = baseline.rssKb;
      let peakPssKb = baseline.pssKb;
      const sampler = setInterval(() => {
        const m = readProcMemKb(proc.pid);
        if (m.rssKb > peakRssKb) peakRssKb = m.rssKb;
        if (m.pssKb > peakPssKb) peakPssKb = m.pssKb;
      }, 50);

      const latencies = [];
      let errors = 0;
      const tWave = performance.now();
      await Promise.all(
        Array.from({ length: n }, (_, i) =>
          callOne(baseUrl, i + 1, DELAY_MS)
            .then((ms) => latencies.push(ms))
            .catch(() => {
              errors++;
            }),
        ),
      );
      const wallMs = Number((performance.now() - tWave).toFixed(1));
      clearInterval(sampler);

      const endMem = readProcMemKb(proc.pid);
      if (endMem.rssKb > peakRssKb) peakRssKb = endMem.rssKb;
      if (endMem.pssKb > peakPssKb) peakPssKb = endMem.pssKb;

      latencies.sort((a, b) => a - b);
      const deltaKb = Math.max(0, peakRssKb - baseline.rssKb);
      waves.push({
        concurrency: n,
        ok: latencies.length,
        errors,
        wallMs,
        baselineRssMb: kbToMb(baseline.rssKb),
        peakRssMb: kbToMb(peakRssKb),
        peakPssMb: kbToMb(peakPssKb),
        deltaRssMb: kbToMb(deltaKb),
        kbPerCall: Number((deltaKb / Math.max(1, latencies.length)).toFixed(1)),
        p50Ms: percentile(latencies, 0.5),
        p99Ms: percentile(latencies, 0.99),
      });
      console.error(
        `  [${spec.id}] N=${n}: baseline=${kbToMb(baseline.rssKb)}MB peak=${kbToMb(peakRssKb)}MB (+${kbToMb(deltaKb)}MB, ${(deltaKb / Math.max(1, latencies.length)).toFixed(1)} KB/call) p50=${percentile(latencies, 0.5)}ms p99=${percentile(latencies, 0.99)}ms ok=${latencies.length}/${n}`,
      );
      await sleep(2000);
    }

    return {
      baselineRssMb: kbToMb(baseline.rssKb),
      baselinePssMb: kbToMb(baseline.pssKb),
      waves,
    };
  } finally {
    await stopProcess(proc);
  }
}

async function runBurstIdleScenario(spec) {
  const baseUrl = `http://127.0.0.1:${spec.port}`;
  const proc = startProcess(spec.cmd, spec.args);
  try {
    await waitForHealth(`${baseUrl}/health`);
    const warmupCount = spec.id.startsWith("workerd-") && spec.id !== "workerd-shared" ? TENANTS : 10;
    for (let i = 0; i < warmupCount; i++) {
      await callOne(baseUrl, i, 5);
    }
    await sleep(1500);

    const trace = [];
    const t0 = performance.now();
    let phase = "baseline";
    let inFlight = 0;
    let totalDone = 0;
    let totalErrors = 0;

    const sampleNow = () => {
      const m = readProcMemKb(proc.pid);
      trace.push({
        runtime: spec.id,
        tSec: Number(((performance.now() - t0) / 1000).toFixed(2)),
        phase,
        inFlight,
        rssMb: kbToMb(m.rssKb),
        pssMb: kbToMb(m.pssKb),
      });
    };

    sampleNow();
    const baselineMb = trace[0].rssMb;
    const sampler = setInterval(sampleNow, 250);

    phase = "burst";
    const burstEnd = performance.now() + BURST_SECS * 1000;
    let nextId = 1;
    const workers = Array.from({ length: BURST_CONCURRENCY }, async () => {
      while (performance.now() < burstEnd) {
        const id = nextId++;
        inFlight++;
        try {
          await callOne(baseUrl, id, DELAY_MS);
          totalDone++;
        } catch {
          totalErrors++;
        } finally {
          inFlight--;
        }
      }
    });
    await Promise.all(workers);

    phase = "idle";
    const idleStart = performance.now();
    await sleep(IDLE_SECS * 1000);
    clearInterval(sampler);
    sampleNow();

    const peakMb = Math.max(...trace.map((p) => p.rssMb));
    const idlePoints = trace.filter((p) => p.phase === "idle");
    const idleStartSec = (idleStart - t0) / 1000;
    const atIdle = (sec) => {
      const target = idleStartSec + sec;
      let best = idlePoints[idlePoints.length - 1];
      for (const pt of idlePoints) {
        if (Math.abs(pt.tSec - target) < Math.abs(best.tSec - target)) best = pt;
      }
      return best?.rssMb ?? baselineMb;
    };

    const summary = {
      baselineRssMb: baselineMb,
      peakRssMb: peakMb,
      after10sIdleMb: atIdle(10),
      after30sIdleMb: atIdle(Math.min(30, IDLE_SECS)),
      afterEndIdleMb: idlePoints[idlePoints.length - 1]?.rssMb ?? baselineMb,
      idleSecs: IDLE_SECS,
      totalDone,
      totalErrors,
    };
    console.error(
      `  [${spec.id}] burst(${BURST_CONCURRENCY}x${BURST_SECS}s)->idle(${IDLE_SECS}s): base=${summary.baselineRssMb}MB peak=${summary.peakRssMb}MB +10s=${summary.after10sIdleMb}MB end=${summary.afterEndIdleMb}MB done=${totalDone}`,
    );

    return { summary, trace };
  } finally {
    await stopProcess(proc);
  }
}

async function main() {
  mkdirSync(RESULTS_DIR, { recursive: true });

  const upstream = startProcess(process.execPath, [join(ROOT, "bench/mock-upstream.mjs"), String(UPSTREAM_PORT)]);
  await waitForHealth(`http://127.0.0.1:${UPSTREAM_PORT}/health`);

  const envInfo = {
    date: new Date().toISOString(),
    platform: `${os.platform()}/${os.arch()}`,
    kernel: os.release(),
    cpus: os.cpus().length,
    totalMemGb: Number((os.totalmem() / 1024 ** 3).toFixed(1)),
    versions: {
      node: versionOf(process.execPath, ["--version"]),
      deno: versionOf("deno", ["--version"]),
      workerd: versionOf("workerd", ["--version"]),
    },
    params: {
      delayMs: DELAY_MS,
      levels: LEVELS,
      burstConcurrency: BURST_CONCURRENCY,
      burstSecs: BURST_SECS,
      idleSecs: IDLE_SECS,
      tenants: TENANTS,
    },
  };

  const specs = buildRuntimeSpecs().filter((s) => !ONLY || ONLY.has(s.id));
  const results = [];
  const allTraces = [];

  try {
    for (const spec of specs) {
      console.error(`\n=== ${spec.label} ===`);
      const concurrency = await runConcurrencyScenario(spec);
      const burstIdle = await runBurstIdleScenario(spec);
      results.push({
        id: spec.id,
        label: spec.label,
        isolation: spec.isolation,
        concurrency,
        burstIdle: burstIdle.summary,
      });
      allTraces.push(...burstIdle.trace);
    }
  } finally {
    await stopProcess(upstream);
  }

  const output = { env: envInfo, results };
  writeFileSync(join(RESULTS_DIR, "summary.json"), JSON.stringify(output, null, 2));

  const csvLines = [
    "runtime,t_sec,phase,in_flight,rss_mb,pss_mb",
    ...allTraces.map((p) => `${p.runtime},${p.tSec},${p.phase},${p.inFlight},${p.rssMb},${p.pssMb}`),
  ];
  writeFileSync(join(RESULTS_DIR, "burst-trace.csv"), csvLines.join("\n") + "\n");

  // Print Markdown report to stdout.
  console.log("# berm (Wasmtime AOT) vs. V8 — Memory Density & Reclamation\n");
  console.log(
    `Environment: \`${envInfo.platform}\` · kernel \`${envInfo.kernel}\` · ${envInfo.cpus} CPUs · ${envInfo.totalMemGb} GB RAM · mock upstream delay ${DELAY_MS} ms`,
  );
  console.log(
    `Versions: Node \`${envInfo.versions.node}\` · Deno \`${envInfo.versions.deno}\` · workerd \`${envInfo.versions.workerd}\`\n`,
  );

  console.log("## Scenario A: Concurrent I/O-waiting calls (RSS)\n");
  console.log("| Runtime | Isolation | Baseline | 100 peak | 500 peak | 1,000 peak | Delta @1,000 | KB/call @1,000 | p99 @1,000 |");
  console.log("| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |");
  for (const r of results) {
    const byN = new Map(r.concurrency.waves.map((w) => [w.concurrency, w]));
    const w100 = byN.get(100);
    const w500 = byN.get(500);
    const w1000 = byN.get(1000) ?? r.concurrency.waves.at(-1);
    console.log(
      `| ${r.label} | ${r.isolation} | ${r.concurrency.baselineRssMb} MB | ${w100 ? `${w100.peakRssMb} MB` : "—"} | ${w500 ? `${w500.peakRssMb} MB` : "—"} | ${w1000 ? `${w1000.peakRssMb} MB` : "—"} | ${w1000 ? `+${w1000.deltaRssMb} MB` : "—"} | ${w1000 ? `${w1000.kbPerCall} KB` : "—"} | ${w1000 ? `${w1000.p99Ms} ms` : "—"} |`,
    );
  }

  console.log(`\n## Scenario B: Burst (${BURST_CONCURRENCY} concurrent × ${BURST_SECS}s) → Idle (${IDLE_SECS}s)\n`);
  console.log(`| Runtime | Baseline | Burst peak | +10s idle | +${IDLE_SECS}s idle | Calls completed |`);
  console.log("| --- | ---: | ---: | ---: | ---: | ---: |");
  for (const r of results) {
    const b = r.burstIdle;
    console.log(
      `| ${r.label} | ${b.baselineRssMb} MB | ${b.peakRssMb} MB | ${b.after10sIdleMb} MB | ${b.afterEndIdleMb} MB | ${b.totalDone} |`,
    );
  }
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
