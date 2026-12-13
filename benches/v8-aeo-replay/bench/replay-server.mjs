import http from "node:http";

const port = Number(process.argv[2] ?? "9000");
const delayMs = Number(process.argv[3] ?? process.env.DELAY_MS ?? "0");

// Deterministic PRNG per site index so every runtime sees identical bytes.
function hashUnit(siteId, salt) {
  let h = (siteId * 2654435761 + salt * 2246822519) >>> 0;
  h = Math.imul(h ^ (h >>> 15), 2246822507) >>> 0;
  h = Math.imul(h ^ (h >>> 13), 3266489917) >>> 0;
  return ((h ^ (h >>> 16)) >>> 0) / 4294967296;
}

const LOREM_SECTION = `<section class="feature">
  <h2>Programmable infrastructure for autonomous agent workflows</h2>
  <p>Teams deploy deterministic services with strict memory budgets, structured tool schemas, and built-in per-caller state. Every endpoint answers over HTTP and MCP with reproducible latency and clear error diagnostics.</p>
  <ul>
    <li>Machine-readable documentation served via llms.txt and Link headers</li>
    <li>Server-rendered HTML content readable by crawlers without executing client JavaScript</li>
    <li>Structured discovery metadata under well-known endpoints for automated onboarding</li>
  </ul>
</section>\n`.repeat(24); // ~14 KB of realistic structured HTML body

function siteProfile(id) {
  if (id < 15) {
    // 15 leaders passing all 9 checks (matching the 15 YC 9/9 startups).
    return {
      id,
      allowsCrawlers: true,
      hasContentSignalBlock: false,
      textWithoutJs: true,
      indexable: true,
      noindex: false,
      canonicalElsewhere: false,
      hasSitemap: true,
      sitemapInRobots: true,
      sitemapIndex: id % 3 === 0,
      hasLlms: true,
      llmsHasTitle: true,
      llmsBrokenLink: false,
      hasMarkdown: true,
      markdownHasVary: true,
      hasLinkHeaders: true,
      hasDiscovery: true,
      invalidDiscovery: false,
      hasMcp: true,
      mcpSignIn: id % 4 !== 0,
      pageCount: 10,
    };
  }
  const hasSitemap = hashUnit(id, 4) < 0.74;
  const hasLlms = hashUnit(id, 5) < 0.54;
  const hasMarkdown = hashUnit(id, 6) < 0.16;
  const hasDiscovery = hashUnit(id, 8) < 0.12;
  const hasMcp = hashUnit(id, 9) < 0.14;
  const indexable = hashUnit(id, 3) < 0.87;
  return {
    id,
    allowsCrawlers: hashUnit(id, 1) < 0.89,
    hasContentSignalBlock: hashUnit(id, 11) < 0.03,
    textWithoutJs: hashUnit(id, 2) < 0.88,
    indexable,
    noindex: !indexable && hashUnit(id, 12) < 0.5,
    canonicalElsewhere: !indexable && hashUnit(id, 12) >= 0.5,
    hasSitemap,
    sitemapInRobots: hasSitemap && hashUnit(id, 13) < 0.96,
    sitemapIndex: hasSitemap && hashUnit(id, 14) < 0.12,
    hasLlms,
    llmsHasTitle: hasLlms && hashUnit(id, 15) < 0.94,
    llmsBrokenLink: hasLlms && hashUnit(id, 16) < 0.06,
    hasMarkdown,
    markdownHasVary: hasMarkdown && hashUnit(id, 17) < 0.92,
    hasLinkHeaders: hashUnit(id, 7) < 0.06,
    hasDiscovery,
    invalidDiscovery: hasDiscovery && hashUnit(id, 18) < 0.05,
    hasMcp,
    mcpSignIn: hasMcp && hashUnit(id, 19) < 0.77,
    pageCount: 8 + (id % 8),
  };
}

function renderHtml(p, host, pathname) {
  const origin = `http://${host}`;
  const canonicalUrl = p.canonicalElsewhere ? `${origin}/other-canonical` : `${origin}${pathname}`;
  const metaRobots = p.noindex ? `<meta name="robots" content="noindex, nofollow">` : `<meta name="robots" content="index, follow">`;
  if (!p.textWithoutJs) {
    return `<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <title>Company ${p.id}</title>
  ${metaRobots}
  <link rel="canonical" href="${canonicalUrl}">
  <style>body{margin:0;font-family:sans-serif}</style>
  <script src="/assets/vendor.js"></script>
  <script src="/assets/app.js"></script>
</head>
<body>
  <div id="root">Loading...</div>
  <script>window.__BOOT__ = { id: ${p.id}, route: ${JSON.stringify(pathname)} };</script>
</body>
</html>`;
  }
  return `<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <title>Company ${p.id} — ${pathname}</title>
  ${metaRobots}
  <link rel="canonical" href="${canonicalUrl}">
  <link rel="icon" href="/favicon.ico">
  <style>.hero{padding:2rem} .feature{margin:1rem 0}</style>
  <script defer src="/assets/analytics.js"></script>
</head>
<body>
  <header><nav><a href="/">Home</a> <a href="/docs">Docs</a> <a href="/pricing">Pricing</a></nav></header>
  <main>
    <article>
      <h1>Company ${p.id} (${pathname})</h1>
      <p>Server-rendered landing and documentation page for Company ${p.id}, audited during the local YC agent-readiness replay benchmark.</p>
      ${LOREM_SECTION}
    </article>
  </main>
  <footer><p>Copyright Company ${p.id}</p></footer>
</body>
</html>`;
}

