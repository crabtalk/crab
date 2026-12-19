-- Each X profile some caller watches, read through FxEmbed: when it was last fetched, and why that fetch failed, null when it did not.
CREATE TABLE watch_profiles (
    url TEXT PRIMARY KEY,
    fetched INTEGER NOT NULL,
    error TEXT
);
