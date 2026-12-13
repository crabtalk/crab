// 1:1 JS/TS port of `services/web/aeo` (all 9 agent-readiness checks).
// Shared identically across workerd, Deno, and Node.js.

const AGENT = "CrabTalk-AEO/1.0 (+https://crabtalk.ai/docs/reference/crawlers)";
const HTML_ACCEPT = "text/html, application/xhtml+xml";
const MARKDOWN_ACCEPT = "text/markdown";
const MCP_ACCEPT = "application/json, text/event-stream";
const INITIALIZE_BODY = JSON.stringify({
  jsonrpc: "2.0",
  id: 1,
  method: "initialize",
  params: {
    protocolVersion: "2025-06-18",
    capabilities: {},
    clientInfo: { name: "CrabTalk-AEO", version: "1.0" },
  },
});

const SHELL_TEXT = 200;
const CHECKED_LINKS = 10;
const MAX_SITEMAPS = 8;
const SITEMAP_ROUND = 2;
const MAX_LISTED = 50_000;
const MAX_REDIRECTS = 3;

const AGENTS = [
  "GPTBot", "OAI-SearchBot", "ChatGPT-User", "ClaudeBot", "Claude-SearchBot",
  "Claude-User", "PerplexityBot", "Perplexity-User", "Googlebot", "Google-Extended",
  "Google-CloudVertexBot", "bingbot", "Applebot", "Applebot-Extended", "Bytespider",
  "meta-externalagent", "meta-externalfetcher", "FacebookBot", "Amazonbot",
  "DuckAssistBot", "MistralAI-User", "CCBot",
];

const DISCOVERY = [
  ["API catalog", "/.well-known/api-catalog", true],
  ["MCP Server Card", "/.well-known/mcp/server-card.json", true],
  ["Agent Skills index", "/.well-known/agent-skills/index.json", true],
  ["A2A agent card", "/.well-known/agent-card.json", true],
  ["OAuth protected resource metadata", "/.well-known/oauth-protected-resource", true],
  ["auth.md", "/auth.md", false],
  ["AI catalog", "/.well-known/ai-catalog.json", true],
];
const CARD_INDEX = 1;

const CHECK_NAMES = [
  "CrawlerRules",
  "TextWithoutJs",
  "IndexablePages",
  "Sitemaps",
  "LlmsTxt",
  "MarkdownCopy",
  "LinkHeaders",
  "DiscoveryFiles",
  "McpServer",
];

function isSuccess(status) {
  return status >= 200 && status < 300;
}

function getHeader(headers, name) {
  const lower = name.toLowerCase();
  for (const [k, v] of headers) {
    if (k.toLowerCase() === lower) return v;
  }
  return null;
}

function getAllHeaders(headers, name) {
  const lower = name.toLowerCase();
  const out = [];
  for (const [k, v] of headers) {
    if (k.toLowerCase() === lower) out.push(v);
  }
  return out;
}

// --- RFC 9309 robots.txt ---
function parseContentSignals(val, target) {
  for (const pair of val.split(",")) {
    const eq = pair.indexOf("=");
    if (eq < 0) continue;
    const key = pair.slice(0, eq).trim().toLowerCase();
    const v = pair.slice(eq + 1).trim().toLowerCase();
    const field = key === "search" ? "search" : key === "ai-input" ? "ai_input" : key === "ai-train" ? "ai_train" : null;
    if (!field) continue;
    if (v === "no") target[field] = false;
    else if (v === "yes" && target[field] === null) target[field] = true;
  }
}

function mergeContentSignals(dst, src) {
  for (const field of ["search", "ai_input", "ai_train"]) {
    if (src[field] !== null) {
      dst[field] = (dst[field] ?? true) && src[field];
    }
  }
}

