-- What a site's last read leaves to do in `crawl_urls`, done over the ticks after it, null once done: `listing` the URLs its sitemaps listed, each a URL, kind and lastmod, and `dropped` the URLs its robots.txt disallows, both as JSON.
ALTER TABLE crawl_sites ADD COLUMN listing TEXT;
ALTER TABLE crawl_sites ADD COLUMN dropped TEXT;
CREATE INDEX crawl_sites_unsettled ON crawl_sites (domain) WHERE listing IS NOT NULL OR dropped IS NOT NULL;
