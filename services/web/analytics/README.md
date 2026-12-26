# Analytics

Analytics measures how people find and move through your websites, from the page they land on to a click such as Subscribe, ties your Stripe payments to the visits that led to them, and reads how your sites do in Google Search. One deployment measures any number of your sites. `crabtalk/analytics` is a demo that measures CrabTalk's own sites in the open: it is public, so anyone signed in can read its reports, revenue and search data included. Remix it to measure yours, with your own Stripe, Cloudflare and Google accounts.

## Call

Attribute a site's visitors, paying customers and revenue to the channels that first brought them:

```sh
crab call {{service}} channels '{"since":0,"model":"first","domain":"crabtalk.ai"}'
```

## Set up a remix

1. Run `crab remix crabtalk/analytics`, then `crab remix` in the folder it writes. The deploy page offers the Stripe, Cloudflare and Google Search Console credentials; each is optional. On CrabTalk it takes a Pro plan: `funnel`, `channels` and `stats` read more in a call than Free allows.

   A remix is private unless `crab.remix.toml` sets `public = true`: it answers only your account, its members, keys and apps; everyone else gets `404`. Your snippets still record visits, because each calls through one of your account's apps. Setting `public = true` lets anyone signed in read your reports and revenue, as with `crabtalk/analytics`.
2. Add each site, as the deployment's owner:

   ```sh
   crab call <you>/analytics add_site '{"domain":"example.com"}'
   ```

   `remove_site` stops recording a site and keeps what it recorded; `sites` lists them. A domain is kept without `www.`, and visits to either host count for it.
3. For each site, register an app for its origin, including `www.` when the site uses it:

   ```sh
   crab app create site-analytics --origin https://example.com --service <you>/analytics
   ```

4. Add the snippet to each site with its app's id. The site owner manages consent for browser storage.

```html
<script>
(() => {
  const app = "<app id>";
  const id = (store, key) => store.getItem(key) || (store.setItem(key, crypto.randomUUID()), store.getItem(key));
  let visitor, session;
  try { visitor = id(localStorage, "crabtalk_vid"); session = id(sessionStorage, "crabtalk_sid"); } catch {}
  const q = new URLSearchParams(location.search);
  const track = (extra = {}) => fetch("https://api.crabtalk.ai/services/<you>/analytics/tools/track", {
    method: "POST",
    headers: { "Content-Type": "application/json", "X-App": app },
    body: JSON.stringify({
      domain: location.hostname, visitor, session: session || "none", path: location.pathname,
      referrer: document.referrer || null,
      utm: { source: q.get("utm_source"), medium: q.get("utm_medium"), campaign: q.get("utm_campaign") },
      ...extra,
    }),
    keepalive: true,
  });
  track();
  window.crabtalk = { track: (event) => track({ event }) };
})();
</script>
```

Single-page apps call `crabtalk.track()` on navigation, and `crabtalk.track("subscribe_click")` records a named event. An event name is 1 to 64 lowercase letters, digits, underscores or hyphens. Without a stored visitor id, the service uses the host's daily key for the browser; without either, the visit is refused. A visit to a domain not added is refused.

`event` records a named event, such as a signup, from your own backend, for the deployment's owner alone. Pass the visitor and session ids from the browser; the event takes the visitor's latest channel, or `direct`.

## Revenue

Revenue comes only from Stripe; no tool takes an amount. Copy the browser's ids into Stripe metadata as `crabtalk_visitor_id` and `crabtalk_session_id`: for payment-mode Checkout, both the session's `metadata` and `payment_intent_data.metadata`; for subscription-mode Checkout, both the session's `metadata` and `subscription_data.metadata`.

The Stripe credential is a restricted key with Read on Checkout Sessions, PaymentIntents, Customers and Invoices. `sync_revenue` runs every hour, and again at once while more history is left; a run writes at most 1,000 rows, about 200 payments. It reads newly created objects in bounded windows and keeps its progress; `channels` answers how far it has synced in `revenue_synced_through`. An object that completes or is paid after its creation time passes the cursor can be missed. Revenue records gross payments and subscription renewals, without later refunds.

## Reports

`funnel`, `channels` and `stats` take an inclusive `since` and an exclusive `until` in Unix seconds; omit `until` for now. Each takes an optional `domain` for one site; without it they report every site together, and revenue counts toward a site through visitors who visited it.

- `funnel` counts visitors who completed two to eight page or event steps in order within the window. A step starting with `/` is a page, ending in `*` a page prefix; any other step is an event name.
- `channels` reports visitors, paying customers and revenue by currency. Set `by` to `channel` (the default), `source`, `medium`, `campaign` or `landing`. First touch uses the earliest hit; last touch the latest hit before the visitor's first payment in the window, or their latest hit if unpaid. By `landing`, both use the earliest page view. Missing values and unmatched payments appear as `unattributed`.
- `stats` compares totals with the preceding period of equal length, with UTC buckets by `interval`, `day` (the default) or `week` (starting Monday). Conversion is paying customers divided by visitors. Revenue and revenue per visitor are in minor units by currency. Bounce rate is the share of sessions that start in the period with exactly one page view.
- `journey` takes a Stripe customer id or a visitor id in `customer`, and answers each visit's time, landing page, channel and pages, and the payments, in order, with the days from the first visit to the first payment. It keeps the earliest 25 visits, 25 pages a visit and 100 payments, flagging each list that was cut.
- `cloudflare_traffic` answers what Cloudflare served for a site: successful HTML responses, their visits, daily counts, and up to ten paths and referrers, for up to 31 days. The site's zone is found through the connected Cloudflare account, which grants Zone Read and Analytics Read, the first time it is asked. Sampled counts are marked.

## Search Console

With a Google account connected that can read a site's domain property, `sc-domain:<domain>` in Search Console, four tools read Google Search for each measured site. Connecting it approves read-only Search Console access; without it the four are refused.

```sh
crab call {{service}} search_queries '{"domain":"crabtalk.ai","days":28}'
```

- `search_queries`: clicks, impressions, click-through rate and average position for each search query, most clicked first. `page` keeps only searches that showed that page.
- `search_pages`: the same figures for each page. `query` keeps only pages shown for that query.
- `search_inspect`: whether Google indexed a URL of a measured site and why, its last crawl and the canonical Google chose. Google is asked about a URL at most once an hour, and at most 2,000 times in any 24 hours across a site's URLs, its daily quota per property. Between, the last answer returns with `cached` true, `inspected_at` and `next_update`; a URL never inspected is refused until the quota frees, the time named in the refusal. Answers are kept in the deployment's own database.
- `search_sitemaps`: the sitemaps submitted for a site, when Google last read each, the URLs each lists and their errors and warnings.

`days` runs 1 to 480 and defaults to 28; `limit` runs 1 to 1,000 and defaults to 100. Search Console data lags two to three days and goes back 16 months.

## Limits

Browser visits and events can be forged: anyone who reads a page can call `track` with its app id. Only added domains are counted, and the host limits each address per minute. Keep conversions you need to trust on Stripe or on your backend through `event`. `funnel`, `channels` and `stats` each read at most 100,000 rows, enough for about 50,000 visits and events in the window; a wider window is refused, so ask for a shorter one or one `domain`. The tools are free to call; storage counts toward the deployment owner's plan.
