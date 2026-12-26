-- The position the page's next section is cut at, null once all of its Markdown is in `docs_sections`.
ALTER TABLE docs_pages ADD COLUMN cut INTEGER;
CREATE INDEX docs_pages_cut ON docs_pages (url) WHERE cut IS NOT NULL;
