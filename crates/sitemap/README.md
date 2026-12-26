# crab-sitemap

Parse XML sitemaps and sitemap indexes in Rust, as [sitemaps.org](https://www.sitemaps.org/protocol.html) describes them. It is `no_std` with `alloc` and makes no requests: you pass it the file's text.

```sh
cargo add crab-sitemap
```

```rust
use crab_sitemap::Sitemap;

let sitemap = Sitemap::parse(
    r#"<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
        <url>
            <loc>https://example.com/?a=1&amp;b=2</loc>
            <lastmod>2026-12-01</lastmod>
        </url>
    </urlset>"#,
);

assert!(sitemap.complete);
let (url, lastmod) = &sitemap.urls[0];
assert_eq!(url, "https://example.com/?a=1&b=2");
assert_eq!(lastmod.as_deref(), Some("2026-12-01"));
```

- **`urls`:** each page of a sitemap, with its `lastmod` as written.
- **`sitemaps`:** the sitemaps an index names. Fetch each one and parse it the same way.
- **`complete`:** false when the file was cut short or isn't a sitemap. The entries read before that point are kept.

An entry without a `loc` is left out, and the `loc` of an image or video inside an entry is not taken for the page's. A compressed `.xml.gz` file has to be decompressed first.

To find a site's sitemaps from its `robots.txt`, see [`crab-robots`](https://crates.io/crates/crab-robots). Both are part of [CrabTalk](https://crabtalk.ai).

## License

Apache-2.0