function buildResponse(rawHost, method, pathname, acceptHeader) {
  const host = (rawHost || "").toLowerCase().split(":")[0];
  const isMcpSub = host.startsWith("mcp.");
  const baseHost = isMcpSub ? host.slice(4) : host;
  const match = baseHost.match(/^site-(\d+)$/);
  if (!match) {
    return { status: 404, headers: { "content-type": "text/plain" }, body: "unknown host" };
  }
  const id = Number(match[1]);
  const p = siteProfile(id);
  const origin = `http://${baseHost}`;

  // MCP server probes
  if (method === "POST" && (isMcpSub || pathname === "/mcp")) {
    if (!p.hasMcp) {
      return { status: 404, headers: { "content-type": "text/plain" }, body: "not found" };
    }
    if (p.mcpSignIn) {
      return {
        status: 401,
        headers: {
          "content-type": "application/json",
          "www-authenticate": `Bearer resource_metadata="${origin}/.well-known/oauth-protected-resource"`,
        },
        body: JSON.stringify({ error: "unauthorized" }),
      };
    }
    return {
      status: 200,
      headers: { "content-type": "application/json" },
      body: JSON.stringify({
        jsonrpc: "2.0",
        id: 1,
        result: { protocolVersion: "2025-06-18", capabilities: { tools: {} }, serverInfo: { name: baseHost, version: "1.0" } },
      }),
    };
  }

  if (isMcpSub) {
    return { status: 404, headers: { "content-type": "text/plain" }, body: "not found" };
  }

  // robots.txt
  if (pathname === "/robots.txt") {
    const lines = [];
    if (!p.allowsCrawlers) {
      lines.push(
        "# Managed robots.txt",
        "User-agent: GPTBot",
        "Disallow: /",
        "",
        "User-agent: ClaudeBot",
        "Disallow: /",
        "",
        "User-agent: Bytespider",
        "Disallow: /",
        "",
      );
    }
    lines.push("User-agent: *");
    if (p.hasContentSignalBlock) {
      lines.push("Content-Signal: ai-input=no, search=yes");
    }
    lines.push("Allow: /");
    if (p.sitemapInRobots) {
      lines.push(`Sitemap: ${origin}/sitemap.xml`);
    }
    return { status: 200, headers: { "content-type": "text/plain; charset=utf-8" }, body: lines.join("\n") + "\n" };
  }

  // sitemap.xml & child sitemap
  if (pathname === "/sitemap.xml") {
    if (!p.hasSitemap) {
      return { status: 404, headers: { "content-type": "text/plain" }, body: "not found" };
    }
    if (p.sitemapIndex) {
      const xml = `<?xml version="1.0" encoding="UTF-8"?>
<sitemapindex xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
  <sitemap><loc>${origin}/sitemap-pages.xml</loc></sitemap>
</sitemapindex>`;
      return { status: 200, headers: { "content-type": "application/xml; charset=utf-8" }, body: xml };
    }
    const urls = [`<url><loc>${origin}/</loc></url>`];
    for (let i = 1; i <= p.pageCount; i++) {
      urls.push(`<url><loc>${origin}/page-${i}</loc></url>`);
    }
    const xml = `<?xml version="1.0" encoding="UTF-8"?>
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
  ${urls.join("\n  ")}
</urlset>`;
    return { status: 200, headers: { "content-type": "application/xml; charset=utf-8" }, body: xml };
  }

  if (pathname === "/sitemap-pages.xml" && p.hasSitemap && p.sitemapIndex) {
    const urls = [`<url><loc>${origin}/</loc></url>`];
    for (let i = 1; i <= p.pageCount; i++) {
      urls.push(`<url><loc>${origin}/page-${i}</loc></url>`);
    }
    const xml = `<?xml version="1.0" encoding="UTF-8"?>
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
  ${urls.join("\n  ")}
</urlset>`;
    return { status: 200, headers: { "content-type": "application/xml; charset=utf-8" }, body: xml };
  }

  // llms.txt
  if (pathname === "/llms.txt") {
    if (!p.hasLlms) {
      return { status: 404, headers: { "content-type": "text/plain" }, body: "not found" };
    }
    const lines = [];
    if (p.llmsHasTitle) lines.push(`# Company ${p.id}`);
    lines.push("", `> Agent documentation index for Company ${p.id}.`, "");
    lines.push(`- [Home](${origin}/)`);
    lines.push(`- [Docs](${origin}/docs)`);
    lines.push(`- [Pricing](${origin}/pricing)`);
    lines.push(`- [Guide](${origin}/page-1)`);
    if (p.llmsBrokenLink) {
      lines.push(`- [Deprecated](${origin}/dead-link)`);
    }
    return { status: 200, headers: { "content-type": "text/markdown; charset=utf-8" }, body: lines.join("\n") + "\n" };
  }

  if (pathname === "/dead-link") {
    return { status: 404, headers: { "content-type": "text/plain" }, body: "not found" };
  }

  // Discovery files
  if (pathname === "/.well-known/api-catalog") {
    if (!p.hasDiscovery) return { status: 404, headers: { "content-type": "text/plain" }, body: "not found" };
    if (p.invalidDiscovery) return { status: 200, headers: { "content-type": "application/json" }, body: "{bad json" };
    return { status: 200, headers: { "content-type": "application/linkset+json" }, body: JSON.stringify({ linkset: [{ anchor: origin }] }) };
  }
  if (pathname === "/.well-known/mcp/server-card.json") {
    if (!p.hasDiscovery || !p.hasMcp) return { status: 404, headers: { "content-type": "text/plain" }, body: "not found" };
    return { status: 200, headers: { "content-type": "application/json" }, body: JSON.stringify({ name: baseHost, url: `${origin}/mcp` }) };
  }
  if (pathname === "/.well-known/oauth-protected-resource") {
    if (!p.hasDiscovery) return { status: 404, headers: { "content-type": "text/plain" }, body: "not found" };
    return { status: 200, headers: { "content-type": "application/json" }, body: JSON.stringify({ resource: origin }) };
  }
  if (pathname === "/auth.md") {
    if (!p.hasDiscovery) return { status: 404, headers: { "content-type": "text/plain" }, body: "not found" };
    return { status: 200, headers: { "content-type": "text/markdown; charset=utf-8" }, body: `# Auth for ${baseHost}\n` };
  }
  if (pathname.startsWith("/.well-known/")) {
    return { status: 404, headers: { "content-type": "text/plain" }, body: "not found" };
  }

  // HTML or Markdown pages (/, /docs, /pricing, /page-N)
  const wantsMd = (acceptHeader || "").toLowerCase().includes("text/markdown");
  if (wantsMd && p.hasMarkdown) {
    const headers = { "content-type": "text/markdown; charset=utf-8" };
    if (p.markdownHasVary) headers["vary"] = "Accept";
    return { status: 200, headers, body: `# Company ${p.id} (${pathname})\n\nMarkdown representation for AI agents.\n` };
  }

  const headers = { "content-type": "text/html; charset=utf-8" };
  if (pathname === "/" && p.hasLinkHeaders) {
    headers["link"] = `</.well-known/api-catalog>; rel="api-catalog", </docs>; rel="service-doc"`;
  }
  return { status: 200, headers, body: renderHtml(p, baseHost, pathname) };
}

