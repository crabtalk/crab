import http from "node:http";

const port = Number(process.argv[2] ?? "8085");
const decoder = new TextDecoder("latin1");

async function runBlowup(id, mb, yieldEveryMb = 1) {
  const steps = mb * 16; // 16 * 64 KiB = 1 MiB of flat SeqOneByteString on V8 heap
  const scratch = new Uint8Array(65_536);
  scratch.fill(97);
  const chunks = [];
  let checksum = id >>> 0;
  for (let i = 0; i < steps; i++) {
    for (let off = 0; off < 65_536; off += 4096) {
      scratch[off] = 65 + ((i + off) % 26);
    }
    const s = decoder.decode(scratch);
    checksum = (checksum + s.charCodeAt(0) + s.charCodeAt(61_440)) >>> 0;
    chunks.push(s);
    if (yieldEveryMb > 0 && (i + 1) % (yieldEveryMb * 16) === 0) {
      await new Promise((r) => setTimeout(r, 0));
    }
  }
  return { allocated_mb: mb, checksum };
}

const server = http.createServer(async (req, res) => {
  if (req.url === "/health" && req.method === "GET") {
    res.writeHead(200, { "content-type": "text/plain" });
    res.end("ok");
    return;
  }
  if (req.method !== "POST") {
    res.writeHead(404);
    res.end("not found");
    return;
  }
  try {
    const chunks = [];
    for await (const chunk of req) chunks.push(chunk);
    const body = JSON.parse(Buffer.concat(chunks).toString("utf8"));

    if (req.url === "/blowup") {
      const result = await runBlowup(body.id ?? 0, body.mb ?? 256, body.yield_every_mb ?? 1);
      res.writeHead(200, { "content-type": "application/json" });
      res.end(JSON.stringify(result));
      return;
    }
    if (req.url !== "/call") {
      res.writeHead(404);
      res.end("not found");
      return;
    }

    const { id, url: upstreamUrl } = body;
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
