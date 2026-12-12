import { basename, dirname, join } from "node:path";
import { writeFileSync } from "node:fs";

const mode = process.argv[2] ?? "shared";
const port = Number(process.argv[3] ?? "8082");
const tenants = Number(process.argv[4] ?? "100");
const outPath = process.argv[5] ?? join(dirname(new URL(import.meta.url).pathname), `workerd-${mode}.capnp`);
const maxOldSpaceMb = Number(process.argv[6] ?? "0");

const v8FlagsLine =
  maxOldSpaceMb > 0 ? `  v8Flags = ["--max-old-space-size=${maxOldSpaceMb}"],\n` : "";

if (mode === "shared") {
  const capnp = `using Workerd = import "/workerd/workerd.capnp";

const config :Workerd.Config = (
  services = [
    (name = "main", worker = .mainWorker),
    (name = "internet", network = (allow = ["private", "public"])),
  ],
  sockets = [
    (name = "http", address = "127.0.0.1:${port}", http = (), service = "main"),
  ],
${v8FlagsLine});

const mainWorker :Workerd.Worker = (
  modules = [
    (name = "worker", esModule = embed "worker.mjs"),
  ],
  compatibilityDate = "2025-01-01",
  globalOutbound = "internet",
);
`;
  writeFileSync(outPath, capnp);
} else {
  const healthyTenants = Math.max(1, tenants - 1);
  const noisyIdx = tenants - 1;
  const bindings = Array.from({ length: tenants }, (_, i) => `    (name = "T${i}", service = "tenant-${i}"),`).join("\n");
  const tenantServices = Array.from({ length: tenants }, (_, i) => `    (name = "tenant-${i}", worker = .tenantWorker${i}),`).join("\n");
  const tenantWorkers = Array.from(
    { length: tenants },
    (_, i) => `const tenantWorker${i} :Workerd.Worker = (
  modules = [
    (name = "worker", esModule = embed "worker.mjs"),
  ],
  compatibilityDate = "2025-01-01",
  globalOutbound = "internet",
);`,
  ).join("\n\n");

  const routerCode = `export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    if (url.pathname === "/health") return new Response("ok");
    if (request.method !== "POST") return new Response("not found", { status: 404 });
    const body = await request.text();
    if (url.pathname === "/blowup") {
      return env["T${noisyIdx}"].fetch("http://tenant/blowup", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body,
      });
    }
    if (url.pathname !== "/call") return new Response("not found", { status: 404 });
    const { id } = JSON.parse(body);
    const svc = env["T" + (id % ${healthyTenants})];
    return svc.fetch("http://tenant/call", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body,
    });
  },
};
`;

  const routerFile = basename(outPath).replace(/\.capnp$/, ".router.mjs");
  const routerPath = join(dirname(outPath), routerFile);
  writeFileSync(routerPath, routerCode);

  const capnp = `using Workerd = import "/workerd/workerd.capnp";

const config :Workerd.Config = (
  services = [
    (name = "router", worker = .routerWorker),
${tenantServices}
    (name = "internet", network = (allow = ["private", "public"])),
  ],
  sockets = [
    (name = "http", address = "127.0.0.1:${port}", http = (), service = "router"),
  ],
${v8FlagsLine});

const routerWorker :Workerd.Worker = (
  modules = [
    (name = "router", esModule = embed "${routerFile}"),
  ],
  bindings = [
${bindings}
  ],
  compatibilityDate = "2025-01-01",
  globalOutbound = "internet",
);

${tenantWorkers}
`;
  writeFileSync(outPath, capnp);
}