let totalRequests = 0;

const server = http.createServer((req, res) => {
  const url = new URL(req.url ?? "/", `http://127.0.0.1:${port}`);
  if (url.pathname === "/health") {
    res.writeHead(200, { "content-type": "text/plain" });
    res.end("ok");
    return;
  }
  if (url.pathname === "/stats") {
    res.writeHead(200, { "content-type": "application/json" });
    res.end(JSON.stringify({ totalRequests }));
    return;
  }
  totalRequests++;
  const replayHost = req.headers["x-replay-host"] ?? req.headers["host"] ?? "";
  const accept = req.headers["accept"] ?? "";
  const send = () => {
    const out = buildResponse(String(replayHost), req.method ?? "GET", url.pathname, String(accept));
    res.writeHead(out.status, { ...out.headers, "content-length": Buffer.byteLength(out.body) });
    res.end(out.body);
  };
  // Drain request body for POST requests before responding.
  req.resume();
  req.on("end", () => {
    if (delayMs > 0) setTimeout(send, delayMs);
    else send();
  });
});

server.keepAliveTimeout = 60_000;
server.maxConnections = 10_000;
server.listen(port, "127.0.0.1", () => {
  console.error(`replay-server listening on http://127.0.0.1:${port} (delay=${delayMs}ms)`);
});
