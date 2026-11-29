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
```

`site` is the docs site's URL. `paths` lists the path prefixes of the docs pages, comma-separated, and defaults to `/`, every page the sitemaps list. The copy reads the site every minute: its `robots.txt` and sitemaps every 15 minutes, and up to four new or changed pages a run, so a site of a hundred pages fills in under half an hour. Everything it reads stays in the copy's database.

## Limits

- Requests carry `User-Agent: CrabTalk-Docs/1.0 (+https://crabtalk.ai/docs/reference/crawlers)`. Pages come from the site's sitemaps, as its `robots.txt` allows them to `CrabTalk-Docs`. Pages no sitemap lists are not read, and a page dropped from the sitemaps is no longer answered.
- A page is asked for Markdown first, with `Accept: text/markdown`, and Markdown it answers is kept as the site serves it: one request a page. A page answered with HTML costs a second request, for its Markdown copy at its URL with `.md` appended. A page without either is read from its server-rendered HTML, up to 512 KiB, without running JavaScript: its main region, else its article, else its body, becomes Markdown, and navigation, footers and forms are left out. A page that renders its text with JavaScript is kept without text.
- The site is read again every 15 minutes. A page is fetched again when its sitemap `lastmod` changes, or once a day when it has none.
- Sections are cut at headings of level one to three. `search` matches every word of the query, else any of them, ranked by SQLite full-text search.
