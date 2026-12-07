-- Each page some caller watches: its site, when it stops being checked unless a caller names it again, and whether its last read held no text.
CREATE TABLE watch_pages (
    url TEXT PRIMARY KEY,
    domain TEXT NOT NULL,
    until INTEGER NOT NULL,
    empty INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX watch_pages_until ON watch_pages (until);

-- Each version of a page, written when its Markdown or its head changed: the head as lines of `name: value`, empty for a page with none. `id` only grows: callers acknowledge changes by it.
CREATE TABLE watch_versions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    url TEXT NOT NULL,
    at INTEGER NOT NULL,
    title TEXT NOT NULL,
    head TEXT NOT NULL,
    markdown TEXT NOT NULL
);
CREATE INDEX watch_versions_page ON watch_versions (url, id);
