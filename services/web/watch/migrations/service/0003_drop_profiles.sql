-- X profiles are no longer watched: drop them, their versions and their fetch record.
DELETE FROM watch_versions WHERE url IN (SELECT url FROM watch_pages WHERE domain = 'api.fxtwitter.com');
DELETE FROM watch_pages WHERE domain = 'api.fxtwitter.com';
DROP TABLE watch_profiles;
