-- Each message sent, and when it arrived in Unix ms. Nothing about its sender.
CREATE TABLE feedback (
    id INTEGER PRIMARY KEY,
    text TEXT NOT NULL,
    at INTEGER NOT NULL
);
