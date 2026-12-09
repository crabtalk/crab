-- The latest audit of each domain: its score, the checks it passed as bits in
-- `CheckName` order, and its report as JSON.
CREATE TABLE audits (
    domain TEXT PRIMARY KEY,
    score INTEGER NOT NULL,
    passed INTEGER NOT NULL,
    report TEXT NOT NULL,
    audited_at INTEGER NOT NULL
);
CREATE INDEX audits_score ON audits (score DESC, domain);
