import http from "node:http";
import { pathToFileURL } from "node:url";
import { join } from "node:path";

const port = Number(process.argv[2] ?? "8085");
const servicesDir = process.argv[3];
if (!servicesDir) {
  console.error("Usage: node server.mjs <port> <servicesDir>");
  process.exit(1);
}

const cache = new Map();

const server = http.createServer(async (req, res) => {
  if (req.url === "/health" && req.method === "GET") {
    res.writeHead(200, { "content-type": "text/plain" });
    res.end("ok");
    return;
  }
  const m = (req.url ?? "").match(/^\/svc\/(\d+)$/);
  if (!m || req.method !== "POST") {
    res.writeHead(404);
    res.end("not found");
    return;
  }
  try {
    const id = Number(m[1]);
    let mod = cache.get(id);
    if (!mod) {
      mod = await import(pathToFileURL(join(servicesDir, `svc-${id}.mjs`)).href);
      cache.set(id, mod);
    }
    const chunks = [];
    for await (const chunk of req) chunks.push(chunk);
    const input = JSON.parse(Buffer.concat(chunks).toString("utf8"));
    const out = JSON.stringify(mod.rank(input));
    res.writeHead(200, { "content-type": "application/json" });
    res.end(out);
  } catch (err) {
    res.writeHead(500);
    res.end(String(err));
  }
});

server.keepAliveTimeout = 60_000;
server.listen(port, "127.0.0.1", () => {
  console.error(`node-cold-server listening on http://127.0.0.1:${port}`);
});
