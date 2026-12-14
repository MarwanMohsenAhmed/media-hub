-- MediaHub v3 initial schema.
-- Timestamps are Unix epoch seconds. Progress is a 0.0..=1.0 fraction.

CREATE TABLE settings (
    key TEXT PRIMARY KEY NOT NULL,
    value TEXT NOT NULL
);

CREATE TABLE downloads (
    id TEXT PRIMARY KEY NOT NULL,
    source_url TEXT NOT NULL,
    title TEXT NOT NULL,
    channel_name TEXT NOT NULL DEFAULT '',
    thumbnail_url TEXT NOT NULL DEFAULT '',
    preset TEXT NOT NULL,
    status TEXT NOT NULL,
    progress REAL NOT NULL DEFAULT 0.0,
    total_bytes INTEGER,
    downloaded_bytes INTEGER NOT NULL DEFAULT 0,
    output_path TEXT,
    error_message TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE INDEX idx_downloads_updated ON downloads(updated_at DESC);

CREATE TABLE watch_history (
    video_id TEXT PRIMARY KEY NOT NULL,
    title TEXT NOT NULL,
    channel_name TEXT NOT NULL,
    channel_id TEXT NOT NULL DEFAULT '',
    thumbnail_url TEXT NOT NULL DEFAULT '',
    duration_secs INTEGER NOT NULL DEFAULT 0,
    source_url TEXT NOT NULL,
    watched_at INTEGER NOT NULL
);
CREATE INDEX idx_history_watched ON watch_history(watched_at DESC);

CREATE TABLE subscriptions (
    channel_id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL,
    avatar_url TEXT NOT NULL DEFAULT '',
    subscribed_at INTEGER NOT NULL
);
CREATE INDEX idx_subs_name ON subscriptions(name COLLATE NOCASE);

CREATE TABLE search_history (
    query TEXT PRIMARY KEY NOT NULL,
    searched_at INTEGER NOT NULL
);
CREATE INDEX idx_search_recent ON search_history(searched_at DESC);
