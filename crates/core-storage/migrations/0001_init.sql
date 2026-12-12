-- Initial MediaHub Desktop SQLite schema (Phase 2).

CREATE TABLE IF NOT EXISTS settings (
    key TEXT PRIMARY KEY,
    value_json TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS download_tasks (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    source_url TEXT NOT NULL,
    output_path TEXT NOT NULL,
    format_label TEXT NOT NULL,
    status TEXT NOT NULL,
    error_message TEXT,
    bytes_downloaded INTEGER NOT NULL DEFAULT 0,
    total_bytes INTEGER,
    speed_bytes_per_sec INTEGER NOT NULL DEFAULT 0,
    active_threads INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_download_tasks_created_at
    ON download_tasks(created_at DESC);

CREATE TABLE IF NOT EXISTS subscriptions (
    channel_id TEXT PRIMARY KEY,
    channel_name TEXT NOT NULL,
    channel_url TEXT NOT NULL,
    avatar_url TEXT NOT NULL,
    subscribed_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS watch_later (
    video_id TEXT PRIMARY KEY,
    video_json TEXT NOT NULL,
    added_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS watch_history (
    video_id TEXT PRIMARY KEY,
    video_json TEXT NOT NULL,
    last_position_secs INTEGER NOT NULL DEFAULT 0,
    watched_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_watch_history_watched_at
    ON watch_history(watched_at DESC);
