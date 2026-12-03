# DataForSEO

Rust library for code running in a CrabTalk service. It has no standalone tools or deployable template; link it into your service, then expose the operations your users need.

Monthly Google search volumes of keywords, from DataForSEO's Google Ads data, sent with the deployment's DataForSEO credentials.

## Using it

Add the library to your service's crate:

```toml
[dependencies]
crabkit = { git = "https://github.com/crabtalk/crab", features = ["dataforseo"] }
```

The library is also the crate `crabkit-dataforseo` on its own.

Call it from your own tools:

```rust,ignore
use berm_lang::{Result, tool};
use crabkit::dataforseo::{Market, Volume};

/// Monthly searches of a keyword in the United States
#[tool]
pub fn volume(keyword: String) -> Result<Vec<Volume>> {
    let market = Market { location: 2840, language: "en".into() };
    market.volumes(&[keyword])
}
```

The service declares nothing the library already declares: the library's `crab.toml` declares the optional `dataforseo` credential for `api.dataforseo.com`, and it reaches the service's manifest when the service links the library.

- `Market { location, language }` is a DataForSEO location code, 2840 for the United States, and a language code, `en`.
- `market.volumes(&keywords)` answers each keyword's average monthly searches over the last 12 months and each of those months, in one request for up to `KEYWORDS` (1,000) keywords. More are refused unsent. Google counts keywords lowercased, merges near-identical phrasings into one figure, and answers no row for a keyword it refuses.
- Every request spends the DataForSEO balance, and a request for 1,000 keywords costs the same as one. Errors keep DataForSEO's status code and message.

## Setting it up

Set the `dataforseo` credential's `DATAFORSEO_AUTH_TOKEN` to the Base64 of the account's `login:password` from [API Access](https://app.dataforseo.com/api-access). A daily cost limit under DataForSEO's API Settings caps what the deployment can spend.

[Search volume endpoint](https://docs.dataforseo.com/v3/keywords_data/google_ads/search_volume/live/) · [Pricing](https://dataforseo.com/pricing)
