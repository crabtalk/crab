-- A remix's text and cron expressions in place of its image's, as JSON.
ALTER TABLE services ADD COLUMN text TEXT;
ALTER TABLE services ADD COLUMN schedules TEXT NOT NULL DEFAULT '{}';
