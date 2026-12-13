import { spawn, execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import os from "node:os";

const ROOT = resolve(dirname(new URL(import.meta.url).pathname), "..");
const RESULTS_DIR = process.env.RESULTS_DIR ?? join(ROOT, "results");
const REPLAY_PORT = Number(process.env.REPLAY_PORT ?? "9000");
const SITES = Number(process.env.SITES ?? "1018");
const CONCURRENCY = Number(process.env.CONCURRENCY ?? "32");
const IO_DELAY_MS = Number(process.env.IO_DELAY_MS ?? "20");
const IO_CONCURRENCY = Number(process.env.IO_CONCURRENCY ?? "64");
const ONLY = process.env.ONLY ? new Set(process.env.ONLY.split(",")) : null;

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const CLK_TCK = (() => {
  try {
    return Number(execFileSync("getconf", ["CLK_TCK"], { encoding: "utf8" }).trim()) || 100;
  } catch {
    return 100;
  }
})();

function readProcMemKb(pid) {
  const rollup = `/proc/${pid}/smaps_rollup`;
  if (existsSync(rollup)) {
    try {
      const text = readFileSync(rollup, "utf8");
      const get = (key) => {
        const m = text.match(new RegExp(`^${key}:\\s+(\\d+)\\s+kB`, "m"));
        return m ? Number(m[1]) : 0;
      };
      return { rssKb: get("Rss"), pssKb: get("Pss") };
    } catch {
      return { rssKb: 0, pssKb: 0 };
    }
  }
  return { rssKb: 0, pssKb: 0 };
}

function readProcCpuSec(pid) {
  const statPath = `/proc/${pid}/stat`;
  if (!existsSync(statPath)) return 0;
  try {
    const text = readFileSync(statPath, "utf8");
    const rparen = text.lastIndexOf(")");
    const fields = text.slice(rparen + 2).trim().split(/\s+/);
    // utime is field 14 (index 11 after comm), stime is field 15 (index 12 after comm).
    const utime = Number(fields[11]) || 0;
    const stime = Number(fields[12]) || 0;
    return (utime + stime) / CLK_TCK;
  } catch {
    return 0;
  }
}

function kbToMb(kb) {
  return Number((kb / 1024).toFixed(2));
}

function percentile(values, p) {
  if (!values.length) return 0;
  const sorted = [...values].sort((a, b) => a - b);
  const idx = Math.min(sorted.length - 1, Math.floor((sorted.length - 1) * p));
  return Number(sorted[idx].toFixed(2));
}

function versionOf(cmd, args) {
  try {
    return execFileSync(cmd, args, { encoding: "utf8" }).trim().split("\n")[0];
  } catch {
    return "unknown";
  }
}

function startProcess(cmd, args) {
  const child = spawn(cmd, args, { stdio: ["ignore", "pipe", "pipe"] });
  let stderr = "";
  child.stderr.on("data", (d) => {
    stderr = (stderr + d.toString()).slice(-2000);
  });
  child.on("exit", (code, signal) => {
    if ((code && code !== 0) || (signal && !child.killed)) {
      console.error(`[${cmd}] exited code=${code} signal=${signal}: ${stderr.slice(-400)}`);
    }
  });
  return { child, getStderr: () => stderr };
}

async function stopProcess(proc) {
  const child = proc?.child;
  if (!child || child.exitCode !== null || child.signalCode !== null) return;
  const exited = new Promise((r) => child.once("exit", r));
  child.kill("SIGTERM");
  await Promise.race([exited, sleep(3000)]);
  if (child.exitCode === null && child.signalCode === null) {
    child.kill("SIGKILL");
    await Promise.race([exited, sleep(3000)]);
  }
}

async function waitForHealth(url, timeoutMs = 20_000) {
  const start = Date.now();
  while (Date.now() - start < timeoutMs) {
    try {
      const res = await fetch(url, { signal: AbortSignal.timeout(2000) });
      if (res.ok) return;
    } catch {}
    await sleep(50);
  }
  throw new Error(`Timed out waiting for ${url}`);
}

function reportMask(report) {
  let mask = 0;
  for (let i = 0; i < report.checks.length; i++) {
    if (report.checks[i].passed) mask |= 1 << i;
  }
  return mask;
}

async function auditOne(baseUrl, siteId) {
  const site = `http://site-${String(siteId).padStart(4, "0")}/`;
  const t0 = performance.now();
  const res = await fetch(`${baseUrl}/audit`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    signal: AbortSignal.timeout(30_000),
    body: JSON.stringify({ site }),
  });
  const text = await res.text();
  const ms = performance.now() - t0;
  if (!res.ok) {
    throw new Error(`HTTP ${res.status} on ${site}: ${text.slice(0, 200)}`);
  }
  const report = JSON.parse(text);
  return {
    siteId,
    ms,
    passed: report.score.passed,
    mask: reportMask(report),
  };
}

