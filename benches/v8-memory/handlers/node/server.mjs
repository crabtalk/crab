import http from "node:http";

const port = Number(process.argv[2] ?? "8085");

const server = http.createServer(async (req, res) => {
  if (req.url === "/health" && req.method === "GET") {
    res.writeHead(200, { "content-type": "text/plain" });
    res.end("ok");
    return;
  }
  if (req.url !== "/call" || req.method !== "POST") {
    res.writeHead(404);
    res.end("not found");
    return;
  }
  try {
    const chunks = [];
    for await (const chunk of req) chunks.push(chunk);
    const { id, url: upstreamUrl } = JSON.parse(Buffer.concat(chunks).toString("utf8"));
    const resp = await fetch(upstreamUrl);
    if (!resp.ok) {
      res.writeHead(502);
      res.end(`upstream ${resp.status}`);
      return;
    }
    const data = await resp.json();
    let checksum = data.title.length + id;
    for (const item of data.items) {
      checksum += item.score + item.name.length;
      for (const tag of item.tags) {
        checksum += tag.length;
      }
    }
    const out = JSON.stringify({
      id: data.id,
      count: data.items.length,
      checksum,
    });
    res.writeHead(200, { "content-type": "application/json" });
    res.end(out);
  } catch (err) {
    res.writeHead(500);
    res.end(String(err));
  }
});

server.keepAliveTimeout = 60_000;
server.listen(port, "127.0.0.1", () => {
  console.error(`node-server listening on http://127.0.0.1:${port}`);
});
