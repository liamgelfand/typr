-- Stop keeping an ordered keylog on disk.
--
-- Raw key events are no longer persisted by default; passive capture now
-- rolls each in-memory batch up into aggregates. Keep a per-session keystroke
-- count so session history stays meaningful, backfill it from the old log,
-- then purge every existing raw event once.

ALTER TABLE sessions ADD COLUMN key_count INTEGER NOT NULL DEFAULT 0;

UPDATE sessions
SET key_count = (SELECT COUNT(*) FROM events e WHERE e.session_id = sessions.id);

DELETE FROM events;

-- Opt-in raw event log (off by default) and its retention window.
INSERT OR IGNORE INTO settings (key, value) VALUES ('store_raw_events', 'false');
INSERT OR IGNORE INTO settings (key, value) VALUES ('raw_events_retention_days', '7');

-- Random per-install salt for window-title hashes.
INSERT OR IGNORE INTO settings (key, value) VALUES ('title_hash_salt', lower(hex(randomblob(16))));