function buildRuntimeSpecs() {
  const workerdDir = join(ROOT, "handlers/workerd");
  const capnp = join(workerdDir, "workerd-aeo.capnp");
  execFileSync(process.execPath, [join(workerdDir, "gen-config.mjs"), "8082", String(REPLAY_PORT), capnp]);

  const bermBin = process.env.BERM_SERVER_BIN ?? join(ROOT, "berm-server/target/release/berm-aeo-server");
  const wasmPath = process.env.BERM_WASM_PATH ?? join(ROOT, "aeo.wasm");
  const replayOrigin = `http://127.0.0.1:${REPLAY_PORT}`;

  return [
    {
      id: "berm",
      label: "berm (unmodified crabtalk/aeo Wasm AOT)",
      isolation: "Fresh Wasm store per call",
      port: 8081,
      cmd: bermBin,
      args: ["--wasm", wasmPath, "--port", "8081", "--replay-port", String(REPLAY_PORT), "--instances", "128"],
    },
    {
      id: "workerd",
      label: "workerd (V8, 1 shared isolate)",
      isolation: "Shared isolate (JS port)",
      port: 8082,
      cmd: "workerd",
      args: ["serve", capnp],
    },
    {
      id: "deno",
      label: "Deno (V8, 1 shared isolate)",
      isolation: "Shared isolate (JS port)",
      port: 8084,
      cmd: "deno",
      args: ["run", "--allow-net", join(ROOT, "handlers/deno/server.ts"), "8084", replayOrigin],
    },
    {
      id: "node",
      label: "Node.js (V8, 1 shared isolate)",
      isolation: "Shared isolate (JS port)",
      port: 8085,
      cmd: process.execPath,
      args: [join(ROOT, "handlers/node/server.mjs"), "8085", replayOrigin],
    },
  ];
}

async function runReplayBatch(spec, concurrency, referenceMasks) {
  const baseUrl = `http://127.0.0.1:${spec.port}`;
  const proc = startProcess(spec.cmd, spec.args);
  try {
    await waitForHealth(`${baseUrl}/health`);

    // Warm up 5 sites before measuring the full 1,018-site batch.
    for (let i = 0; i < 5; i++) {
      await auditOne(baseUrl, i);
    }
    await sleep(300);

    const baselineMem = readProcMemKb(proc.child.pid);
    const cpuBefore = readProcCpuSec(proc.child.pid);
    let peakRssKb = baselineMem.rssKb;
    let peakPssKb = baselineMem.pssKb;

    const sampler = setInterval(() => {
      const m = readProcMemKb(proc.child.pid);
      if (m.rssKb > peakRssKb) peakRssKb = m.rssKb;
      if (m.pssKb > peakPssKb) peakPssKb = m.pssKb;
    }, 50);

    let nextId = 0;
    const latencies = new Array(SITES);
    const masks = new Array(SITES);
    const scores = new Array(SITES);
    let mismatches = 0;
    const mismatchExamples = [];

    const t0 = performance.now();
    const workers = Array.from({ length: concurrency }, async () => {
      while (true) {
        const id = nextId++;
        if (id >= SITES) break;
        const r = await auditOne(baseUrl, id);
        latencies[id] = r.ms;
        masks[id] = r.mask;
        scores[id] = r.passed;
        if (referenceMasks && referenceMasks[id] !== r.mask) {
          mismatches++;
          if (mismatchExamples.length < 5) {
            mismatchExamples.push({ id, expected: referenceMasks[id], got: r.mask });
          }
        }
      }
    });
    await Promise.all(workers);
    const wallSec = Number(((performance.now() - t0) / 1000).toFixed(2));
    clearInterval(sampler);

    const endMem = readProcMemKb(proc.child.pid);
    if (endMem.rssKb > peakRssKb) peakRssKb = endMem.rssKb;
    if (endMem.pssKb > peakPssKb) peakPssKb = endMem.pssKb;
    const cpuSec = Number(Math.max(0, readProcCpuSec(proc.child.pid) - cpuBefore).toFixed(2));

    const avgScore = Number((scores.reduce((a, b) => a + b, 0) / SITES).toFixed(2));
    const nineOfNine = scores.filter((s) => s === 9).length;

    const summary = {
      id: spec.id,
      label: spec.label,
      isolation: spec.isolation,
      sites: SITES,
      concurrency,
      wallSec,
      cpuSec,
      cpuMsPerSite: Number(((cpuSec * 1000) / SITES).toFixed(2)),
      baselineRssMb: kbToMb(baselineMem.rssKb),
      peakRssMb: kbToMb(peakRssKb),
      peakPssMb: kbToMb(peakPssKb),
      p50Ms: percentile(latencies, 0.5),
      p99Ms: percentile(latencies, 0.99),
      avgScore,
      nineOfNine,
      mismatches,
      mismatchExamples,
    };

    console.error(
      `  [${spec.id}] wall=${wallSec}s cpu=${cpuSec}s (${summary.cpuMsPerSite}ms/site) | RSS ${summary.baselineRssMb}->${summary.peakRssMb}MB | p50=${summary.p50Ms}ms p99=${summary.p99Ms}ms | avg=${avgScore}/9 (9/9: ${nineOfNine}) parity_mismatches=${mismatches}`,
    );
    return { summary, masks };
  } finally {
    await stopProcess(proc);
  }
}

