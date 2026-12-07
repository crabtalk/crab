-- Each page the caller watches, and the heading anchor of the one section watched, empty for the whole page. Versions up to `after` were written before it was watched.
CREATE TABLE pages (
    url TEXT NOT NULL,
    section TEXT NOT NULL,
    after INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (url, section)
);
