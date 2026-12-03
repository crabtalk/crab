-- A remix's services that call its owner-only tools as its owner, as JSON, in
-- place of its image's; NULL keeps the image's.
ALTER TABLE services ADD COLUMN owners TEXT;
