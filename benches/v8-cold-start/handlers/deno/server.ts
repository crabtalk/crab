const port = Number(Deno.args[0] ?? "8084");
const servicesDir = Deno.args[1];
if (!servicesDir) {
  console.error("Usage: deno run --allow-net --allow-read server.ts <port> <servicesDir>");
  Deno.exit(1);
}

const cache = new Map<number, { rank: (input: unknown) => unknown }>();

Deno.serve({ hostname: "127.0.0.1", port }, async (request) => {
  const url = new URL(request.url);
  if (url.pathname === "/health") {
    return new Response("ok");
  }
  const m = url.pathname.match(/^\/svc\/(\d+)$/);
  if (!m || request.method !== "POST") {
    return new Response("not found", { status: 404 });
  }
  const id = Number(m[1]);
  let mod = cache.get(id);
  if (!mod) {
    mod = await import(`file://${servicesDir}/svc-${id}.mjs`);
    cache.set(id, mod);
  }
  const input = await request.json();
  return Response.json(mod.rank(input));
});
