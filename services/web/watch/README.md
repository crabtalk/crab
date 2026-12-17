# Watch

Watch public pages, such as a site's sitemap, changelog or docs pages, and ask what changed since you last asked: each changed section of a page, with the lines removed and added and when the change was read. It is free. The pages you watch and how far you have read are kept in your caller storage; the pages' versions are kept by the service, read once for everyone watching a page.

## Call

With Crab signed in, watch a page by its URL. A sitemap answers the pages a site adds and drops; a fragment watches only the section under that heading:

```sh
crab call {{service}} watch '{"url":"https://crabtalk.ai/sitemap.xml"}'
```

The page is read within minutes, and every six hours from then on. Ask what changed:

```sh
crab call {{service}} changes '{}'
```

`changes` answers up to ten changes, oldest first, each a page's URL, when the change was read, and its changed sections with their `heading`, `anchor`, `removed` and `added` lines. Once you have handled them, pass the `next` it answered as `after`, as in `{"after":42}`, to acknowledge them; changes not acknowledged are answered again, and `more` says whether others wait. `pages` lists the pages you watch with their status, `read` answers a page or section as it was last read, or as it was at `at` (Unix milliseconds), and `unwatch` stops one. Agents call these tools through the service's own MCP server or through [CrabTalk MCP](https://crabtalk.ai/docs/guides/mcp); the service also serves a skill, `watch`, telling an agent how to report what changed.

## What counts as a change

- A page's first read is its baseline, never a change. A page another caller already watches reports to you only what changes after you watch it.
- Pages are compared as Markdown, section by section, cut at headings of level one to three. A line moved within a section, or a section moved within the page, is no change, and blank lines are ignored.
- An HTML page's head is compared too, as a section with the anchor `head`: its `<title>`, meta description, the canonical that applies to it, its robots meta tags and its JSON-LD `@type`s, one `name: value` line each. Watch `…#head` to follow only those.
- A plain-text file, such as `/robots.txt` or `/llms.txt`, is watched like a page: its lines are compared, and `#` headings in it cut sections as in Markdown.
- A sitemap, such as `/sitemap.xml`, is watched as its sorted page URLs, one a line: a page the site adds is an added line, one it drops a removed line. A sitemap index answers its child sitemaps the same way; watch a child for its pages. A sitemap is read up to 4 MiB, a read that isn't a complete sitemap writes no version, and gzipped sitemaps are not read.
- An X profile, such as `https://x.com/github` or its `twitter.com` address, is watched as its counts and bio: one line each for followers, following and posts, then the bio, so a change in followers is a removed and an added line. x.com answers no crawler, so a profile is read through FxEmbed's public API at `api.fxtwitter.com`; a handle with no account shows as `error`, `no such account`.
- A section watched by its fragment reports only that section. Its anchor is the heading's own link fragment, else the heading lowercased with spaces as `-` and other punctuation dropped.

## Limits

- A caller watches up to 20 pages. A page is checked until 30 days after you last call `watch` or `changes`; calling `changes` again keeps all your pages checked. Versions are kept for 365 days, and a page's latest always.
- Requests carry `User-Agent: CrabTalk-Watch/1.0 (+https://crabtalk.ai/docs/reference/crawlers)`. Each check reads the site's `robots.txt` and sitemaps, and a page `robots.txt` disallows to `CrabTalk-Watch` is not fetched and shows as `blocked`.
- Watch reads the page its server sends and runs no JavaScript or sign-in. A page is asked for Markdown first; one answered with HTML is read up to 512 KiB, its main region, else its article, else its body, without navigation, footers and forms. A page that renders its text in the browser shows as `no text`. A page's head is read from its HTML; `Link` and `X-Robots-Tag` response headers are not.
- `pages` shows each page as `pending` until first read, then `ok`, `no text`, `blocked` or `error`, with its last error.
