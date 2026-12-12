import { spawn, execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import os from "node:os";

const ROOT = resolve(dirname(new URL(import.meta.url).pathname), "..");
const RESULTS_DIR = process.env.RESULTS_DIR ?? join(ROOT, "results");
const UPSTREAM_PORT = Number(process.env.UPSTREAM_PORT ?? "9000");
const DELAY_MS = Number(process.env.DELAY_MS ?? "100");
const HEALTHY_CONCURRENCY = Number(process.env.HEALTHY_CONCURRENCY ?? "99");
const TENANTS = Number(process.env.TENANTS ?? "100");
const BEFORE_SECS = Number(process.env.BEFORE_SECS ?? "3");
const WARMUP_SECS = Number(process.env.WARMUP_SECS ?? "2");
const DURING_SECS = Number(process.env.DURING_SECS ?? "3");
const AFTER_SECS = Number(process.env.AFTER_SECS ?? "3");
const SPIKE_MB = Number(process.env.SPIKE_MB ?? "256");
const RUNAWAY_MB = Number(process.env.RUNAWAY_MB ?? "2048");
const V8_CAP_MB = Number(process.env.V8_CAP_MB ?? "128");
const YIELD_EVERY_MB = Number(process.env.YIELD_EVERY_MB ?? "1");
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
  const rollup = `/proc/${pid}/smaps_rollup`;
  if (existsSync(rollup)) {
    try {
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
    } catch {
      return { rssKb: 0, pssKb: 0, privateDirtyKb: 0 };
    }
  }
  const status = `/proc/${pid}/status`;
  if (existsSync(status)) {
    try {
      const text = readFileSync(status, "utf8");
      const m = text.match(/^VmRSS:\s+(\d+)\s+kB/m);
      const rssKb = m ? Number(m[1]) : 0;
      return { rssKb, pssKb: rssKb, privateDirtyKb: rssKb };
    } catch {
      return { rssKb: 0, pssKb: 0, privateDirtyKb: 0 };
    }
  }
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
  if (!sorted.length) return null;
  const idx = Math.min(sorted.length - 1, Math.floor((sorted.length - 1) * p));
  return Number(sorted[idx].toFixed(1));
}

function versionOf(cmd, args) {
  try {
    return execFileSync(cmd, args, { encoding: "utf8" }).trim().split("\n")[0];
  } catch {
    return "unknown";
  }
}

async function waitForHealth(url, timeoutMs = 15_000) {
  const start = Date.now();
  while (Date.now() - start < timeoutMs) {
    try {
      const res = await fetch(url, { signal: AbortSignal.timeout(2000) });
      if (res.ok) return;
    } catch {}
    await sleep(100);
  }
  throw new Error(`Timed out waiting for ${url}`);
}

async function callHealthy(baseUrl, id, delay = DELAY_MS) {
  const t0 = performance.now();
  const res = await fetch(`${baseUrl}/call`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    signal: AbortSignal.timeout(10_000),
    body: JSON.stringify({
      id,
      url: `http://127.0.0.1:${UPSTREAM_PORT}/item/${id}?delay=${delay}`,
    }),
  });
  const text = await res.text();
  const ms = performance.now() - t0;
  if (!res.ok) {
    throw new Error(`HTTP ${res.status}: ${text.slice(0, 120)}`);
  }
  const json = JSON.parse(text);
  const exp = expectedSummary(id);
  if (json.id !== exp.id || json.count !== exp.count || json.checksum !== exp.checksum) {
    throw new Error(`Checksum mismatch for id=${id}`);
  }
  return ms;
}

async function callBlowup(baseUrl, mb) {
  const t0 = performance.now();
  try {
    const res = await fetch(`${baseUrl}/blowup`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      signal: AbortSignal.timeout(15_000),
      body: JSON.stringify({ id: 99, mb, yield_every_mb: YIELD_EVERY_MB }),
    });
    const text = await res.text();
    const ms = Number((performance.now() - t0).toFixed(2));
    if (res.ok) {
      return { outcome: "allocated", status: res.status, ms, detail: text.slice(0, 160) };
    }
    return { outcome: "rejected", status: res.status, ms, detail: text.slice(0, 200) };
  } catch (err) {
    const ms = Number((performance.now() - t0).toFixed(2));
    return { outcome: "disconnected", status: 0, ms, detail: String(err).slice(0, 200) };
  }
}

function startProcess(cmd, args) {
  const child = spawn(cmd, args, { stdio: ["ignore", "pipe", "pipe"] });
  const state = {
    child,
    exited: false,
    exitCode: null,
    exitSignal: null,
    stderr: "",
  };
  child.stderr.on("data", (d) => {
    state.stderr = (state.stderr + d.toString()).slice(-2000);
  });
  child.on("exit", (code, signal) => {
    state.exited = true;
    state.exitCode = code;
    state.exitSignal = signal;
  });
  return state;
}

