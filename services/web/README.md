# Web

Services for reading, inspecting and measuring websites.

- [AEO](aeo/README.md): technical page checks, AI crawler access, site audits, Google Search Console data and search volumes, deployed as `crabtalk/aeo`.
- [Analytics](analytics/README.md): website funnels and Stripe revenue attribution, configured as `crabtalk/analytics`.
- [Docs](docs/README.md): a documentation site's pages for agents, searched, read by section and grepped, configured as `crabtalk/docs`.
- [Watch](watch/README.md): public pages a caller watches, checked every six hours, and the sections that changed since the caller last asked, called at `crabtalk/watch`.

Deploy AEO with `crab deploy services/web/aeo` from a Cloud context for `crabtalk`; each deploy records the version others remix.
