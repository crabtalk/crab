# Cloudflare Analytics Rust library

Read daily page views, visits, top paths and referrers for one Cloudflare zone hostname through the [GraphQL Analytics API](https://developers.cloudflare.com/analytics/graphql-api/tutorials/end-customer-analytics/).

A consuming service enables `secret_resources = true` and passes a granted runtime secret ID to `traffic::Site::traffic`. The Cloudflare token needs zone Analytics Read access. The query accepts an inclusive start and exclusive end in Unix seconds, up to 31 days. Counts identify adaptive sampling when Cloudflare reports a sample interval above one.
