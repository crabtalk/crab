import { dirname, join } from "node:path";
import { writeFileSync } from "node:fs";

const port = Number(process.argv[2] ?? "8082");
const replayPort = Number(process.argv[3] ?? "9000");
const outPath = process.argv[4] ?? join(dirname(new URL(import.meta.url).pathname), "workerd-aeo.capnp");

const capnp = `using Workerd = import "/workerd/workerd.capnp";

const config :Workerd.Config = (
  services = [
    (name = "main", worker = .mainWorker),
    (name = "internet", network = (allow = ["private", "public"])),
  ],
  sockets = [
    (name = "http", address = "127.0.0.1:${port}", http = (), service = "main"),
  ],
);

const mainWorker :Workerd.Worker = (
  modules = [
    (name = "worker", esModule = embed "worker.mjs"),
    (name = "aeo-core.mjs", esModule = embed "../aeo-core.mjs"),
  ],
  bindings = [
    (name = "REPLAY_ORIGIN", text = "http://127.0.0.1:${replayPort}"),
  ],
  compatibilityDate = "2025-01-01",
  globalOutbound = "internet",
);
`;

writeFileSync(outPath, capnp);
