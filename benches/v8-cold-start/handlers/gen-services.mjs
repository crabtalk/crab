import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const count = Number(process.argv[2] ?? "1000");
const outDir = process.argv[3];
if (!outDir) {
  console.error("Usage: node gen-services.mjs <count> <outDir>");
  process.exit(1);
}

mkdirSync(outDir, { recursive: true });

function rankBody(salt) {
  return `const SERVICE_SALT = ${JSON.stringify(salt)};
let SALT_SUM = 0;
for (let i = 0; i < SERVICE_SALT.length; i++) SALT_SUM += SERVICE_SALT.charCodeAt(i);

export function rank({ query, top_k, min_score, docs }) {
  const qTrim = query.trim();
  const qTokens = qTrim ? qTrim.toLowerCase().split(/\\s+/) : [];
  const scored = [];
  for (let d = 0; d < docs.length; d++) {
    const doc = docs[d];
    let score = doc.priority * 10;
    const tTrim = doc.title.trim();
    if (tTrim) {
      const titleTokens = tTrim.toLowerCase().split(/\\s+/);
      for (let i = 0; i < titleTokens.length; i++) {
        const tok = titleTokens[i];
        for (let q = 0; q < qTokens.length; q++) {
          if (tok === qTokens[q]) score += 25;
        }
      }
    }
    const bTrim = doc.body.trim();
    if (bTrim) {
      const bodyTokens = bTrim.toLowerCase().split(/\\s+/);
      for (let i = 0; i < bodyTokens.length; i++) {
        const tok = bodyTokens[i];
        for (let q = 0; q < qTokens.length; q++) {
          if (tok === qTokens[q]) score += 5;
        }
      }
    }
    const tags = doc.tags;
    for (let i = 0; i < tags.length; i++) {
      const tag = tags[i].toLowerCase();
      for (let q = 0; q < qTokens.length; q++) {
        if (tag === qTokens[q]) score += 15;
      }
    }
    score += (SALT_SUM + doc.id) % 7;
    if (score >= min_score) {
      scored.push([doc.id, score]);
    }
  }
  scored.sort((a, b) => (b[1] - a[1]) || (a[0] - b[0]));
  const matched = scored.length;
  const take = Math.min(top_k, matched);
  const top_ids = new Array(take);
  let checksum = SALT_SUM;
  for (let idx = 0; idx < take; idx++) {
    const [id, score] = scored[idx];
    top_ids[idx] = id;
    checksum += (idx + 1) * (id * 31 + score);
  }
  return { service: SERVICE_SALT, matched, top_ids, checksum };
}

export default {
  async fetch(request) {
    const url = new URL(request.url);
    if (url.pathname === "/health") return new Response("ok");
    if (request.method !== "POST") return new Response("not found", { status: 404 });
    const input = await request.json();
    return Response.json(rank(input));
  },
};
`;
}

for (let i = 0; i < count; i++) {
  const salt = `CRABTALK_BENCH_SERVICE_SALT_${String(i).padStart(4, "0")}`;
  writeFileSync(join(outDir, `svc-${i}.mjs`), rankBody(salt));
}
