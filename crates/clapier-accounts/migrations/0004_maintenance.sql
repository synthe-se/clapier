-- What the hourly chores did to the database, for the one running it to
-- see (clapier --db-status, and the log at start). Kept ninety days.
CREATE TABLE maintenance (
    id INTEGER PRIMARY KEY NOT NULL,
    at INTEGER NOT NULL,
    freed_pages INTEGER NOT NULL,
    free_pages INTEGER NOT NULL,
    size_bytes INTEGER NOT NULL,
    checkpointed INTEGER NOT NULL
);
CREATE INDEX maintenance_at ON maintenance (at);
