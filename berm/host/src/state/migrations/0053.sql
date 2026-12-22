-- The data someone's event subscription reads, as the daemon last set it:
-- `whose` is the account whose caller storage it is, '' for the service's own.
-- `saves` counts its saves until the daemon confirms it was told.
CREATE TABLE service_watches (
    service TEXT NOT NULL,
    whose TEXT NOT NULL,
    saves INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (service, whose)
) WITHOUT ROWID;
CREATE INDEX idx_service_watches_saves ON service_watches (saves) WHERE saves > 0;
