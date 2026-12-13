import { basename, dirname, join, relative } from "node:path";
import { writeFileSync } from "node:fs";

const mode = process.argv[2] ?? "shared";
const port = Number(process.argv[3] ?? "8082");
const count = Number(process.argv[4] ?? "1000");
const servicesDir = process.argv[5];
const outPath = process.argv[6] ?? join(dirname(new URL(import.meta.url).pathname), `workerd-${mode}-${count}.capnp`);

const outDir = dirname(outPath);
const relServices = relative(outDir, servicesDir);

if (mode === "shared") {
  // One shared V8 isolate embedding all `count` distinct ES modules, lazily imported on first call.
  const routerFile = basename(outPath).replace(/\.capnp$/, ".router.mjs");
  const routerPath = join(outDir, routerFile);
  const cases = Array.from({ length: count }, (_, i) => `    case ${i}: return import("./svc-${i}.mjs");`).join("\n");
  const routerCode = `const cache = new Map();
function load(id) {
  switch (id) {
${cases}
    default: return null;
  }
}

export default {
  async fetch(request) {
    const url = new URL(request.url);
    if (url.pathname === "/health") return new Response("ok");
    const m = url.pathname.match(/^\\/svc\\/(\\d+)$/);
    if (!m || request.method !== "POST") return new Response("not found", { status: 404 });
    const id = Number(m[1]);
    let mod = cache.get(id);
    if (!mod) {
      const p = load(id);
      if (!p) return new Response("unknown service", { status: 404 });
      mod = await p;
      cache.set(id, mod);
    }
    const input = await request.json();
    return Response.json(mod.rank(input));
  },
};
`;
  writeFileSync(routerPath, routerCode);

  const moduleLines = Array.from(
    { length: count },
    (_, i) => `    (name = "svc-${i}.mjs", esModule = embed "${relServices}/svc-${i}.mjs"),`,
  ).join("\n");

  const capnp = `using Workerd = import "/workerd/workerd.capnp";

const config :Workerd.Config = (
  services = [
    (name = "main", worker = .mainWorker),
  ],
  sockets = [
    (name = "http", address = "127.0.0.1:${port}", http = (), service = "main"),
  ],
);

const mainWorker :Workerd.Worker = (
  modules = [
    (name = "router", esModule = embed "${routerFile}"),
${moduleLines}
  ],
  compatibilityDate = "2025-01-01",
);
`;
  writeFileSync(outPath, capnp);
} else {
  // `count` separate V8 isolates inside one workerd process.
  const bindings = Array.from({ length: count }, (_, i) => `    (name = "S${i}", service = "svc-${i}"),`).join("\n");
  const tenantServices = Array.from({ length: count }, (_, i) => `    (name = "svc-${i}", worker = .svcWorker${i}),`).join("\n");
  const tenantWorkers = Array.from(
    { length: count },
    (_, i) => `const svcWorker${i} :Workerd.Worker = (
  modules = [
    (name = "worker", esModule = embed "${relServices}/svc-${i}.mjs"),
  ],
  compatibilityDate = "2025-01-01",
);`,
  ).join("\n\n");

  const routerFile = basename(outPath).replace(/\.capnp$/, ".router.mjs");
  const routerPath = join(outDir, routerFile);
  const routerCode = `export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    if (url.pathname === "/health") return new Response("ok");
    const m = url.pathname.match(/^\\/svc\\/(\\d+)$/);
    if (!m || request.method !== "POST") return new Response("not found", { status: 404 });
    const svc = env["S" + m[1]];
    if (!svc) return new Response("unknown service", { status: 404 });
    const body = await request.text();
    return svc.fetch("http://svc/call", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body,
    });
  },
};
`;
  writeFileSync(routerPath, routerCode);

  const capnp = `using Workerd = import "/workerd/workerd.capnp";

const config :Workerd.Config = (
  services = [
    (name = "router", worker = .routerWorker),
${tenantServices}
  ],
  sockets = [
    (name = "http", address = "127.0.0.1:${port}", http = (), service = "router"),
  ],
);

const routerWorker :Workerd.Worker = (
  modules = [
    (name = "router", esModule = embed "${routerFile}"),
  ],
  bindings = [
${bindings}
  ],
  compatibilityDate = "2025-01-01",
);

${tenantWorkers}
`;
  writeFileSync(outPath, capnp);
}
