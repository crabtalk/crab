# AEO Rust API

```toml
[dependencies]
aeo = { package = "crab-aeo", git = "https://github.com/crabtalk/crabtalk", tag = "v0.2.5", default-features = false }
```

```rust,ignore
use aeo::report::Report;

let report = Report::audit("example.com", now)?;
```

`Report::audit` audits a site from its home page as the `audit` tool does, dated `now` in Unix milliseconds; it neither reads nor keeps stored reports. `aeo::crawlers::Robots` reads a `robots.txt` as RFC 9309 does, `crawler` answering one crawler's rule and content signals for a path, and `aeo::llms` reads an `llms.txt`. The `audit` tool is exported with the default `tools` feature.
