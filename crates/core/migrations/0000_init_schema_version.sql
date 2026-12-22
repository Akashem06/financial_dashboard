-- Bootstrap: tracks which migrations have been applied.
-- Each subsequent migration file is run once and recorded here.
CREATE TABLE IF NOT EXISTS schema_migrations (
    version     INTEGER PRIMARY KEY,
    applied_at  TEXT NOT NULL DEFAULT (datetime('now'))
);
