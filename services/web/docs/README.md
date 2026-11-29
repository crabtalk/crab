# Docs

Serve a documentation site to agents: search its pages, read a page or one of its sections, and find exact text such as a command, a flag or an error code. A deployed copy reads one site, the pages its sitemaps list under the paths you choose, and keeps them in its own database.

## Call

Each copy answers for its own site. With Crab signed in, call a copy by its address:

```sh
crab call owner/docs search '{"query":"custom domain"}'
```

Replace `owner/docs` with the copy's address. `search` answers up to ten sections, best first, each with its page URL, title, heading, the section's anchor and an excerpt. Then read the page, or only the section:

```sh
crab call owner/docs read '{"page":"/docs/guides/domains","section":"limits"}'
```

`read` with no `page` lists every page it holds. `grep` answers up to fifty lines that hold a text, ignoring case:

```sh
crab call owner/docs grep '{"text":"crab domain add"}'
```

All three read only and are free. The copy also serves a skill, `docs`, over MCP's skills extension: it tells an agent to search, read the section and grep for exact names before answering, and to cite the page. Agents call them through the copy's own MCP server, or through [CrabTalk MCP](https://crabtalk.ai/docs/guides/mcp). To let agents connect with no sign-in, register an app with `--mcp --anonymous` for the copy; see [service MCP servers](https://crabtalk.ai/docs/guides/service-mcp).

## Deploy your own

```sh
crab deploy crabtalk/docs
crab var set docs site https://docs.example.com
crab var set docs paths /docs/,/guides/
crab cron run docs crawl
```

`site` is the docs site's URL. `paths` lists the path prefixes of the docs pages, comma-separated, and defaults to `/`, every page the sitemaps list. `crab cron run docs crawl` crawls now; otherwise the copy crawls the site once a day, at midnight UTC, or as often as `crab cron set docs crawl "0 * * * *"` sets: it reads its `robots.txt` and sitemaps, then fetches every page that is new, changed or failed last time, a run after another until none is left. The first crawl reads every page; a site of a few hundred pages with Markdown copies fills in minutes. Everything it reads stays in the copy's database.

## Limits

- Requests carry `User-Agent: CrabTalk-Docs/1.0 (+https://crabtalk.ai/docs/reference/crawlers)`. Pages come from the site's sitemaps, as its `robots.txt` allows them to `CrabTalk-Docs`. Pages no sitemap lists are not read, and a page dropped from the sitemaps is no longer answered.
- Docs reads static pages and runs no JavaScript. A page is asked for Markdown first, with `Accept: text/markdown`, and Markdown it answers is kept as the site serves it: one request a page. A page answered with HTML costs a second request, for its Markdown copy at its URL with `.md` appended.
- A page with no Markdown is read from the HTML its server sends, up to 512 KiB: its main region, else its article, else its body, becomes Markdown, and navigation, footers and forms are left out. A page that renders its text in the browser, as a single-page app does, is kept without text. Serve Markdown copies, or render the docs on the server.
- A crawl fetches a page again when its sitemap `lastmod` changes. A page with no `lastmod` is asked again each crawl with `If-None-Match` and `If-Modified-Since`, and one that answers unchanged is kept as it is.
- A run takes up to 20 pages answered as Markdown, or one read from HTML, so a site served only as HTML takes about a run a page.
- Sections are cut at headings of level one to three. `search` matches any word of the query, common question words aside, ranked by SQLite full-text search: sections matching more of the words rank higher, and a word in a heading counts ten times one in the text.
