-- Phase 4: Persist extended download task metadata (headers, cookies, thumbnail, audio/mux flags, media type)
ALTER TABLE download_tasks ADD COLUMN headers_json TEXT NOT NULL DEFAULT '[]';
ALTER TABLE download_tasks ADD COLUMN cookies TEXT;
ALTER TABLE download_tasks ADD COLUMN thumbnail_url TEXT;
ALTER TABLE download_tasks ADD COLUMN is_audio_only INTEGER NOT NULL DEFAULT 0;
ALTER TABLE download_tasks ADD COLUMN needs_muxing INTEGER NOT NULL DEFAULT 0;
ALTER TABLE download_tasks ADD COLUMN media_type TEXT;
