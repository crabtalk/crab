const port = Number(Deno.args[0] ?? "8084");

Deno.serve({ hostname: "127.0.0.1", port }, async (request) => {
  const url = new URL(request.url);
  if (url.pathname === "/health") {
    return new Response("ok");
  }
  if (url.pathname !== "/call" || request.method !== "POST") {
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
