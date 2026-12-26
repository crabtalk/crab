-- Sites in the order they are read: those watched first, then least recently read.
DROP INDEX crawl_sites_first;
CREATE INDEX crawl_sites_first ON crawl_sites (first DESC, read);
