-- Add UNIQUE(name) to categories and UNIQUE(field,match_type,pattern) to rules.
-- Also removes the duplicate category rows that accumulated before the constraint existed.

PRAGMA foreign_keys = OFF;

-- Remove duplicates: keep the lowest id for each category name.
DELETE FROM categories WHERE id NOT IN (
    SELECT MIN(id) FROM categories GROUP BY name
);

-- Recreate categories with UNIQUE(name).
CREATE TABLE categories_new (
    id        INTEGER PRIMARY KEY,
    name      TEXT NOT NULL UNIQUE,
    parent_id INTEGER REFERENCES categories_new(id),
    kind      TEXT NOT NULL CHECK(kind IN ('expense','income','transfer'))
);
INSERT INTO categories_new SELECT id, name, parent_id, kind FROM categories;
DROP TABLE categories;
ALTER TABLE categories_new RENAME TO categories;

-- Recreate rules with UNIQUE(field, match_type, pattern).
-- Keeps the first occurrence of any duplicate.
CREATE TABLE rules_new (
    id          INTEGER PRIMARY KEY,
    priority    INTEGER NOT NULL DEFAULT 0,
    field       TEXT NOT NULL,
    match_type  TEXT NOT NULL CHECK(match_type IN ('contains','regex','exact')),
    pattern     TEXT NOT NULL,
    category_id INTEGER NOT NULL REFERENCES categories(id),
    enabled     INTEGER NOT NULL DEFAULT 1,
    UNIQUE(field, match_type, pattern)
);
INSERT OR IGNORE INTO rules_new SELECT * FROM rules;
DROP TABLE rules;
ALTER TABLE rules_new RENAME TO rules;

PRAGMA foreign_keys = ON;

INSERT INTO schema_migrations(version) VALUES (3);
