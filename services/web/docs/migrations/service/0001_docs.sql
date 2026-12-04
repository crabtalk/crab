-- A docs page as last read, in Markdown.
CREATE TABLE docs_pages (
    url TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    markdown TEXT NOT NULL,
    read INTEGER NOT NULL
);

-- A page's text under each of its headings, in page order; the text before the first heading has no anchor.
CREATE TABLE docs_sections (
    id INTEGER PRIMARY KEY,
    url TEXT NOT NULL,
    position INTEGER NOT NULL,
    anchor TEXT NOT NULL,
    heading TEXT NOT NULL,
    body TEXT NOT NULL
);
CREATE INDEX docs_sections_page ON docs_sections (url, position);

CREATE VIRTUAL TABLE docs_search USING fts5(heading, body, content='docs_sections', content_rowid='id', tokenize='porter unicode61');
CREATE TRIGGER docs_section_insert AFTER INSERT ON docs_sections BEGIN
    INSERT INTO docs_search(rowid, heading, body) VALUES (new.id, new.heading, new.body);
END;
CREATE TRIGGER docs_section_delete AFTER DELETE ON docs_sections BEGIN
    INSERT INTO docs_search(docs_search, rowid, heading, body) VALUES ('delete', old.id, old.heading, old.body);
END;
