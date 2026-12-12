const port = Number(Deno.args[0] ?? "8084");
const decoder = new TextDecoder("latin1");

async function runBlowup(id: number, mb: number, yieldEveryMb = 1) {
  const steps = mb * 16; // 16 * 64 KiB = 1 MiB of flat SeqOneByteString on V8 heap
  const scratch = new Uint8Array(65_536);
  scratch.fill(97);
  const chunks: string[] = [];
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

Deno.serve({ hostname: "127.0.0.1", port }, async (request) => {
  const url = new URL(request.url);
  if (url.pathname === "/health") {
    return new Response("ok");
  }
  if (request.method !== "POST") {
    return new Response("not found", { status: 404 });
  }
  if (url.pathname === "/blowup") {
    const { id = 0, mb = 256, yield_every_mb = 1 } = await request.json();
    const result = await runBlowup(id, mb, yield_every_mb);
    return Response.json(result);
  }
  if (url.pathname !== "/call") {
    return new Response("not found", { status: 404 });
  }
  const { id, url: upstreamUrl } = await request.json();
  const resp = await fetch(upstreamUrl);
  if (!resp.ok) {
    return new Response(`upstream ${resp.status}`, { status: 502 });
  }
  const data = await resp.json();
  let checksum = data.title.length + id;
  for (const item of data.items) {
    checksum += item.score + item.name.length;
    for (const tag of item.tags) {
      checksum += tag.length;
    }
  }
  return Response.json({
    id: data.id,
    count: data.items.length,
    checksum,
  });
});
