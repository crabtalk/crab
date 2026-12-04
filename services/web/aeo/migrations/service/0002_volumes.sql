-- Each listed query's Google search volume, from the month (YYYY-MM) it was
-- last asked of DataForSEO: null when Google has no figure.
CREATE TABLE volumes (
    query TEXT PRIMARY KEY,
    month TEXT NOT NULL,
    volume INTEGER,
    monthly TEXT NOT NULL
);
