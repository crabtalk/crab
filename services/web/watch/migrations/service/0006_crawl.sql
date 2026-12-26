CREATE TABLE IF NOT EXISTS crawl_sites (
    domain TEXT PRIMARY KEY,
    robots TEXT,
    signal TEXT,
    read INTEGER NOT NULL DEFAULT 0,
    failures INTEGER NOT NULL DEFAULT 0,
    first INTEGER NOT NULL DEFAULT 0,
    error TEXT,
    failed INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE crawl_sites_next (
    domain TEXT PRIMARY KEY,
    robots TEXT,
    signal TEXT,
    read INTEGER NOT NULL DEFAULT 0,
    failures INTEGER NOT NULL DEFAULT 0,
    first INTEGER NOT NULL DEFAULT 0,
    error TEXT,
    failed INTEGER NOT NULL DEFAULT 0,
    listing TEXT,
    dropped TEXT
);
INSERT INTO crawl_sites_next (domain, robots, signal, read, failures, first, error, failed)
    SELECT domain, robots, signal, read, failures, first, error, failed FROM crawl_sites;
DROP TABLE crawl_sites;
ALTER TABLE crawl_sites_next RENAME TO crawl_sites;
CREATE INDEX crawl_sites_first ON crawl_sites (first DESC, read);
CREATE INDEX crawl_sites_failed ON crawl_sites (failed);
CREATE INDEX crawl_sites_unsettled ON crawl_sites (domain) WHERE listing IS NOT NULL OR dropped IS NOT NULL;

CREATE TABLE IF NOT EXISTS crawl_urls (
    url TEXT PRIMARY KEY,
    domain TEXT NOT NULL,
    kind TEXT NOT NULL,
    lastmod TEXT,
    listed INTEGER NOT NULL DEFAULT 0,
    bytes INTEGER,
    due INTEGER DEFAULT 0
);
CREATE INDEX IF NOT EXISTS crawl_urls_domain ON crawl_urls (domain, kind);
CREATE INDEX IF NOT EXISTS crawl_urls_due ON crawl_urls (domain, due);

CREATE TABLE IF NOT EXISTS crawl_pages (
    url TEXT PRIMARY KEY,
    status INTEGER NOT NULL,
    etag TEXT,
    modified TEXT,
    lastmod TEXT,
    fetched INTEGER NOT NULL,
    title TEXT,
    description TEXT,
    text TEXT,
    error TEXT
);
