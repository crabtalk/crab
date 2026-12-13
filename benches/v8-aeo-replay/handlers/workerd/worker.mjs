import { auditSite } from "./aeo-core.mjs";

export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    if (url.pathname === "/health") return new Response("ok");
    if (url.pathname !== "/audit" || request.method !== "POST") {
      return new Response("not found", { status: 404 });
    }
    const { site } = await request.json();
    const report = await auditSite(site, env.REPLAY_ORIGIN);
    return Response.json(report);
  },
};
