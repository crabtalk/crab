# AEO

Inspect a public page for technical SEO, check whether AI crawlers can read a site, audit a site and compare findings over time, and read how the site performs in Google Search. The checks and the audit need no provider key.

## Call

With Crab signed in to Cloud, call CrabTalk's deployment, `crabtalk/aeo`:

```sh
crab call crabtalk/aeo check '{"url":"https://example.com"}'
```

Returns the final URL, title, descriptions, canonical declarations and targets, HTML language, h1 headings, image counts and missing-alt samples, scoped robots directives, JSON-LD blocks, social metadata, hreflang declarations and findings. You can also call it through [CrabTalk MCP](https://crabtalk.ai/docs/guides/mcp).

- Metadata checks cover missing or multiple HTML titles (excluding SVG titles), missing or multiple descriptions, missing language, missing or multiple h1 headings and images without alt attributes. Empty alt attributes remain valid for decorative images.
- Canonical checks read HTML links and HTTP `Link` headers, report invalid targets, declarations outside `<head>`, multiple declarations and conflicting targets. The `canonical` field uses the first declaration applicable to the final page URL; all declarations and raw Link headers remain available as evidence. Header targets resolve against the response URL; HTML targets use the document base URL.
- JSON-LD checks parse each `application/ld+json` script, list discovered `@type` values, including arrays and nested graphs, and report invalid JSON or root, `@type` and `@graph` shapes. These checks do not establish full JSON-LD validity or rich-result eligibility.
- Social checks report Open Graph's required title, type, image and URL, Twitter Card metadata, invalid page/image/player URLs and conflicting scalar properties. Twitter title, description and image checks allow Open Graph fallbacks; multiple Open Graph images are allowed. Social findings describe sharing metadata, not ranking factors.
- Robots evidence retains the HTML or header source and crawler scope. Recognized meta names are `robots`, `googlebot`, `googlebot-news` and `bingbot`; X-Robots-Tag crawler names are retained. Noindex findings name their scope; they do not assert that every crawler is blocked.
- Hreflang checks inspect HTML head alternates for supported language, script and region codes, absolute HTTP/HTTPS targets and conflicting URLs for one language. `x-default` is accepted. Identical repeated targets are not conflicts.

`ai_access` reads whether AI crawlers can reach and read a site:

```sh
crab call crabtalk/aeo ai_access '{"site":"https://example.com/"}'
```

- Each of GPTBot, OAI-SearchBot, ChatGPT-User, ClaudeBot, Claude-SearchBot, Claude-User, PerplexityBot, Perplexity-User, Googlebot, Google-Extended, Google-CloudVertexBot, bingbot, Applebot, Applebot-Extended, Bytespider, meta-externalagent, meta-externalfetcher, FacebookBot, Amazonbot, DuckAssistBot, MistralAI-User and CCBot is `allowed`, `blocked` or `unspecified` for the root page's path, with the `robots.txt` group that applied: the crawler's own, else `*`. Rules are read as RFC 9309 reads them: the longest matching pattern wins, `allow` wins a tie, and `*` and a final `$` match. `unspecified` means no group names the crawler and there is no `*` group, or `robots.txt` did not answer 2xx.
- Each crawler's `Content-Signal` values for `search`, `ai-input` and `ai-train` come from the same selected groups as its crawl rule. If selected groups disagree, `no` takes precedence. The tool warns once per applicable group for each `ai-input=no` or `search=no` signal and names the affected crawlers.
- `/llms.txt`: its status, the H1 it opens with, its Markdown link count, and which of its first ten links did not answer 2xx.
- Characters of visible text and script elements in the root page's HTML response; a page with under 200 characters that runs scripts is reported as needing JavaScript for its content.
- Whether the root page answers at its URL with `.md` appended (`index.html.md` for a path ending in `/`), and whether it answers `Accept: text/markdown` with Markdown. A negotiated Markdown response without `Vary: Accept` triggers a warning because shared caches can serve it to browsers.
- Agent discovery links from the root HTML response's `Link` headers include `api-catalog`, `service-desc`, `service-doc`, `describedby` and Markdown `alternate`. An informational finding indicates when none are present.
- The root page's `check` report.

Informational findings identify things to review; an absent canonical or multiple h1 headings are not automatically errors. Title and description lengths are not pass/fail rules.

## Site audit

```sh
crab call crabtalk/aeo audit '{"site":"https://example.com/docs/","pages":["https://example.com/docs/install"],"max":25}'
```

One call does part of the audit and answers the pages checked and audited so far. Call again with the same site until the answer carries `report`. A large site takes several calls. A later call with other `pages` or `max` continues the unfinished audit as it began; an audit left unfinished for a day starts over.

Pass the site's root for the whole site or a path for one section. The audit reads robots.txt and same-origin sitemaps, then checks up to 1,000 listed URLs in URL order, resuming after the last URL it reached and wrapping at the end. It reuses ETag and Last-Modified validators and compares the SEO fields in HTML responses. It reports redirects, failed responses and sitemap entries blocked by robots rules. Discovery reads up to eight sitemap files of 4 MiB each and records up to 50,000 listed URLs. When discovery is incomplete, the report indicates it and preserves previously known sitemap rows.

Use the optional `pages` array to prioritize sitemap URLs you know changed. The audit fills the remaining slots with never-scanned pages, then changed pages with the most incoming internal links, then the oldest remaining scans. The optional `max` defaults to 1,000 and is capped at 1,000. A page beyond the limit stays pending for a later run.

The report opens with new and fixed findings. It also shows the full findings within the report limit and the counts of listed, checked, audited and pending pages. Cross-page checks cover duplicate titles and descriptions, canonical targets, broken internal links and reachable HTML pages missing from a complete sitemap. A cross-page fix requires current checks of the pages involved. Findings that rely on earlier scans are marked stale. The first completed audit establishes the baseline. When the origin's root offers Markdown, the report also flags audited sitemap pages without a Markdown copy and reports when those pages gain one, even if the HTML is unchanged.

The audit keeps scans, the latest report and the unfinished audit for each site or section in your caller storage. Download or delete the data under Storage in your CrabTalk settings.

Audits are free to run.

## Search volumes

`volumes` reports how many times a month Google is searched for each query in the var `queries`, one a line, in the United States, most searched first: the average of the last 12 months, and each month.

```sh
crab call crabtalk/aeo volumes '{}'
```

The figures come from DataForSEO through the `dataforseo` credential and are kept in the deployment's own database. `volumes` reads them, never calls DataForSEO, and is free to call. The cron `refresh` runs daily at 06:00 UTC and asks DataForSEO, in one request, only for the listed queries without a figure from the current month: once a month for an unchanged list, and the day after a query is added. `crab cron run crabtalk/aeo refresh` runs it at once. Queries are lowercased with their spaces collapsed, and `queries` lists at most 1,000. A query Google has no figure for reports none until the next month's refresh.

A remix sets `queries` in `crab.remix.toml`, and the `dataforseo` credential to the Base64 of its DataForSEO `login:password`. Without the credential `refresh` fails and `volumes` reports no figures.

## Search Console

Four tools read one Google Search Console property, the var `property`. On `crabtalk/aeo` it is `sc-domain:crabtalk.ai`: anyone can read crabtalk.ai's own search data.

```sh
crab call crabtalk/aeo queries '{"days":28}'
```

- `queries`: clicks, impressions, click-through rate and average position for each search query, most clicked first. `page` keeps only searches that showed that page.
- `pages`: the same figures for each page. `query` keeps only pages shown for that query.
- `inspect`: whether Google indexed a URL of the site and why, its last crawl and the canonical Google chose. Google is asked about a URL at most once an hour, and at most 2,000 times in any 24 hours across all URLs, its daily quota per property. Between, the last answer returns with `cached` true, `inspected_at` and `next_update`; a URL never inspected is refused until the quota frees, the time named in the refusal. Answers are kept in the deployment's own database.
- `sitemaps`: the submitted sitemaps, when Google last read each, the URLs each lists and their errors and warnings.

`days` runs 1 to 480 and defaults to 28; `limit` runs 1 to 1,000 and defaults to 100. Search Console data lags two to three days and goes back 16 months. The tools are free to call.

A remix sets `property` in `crab.remix.toml`, as `sc-domain:example.com` for a domain property or `https://example.com/` for a URL-prefix property, and connects a Google account that can read the property, approving read-only Search Console access. Without a connected account the four tools are refused; the checks and the audit work either way. A remix takes calls from its owner alone unless `public` is set in `crab.remix.toml`.

## Limits

Every request carries `User-Agent: CrabTalk-AEO/1.0 (+https://crabtalk.ai/docs/reference/crawlers)`. The audit follows the `robots.txt` group for `CrabTalk-AEO`, else `*`.

The page checks inspect the returned UTF-8 HTML and response headers. `ai_access` reads `robots.txt` and `llms.txt` at the root page's origin without following their redirects, up to 512 KiB each, and checks the root path. The checks use static HTTP responses. Use `audit` to check same-origin canonical and internal link targets. Hreflang reciprocity, HTTP-header and sitemap hreflang annotations, and remote JSON-LD contexts are outside the page checks.

Accepts at most 12,000 DOM nodes, 12,000 start tags, 12,000 total attributes, depth 128 and 128 attributes per element. Fetches at most 512 KiB of HTML with up to three redirects and a ten-second timeout per request. Unsupported content types and unsuccessful HTTP responses fail explicitly. Reports include at most twenty h1 texts and twenty missing-alt image samples beside their full counts; metadata reports over 256 KiB fail explicitly. Image sample positions are one-based among all img elements; JSON-LD block positions are one-based among matching scripts. Other evidence lists are complete within the report limit.

Markdown coverage adds up to two GETs at the root and up to two per page the run audits or rechecks after a prior audit. The audit tries the method that worked at the root first, then falls back to the other: a `.md` URL (`index.html.md` for a trailing slash) or `Accept: text/markdown`.

[Source deployment](https://github.com/crabtalk/crab/blob/main/services/README.md#building-from-source) · [Rust API](https://github.com/crabtalk/crab/blob/main/services/web/aeo/LIBRARY.md) · [Google metadata documentation](https://developers.google.com/search/docs/crawling-indexing/special-tags) · [Search Console API](https://developers.google.com/webmaster-tools/v1/api_reference_index) · [DataForSEO search volume](https://docs.dataforseo.com/v3/keywords_data/google_ads/search_volume/live/)
