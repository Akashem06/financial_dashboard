-- Alerts engine. Checks write alerts, notifiers deliver them through channels.
-- None of this is derived from raw data, so rebuild never touches it.

-- One row per distinct warning, dedup_key stops the same warning from repeating
CREATE TABLE alerts (
    id             INTEGER PRIMARY KEY,
    kind           TEXT NOT NULL,                       -- check id, e.g. budget_pace
    dedup_key      TEXT NOT NULL UNIQUE,
    severity       TEXT NOT NULL CHECK(severity IN ('info','warn','critical')),
    title          TEXT NOT NULL,                       -- safe for push, no amounts or merchants
    body           TEXT NOT NULL,                       -- full detail, shown in the app
    data_json      TEXT NOT NULL DEFAULT '{}',
    created_at     TEXT NOT NULL DEFAULT (datetime('now')),
    acked_at       TEXT,
    snoozed_until  TEXT                                 -- YYYY-MM-DD, hidden until then
);
CREATE INDEX idx_alerts_created ON alerts(created_at);

-- Delivery channels, config_json holds whatever the channel kind needs (url, token, format)
CREATE TABLE alert_channels (
    id            INTEGER PRIMARY KEY,
    name          TEXT NOT NULL UNIQUE,
    kind          TEXT NOT NULL,                        -- ntfy | webhook
    config_json   TEXT NOT NULL DEFAULT '{}',
    min_severity  TEXT NOT NULL DEFAULT 'warn' CHECK(min_severity IN ('info','warn','critical')),
    detail        TEXT NOT NULL DEFAULT 'title' CHECK(detail IN ('title','full')),
    enabled       INTEGER NOT NULL DEFAULT 1,
    created_at    TEXT NOT NULL DEFAULT (datetime('now'))
);

-- Which alert went to which channel, failed sends retry on the next run
CREATE TABLE alert_deliveries (
    alert_id    INTEGER NOT NULL REFERENCES alerts(id) ON DELETE CASCADE,
    channel_id  INTEGER NOT NULL REFERENCES alert_channels(id) ON DELETE CASCADE,
    attempts    INTEGER NOT NULL DEFAULT 0,
    sent_at     TEXT,
    last_error  TEXT,
    PRIMARY KEY (alert_id, channel_id)
);

INSERT INTO schema_migrations(version) VALUES (9);