function parseRobots(text) {
  const groups = [];
  const sitemaps = [];
  let open = false;
  const clean = text.startsWith("\ufeff") ? text.slice(1) : text;
  for (const rawLine of clean.split(/\r?\n/)) {
    const hash = rawLine.indexOf("#");
    const line = (hash >= 0 ? rawLine.slice(0, hash) : rawLine).trim();
    const colon = line.indexOf(":");
    if (colon < 0) continue;
    const key = line.slice(0, colon).trim().toLowerCase();
    const value = line.slice(colon + 1).trim();
    if (key === "user-agent") {
      if (!open) {
        groups.push({ agents: [], rules: [], contentSignals: { search: null, ai_input: null, ai_train: null } });
        open = true;
      }
      if (groups.length) groups[groups.length - 1].agents.push(value);
    } else if (key === "allow" || key === "disallow") {
      open = false;
      if (groups.length && value.length > 0) {
        groups[groups.length - 1].rules.push([key === "allow", value]);
      }
    } else if (key === "content-signal") {
      if (groups.length) parseContentSignals(value, groups[groups.length - 1].contentSignals);
    } else if (key === "sitemap" && value.length > 0) {
      sitemaps.push(value);
    }
  }
  return { groups, sitemaps };
}

function patternMatches(pattern, path) {
  let anchored = false;
  if (pattern.endsWith("$")) {
    anchored = true;
    pattern = pattern.slice(0, -1);
  }
  const parts = pattern.split("*");
  if (!path.startsWith(parts[0])) return false;
  let rest = path.slice(parts[0].length);
  for (let i = 1; i < parts.length; i++) {
    const part = parts[i];
    if (anchored && i === parts.length - 1) {
      return rest.endsWith(part);
    }
    const at = rest.indexOf(part);
    if (at < 0) return false;
    rest = rest.slice(at + part.length);
  }
  return !anchored || rest.length === 0;
}

function groupsFor(robots, agent) {
  const token = agent.split("/")[0].toLowerCase();
  const own = [];
  for (let i = 0; i < robots.groups.length; i++) {
    if (robots.groups[i].agents.some((a) => a.toLowerCase() === token)) own.push([i, robots.groups[i]]);
  }
  if (own.length > 0) return own;
  const star = [];
  for (let i = 0; i < robots.groups.length; i++) {
    if (robots.groups[i].agents.some((a) => a === "*")) star.push([i, robots.groups[i]]);
  }
  return star;
}

function evalRule(groups, path) {
  let bestLen = -1;
  let bestAllow = true;
  let found = false;
  for (const [, group] of groups) {
    for (const [allow, pattern] of group.rules) {
      if (patternMatches(pattern, path)) {
        if (!found || pattern.length > bestLen || (pattern.length === bestLen && allow && !bestAllow)) {
          found = true;
          bestLen = pattern.length;
          bestAllow = allow;
        }
      }
    }
  }
  return found && !bestAllow ? "Blocked" : "Allowed";
}

function robotsBlocked(robots, pages) {
  const decided = new Map();
  return AGENTS.map((agent) => {
    const groups = groupsFor(robots, agent);
    const key = groups.map(([idx]) => idx).join(",");
    let list = decided.get(key);
    if (!list) {
      list = pages.filter(([, path]) => evalRule(groups, path) === "Blocked").map(([url]) => url);
      decided.set(key, list);
    }
    return [agent, list];
  });
}

function robotsRestrictiveSignals(robots) {
  const signals = { search: false, ai_input: false };
  for (const agent of AGENTS) {
    for (const [, group] of groupsFor(robots, agent)) {
      if (group.contentSignals.search === false) signals.search = true;
      if (group.contentSignals.ai_input === false) signals.ai_input = true;
    }
  }
  return signals;
}

// --- XML Sitemap parser ---
function parseSitemapXml(text) {
  const sitemaps = [];
  const urls = [];
  const hasUrlset = /<urlset[\s>]/i.test(text) && /<\/urlset>/i.test(text);
  const hasIndex = /<sitemapindex[\s>]/i.test(text) && /<\/sitemapindex>/i.test(text);
  if (hasIndex) {
    const re = /<sitemap\b[^>]*>[\s\S]*?<loc>\s*([^<\s]+)\s*<\/loc>[\s\S]*?<\/sitemap>/gi;
    let m;
    while ((m = re.exec(text)) !== null) sitemaps.push(decodeXml(m[1]));
  }
  if (hasUrlset) {
    const re = /<url\b[^>]*>[\s\S]*?<loc>\s*([^<\s]+)\s*<\/loc>[\s\S]*?<\/url>/gi;
    let m;
    while ((m = re.exec(text)) !== null) urls.push(decodeXml(m[1]));
  }
  return { complete: hasUrlset || hasIndex, sitemaps, urls };
}

