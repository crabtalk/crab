# Docs

Serve a documentation site to agents: search its pages, read a page or one of its sections, and find exact text such as a command, a flag or an error code. It reads one site, the pages its sitemaps list under its docs URL, and keeps them in its own database.

## Call

With Crab signed in, call it by its address:

```sh
crab call {{service}} search '{"query":"custom domain"}'
```

`search` answers up to ten sections, best first, each with its page URL, title, heading, the section's anchor and an excerpt. Then read the page, or only the section:

```sh
crab call {{service}} read '{"page":"/docs/platform/service-mcp","section":"custom-domains"}'
```

`read` with no `page` lists every page it holds. `grep` answers up to fifty lines that hold a text, ignoring case:

```sh
crab call {{service}} grep '{"text":"crab domain add"}'
```

All four (`search`, `read`, `grep`, and `status`) are read-only and free. `status` reports the configured docs URL, indexed page and section counts, failed fetches, last crawl timestamp, and indexed pages. It also serves a skill, `docs`, over MCP's skills extension: it tells an agent to search, read the section and grep for exact names before answering, and to cite the page. Agents call them through its own MCP server, with no sign-in since all four take anonymous calls (see [service MCP servers](https://crabtalk.ai/docs/platform/service-mcp)), or through [CrabTalk MCP](https://crabtalk.ai/docs/platform/mcp).

## Crawling

The var `site` is the docs' URL, such as `https://docs.example.com/docs/`: its origin finds `robots.txt` and the sitemaps, and pages outside its path are skipped unless the var `pages` names them, a URL or a path on the site a line, such as `/pricing`. A remix sets its own in `crab.remix.toml`, and takes a Pro plan on CrabTalk, since a crawl reads more in a run than Free allows.

The service crawls its site once a day, at midnight UTC: it reads its `robots.txt` and sitemaps, then fetches every page that is new, changed or failed last time, a run after another until none is left. The first crawl reads every page; a site of a few hundred pages with Markdown copies fills in minutes. Everything it reads stays in the service's database.

## Limits

- Requests carry `User-Agent: CrabTalk-Docs/1.0 (+https://crabtalk.ai/docs/reference/crawlers)`. Pages come from the site's sitemaps, as its `robots.txt` allows them to `CrabTalk-Docs`. Pages no sitemap lists are not read, and a page dropped from the sitemaps is no longer answered and is deleted when the crawl finishes.
- Docs reads static pages and runs no JavaScript. A page is asked for Markdown first, with `Accept: text/markdown`, and Markdown it answers is kept as the site serves it: one request a page. A page answered with HTML costs another request for its Markdown copy, at `<url>.md`, or two for a trailing-slash URL, at `index.html.md` and `<trimmed>.md`. Sitemap `.md` duplicates under the docs prefix are skipped unless explicitly named in `pages`.
- A page with no Markdown is read from the HTML its server sends, up to 512 KiB: its main region, else its article, else its body, becomes Markdown, and navigation, footers and forms are left out. A page that renders its text in the browser, as a single-page app does, is not indexed. Serve Markdown copies, or render the docs on the server.
- A crawl fetches a page again when its sitemap `lastmod` changes. A page with no `lastmod` is asked again each crawl with `If-None-Match` and `If-Modified-Since`, and one that answers unchanged is kept as it is.
- A run writes at most 1,000 rows, index entries included: up to 100 URLs a sitemap added, changed or dropped, or up to 150 sections. The rest waits for the next run, right after, so a page just read is searched a run later.
- A run takes up to 20 pages answered as Markdown and stops after one answered with HTML, even when its `.md` copy is kept, so a site that answers HTML takes about a run a page.
- Sections are cut at headings of level one to three. `search` matches any word of the query, common question words aside, ranked by SQLite full-text search: sections matching more of the words rank higher, and a word in a heading counts ten times one in the text.
