import http from "node:http";
import { auditSite } from "../aeo-core.mjs";

const port = Number(process.argv[2] ?? "8085");
const replayOrigin = process.argv[3] ?? "http://127.0.0.1:9000";

const server = http.createServer(async (req, res) => {
  if (req.url === "/health" && req.method === "GET") {
    res.writeHead(200, { "content-type": "text/plain" });
    res.end("ok");
    return;
  }
  if (req.url !== "/audit" || req.method !== "POST") {
    res.writeHead(404);
    res.end("not found");
    return;
  }
  try {
    const chunks = [];
    for await (const chunk of req) chunks.push(chunk);
    const { site } = JSON.parse(Buffer.concat(chunks).toString("utf8"));
    const report = await auditSite(site, replayOrigin);
    const out = JSON.stringify(report);
    res.writeHead(200, { "content-type": "application/json" });
    res.end(out);
  } catch (err) {
    res.writeHead(500);
    res.end(String(err));
  }
});

server.keepAliveTimeout = 60_000;
server.listen(port, "127.0.0.1", () => {
  console.error(`node-aeo-server listening on http://127.0.0.1:${port}`);
});