function decodeXml(s) {
  return s.replace(/&amp;/g, "&").replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&quot;/g, '"');
}

// --- llms.txt ---
function llmsTitle(text) {
  for (const line of text.split(/\r?\n/)) {
    if (!line.trim()) continue;
    if (line.startsWith("# ")) {
      const t = line.slice(2).trim();
      return t.length > 0 ? t : null;
    }
    return null;
  }
  return null;
}

function llmsLinks(text, baseUrl) {
  const links = [];
  let pos = 0;
  while (true) {
    const at = text.indexOf("](", pos);
    if (at < 0) break;
    const start = at + 2;
    const end = text.indexOf(")", start);
    if (end < 0) break;
    const target = text.slice(start, end).trim().split(/\s+/)[0] ?? "";
    try {
      const u = new URL(target, baseUrl);
      if (u.protocol === "http:" || u.protocol === "https:") links.push(u.toString());
    } catch {}
    pos = end + 1;
  }
  return links;
}

// --- RFC 8288 Link headers ---
function isMarkdownType(ct) {
  const lower = ct.split(";")[0].trim().toLowerCase();
  return lower === "text/markdown" || lower === "text/x-markdown";
}

function inspectAgentLinks(homeAnswer) {
  const found = [];
  const usefulRels = new Set(["api-catalog", "service-desc", "service-doc", "describedby"]);
  for (const val of getAllHeaders(homeAnswer.headers, "link")) {
    const re = /<([^>]+)>([^,]*)/g;
    let m;
    while ((m = re.exec(val)) !== null) {
      const params = m[2];
      const relMatch = params.match(/;\s*rel\s*=\s*(?:"([^"]+)"|([^\s;]+))/i);
      const typeMatch = params.match(/;\s*type\s*=\s*(?:"([^"]+)"|([^\s;]+))/i);
      const rels = (relMatch?.[1] ?? relMatch?.[2] ?? "").toLowerCase().split(/\s+/).filter(Boolean);
      const mediaType = typeMatch?.[1] ?? typeMatch?.[2] ?? null;
      for (const rel of rels) {
        if (usefulRels.has(rel) || (rel === "alternate" && mediaType && isMarkdownType(mediaType))) {
          try {
            found.push({ rel, target: new URL(m[1], homeAnswer.url).toString(), media_type: mediaType });
          } catch {}
        }
      }
    }
  }
  return found;
}

