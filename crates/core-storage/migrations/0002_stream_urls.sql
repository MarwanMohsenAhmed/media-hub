-- Phase 3: Persist resolved video/audio stream URLs on download tasks
-- so Phase 4 can download queued jobs directly without re-scraping when valid.
ALTER TABLE download_tasks ADD COLUMN video_stream_url TEXT;
ALTER TABLE download_tasks ADD COLUMN audio_stream_url TEXT;
