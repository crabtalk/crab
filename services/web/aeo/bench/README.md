# AEO benchmarks

Generate synthetic fixtures, then run the service from the repository root:

```sh
python3 services/web/aeo/bench/generate.py /tmp/crab-aeo-bench
crab budget bench services/web/aeo check --cases /tmp/crab-aeo-bench/seo.jsonl --runs 10
```

Workloads also cover a near-512 KiB JSON-LD graph, many JSON-LD blocks, and canonical, hreflang, social, robots and description evidence.

The workloads include normal pages, accepted boundary inputs, structural and size refusals, and a simulated 100 ms HTTP response. No upstream requests are sent. These fixtures do not establish coverage for every HTML input. Costs reflect the current budgets and the reported rate source; repeat after changing a budget.

## Site audit

Run the local fixture from the repository root.

```sh
cargo nextest run --manifest-path services/web/aeo/tests/runtime/Cargo.toml --no-capture -E 'test(=thousand_page_fixture)'
```

The fixture builds the Wasm service and uses caller SQLite storage and 1,000 HTML pages with 24 internal links each. It first establishes a baseline, then runs an unchanged audit with 304 responses and a changed audit with 200 HTML responses and revised titles, descriptions and headings. Both measured runs simulate 100 ms per page response. To reuse a built image, set `BERM_TEST_IMAGE_CRAB_AEO` to the image from `crab build services/web/aeo`.

Measured on arm64 macOS on 2026-12-04. Each audit is the calls of `audit` until a report comes back; the largest single call is what its budget has to hold.

| 1,000 checked pages | Calls | Rows read | Rows written | Guest CPU (µs) | Largest call's CPU (µs) | Largest call's rows read |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Nothing changed | 5 | 35,337 | 32 | 98,560 | 62,166 | 30,275 |
| Every page changed | 7 | 146,513 | 2,132 | 291,976 | 64,222 | 107,706 |