// --- HTML sample inspection (matches `services/web/aeo/src/sample.rs`) ---
function inspectSample(url, htmlAnswer, mdAnswer) {
  const sample = {
    url,
    status: null,
    text: null,
    scripts: null,
    noindex: false,
    canonical: null,
    markdown: false,
    vary_accept: false,
  };
  if (mdAnswer && isSuccess(mdAnswer.status)) {
    const ct = getHeader(mdAnswer.headers, "content-type") ?? "";
    if (isMarkdownType(ct)) {
      sample.markdown = true;
      const varies = getAllHeaders(mdAnswer.headers, "vary");
      sample.vary_accept = varies.some((v) =>
        v.split(",").some((f) => f.trim().toLowerCase() === "accept"),
      );
    }
  }
  if (!htmlAnswer) return sample;
  sample.status = htmlAnswer.status;
  if (!isSuccess(htmlAnswer.status)) return sample;

  const html = htmlAnswer.body;

  // X-Robots-Tag header check
  for (const xrt of getAllHeaders(htmlAnswer.headers, "x-robots-tag")) {
    if (/\bnoindex\b/i.test(xrt)) sample.noindex = true;
  }

  // <meta name="robots" ...> check
  const metaRe = /<meta\b[^>]*>/gi;
  let m;
  while ((m = metaRe.exec(html)) !== null) {
    const tag = m[0];
    const nameM = tag.match(/\bname\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))/i);
    const name = (nameM?.[1] ?? nameM?.[2] ?? nameM?.[3] ?? "").toLowerCase();
    if (name === "robots" || name === "googlebot") {
      const contentM = tag.match(/\bcontent\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))/i);
      const content = contentM?.[1] ?? contentM?.[2] ?? contentM?.[3] ?? "";
      if (/\bnoindex\b/i.test(content)) sample.noindex = true;
    }
  }

  // <link rel="canonical" href="..."> check
  const linkRe = /<link\b[^>]*>/gi;
  while ((m = linkRe.exec(html)) !== null) {
    const tag = m[0];
    const relM = tag.match(/\brel\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))/i);
    const rel = (relM?.[1] ?? relM?.[2] ?? relM?.[3] ?? "").toLowerCase();
    if (rel.split(/\s+/).includes("canonical")) {
      const hrefM = tag.match(/\bhref\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))/i);
      const href = hrefM?.[1] ?? hrefM?.[2] ?? hrefM?.[3] ?? null;
      if (href) {
        try {
          sample.canonical = new URL(href, htmlAnswer.url).toString();
          break;
        } catch {}
      }
    }
  }

  // Count <script> tags
  const scriptMatches = html.match(/<script\b/gi);
  sample.scripts = scriptMatches ? scriptMatches.length : 0;

  // Extract visible body text excluding script/style/noscript/template
  const bodyOpen = html.search(/<body\b[^>]*>/i);
  const bodyClose = html.search(/<\/body>/i);
  const bodyHtml =
    bodyOpen >= 0
      ? html.slice(html.indexOf(">", bodyOpen) + 1, bodyClose > bodyOpen ? bodyClose : undefined)
      : html;
  const cleaned = bodyHtml
    .replace(/<script\b[\s\S]*?<\/script>/gi, " ")
    .replace(/<style\b[\s\S]*?<\/style>/gi, " ")
    .replace(/<noscript\b[\s\S]*?<\/noscript>/gi, " ")
    .replace(/<template\b[\s\S]*?<\/template>/gi, " ")
    .replace(/<!--[\s\S]*?-->/g, " ")
    .replace(/<[^>]+>/g, " ");
  let chars = 0;
  for (const word of cleaned.split(/\s+/)) {
    chars += word.length;
  }
  sample.text = chars;

  return sample;
}

// --- Discovery files & MCP server ---
function inspectDiscovery(name, url, isJson, answer) {
  if (!answer || !isSuccess(answer.status)) return { name, url, state: "Absent" };
  const ct = (getHeader(answer.headers, "content-type") ?? "").toLowerCase();
  if (ct.includes("html")) return { name, url, state: "Absent" };
  if (!isJson) return { name, url, state: "Found" };
  try {
    const val = JSON.parse(answer.body);
    return val && typeof val === "object" && !Array.isArray(val)
      ? { name, url, state: "Found" }
      : { name, url, state: "Invalid" };
  } catch {
    return { name, url, state: "Invalid" };
  }
}

function cardEndpoint(answer) {
  if (!answer || !isSuccess(answer.status)) return null;
  try {
    const card = JSON.parse(answer.body);
    const candidates = [card.url, card.endpoint, ...(Array.isArray(card.remotes) ? card.remotes.map((r) => r?.url) : [])];
    for (const c of candidates) {
      if (typeof c !== "string") continue;
      try {
        const u = new URL(c);
        if (u.protocol === "http:" || u.protocol === "https:") return u.toString();
      } catch {}
    }
  } catch {}
  return null;
}

function inspectMcp(answer) {
  if (!answer) return null;
  const ct = (getHeader(answer.headers, "content-type") ?? "").toLowerCase();
  const jsonRpc = (ct.includes("json") || ct.includes("event-stream")) && answer.body.includes('"jsonrpc"');
  const challenge =
    answer.status === 401 &&
    getAllHeaders(answer.headers, "www-authenticate").some((v) => v.toLowerCase().includes("resource_metadata"));
  if (!jsonRpc && !challenge) return null;
  return { url: answer.url, sign_in: answer.status === 401 };
}

