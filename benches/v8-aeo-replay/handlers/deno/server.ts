import { auditSite } from "../aeo-core.mjs";

const port = Number(Deno.args[0] ?? "8084");
const replayOrigin = Deno.args[1] ?? "http://127.0.0.1:9000";

Deno.serve({ hostname: "127.0.0.1", port }, async (request) => {
  const url = new URL(request.url);
  if (url.pathname === "/health") return new Response("ok");
  if (url.pathname !== "/audit" || request.method !== "POST") {
    return new Response("not found", { status: 404 });
  }
  const { site } = await request.json();
  const report = await auditSite(site, replayOrigin);
  return Response.json(report);
});
