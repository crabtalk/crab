-- A remix's var values, as JSON, beside its text and schedules; a source
-- deployment's come from its image alone.
ALTER TABLE services ADD COLUMN vars TEXT NOT NULL DEFAULT '{}';
DROP TABLE service_vars;
