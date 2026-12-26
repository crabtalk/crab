# crab-robots

Parse `robots.txt` in Rust and check whether a crawler may fetch a path, by the rules of [RFC 9309](https://www.rfc-editor.org/rfc/rfc9309). It is `no_std` with `alloc`, has no dependencies, and makes no requests: you pass it the file's text.

```sh
cargo add crab-robots
```

```rust
use crab_robots::Robots;

let robots = Robots::from(
    "User-agent: *\n\
     Disallow: /private/\n\
     Allow: /private/press$\n\
     Sitemap: https://example.com/sitemap.xml\n",
);

let rules = robots.applied("MyBot/1.0");
assert!(rules.allows("/blog"));
assert!(!rules.allows("/private/notes"));
assert!(rules.allows("/private/press"));
assert_eq!(robots.sitemaps, ["https://example.com/sitemap.xml"]);
```

- **Groups:** a crawler gets the groups that name it, ASCII case ignored, or those for `*` when none does.
- **Rules:** the longest matching pattern decides, and `Allow` wins a tie. `*` matches any run of characters and a final `$` the end of the path.
- **Paths:** pass a URL's path and query. They are compared percent-encoded, so `/café` and `/caf%C3%A9` are the same.
- **Content signals:** `Content-Signal` values are kept as written, for the file and for each group.

To read the sitemaps it lists, see [`crab-sitemap`](https://crates.io/crates/crab-sitemap). Both are part of [CrabTalk](https://crabtalk.ai).

## License

Apache-2.0
