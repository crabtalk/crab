---
name: watch
description: Report what changed on the web pages the person watches, such as a site's sitemap, changelog or docs pages. Use when asked what changed, to keep an eye on a page or a site's pages, or for a regular report.
---

# Watch

This server reads the pages the person watches every six hours and keeps each version. Report from it, not from memory or a fresh visit: it holds what the page said before.

1. To watch a page, call `watch` with its URL. Add the heading's fragment, such as `#limits`, to watch only that section. `pages` lists what is watched and whether each page reads: `no text` means it renders in the browser, `blocked` that its `robots.txt` disallows it.
2. Call `changes`. Each change is a page, when it was read, and each changed section with the lines `removed` and `added`.
3. When a change needs context, call `read` with the page and the section's `anchor` as its fragment; pass `at` to read it as it was before.
4. Report each change: the page and section, what it said and what it says now, and when it changed, citing the URL with its anchor. A section anchored `head` is the page's title, meta description, canonical, robots tags and schema types; `robots.txt` and `llms.txt` can be watched like pages, and a sitemap such as `/sitemap.xml` as its page URLs, so an added line is a new page on the site. An X profile, such as `https://x.com/github`, is watched as its follower, following and post counts and its bio: report its follower change as the old and new count. On other pages, leave out changes that only touch counters, rotating testimonials or other text that changes on every visit, and dates such as "Last updated" unless the person asks how fresh a page is kept.
5. Once reported, call `changes` with the `next` it answered as `after`. Until then the same changes are answered again. While `more` is true, call it again for the rest.

If nothing changed, say so. Never describe a page's change from memory.
