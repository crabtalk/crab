# AEO

Score a site on nine checks of whether AI crawlers, answer engines and agents can reach and read it, from what the site serves to anyone, and say what to fix first. It is free and needs no provider account.

## Call

Audit a site by its domain or a URL:

```sh
crab call {{service}} audit '{"site":"example.com"}'
```

It answers a `score` out of nine, then each of the nine `checks` with whether it passed, its severity (`keeps_agents_out`, `fix` or `info`) and its issues, each saying what to fix and on which pages. `evidence` holds what the checks read, and the `icon` the home page declares. A check passes when it found no issue.

Query the audits stored, without reading any site:

```sh
crab call {{service}} audits '{"domains":["stripe.com","vercel.com","figma.com"],"failing":"llms_txt"}'
```

It answers how many audits matched, their average score and how many failed each check, then the audits, highest score first, a page at a time. `domains` keeps a list of domains, such as a list of companies, and names those not yet audited; `failing` keeps the audits that failed one check.

Read one domain's stored audit, of any age, without reading the site:

```sh
crab call {{service}} report '{"site":"example.com"}'
```

It answers the stored `report`, how many stored audits scored `below` it and how many there are (`of`), and `scores`, how many passed each of 0 to 9 checks; null for a domain never audited. Through the service's own MCP server, it needs no sign-in.

Agents call all three through the service's own MCP server or through [CrabTalk MCP](https://crabtalk.ai/docs/platform/mcp).

## The nine checks

| Check | Fails when | Worst severity |
| --- | --- | --- |
| `crawler_rules` | `robots.txt` blocks one of 22 AI and search crawlers, such as GPTBot, ClaudeBot or PerplexityBot, from the home page or a page the sitemaps list; its content signals say `search=no` or `ai-input=no`; or it answers 5xx or 429, so crawlers treat every page as disallowed | `keeps_agents_out` |
| `text_without_js` | A sample page holds under 200 characters of text and runs scripts | `keeps_agents_out` |
| `indexable_pages` | A sample page doesn't answer 200, asks for `noindex`, or names another URL as its canonical | `keeps_agents_out` |
| `sitemaps` | None is readable, a named one answers an error or isn't a sitemap, or `robots.txt` names none | `fix` |
| `llms_txt` | It is missing, doesn't open with an H1, or one of its first ten links answers 404 or 410 | `fix` |
| `markdown_copy` | A sample page answers `Accept: text/markdown` with HTML, or with Markdown but no `Vary: Accept` | `fix` |
| `link_headers` | The home page's `Link` headers point agents at no API catalog, API description, docs or Markdown copy | `info` |
| `discovery_files` | The site publishes none of the API catalog, MCP Server Card, Agent Skills index, A2A agent card, OAuth protected resource metadata, `auth.md` or AI catalog, or one isn't valid JSON | `fix` |
| `mcp_server` | No MCP server answers `initialize` at the endpoint the Server Card names, `mcp.<domain>/`, `mcp.<domain>/mcp` or `<domain>/mcp` | `info` |

The sample pages are the home page and four the sitemaps list, at their start, a quarter, half and three quarters of the way, among those `robots.txt` lets `CrabTalk-AEO` read; when `robots.txt` doesn't answer, or answers 5xx or 429, only the home page.

## What it keeps

The service keeps each domain's latest report, replacing it at each audit. A domain audited in the last ten minutes answers that report, with `cached` true, without reading the site again. Only a public domain name is kept; who asked is not. On `crabtalk/aeo`, each audited domain's latest report is also served at `https://crabtalk.ai/use-cases/agent-readiness/{domain}` (and its Markdown twin at `.md`).

## Limits

- Requests carry `User-Agent: CrabTalk-AEO/1.0 (+https://crabtalk.ai/docs/reference/crawlers)`, and a site may answer it differently from the crawlers it names. No JavaScript runs.
- A request waits eight seconds and follows up to three redirects; sample pages answer as they are. A `robots.txt`, sitemap or sample page that doesn't answer in time raises no issue; a home page that doesn't answer fails the audit, with the reason.
- Up to eight sitemaps are read, each up to 8 MiB, and up to 50,000 of the site's pages from them. A page is read up to 4 MiB, and one still over 512 KiB without its scripts, styles and SVG isn't checked.
- `audits` answers 50 audits a page, up to 200 with `limit`; pass a page's `next` as `after`.

[Source deployment](https://github.com/crabtalk/crabtalk/blob/main/services/README.md#building-from-source) · [Rust API](https://github.com/crabtalk/crabtalk/blob/main/services/web/aeo/LIBRARY.md)