// --- HTTP fetch helper rewritten to local replay server ---
function makeFetcher(replayOrigin) {
  async function fetchOne(ask) {
    let url = ask.url;
    for (let hop = 0; hop <= MAX_REDIRECTS; hop++) {
      const parsed = new URL(url);
      const target = `${replayOrigin}${parsed.pathname}${parsed.search}`;
      const headers = {
        "user-agent": AGENT,
        "x-replay-host": parsed.host,
      };
      if (ask.accept) headers["accept"] = ask.accept;
      if (ask.body) headers["content-type"] = "application/json";
      try {
        const resp = await fetch(target, {
          method: ask.method,
          headers,
          body: ask.body ?? undefined,
          redirect: "manual",
        });
        const respHeaders = [];
        resp.headers.forEach((v, k) => respHeaders.push([k, v]));
        const body = await resp.text();
        const answer = { url, status: resp.status, headers: respHeaders, body };
        if (ask.follow && hop < MAX_REDIRECTS && [301, 302, 303, 307, 308].includes(resp.status)) {
          const loc = getHeader(respHeaders, "location");
          if (loc) {
            try {
              const nextUrl = new URL(loc, url);
              if (nextUrl.protocol === "http:" || nextUrl.protocol === "https:") {
                url = nextUrl.toString();
                continue;
              }
            } catch {}
          }
        }
        return answer;
      } catch {
        return null;
      }
    }
    return null;
  }

  return function fetchAll(asks) {
    return Promise.all(asks.map(fetchOne));
  };
}

