-- Google's latest inspection of each URL, as JSON, and when it ran in Unix ms.
CREATE TABLE inspections (
    url TEXT PRIMARY KEY,
    result TEXT NOT NULL,
    inspected_at INTEGER NOT NULL
);

-- One row per live inspection, kept 24 hours: each property's daily quota.
CREATE TABLE inspected (
    property TEXT NOT NULL,
    at INTEGER NOT NULL
);
CREATE INDEX inspected_property ON inspected (property, at);
