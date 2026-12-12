import http from "node:http";

const port = Number(process.argv[2] ?? "9000");

function buildPayload(id) {
  const items = Array.from({ length: 20 }, (_, i) => ({
    name: `record-${id}-item-${i}-payload`,
    score: (id * 31 + i * 17) % 1000,
    tags: [`tier-${i % 4}`, `region-${id % 3}`, "agent-tool"],
  }));
  return JSON.stringify({
    id,
    title: `Upstream report for request ${id}`,
    items,
  });
}

const server = http.createServer((req, res) => {
  const url = new URL(req.url ?? "/", `http://127.0.0.1:${port}`);
  if (url.pathname === "/health") {
    res.writeHead(200);
    res.end("ok");
    return;
  }
  const match = url.pathname.match(/^\/item\/(\d+)$/);
  if (!match) {
    res.writeHead(404);
    res.end("not found");
    return;
  }
  const id = Number(match[1]);
  const delay = Math.max(0, Number(url.searchParams.get("delay") ?? "300"));
  const body = buildPayload(id);
  setTimeout(() => {
    res.writeHead(200, {
      "content-type": "application/json",
      "content-length": Buffer.byteLength(body),
    });
    res.end(body);
  }, delay);
});

server.keepAliveTimeout = 60_000;
server.maxConnections = 10_000;
server.listen(port, "127.0.0.1", () => {
  console.error(`mock-upstream listening on http://127.0.0.1:${port}`);
});
