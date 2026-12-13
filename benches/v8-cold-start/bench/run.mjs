import { spawn, execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import os from "node:os";

const ROOT = resolve(dirname(new URL(import.meta.url).pathname), "..");
const RESULTS_DIR = process.env.RESULTS_DIR ?? join(ROOT, "results");
const SERVICES_DIR = process.env.SERVICES_DIR ?? join(ROOT, "services");
const SERVICES = Number(process.env.SERVICES ?? "1000");
const CURVE_SERVICES = Number(process.env.CURVE_SERVICES ?? "10");
const CURVE_CALLS = Number(process.env.CURVE_CALLS ?? "1000");
const DOCS_COUNT = Number(process.env.DOCS_COUNT ?? "120");
const ONLY = process.env.ONLY ? new Set(process.env.ONLY.split(",")) : null;

const CHECKPOINTS = [1, 2, 3, 5, 10, 20, 50, 100, 250, 500, 1000].filter((c) => c <= CURVE_CALLS);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const VOCAB = [
  "rust", "wasm", "agent", "memory", "sqlite", "isolate", "latency", "mcp",
  "tool", "budget", "sandbox", "runtime", "cache", "cold", "warm", "jit",
  "aot", "worker", "tenant", "query", "schema", "stream", "token", "vector",
  "index", "parse", "rank", "score", "store", "cloud", "edge", "host",
];

function buildPayload() {
  const docs = [];
  for (let i = 0; i < DOCS_COUNT; i++) {
    const titleWords = [];
    for (let j = 0; j < 5; j++) {
      titleWords.push(VOCAB[(i * 7 + j * 11) % VOCAB.length]);
    }
    const bodyWords = [];
    for (let j = 0; j < 20; j++) {
      bodyWords.push(VOCAB[(i * 13 + j * 5 + (i % 3)) % VOCAB.length]);
    }
    docs.push({
      id: i,
      title: `doc-${i} ${titleWords.join(" ")}`,
      body: bodyWords.join(" "),
      tags: [
        VOCAB[(i * 3) % VOCAB.length],
        VOCAB[(i * 5 + 1) % VOCAB.length],
        `tier-${i % 4}`,
      ],
      priority: (i % 5) + 1,
    });
  }
  return {
    query: "rust wasm agent memory",
    top_k: 10,
    min_score: 20,
    docs,
  };
}

function expectedRank(serviceId, payload) {
  const salt = `CRABTALK_BENCH_SERVICE_SALT_${String(serviceId).padStart(4, "0")}`;
  let saltSum = 0;
  for (let i = 0; i < salt.length; i++) saltSum += salt.charCodeAt(i);
  const qTokens = payload.query.trim().toLowerCase().split(/\s+/);
  const scored = [];
  for (const doc of payload.docs) {
    let score = doc.priority * 10;
    for (const tok of doc.title.trim().toLowerCase().split(/\s+/)) {
      for (const qt of qTokens) if (tok === qt) score += 25;
    }
    for (const tok of doc.body.trim().toLowerCase().split(/\s+/)) {
      for (const qt of qTokens) if (tok === qt) score += 5;
    }
    for (const tag of doc.tags) {
      const t = tag.toLowerCase();
      for (const qt of qTokens) if (t === qt) score += 15;
    }
    score += (saltSum + doc.id) % 7;
    if (score >= payload.min_score) scored.push([doc.id, score]);
  }
  scored.sort((a, b) => (b[1] - a[1]) || (a[0] - b[0]));
  const take = Math.min(payload.top_k, scored.length);
  const top_ids = scored.slice(0, take).map(([id]) => id);
  let checksum = saltSum;
  for (let idx = 0; idx < take; idx++) {
    const [id, score] = scored[idx];
    checksum += (idx + 1) * (id * 31 + score);
  }
  return { service: salt, matched: scored.length, top_ids, checksum };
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
      return { rssKb: get("Rss"), pssKb: get("Pss"), privateDirtyKb: get("Private_Dirty") };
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

function percentile(values, p) {
  if (!values.length) return 0;
  const sorted = [...values].sort((a, b) => a - b);
  const idx = Math.min(sorted.length - 1, Math.floor((sorted.length - 1) * p));
  return Number(sorted[idx].toFixed(2));
}

function median(values) {
  if (!values.length) return 0;
  const sorted = [...values].sort((a, b) => a - b);
  const mid = Math.floor(sorted.length / 2);
  const val = sorted.length % 2 ? sorted[mid] : (sorted[mid - 1] + sorted[mid]) / 2;
  return Number(val.toFixed(2));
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
      console.error(`[${cmd}] exited code=${code} signal=${signal}: ${stderr.slice(-500)}`);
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

async function waitForHealth(url, timeoutMs = 120_000) {
  const start = performance.now();
  while (performance.now() - start < timeoutMs) {
    try {
      const res = await fetch(url, { signal: AbortSignal.timeout(2000) });
      if (res.ok) return Number((performance.now() - start).toFixed(1));
    } catch {}
    await sleep(50);
  }
  throw new Error(`Timed out waiting for ${url}`);
}

async function callService(baseUrl, id, payloadJson, expected) {
  const t0 = performance.now();
  const res = await fetch(`${baseUrl}/svc/${id}`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    signal: AbortSignal.timeout(30_000),
    body: payloadJson,
  });
  const text = await res.text();
  const ms = performance.now() - t0;
  if (!res.ok) {
    throw new Error(`HTTP ${res.status} on /svc/${id}: ${text.slice(0, 200)}`);
  }
  if (expected) {
    const json = JSON.parse(text);
    if (
      json.service !== expected.service ||
      json.matched !== expected.matched ||
      json.checksum !== expected.checksum
    ) {
      throw new Error(
        `Mismatch on /svc/${id}: got ${text.slice(0, 200)}, expected ${JSON.stringify(expected)}`,
      );
    }
  }
  return ms;
}

function buildRuntimeSpecs(serviceCount) {
  const workerdDir = join(ROOT, "handlers/workerd");
  const sharedCapnp = join(workerdDir, `workerd-shared-${serviceCount}.capnp`);
  const multiCapnp = join(workerdDir, `workerd-multi-${serviceCount}.capnp`);
  execFileSync(process.execPath, [
    join(workerdDir, "gen-config.mjs"),
    "shared",
    "8082",
    String(serviceCount),
    SERVICES_DIR,
    sharedCapnp,
  ]);
  execFileSync(process.execPath, [
    join(workerdDir, "gen-config.mjs"),
    "multi",
    "8083",
    String(serviceCount),
    SERVICES_DIR,
    multiCapnp,
  ]);

  const bermBin = process.env.BERM_SERVER_BIN ?? join(ROOT, "berm-server/target/release/berm-cold-server");
  const wasmPath = process.env.BERM_WASM_PATH ?? join(ROOT, "guest.wasm");

  return [
    {
      id: "berm",
      label: "berm (Wasmtime AOT, per-call instance)",
      isolation: "Fresh Wasm store per call (4 MB cap)",
      port: 8081,
      cmd: bermBin,
      args: ["--wasm", wasmPath, "--port", "8081", "--services", String(serviceCount), "--code-cache-mb", "4096"],
    },
    {
      id: "workerd-shared",
      label: "workerd (V8, 1 shared isolate)",
      isolation: "Shared isolate (no per-tenant isolation)",
      port: 8082,
      cmd: "workerd",
      args: ["serve", sharedCapnp],
    },
    {
      id: "workerd-multi",
      label: `workerd (V8, ${serviceCount} tenant isolates)`,
      isolation: `${serviceCount} separate V8 isolates`,
      port: 8083,
      cmd: "workerd",
      args: ["serve", multiCapnp],
    },
    {
      id: "deno",
      label: "Deno (V8, 1 shared isolate)",
      isolation: "Shared isolate (no per-tenant isolation)",
      port: 8084,
      cmd: "deno",
      args: ["run", "--allow-net", "--allow-read", join(ROOT, "handlers/deno/server.ts"), "8084", SERVICES_DIR],
    },
    {
      id: "node",
      label: "Node.js (V8, 1 shared isolate)",
      isolation: "Shared isolate (no per-tenant isolation)",
      port: 8085,
      cmd: process.execPath,
      args: [join(ROOT, "handlers/node/server.mjs"), "8085", SERVICES_DIR],
    },
  ];
}

async function runWarmupCurve(spec, payload, payloadJson) {
  const baseUrl = `http://127.0.0.1:${spec.port}`;
  const proc = startProcess(spec.cmd, spec.args);
  try {
    await waitForHealth(`${baseUrl}/health`);
    // Warm up client HTTP connection on /health only (services remain 100% cold).
    for (let i = 0; i < 5; i++) {
      await fetch(`${baseUrl}/health`);
    }

    const byCheckpoint = new Map(CHECKPOINTS.map((c) => [c, []]));
    for (let s = 0; s < CURVE_SERVICES; s++) {
      const exp = expectedRank(s, payload);
      for (let c = 1; c <= CURVE_CALLS; c++) {
        const verify = c === 1 || c === CURVE_CALLS ? exp : null;
        const ms = await callService(baseUrl, s, payloadJson, verify);
        if (byCheckpoint.has(c)) {
          byCheckpoint.get(c).push(ms);
        }
      }
    }

    const curve = CHECKPOINTS.map((callNum) => {
      const vals = byCheckpoint.get(callNum);
      return {
        callNum,
        medianMs: median(vals),
        p90Ms: percentile(vals, 0.9),
      };
    });
    const at = (n) => curve.find((p) => p.callNum === n)?.medianMs ?? null;
    const ratio = at(1) && at(CURVE_CALLS) ? Number((at(1) / at(CURVE_CALLS)).toFixed(2)) : null;
    console.error(
      `  [curve/${spec.id}] Call#1=${at(1)}ms Call#10=${at(10)}ms Call#100=${at(100)}ms Call#${CURVE_CALLS}=${at(CURVE_CALLS)}ms (cliff=${ratio}x)`,
    );
    return { curve, call1Ms: at(1), call10Ms: at(10), call100Ms: at(100), callLastMs: at(CURVE_CALLS), cliffRatio: ratio };
  } finally {
    await stopProcess(proc);
  }
}

async function runLongTail(spec, payload, payloadJson) {
  const baseUrl = `http://127.0.0.1:${spec.port}`;
  const proc = startProcess(spec.cmd, spec.args);
  try {
    const bootMs = await waitForHealth(`${baseUrl}/health`, 180_000);
    await sleep(300);
    const startupMem = readProcMemKb(proc.child.pid);

    for (let i = 0; i < 5; i++) {
      await fetch(`${baseUrl}/health`);
    }

    const latencies = [];
    let peakRssKb = startupMem.rssKb;
    let peakPssKb = startupMem.pssKb;
    let failedAt = null;
    let failReason = "";
    const t0 = performance.now();
    for (let s = 0; s < SERVICES; s++) {
      const exp = expectedRank(s, payload);
      try {
        const ms = await callService(baseUrl, s, payloadJson, exp);
        latencies.push(ms);
      } catch (err) {
        failedAt = s;
        const stderrLines = proc.getStderr().trim().split("\n").slice(-3).join(" | ");
        failReason = stderrLines || String(err).slice(0, 200);
        break;
      }
      if ((s + 1) % 25 === 0) {
        const m = readProcMemKb(proc.child.pid);
        if (m.rssKb > peakRssKb) peakRssKb = m.rssKb;
        if (m.pssKb > peakPssKb) peakPssKb = m.pssKb;
      }
    }
    const totalWallMs = Number((performance.now() - t0).toFixed(1));
    await sleep(300);
    const afterMem = failedAt === null ? readProcMemKb(proc.child.pid) : { rssKb: peakRssKb, pssKb: peakPssKb };
    if (afterMem.rssKb > peakRssKb) peakRssKb = afterMem.rssKb;
    if (afterMem.pssKb > peakPssKb) peakPssKb = afterMem.pssKb;

    const completed = latencies.length;
    const summary = {
      services: SERVICES,
      completed,
      crashed: failedAt !== null,
      failedAt,
      failReason,
      bootMs,
      startupRssMb: kbToMb(startupMem.rssKb),
      afterRssMb: kbToMb(afterMem.rssKb),
      peakRssMb: kbToMb(peakRssKb),
      afterPssMb: kbToMb(afterMem.pssKb),
      deltaRssMb: kbToMb(Math.max(0, peakRssKb - startupMem.rssKb)),
      kbPerService: completed > 0 ? Number((peakRssKb / completed).toFixed(1)) : 0,
      call1P50Ms: percentile(latencies, 0.5),
      call1P95Ms: percentile(latencies, 0.95),
      call1P99Ms: percentile(latencies, 0.99),
      call1MaxMs: percentile(latencies, 1.0),
      totalWallMs,
    };
    if (summary.crashed) {
      console.error(
        `  [longtail/${spec.id}] CRASHED at svc ${failedAt}/${SERVICES}: Call#1 p50=${summary.call1P50Ms}ms | peak RSS=${summary.peakRssMb}MB (${summary.kbPerService} KB/svc) | ${failReason.slice(0, 140)}`,
      );
    } else {
      console.error(
        `  [longtail/${spec.id}] N=${SERVICES}: boot=${bootMs}ms | Call#1 p50=${summary.call1P50Ms}ms p99=${summary.call1P99Ms}ms wall=${totalWallMs}ms | RSS ${summary.startupRssMb}->${summary.afterRssMb}MB (${summary.kbPerService} KB/svc)`,
      );
    }
    return summary;
  } finally {
    await stopProcess(proc);
  }
}

async function main() {
  mkdirSync(RESULTS_DIR, { recursive: true });

  console.error(`Generating ${SERVICES} distinct JS service modules in ${SERVICES_DIR}...`);
  execFileSync(process.execPath, [join(ROOT, "handlers/gen-services.mjs"), String(SERVICES), SERVICES_DIR]);

  const payload = buildPayload();
  const payloadJson = JSON.stringify(payload);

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
      services: SERVICES,
      curveServices: CURVE_SERVICES,
      curveCalls: CURVE_CALLS,
      docsCount: DOCS_COUNT,
      payloadBytes: Buffer.byteLength(payloadJson),
    },
  };

  console.error(`\n=== Scenario A: Call #1 -> #${CURVE_CALLS} warmup curve (median of ${CURVE_SERVICES} distinct cold services) ===`);
  const curveSpecs = buildRuntimeSpecs(CURVE_SERVICES).filter((s) => !ONLY || ONLY.has(s.id));
  const curveResults = [];
  for (const spec of curveSpecs) {
    const res = await runWarmupCurve(spec, payload, payloadJson);
    curveResults.push({ id: spec.id, label: spec.label, isolation: spec.isolation, ...res });
  }

  console.error(`\n=== Scenario B: ${SERVICES} distinct long-tail services invoked once each (Call #1 x ${SERVICES} + RSS) ===`);
  const longTailSpecs = buildRuntimeSpecs(SERVICES).filter((s) => !ONLY || ONLY.has(s.id));
  const longTailResults = [];
  for (const spec of longTailSpecs) {
    const res = await runLongTail(spec, payload, payloadJson);
    longTailResults.push({ id: spec.id, label: spec.label, isolation: spec.isolation, ...res });
  }

  writeFileSync(
    join(RESULTS_DIR, "summary.json"),
    JSON.stringify({ env: envInfo, curve: curveResults, longTail: longTailResults }, null, 2),
  );

  const curveCsv = [
    "runtime,call_num,median_ms,p90_ms",
    ...curveResults.flatMap((r) => r.curve.map((p) => `${r.id},${p.callNum},${p.medianMs},${p.p90Ms}`)),
  ];
  writeFileSync(join(RESULTS_DIR, "warmup-curve.csv"), curveCsv.join("\n") + "\n");

  // Print Markdown report to stdout.
  console.log("# berm (Wasmtime AOT) vs. V8 — Call #1 vs. Call #1,000 & Long-Tail Services\n");
  console.log(
    `Environment: \`${envInfo.platform}\` · kernel \`${envInfo.kernel}\` · ${envInfo.cpus} CPUs · ${envInfo.totalMemGb} GB RAM · ${DOCS_COUNT} docs (${(envInfo.params.payloadBytes / 1024).toFixed(1)} KB JSON input)`,
  );
  console.log(
    `Versions: Node \`${envInfo.versions.node}\` · Deno \`${envInfo.versions.deno}\` · workerd \`${envInfo.versions.workerd}\`\n`,
  );

  console.log(`## Scenario A: Warmup curve — Call #1 to Call #${CURVE_CALLS} (median across ${CURVE_SERVICES} distinct services)\n`);
  console.log(`| Runtime | Isolation | Call #1 | Call #10 | Call #100 | Call #${CURVE_CALLS} | Cold/warm ratio |`);
  console.log("| --- | --- | ---: | ---: | ---: | ---: | ---: |");
  for (const r of curveResults) {
    console.log(
      `| ${r.label} | ${r.isolation} | ${r.call1Ms} ms | ${r.call10Ms} ms | ${r.call100Ms} ms | ${r.callLastMs} ms | ${r.cliffRatio}× |`,
    );
  }

  console.log(`\n## Scenario B: ${SERVICES} distinct services invoked once each (all Call #1)\n`);
  console.log(`| Runtime | Isolation | Completed | Call #1 p50 | Call #1 p99 | Total wall | Startup RSS | Peak/Post RSS | KB / service |`);
  console.log("| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |");
  for (const r of longTailResults) {
    const compStr = r.crashed ? `${r.completed}/${r.services} (OOM)` : `${r.completed}/${r.services}`;
    const wallStr = r.crashed ? "—" : `${(r.totalWallMs / 1000).toFixed(2)} s`;
    console.log(
      `| ${r.label} | ${r.isolation} | ${compStr} | ${r.call1P50Ms} ms | ${r.call1P99Ms} ms | ${wallStr} | ${r.startupRssMb} MB | ${r.peakRssMb} MB | ${r.kbPerService} KB |`,
    );
  }
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