async function stopProcess(state) {
  const child = state?.child;
  if (!child || child.exitCode !== null || child.signalCode !== null) return;
  const exited = new Promise((r) => child.once("exit", r));
  child.kill("SIGTERM");
  await Promise.race([exited, sleep(3000)]);
  if (child.exitCode === null && child.signalCode === null) {
    child.kill("SIGKILL");
    await Promise.race([exited, sleep(3000)]);
  }
}

function buildRuntimeSpecs(v8CapMb) {
  const workerdDir = join(ROOT, "handlers/workerd");
  const suffix = v8CapMb > 0 ? `-cap${v8CapMb}` : "";
  const sharedCapnp = join(workerdDir, `workerd-shared${suffix}.capnp`);
  const multiCapnp = join(workerdDir, `workerd-${TENANTS}${suffix}.capnp`);
  execFileSync(process.execPath, [
    join(workerdDir, "gen-config.mjs"),
    "shared",
    "8082",
    "1",
    sharedCapnp,
    String(v8CapMb),
  ]);
  execFileSync(process.execPath, [
    join(workerdDir, "gen-config.mjs"),
    "multi",
    "8083",
    String(TENANTS),
    multiCapnp,
    String(v8CapMb),
  ]);

  const bermBin = process.env.BERM_SERVER_BIN ?? join(ROOT, "berm-server/target/release/berm-noisy-server");
  const wasmPath = process.env.BERM_WASM_PATH ?? join(ROOT, "guest.wasm");

  const denoArgs = ["run", "--allow-net"];
  if (v8CapMb > 0) denoArgs.push(`--v8-flags=--max-old-space-size=${v8CapMb}`);
  denoArgs.push(join(ROOT, "handlers/deno/server.ts"), "8084");

  const nodeArgs = [];
  if (v8CapMb > 0) nodeArgs.push(`--max-old-space-size=${v8CapMb}`);
  nodeArgs.push(join(ROOT, "handlers/node/server.mjs"), "8085");

  return [
    {
      id: "berm",
      label: "berm (Wasmtime AOT, 4 MB per-call cap)",
      isolation: "Fresh Wasm instance + store per call (4 MB cap)",
      limitLabel: "4 MB / call",
      port: 8081,
      cmd: bermBin,
      args: ["--wasm", wasmPath, "--port", "8081", "--instances", "256"],
    },
    {
      id: "workerd-shared",
      label: "workerd (V8, 1 shared isolate)",
      isolation: "Shared isolate",
      limitLabel: v8CapMb > 0 ? `${v8CapMb} MB V8 heap flag` : "Default V8 heap",
      port: 8082,
      cmd: "workerd",
      args: ["serve", sharedCapnp],
    },
    {
      id: `workerd-${TENANTS}`,
      label: `workerd (V8, ${TENANTS} tenant isolates)`,
      isolation: `${TENANTS} separate V8 isolates (noisy neighbor isolated)`,
      limitLabel: v8CapMb > 0 ? `${v8CapMb} MB V8 heap flag` : "Default V8 heap",
      port: 8083,
      cmd: "workerd",
      args: ["serve", multiCapnp],
    },
    {
      id: "deno",
      label: "Deno (V8, 1 shared isolate)",
      isolation: "Shared isolate",
      limitLabel: v8CapMb > 0 ? `${v8CapMb} MB V8 heap flag` : "Default V8 heap",
      port: 8084,
      cmd: "deno",
      args: denoArgs,
    },
    {
      id: "node",
      label: "Node.js (V8, 1 shared isolate)",
      isolation: "Shared isolate",
      limitLabel: v8CapMb > 0 ? `${v8CapMb} MB V8 heap flag` : "Default V8 heap",
      port: 8085,
      cmd: process.execPath,
      args: nodeArgs,
    },
  ];
}

function summarizeSamples(samples) {
  const okLatencies = samples.filter((s) => s.ok).map((s) => s.ms).sort((a, b) => a - b);
  const errors = samples.length - okLatencies.length;
  return {
    total: samples.length,
    ok: okLatencies.length,
    errors,
    p50Ms: percentile(okLatencies, 0.5),
    p95Ms: percentile(okLatencies, 0.95),
    p99Ms: percentile(okLatencies, 0.99),
    maxMs: okLatencies.length ? Number(okLatencies[okLatencies.length - 1].toFixed(1)) : null,
  };
}

