-- Editable categories and saved CSV column mappings

-- Original name of a seeded category. Built-in rules and MCC defaults look categories up by
-- this, so renaming Groceries keeps them working. NULL for categories the user added.
ALTER TABLE categories ADD COLUMN builtin TEXT;
UPDATE categories SET builtin = name WHERE name IN
    ('Rent','Groceries','Restaurants','Transport','Travel','Subscriptions','Shopping','Health',
     'Education','Fees','Income','Investment','Family','Transfer','Other');
CREATE UNIQUE INDEX idx_categories_builtin ON categories(builtin);

-- One row per saved CSV layout. raw_imports.connector is 'csv:<id>', so rebuild can replay it
CREATE TABLE csv_profiles (
    id            INTEGER PRIMARY KEY,
    name          TEXT NOT NULL UNIQUE,
    mapping_json  TEXT NOT NULL,
    created_at    TEXT NOT NULL DEFAULT (datetime('now'))
);

INSERT INTO schema_migrations(version) VALUES (10);