async function runScenario(name, delayMs, concurrency, specs) {
  const replay = startProcess(process.execPath, [
    join(ROOT, "bench/replay-server.mjs"),
    String(REPLAY_PORT),
    String(delayMs),
  ]);
  try {
    await waitForHealth(`http://127.0.0.1:${REPLAY_PORT}/health`);
    let referenceMasks = null;
    const results = [];
    for (const spec of specs) {
      const { summary, masks } = await runReplayBatch(spec, concurrency, referenceMasks);
      if (!referenceMasks) referenceMasks = masks;
      results.push(summary);
    }
    const statsRes = await fetch(`http://127.0.0.1:${REPLAY_PORT}/stats`);
    const stats = await statsRes.json();
    return { name, delayMs, concurrency, totalHttpRequests: stats.totalRequests, results };
  } finally {
    await stopProcess(replay);
  }
}

async function main() {
  mkdirSync(RESULTS_DIR, { recursive: true });
  const specs = buildRuntimeSpecs().filter((s) => !ONLY || ONLY.has(s.id));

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
      sites: SITES,
      localConcurrency: CONCURRENCY,
      ioDelayMs: IO_DELAY_MS,
      ioConcurrency: IO_CONCURRENCY,
    },
  };

  console.error(`\n=== Scenario A: ${SITES}-site local replay (0 ms delay, concurrency ${CONCURRENCY}) ===`);
  const local = await runScenario("local-0ms", 0, CONCURRENCY, specs);

  console.error(`\n=== Scenario B: ${SITES}-site realistic edge replay (${IO_DELAY_MS} ms delay, concurrency ${IO_CONCURRENCY}) ===`);
  const edge = await runScenario(`edge-${IO_DELAY_MS}ms`, IO_DELAY_MS, IO_CONCURRENCY, specs);

  const output = { env: envInfo, scenarios: { local, edge } };
  writeFileSync(join(RESULTS_DIR, "summary.json"), JSON.stringify(output, null, 2));

  console.log(`# berm (unmodified crabtalk/aeo Wasm AOT) vs. V8 — ${SITES}-Site YC Audit Replay\n`);
  console.log(
    `Environment: \`${envInfo.platform}\` · kernel \`${envInfo.kernel}\` · ${envInfo.cpus} CPUs · ${envInfo.totalMemGb} GB RAM`,
  );
  console.log(
    `Versions: Node \`${envInfo.versions.node}\` · Deno \`${envInfo.versions.deno}\` · workerd \`${envInfo.versions.workerd}\`\n`,
  );

  for (const sc of [local, edge]) {
    const reqsPerRun = Math.round(sc.totalHttpRequests / sc.results.length);
    console.log(`## ${sc.name} (${SITES} sites · ~${reqsPerRun.toLocaleString()} HTTP requests/run · ${sc.delayMs} ms delay · concurrency ${sc.concurrency})\n`);
    console.log("| Runtime | Isolation | Wall time | Process CPU | CPU / site | Peak RSS | p50 / site | p99 / site | Score parity |");
    console.log("| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |");
    for (const r of sc.results) {
      const parity = r.mismatches === 0 ? `${SITES}/${SITES} exact` : `${r.mismatches} diff`;
      console.log(
        `| ${r.label} | ${r.isolation} | ${r.wallSec} s | ${r.cpuSec} s | ${r.cpuMsPerSite} ms | ${r.peakRssMb} MB | ${r.p50Ms} ms | ${r.p99Ms} ms | ${parity} |`,
      );
    }
    console.log("");
  }
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
