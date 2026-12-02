# Search Console

Rust library for code running in a CrabTalk service. It has no standalone tools or deployable template; link it into your service, then expose the operations your users need.

A Google Search Console property's search performance, URL index status and sitemaps, read with an OAuth refresh token kept in the service's secrets.

## Using it

Add the library to your service's crate:

```toml
[dependencies]
crabkit = { git = "https://github.com/crabtalk/crab", features = ["search-console"] }
```

The library is also the crate `crabkit-search-console` on its own.

Call it from your own tools:

```rust,ignore
use berm_lang::{Result, tool};
use crabkit::search_console::{Dimension, Performance, Property, Search};

/// Top search queries over the last 28 days
#[tool(query)]
pub fn queries() -> Result<Vec<Performance>> {
    let property = Property(berm_lang::var("property")?);
    property.search(&Search::last(28, berm_lang::now(), Dimension::Query))
}
```

The service declares nothing the library already declares: the library's `crab.toml` declares `searchconsole.googleapis.com` and the optional `search_console` credential, and they reach the service's manifest when the service links the library.

- `Property(String)` is `sc-domain:example.com` for a domain property, or a URL-prefix property's URL, `https://example.com/`.
- `property.search(&Search)` reports clicks, impressions, click-through rate and average position, one row per value of a `Dimension` (query, page, country, device or date), most clicked first. `Search::last(days, now, by)` covers the last `days` days up to `now`; `filter` keeps rows whose dimension equals a text; `limit` runs 1 to 25,000.
- `property.inspect(url)` is Google's index status of one URL, in Google's terms.
- `property.sitemaps()` lists the submitted sitemaps with their URL counts, errors and warnings.
- Each operation first exchanges the refresh token for an access token, then makes one request. Errors keep Google's status and message.

## Setting it up

Set the three secrets of the `search_console` credential: an OAuth client ID and secret, and a refresh token for the scope `https://www.googleapis.com/auth/webmasters.readonly` from a Google account that can read the property. The credential's guide walks through Google Cloud and the OAuth Playground. Publish the OAuth app to In production: in Testing, Google expires refresh tokens after 7 days. Without the credential, every operation is refused.

[Search Console API](https://developers.google.com/webmaster-tools/v1/api_reference_index) · [Usage limits](https://developers.google.com/webmaster-tools/limits)
