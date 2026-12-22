ALTER TABLE transactions ADD COLUMN category_rule_id INTEGER REFERENCES rules(id);

INSERT INTO schema_migrations(version) VALUES (2);