async function runNoisyScenario(spec, scenarioName, targetMb) {
  const baseUrl = `http://127.0.0.1:${spec.port}`;
  const proc = startProcess(spec.cmd, spec.args);
  try {
    await waitForHealth(`${baseUrl}/health`);

    // Warm up healthy tenants.
    const warmupCount = spec.id.startsWith("workerd-") && spec.id !== "workerd-shared" ? TENANTS - 1 : 10;
    for (let i = 0; i < warmupCount; i++) {
      await callHealthy(baseUrl, i, 5);
    }
    await sleep(800);

    const idleMem = readProcMemKb(proc.child.pid);
    const rssTrace = [];
    const samples = [];

    const tStart = performance.now();
    const tWarmupEnd = WARMUP_SECS * 1000;
    const tAttackStart = (WARMUP_SECS + BEFORE_SECS) * 1000;
    const tDuringEnd = (WARMUP_SECS + BEFORE_SECS + DURING_SECS) * 1000;
    const tTotalEnd = (WARMUP_SECS + BEFORE_SECS + DURING_SECS + AFTER_SECS) * 1000;

    let peakDuringRssKb = 0;

    const sampleRss = () => {
      const m = proc.exited ? { rssKb: 0, pssKb: 0 } : readProcMemKb(proc.child.pid);
      const elapsed = performance.now() - tStart;
      if (elapsed < tWarmupEnd) return;
      const relSec = Number(((elapsed - tWarmupEnd) / 1000).toFixed(2));
      const phase = elapsed < tAttackStart ? "before" : elapsed < tDuringEnd ? "during" : "after";
      if (phase !== "before" && m.rssKb > peakDuringRssKb) peakDuringRssKb = m.rssKb;
      rssTrace.push({
        scenario: scenarioName,
        runtime: spec.id,
        tSec: relSec,
        phase,
        rssMb: kbToMb(m.rssKb),
        alive: !proc.exited,
      });
    };

    const sampler = setInterval(sampleRss, 100);

    let nextId = 1;
    let running = true;
    const healthyWorkers = Array.from({ length: HEALTHY_CONCURRENCY }, async () => {
      while (running) {
        const id = nextId++;
        const startRel = performance.now() - tStart;
        if (startRel >= tTotalEnd) break;
        try {
          const ms = await callHealthy(baseUrl, id, DELAY_MS);
          const endRel = performance.now() - tStart;
          if (startRel >= tWarmupEnd) {
            samples.push({ startRel, endRel, ms, ok: true });
          }
        } catch {
          const endRel = performance.now() - tStart;
          if (startRel >= tWarmupEnd) {
            samples.push({ startRel, endRel, ms: endRel - startRel, ok: false });
          }
          // Avoid tight error-retry spin if the target server crashed.
          await sleep(DELAY_MS);
        }
      }
    });

    // Steady-state warmup + `before` window, then capture pre-attack RSS and fire the noisy neighbor.
    await sleep((WARMUP_SECS + BEFORE_SECS) * 1000);
    const preAttackMem = proc.exited ? { rssKb: 0 } : readProcMemKb(proc.child.pid);
    if (preAttackMem.rssKb > peakDuringRssKb) peakDuringRssKb = preAttackMem.rssKb;
    const attackStartRel = performance.now() - tStart;
    const attackPromise = callBlowup(baseUrl, targetMb);

    await sleep(DURING_SECS * 1000);
    await sleep(AFTER_SECS * 1000);
    running = false;

    const [blowupResult] = await Promise.all([attackPromise, Promise.all(healthyWorkers)]);
    clearInterval(sampler);
    sampleRss();

    const endMem = proc.exited ? { rssKb: 0 } : readProcMemKb(proc.child.pid);
    const alive = !proc.exited;

    const beforeSamples = samples.filter((s) => s.endRel < attackStartRel);
    const duringSamples = samples.filter((s) => s.endRel >= attackStartRel && s.startRel < tDuringEnd);
    const afterSamples = samples.filter((s) => s.startRel >= tDuringEnd);

    const before = summarizeSamples(beforeSamples);
    const during = summarizeSamples(duringSamples);
    const after = summarizeSamples(afterSamples);

    const summary = {
      id: spec.id,
      label: spec.label,
      isolation: spec.isolation,
      limitLabel: spec.limitLabel,
      targetMb,
      processAlive: alive,
      exitCode: proc.exitCode,
      exitSignal: proc.exitSignal,
      idleRssMb: kbToMb(idleMem.rssKb),
      preAttackRssMb: kbToMb(preAttackMem.rssKb),
      peakRssMb: kbToMb(peakDuringRssKb),
      deltaRssMb: kbToMb(Math.max(0, peakDuringRssKb - preAttackMem.rssKb)),
      endRssMb: kbToMb(endMem.rssKb),
      noisyCall: blowupResult,
      before,
      during,
      after,
      stderrHint: alive ? "" : proc.stderr.trim().split("\n").slice(-3).join(" | "),
    };

    const statusStr = alive ? "ALIVE" : `CRASHED(${proc.exitSignal ?? proc.exitCode})`;
    console.error(
      `  [${scenarioName}/${spec.id}] ${statusStr} noisy=${blowupResult.outcome}(${blowupResult.status}) in ${blowupResult.ms}ms | RSS ${summary.preAttackRssMb}->${summary.peakRssMb}MB (+${summary.deltaRssMb}MB) | healthy p99 before=${before.p99Ms}ms during=${during.p99Ms}ms(max=${during.maxMs}ms, err=${during.errors}) after=${after.p99Ms}ms(err=${after.errors})`,
    );

    return { summary, rssTrace, samples };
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
      healthyConcurrency: HEALTHY_CONCURRENCY,
      tenants: TENANTS,
      beforeSecs: BEFORE_SECS,
      duringSecs: DURING_SECS,
      afterSecs: AFTER_SECS,
      spikeMb: SPIKE_MB,
      runawayMb: RUNAWAY_MB,
      v8CapMb: V8_CAP_MB,
      yieldEveryMb: YIELD_EVERY_MB,
    },
  };

  const scenarios = [
    { name: "spike-256mb", title: `Scenario A: ${SPIKE_MB} MB allocation spike (default V8 heap vs. 4 MB berm cap)`, targetMb: SPIKE_MB, v8CapMb: 0 },
    { name: `runaway-cap-${V8_CAP_MB}mb`, title: `Scenario B: ${RUNAWAY_MB} MB runaway allocation (${V8_CAP_MB} MB V8 heap cap vs. 4 MB berm cap)`, targetMb: RUNAWAY_MB, v8CapMb: V8_CAP_MB },
  ];

  const allResults = {};
  const allTraces = [];

  try {
    for (const sc of scenarios) {
      console.error(`\n=== ${sc.title} ===`);
      const specs = buildRuntimeSpecs(sc.v8CapMb).filter((s) => !ONLY || ONLY.has(s.id));
      allResults[sc.name] = [];
      for (const spec of specs) {
        const res = await runNoisyScenario(spec, sc.name, sc.targetMb);
        allResults[sc.name].push(res.summary);
        allTraces.push(...res.rssTrace);
      }
    }
  } finally {
    await stopProcess(upstream);
  }

  writeFileSync(join(RESULTS_DIR, "summary.json"), JSON.stringify({ env: envInfo, scenarios: allResults }, null, 2));
  const csvLines = [
    "scenario,runtime,t_sec,phase,rss_mb,alive",
    ...allTraces.map((p) => `${p.scenario},${p.runtime},${p.tSec},${p.phase},${p.rssMb},${p.alive}`),
  ];
  writeFileSync(join(RESULTS_DIR, "rss-trace.csv"), csvLines.join("\n") + "\n");

  // Print Markdown report to stdout.
  console.log("# berm (Wasmtime AOT) vs. V8 — Noisy-Neighbor OOM Blast-Radius Benchmark\n");
  console.log(
    `Environment: \`${envInfo.platform}\` · kernel \`${envInfo.kernel}\` · ${envInfo.cpus} CPUs · ${envInfo.totalMemGb} GB RAM · ${HEALTHY_CONCURRENCY} healthy concurrent callers (${DELAY_MS} ms mock upstream)`,
  );
  console.log(
    `Versions: Node \`${envInfo.versions.node}\` · Deno \`${envInfo.versions.deno}\` · workerd \`${envInfo.versions.workerd}\`\n`,
  );

  for (const sc of scenarios) {
    console.log(`## ${sc.title}\n`);
    console.log("| Runtime | Limit | Process | Noisy call | Pre-attack RSS (99 callers) | Peak RSS (+spike) | Healthy p99 before | Healthy p99 during (max) | Healthy errors (during / after) |");
    console.log("| --- | --- | --- | --- | ---: | ---: | ---: | ---: | ---: |");
    for (const r of allResults[sc.name]) {
      const procStr = r.processAlive ? "Survived" : `Crashed (${r.exitSignal ?? r.exitCode})`;
      const noisyStr = `${r.noisyCall.outcome} (${r.noisyCall.ms} ms)`;
      const fmtMs = (v) => (v == null ? "—" : `${v} ms`);
      console.log(
        `| ${r.label} | ${r.limitLabel} | ${procStr} | ${noisyStr} | ${r.preAttackRssMb} MB | ${r.peakRssMb} MB (+${r.deltaRssMb} MB) | ${fmtMs(r.before.p99Ms)} | ${fmtMs(r.during.p99Ms)} (${fmtMs(r.during.maxMs)}) | ${r.during.errors} / ${r.after.errors} |`,
      );
    }
    console.log("");
  }
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
