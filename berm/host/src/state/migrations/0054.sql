-- Whether calls from services are held too, or only wakes.
ALTER TABLE held_scopes ADD COLUMN calls INTEGER NOT NULL DEFAULT 1;
