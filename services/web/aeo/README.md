# AEO

Audit whether AI crawlers, answer engines and agents can reach and read a site, from what the site serves to anyone: its `robots.txt`, sitemaps, `llms.txt`, home page headers, five sample pages, agent discovery files and MCP server. It is free and needs no provider account. The service keeps each domain's latest report, and `audits` counts, ranks and filters them; who asked is not kept.

## Call

With Crab signed in, audit a site by its domain or a URL:

```sh
crab call {{service}} audit '{"site":"example.com"}'
```

One call audits the whole site and answers in seconds. `score` counts the checks passed of nine; a check passes when it found no issue. `checks` lists all nine in a fixed order, each with `passed`, its `severity` (`keeps_agents_out`, `fix` or `info`, the worst of its issues) and its `issues`: a message saying what to fix, how many pages it affects and up to three of them. `evidence` holds what the checks read: each crawler's blocked pages and content signals, the sitemaps read, `llms.txt`, the home page's `Link` headers, each sample page, the discovery files and the MCP server found. A domain audited in the last ten minutes answers that audit, with `cached` true, without reading the site again. Agents call it through the service's own MCP server or through [CrabTalk MCP](https://crabtalk.ai/docs/guides/mcp).

`audits` queries the stored audits: the latest of each domain audited, highest score first, each with its rank, score and when it was audited, and above them how many matched, their average score and how many failed each check. `domains` keeps only the domains listed, up to 1,000, such as a list of companies, and names those with no stored audit in `missing`; `failing` keeps only the audits that failed one check, such as `llms_txt`. Ranks count among the audits matched, and equal scores share one. It answers 50 audits a page, up to 200 with `limit`; pass a page's `next` as `after` for the one after it.

```sh
crab call {{service}} audits '{"domains":["stripe.com","vercel.com","figma.com"],"failing":"llms_txt"}'
```

## What it checks

- **AI crawlers kept out.** Each `robots.txt` rule is applied, as RFC 9309 reads it, to every page the sitemaps list and the home page, for GPTBot, OAI-SearchBot, ChatGPT-User, ClaudeBot, Claude-SearchBot, Claude-User, PerplexityBot, Perplexity-User, Googlebot, Google-Extended, Google-CloudVertexBot, bingbot, Applebot, Applebot-Extended, Bytespider, meta-externalagent, meta-externalfetcher, FacebookBot, Amazonbot, DuckAssistBot, MistralAI-User and CCBot; crawlers blocked from the same pages are one issue. `Content-Signal` values of `search=no` or `ai-input=no` are issues too, and a `robots.txt` answering 5xx or 429 is one, since crawlers then treat every page as disallowed.
- **`llms.txt`.** Missing, not opening with an H1, or with links among its first ten answering 404 or 410.
- **Sitemaps.** Those `robots.txt` names, else `/sitemap.xml`, and the sitemaps an index names: none readable, `/sitemap.xml` not named by a `Sitemap:` line, or a named one answering an error or not being a sitemap.
- **`Link` headers.** Whether the home page points agents at an API catalog, API description, docs or a Markdown copy.
- **Sample pages.** The home page and the sitemap's pages at its start, a quarter, half and three quarters of the way, of those `robots.txt` lets `CrabTalk-AEO` read, so an unchanged site samples the same pages; none but the home page when `robots.txt` does not answer or answers a server error. Each is read as crawlers read it: a page that does not answer 200, that asks for `noindex`, whose canonical names another URL, or with under 200 characters of text and scripts, so its content needs JavaScript. Each is asked for `Accept: text/markdown`: a page answering HTML has no Markdown copy, and one answering Markdown without `Vary: Accept` can be cached for browsers.
- **Agent discovery files.** The API catalog, MCP Server Card, Agent Skills index, A2A agent card, OAuth protected resource metadata, `auth.md` and AI catalog at their well-known paths, each `found`, `absent` or `invalid`. Publishing none is an `info` issue; a JSON file that is not JSON is a `fix` one.
- **An MCP server.** An MCP `initialize` request is posted to the endpoint the Server Card names, `mcp.<domain>/`, `mcp.<domain>/mcp` and `<domain>/mcp`; a JSON-RPC answer, or a 401 whose `WWW-Authenticate` names `resource_metadata`, is a server, and `sign_in` says it asked for one. None found is an `info` issue.

## Limits

- Requests carry `User-Agent: CrabTalk-AEO/1.0 (+https://crabtalk.ai/docs/reference/crawlers)`, and a site may answer it differently from the crawlers it names. No JavaScript runs.
- A request waits eight seconds and follows up to three redirects, except sample pages, which answer as they are. A `robots.txt`, sitemap or sample page that does not answer in time is shown without an issue; a home page that does not answer fails the audit with the reason.
- Only a home page on a public domain name is stored and ranked; an IP address or a single-label host is audited and not kept.
- Up to eight sitemaps are read, each up to 8 MiB, and up to 50,000 of the site's pages from them. A page is read up to 4 MiB, and parsed up to 512 KiB without its scripts, styles and SVG; a larger one shows its `error`.

[Source deployment](https://github.com/crabtalk/crab/blob/main/services/README.md#building-from-source) · [Rust API](https://github.com/crabtalk/crab/blob/main/services/web/aeo/LIBRARY.md)