export async function auditSite(site, replayOrigin) {
  const fetchAll = makeFetcher(replayOrigin);
  const raw = site.includes("://") ? site.trim() : `https://${site.trim()}`;
  const given = new URL("/", raw).toString();

  const [homeAnswer] = await fetchAll([{ method: "GET", url: given, accept: HTML_ACCEPT, follow: true }]);
  if (!homeAnswer) {
    throw new Error(`The site's home page did not answer: ${site}`);
  }
  const homeUrlObj = new URL(homeAnswer.url);
  const origin = new URL("/", homeUrlObj).toString();
  const at = (p) => new URL(p, origin).toString();
  const bare = homeUrlObj.hostname.replace(/^www\./, "");
  const guesses = [`https://mcp.${bare}/`, `https://mcp.${bare}/mcp`, at("/mcp")];
  const defaultSitemap = at("/sitemap.xml");

  const round1Asks = [
    { method: "GET", url: at("/robots.txt"), follow: true },
    { method: "GET", url: at("/llms.txt"), follow: true },
    { method: "GET", url: defaultSitemap, follow: true },
    { method: "GET", url: homeAnswer.url, accept: MARKDOWN_ACCEPT, follow: false },
    ...DISCOVERY.map(([, path]) => ({ method: "GET", url: at(path), follow: true })),
    ...guesses.map((url) => ({ method: "POST", url, accept: MCP_ACCEPT, body: INITIALIZE_BODY, follow: false })),
  ];
  const r1 = await fetchAll(round1Asks);
  const [robotsAns, llmsAns, sitemapAns, homeMdAns] = r1;
  const discoveryAns = r1.slice(4, 4 + DISCOVERY.length);
  const probeAns = r1.slice(4 + DISCOVERY.length);

  const failedChecks = new Set();

  // 1. robots.txt
  const robotsStatus = robotsAns?.status ?? null;
  const unreachable = robotsStatus !== null && (robotsStatus >= 500 || robotsStatus === 429);
  const rules = robotsAns && isSuccess(robotsAns.status) ? parseRobots(robotsAns.body) : null;

  const namedSitemaps = [];
  if (rules) {
    for (const s of rules.sitemaps) {
      try {
        const u = new URL(s, robotsAns.url);
        if (u.protocol === "http:" || u.protocol === "https:") namedSitemaps.push(u.toString());
      } catch {}
    }
  }
  const namedAny = namedSitemaps.length > 0;

  // Sitemaps state machine
  const smQueue = [];
  const smSeen = new Set();
  const smFiles = [];
  const listed = [];
  const listedSeen = new Set();
  const enqueueSm = (urls) => {
    for (const u of urls) {
      if (!smSeen.has(u)) {
        smSeen.add(u);
        smQueue.push(u);
      }
    }
  };
  enqueueSm(namedAny ? namedSitemaps : [defaultSitemap]);

  const readSitemap = (url, ans) => {
    const file = { url, status: ans?.status ?? null, pages: 0 };
    smFiles.push(file);
    if (!ans) return "did not answer";
    if (!isSuccess(ans.status)) return `answered ${ans.status}`;
    const parsed = parseSitemapXml(ans.body);
    if (!parsed.complete) return "is not a sitemap";
    for (const child of parsed.sitemaps) {
      try {
        const cu = new URL(child, url);
        if (cu.protocol === "http:" || cu.protocol === "https:") enqueueSm([cu.toString()]);
      } catch {}
    }
    const originStr = homeUrlObj.origin;
    for (const pageStr of parsed.urls) {
      try {
        const pu = new URL(pageStr);
        pu.hash = "";
        if (pu.origin !== originStr) continue;
        file.pages++;
        const ps = pu.toString();
        if (listed.length < MAX_LISTED && !listedSeen.has(ps)) {
          listedSeen.add(ps);
          listed.push(ps);
        }
      } catch {}
    }
    return null;
  };

  let defaultRead = null;
  const unreadable = [];
  const defIdx = smQueue.indexOf(defaultSitemap);
  if (defIdx >= 0) {
    smQueue.splice(defIdx, 1);
    const problem = readSitemap(defaultSitemap, sitemapAns);
    defaultRead = { problem, answered: sitemapAns !== null };
    if (problem && namedAny && sitemapAns !== null) unreadable.push(defaultSitemap);
  }

  // llms.txt
  const llmsFound = llmsAns !== null && isSuccess(llmsAns.status);
  let llmsTitleVal = null;
  let linksToCheck = [];
  if (llmsFound) {
    llmsTitleVal = llmsTitle(llmsAns.body);
    linksToCheck = llmsLinks(llmsAns.body, llmsAns.url).slice(0, CHECKED_LINKS);
  }

  const cardUrl = cardEndpoint(discoveryAns[CARD_INDEX]);
  const extraCard = cardUrl && !guesses.includes(cardUrl) ? cardUrl : null;

  // Round 2: sitemaps + llms.txt links + card endpoint
  const nextSm = () => {
    const room = Math.min(Math.max(0, MAX_SITEMAPS - smFiles.length), SITEMAP_ROUND);
    return smQueue.splice(0, room);
  };
  const smRound1 = nextSm();
  const r2Asks = [
    ...smRound1.map((url) => ({ method: "GET", url, follow: true })),
    ...linksToCheck.map((url) => ({ method: "GET", url, follow: true })),
    ...(extraCard ? [{ method: "POST", url: extraCard, accept: MCP_ACCEPT, body: INITIALIZE_BODY, follow: false }] : []),
  ];
  const r2 = r2Asks.length ? await fetchAll(r2Asks) : [];
  let r2Pos = 0;
  for (const u of smRound1) {
    const ans = r2[r2Pos++];
    const problem = readSitemap(u, ans);
    if (problem && ans !== null) unreadable.push(u);
  }
  let brokenLlmsLinks = 0;
  for (let i = 0; i < linksToCheck.length; i++) {
    const ans = r2[r2Pos++];
    if (ans && (ans.status === 404 || ans.status === 410)) brokenLlmsLinks++;
  }
  const cardProbeAns = extraCard ? r2[r2Pos++] : null;

  while (true) {
    const round = nextSm();
    if (!round.length) break;
    const answers = await fetchAll(round.map((url) => ({ method: "GET", url, follow: true })));
    for (let i = 0; i < round.length; i++) {
      const problem = readSitemap(round[i], answers[i]);
      if (problem && answers[i] !== null) unreadable.push(round[i]);
    }
  }

  // Sample pages (home + up to 4 readable sitemap pages)
  const readable =
    robotsStatus === null || unreachable
      ? []
      : rules
        ? listed.filter((u) => {
            const p = new URL(u);
            return evalRule(groupsFor(rules, AGENT), p.pathname + p.search) !== "Blocked";
          })
        : listed;
  const picked = new Set([homeAnswer.url]);
  const others = [];
  for (const idx of [0, Math.floor(readable.length / 4), Math.floor(readable.length / 2), Math.floor((readable.length * 3) / 4)]) {
    const u = readable[idx];
    if (u && !picked.has(u)) {
      picked.add(u);
      others.push(u);
    }
  }
  const sampleAsks = [];
  for (const u of others) {
    sampleAsks.push({ method: "GET", url: u, accept: HTML_ACCEPT, follow: false });
    sampleAsks.push({ method: "GET", url: u, accept: MARKDOWN_ACCEPT, follow: false });
  }
  const sampleAns = sampleAsks.length ? await fetchAll(sampleAsks) : [];
  const linksFound = inspectAgentLinks(homeAnswer);
  const samples = [inspectSample(homeAnswer.url, homeAnswer, homeMdAns)];
  for (let i = 0; i < others.length; i++) {
    samples.push(inspectSample(others[i], sampleAns[i * 2], sampleAns[i * 2 + 1]));
  }

  // Evaluate all 9 checks identically to `services/web/aeo/src/audit.rs`
  // 0: CrawlerRules
  const allPagesSet = new Set([...listed, homeAnswer.url]);
  const pages = [...allPagesSet].map((u) => {
    const pu = new URL(u);
    return [u, pu.pathname + pu.search];
  });
  const blocked = rules && !unreachable ? robotsBlocked(rules, pages) : [];
  if (unreachable) failedChecks.add(0);
  if (blocked.some(([, list]) => list.length > 0)) failedChecks.add(0);
  if (rules && !unreachable) {
    const sig = robotsRestrictiveSignals(rules);
    if (sig.search || sig.ai_input) failedChecks.add(0);
  }

  // 1: TextWithoutJs
  if (samples.some((s) => s.text !== null && s.text < SHELL_TEXT && s.scripts !== null && s.scripts > 0)) {
    failedChecks.add(1);
  }

  // 2: IndexablePages
  if (samples.some((s) => s.status !== null && !isSuccess(s.status))) failedChecks.add(2);
  if (samples.some((s) => s.noindex)) failedChecks.add(2);
  if (samples.some((s) => s.canonical && s.canonical !== s.url)) failedChecks.add(2);

  // 3: Sitemaps
  if (defaultRead) {
    if (defaultRead.problem && !namedAny && defaultRead.answered) failedChecks.add(3);
    if (!defaultRead.problem && !namedAny) failedChecks.add(3);
  }
  if (unreadable.length > 0) failedChecks.add(3);

  // 4: LlmsTxt
  if (!llmsFound || llmsTitleVal === null || brokenLlmsLinks > 0) failedChecks.add(4);

  // 5: MarkdownCopy
  if (samples.some((s) => s.status !== null && isSuccess(s.status) && !s.markdown)) failedChecks.add(5);
  if (samples.some((s) => s.markdown && !s.vary_accept)) failedChecks.add(5);

  // 6: LinkHeaders
  if (linksFound.length === 0) failedChecks.add(6);

  // 7: DiscoveryFiles
  const discovery = DISCOVERY.map(([name, path, isJson], idx) =>
    inspectDiscovery(name, at(path), isJson, discoveryAns[idx]),
  );
  if (discovery.some((d) => d.state === "Invalid") || !discovery.some((d) => d.state === "Found")) {
    failedChecks.add(7);
  }

  // 8: McpServer
  const mcp = inspectMcp(cardProbeAns) ?? probeAns.map(inspectMcp).find(Boolean) ?? null;
  if (!mcp) failedChecks.add(8);

  const checks = CHECK_NAMES.map((check, idx) => ({
    check,
    passed: !failedChecks.has(idx),
  }));
  const passed = checks.filter((c) => c.passed).length;

  return {
    site: homeAnswer.url,
    domain: bare,
    cached: false,
    score: { passed, of: CHECK_NAMES.length },
    checks,
  };
}
