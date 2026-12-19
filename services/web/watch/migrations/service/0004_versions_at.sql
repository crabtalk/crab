-- Versions by when they were read, for pruning those past retention.
CREATE INDEX watch_versions_at ON watch_versions (at);
