//! Persistent SQLite storage engine for MediaHub Desktop (Phase 2, 3 & 4).
//!
//! Uses runtime `sqlx::query` calls (no compile-time `query!` macros) so the
//! workspace builds and tests cleanly offline without `DATABASE_URL`.

use std::path::PathBuf;
use std::str::FromStr;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use async_trait::async_trait;
use core_types::{
    AppSettings, DetectedMediaType, DownloadStatus, DownloadTask, HistoryEntry, SubscriptionItem,
    VideoItem,
};
use directories::ProjectDirs;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::{Row, SqlitePool};
use uuid::Uuid;

const SETTINGS_KEY: &str = "app_settings";

/// Async persistence contract for settings, downloads, subscriptions, watch later, and history.
#[async_trait]
pub trait StorageService: Send + Sync {
    async fn load_settings(&self) -> Result<AppSettings>;
    async fn save_settings(&self, settings: &AppSettings) -> Result<()>;
    async fn reset_settings(&self) -> Result<AppSettings>;

    async fn upsert_download(&self, task: &DownloadTask) -> Result<()>;
    async fn list_downloads(&self) -> Result<Vec<DownloadTask>>;
    async fn delete_download(&self, id: Uuid) -> Result<()>;
    async fn clear_completed_downloads(&self) -> Result<u64>;

    async fn add_subscription(&self, item: &SubscriptionItem) -> Result<()>;
    async fn remove_subscription(&self, channel_id: &str) -> Result<()>;
    async fn list_subscriptions(&self) -> Result<Vec<SubscriptionItem>>;
    async fn is_subscribed(&self, channel_id: &str) -> Result<bool>;

    async fn add_watch_later(&self, item: &VideoItem) -> Result<()>;
    async fn remove_watch_later(&self, video_id: &str) -> Result<()>;
    async fn list_watch_later(&self) -> Result<Vec<VideoItem>>;

    async fn record_history(&self, entry: &HistoryEntry) -> Result<()>;
    async fn list_history(&self, limit: u32) -> Result<Vec<HistoryEntry>>;
    async fn clear_history(&self) -> Result<u64>;
}

/// SQLite-backed implementation of `StorageService`.
#[derive(Debug, Clone)]
pub struct SqliteStorage {
    pool: SqlitePool,
    db_path: String,
    thumbnail_cache_dir: PathBuf,
    rustypipe_cache_dir: PathBuf,
}

impl SqliteStorage {
    /// Resolves OS app data and cache directories via `ProjectDirs`, creates them if missing,
    /// opens `mediahub.db` in WAL mode, and runs embedded migrations.
    pub async fn open_default() -> Result<Self> {
        let project_dirs = ProjectDirs::from("com", "MediaHub", "MediaHub")
            .context("unable to resolve OS application data directory")?;

        let data_dir = project_dirs.data_dir();
        std::fs::create_dir_all(data_dir)
            .with_context(|| format!("failed to create data dir {}", data_dir.display()))?;

        let thumb_cache_dir = project_dirs.cache_dir().join("thumbnails");
        std::fs::create_dir_all(&thumb_cache_dir).with_context(|| {
            format!(
                "failed to create thumbnail cache dir {}",
                thumb_cache_dir.display()
            )
        })?;

        let rustypipe_cache_dir = project_dirs.cache_dir().join("rustypipe");
        std::fs::create_dir_all(&rustypipe_cache_dir).with_context(|| {
            format!(
                "failed to create rustypipe cache dir {}",
                rustypipe_cache_dir.display()
            )
        })?;

        let db_file = data_dir.join("mediahub.db");
        let db_path_str = db_file.to_string_lossy().into_owned();

        let opts = SqliteConnectOptions::new()
            .filename(&db_file)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal);

        let pool = SqlitePoolOptions::new()
            .max_connections(5)
            .connect_with(opts)
            .await
            .with_context(|| format!("failed to open SQLite database at {db_path_str}"))?;

        let storage = Self {
            pool,
            db_path: db_path_str,
            thumbnail_cache_dir: thumb_cache_dir,
            rustypipe_cache_dir,
        };
        storage.run_migrations().await?;
        Ok(storage)
    }

    /// Opens an isolated in-memory SQLite database for fast unit tests.
    pub async fn open_in_memory() -> Result<Self> {
        let opts = SqliteConnectOptions::from_str("sqlite::memory:")?
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Memory);

        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(opts)
            .await
            .context("failed to open in-memory SQLite database")?;

        let thumb_cache_dir = std::env::temp_dir().join("mediahub_test_thumbnails");
        let _ = std::fs::create_dir_all(&thumb_cache_dir);
        let rustypipe_cache_dir = std::env::temp_dir().join("mediahub_test_rustypipe");
        let _ = std::fs::create_dir_all(&rustypipe_cache_dir);

        let storage = Self {
            pool,
            db_path: ":memory:".to_string(),
            thumbnail_cache_dir: thumb_cache_dir,
            rustypipe_cache_dir,
        };
        storage.run_migrations().await?;
        Ok(storage)
    }

    /// Runs embedded SQLx migrations idempotently.
    pub async fn run_migrations(&self) -> Result<()> {
        sqlx::migrate!("./migrations")
            .run(&self.pool)
            .await
            .context("failed to run SQLite migrations")?;
        Ok(())
    }

    /// Returns the filesystem path to `mediahub.db` (or `":memory:"` in tests).
    pub fn db_path(&self) -> String {
        self.db_path.clone()
    }

    /// Returns the `cache/thumbnails` directory for Phase 3 thumbnail caching.
    pub fn thumbnail_cache_dir(&self) -> PathBuf {
        self.thumbnail_cache_dir.clone()
    }

    /// Returns the `cache/rustypipe` directory so RustyPipe JS player signatures persist across restarts.
    pub fn rustypipe_cache_dir(&self) -> PathBuf {
        self.rustypipe_cache_dir.clone()
    }
}

fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn encode_status(status: &DownloadStatus) -> (&'static str, Option<String>) {
    match status {
        DownloadStatus::Queued => ("queued", None),
        DownloadStatus::Downloading => ("downloading", None),
        DownloadStatus::Paused => ("paused", None),
        DownloadStatus::Muxing => ("muxing", None),
        DownloadStatus::Completed => ("completed", None),
        DownloadStatus::Failed(msg) => ("failed", Some(msg.clone())),
    }
}

fn decode_status(status: &str, error_message: Option<String>) -> DownloadStatus {
    match status {
        "queued" => DownloadStatus::Queued,
        "downloading" => DownloadStatus::Downloading,
        "paused" => DownloadStatus::Paused,
        "muxing" => DownloadStatus::Muxing,
        "completed" => DownloadStatus::Completed,
        "failed" => DownloadStatus::Failed(error_message.unwrap_or_else(|| "Unknown error".into())),
        _ => DownloadStatus::Queued,
    }
}

fn encode_media_type(mt: Option<DetectedMediaType>) -> Option<&'static str> {
    match mt {
        Some(DetectedMediaType::Mp4) => Some("mp4"),
        Some(DetectedMediaType::Hls) => Some("hls"),
        Some(DetectedMediaType::Dash) => Some("dash"),
        Some(DetectedMediaType::Audio) => Some("audio"),
        None => None,
    }
}

fn decode_media_type(mt: Option<String>) -> Option<DetectedMediaType> {
    match mt.as_deref() {
        Some("mp4") => Some(DetectedMediaType::Mp4),
        Some("hls") => Some(DetectedMediaType::Hls),
        Some("dash") => Some(DetectedMediaType::Dash),
        Some("audio") => Some(DetectedMediaType::Audio),
        _ => None,
    }
}

#[async_trait]
impl StorageService for SqliteStorage {
    async fn load_settings(&self) -> Result<AppSettings> {
        let row = sqlx::query("SELECT value_json FROM settings WHERE key = ?1")
            .bind(SETTINGS_KEY)
            .fetch_optional(&self.pool)
            .await?;

        if let Some(row) = row {
            let json: String = row.try_get("value_json")?;
            let parsed: AppSettings = serde_json::from_str(&json)
                .context("failed to deserialize persisted AppSettings")?;
            Ok(parsed.sanitized())
        } else {
            Ok(AppSettings::default())
        }
    }

    async fn save_settings(&self, settings: &AppSettings) -> Result<()> {
        let clean = settings.clone().sanitized();
        let json = serde_json::to_string(&clean)?;
        let now = now_unix_secs();

        sqlx::query(
            "INSERT INTO settings (key, value_json, updated_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET
                 value_json = excluded.value_json,
                 updated_at = excluded.updated_at",
        )
        .bind(SETTINGS_KEY)
        .bind(json)
        .bind(now)
        .execute(&self.pool)
        .await?;

        Ok(())
    }

    async fn reset_settings(&self) -> Result<AppSettings> {
        let defaults = AppSettings::default();
        self.save_settings(&defaults).await?;
        Ok(defaults)
    }

    async fn upsert_download(&self, task: &DownloadTask) -> Result<()> {
        let (status_str, err_msg) = encode_status(&task.status);
        let headers_json = serde_json::to_string(&task.headers).unwrap_or_else(|_| "[]".into());
        let media_type_str = encode_media_type(task.media_type);
        let now = now_unix_secs();

        sqlx::query(
            "INSERT INTO download_tasks (
                 id, title, source_url, output_path, format_label,
                 status, error_message, bytes_downloaded, total_bytes,
                 speed_bytes_per_sec, active_threads,
                 video_stream_url, audio_stream_url,
                 headers_json, cookies, thumbnail_url,
                 is_audio_only, needs_muxing, media_type,
                 created_at, updated_at
             ) VALUES (
                 ?1, ?2, ?3, ?4, ?5,
                 ?6, ?7, ?8, ?9,
                 ?10, ?11,
                 ?12, ?13,
                 ?14, ?15, ?16,
                 ?17, ?18, ?19,
                 ?20, ?21
             )
             ON CONFLICT(id) DO UPDATE SET
                 title = excluded.title,
                 source_url = excluded.source_url,
                 output_path = excluded.output_path,
                 format_label = excluded.format_label,
                 status = excluded.status,
                 error_message = excluded.error_message,
                 bytes_downloaded = excluded.bytes_downloaded,
                 total_bytes = excluded.total_bytes,
                 speed_bytes_per_sec = excluded.speed_bytes_per_sec,
                 active_threads = excluded.active_threads,
                 video_stream_url = excluded.video_stream_url,
                 audio_stream_url = excluded.audio_stream_url,
                 headers_json = excluded.headers_json,
                 cookies = excluded.cookies,
                 thumbnail_url = excluded.thumbnail_url,
                 is_audio_only = excluded.is_audio_only,
                 needs_muxing = excluded.needs_muxing,
                 media_type = excluded.media_type,
                 updated_at = excluded.updated_at",
        )
        .bind(task.id.to_string())
        .bind(&task.title)
        .bind(&task.source_url)
        .bind(&task.output_path)
        .bind(&task.format_label)
        .bind(status_str)
        .bind(err_msg)
        .bind(task.bytes_downloaded as i64)
        .bind(task.total_bytes.map(|b| b as i64))
        .bind(task.speed_bytes_per_sec as i64)
        .bind(task.active_threads as i64)
        .bind(&task.video_stream_url)
        .bind(&task.audio_stream_url)
        .bind(headers_json)
        .bind(&task.cookies)
        .bind(&task.thumbnail_url)
        .bind(if task.is_audio_only { 1_i64 } else { 0_i64 })
        .bind(if task.needs_muxing { 1_i64 } else { 0_i64 })
        .bind(media_type_str)
        .bind(now)
        .bind(now)
        .execute(&self.pool)
        .await?;

        Ok(())
    }

    async fn list_downloads(&self) -> Result<Vec<DownloadTask>> {
        let rows = sqlx::query(
            "SELECT id, title, source_url, output_path, format_label,
                    status, error_message, bytes_downloaded, total_bytes,
                    speed_bytes_per_sec, active_threads,
                    video_stream_url, audio_stream_url,
                    headers_json, cookies, thumbnail_url,
                    is_audio_only, needs_muxing, media_type
             FROM download_tasks
             ORDER BY created_at DESC, rowid DESC",
        )
        .fetch_all(&self.pool)
        .await?;

        let mut tasks = Vec::with_capacity(rows.len());
        for row in rows {
            let id_str: String = row.try_get("id")?;
            let id = Uuid::parse_str(&id_str).context("invalid download UUID in SQLite")?;
            let status_str: String = row.try_get("status")?;
            let err_msg: Option<String> = row.try_get("error_message")?;
            let bytes_downloaded: i64 = row.try_get("bytes_downloaded")?;
            let total_bytes: Option<i64> = row.try_get("total_bytes")?;
            let speed: i64 = row.try_get("speed_bytes_per_sec")?;
            let threads: i64 = row.try_get("active_threads")?;
            let headers_json: String = row
                .try_get::<Option<String>, _>("headers_json")?
                .unwrap_or_else(|| "[]".into());
            let headers: Vec<(String, String)> =
                serde_json::from_str(&headers_json).unwrap_or_default();
            let is_audio_only: i64 = row.try_get("is_audio_only").unwrap_or(0);
            let needs_muxing: i64 = row.try_get("needs_muxing").unwrap_or(0);
            let media_type_str: Option<String> = row.try_get("media_type").unwrap_or(None);

            tasks.push(DownloadTask {
                id,
                title: row.try_get("title")?,
                source_url: row.try_get("source_url")?,
                output_path: row.try_get("output_path")?,
                format_label: row.try_get("format_label")?,
                status: decode_status(&status_str, err_msg),
                bytes_downloaded: bytes_downloaded.max(0) as u64,
                total_bytes: total_bytes.map(|v| v.max(0) as u64),
                speed_bytes_per_sec: speed.max(0) as u64,
                active_threads: threads.clamp(0, u8::MAX as i64) as u8,
                video_stream_url: row.try_get("video_stream_url")?,
                audio_stream_url: row.try_get("audio_stream_url")?,
                headers,
                cookies: row.try_get("cookies").unwrap_or(None),
                thumbnail_url: row.try_get("thumbnail_url").unwrap_or(None),
                is_audio_only: is_audio_only != 0,
                needs_muxing: needs_muxing != 0,
                media_type: decode_media_type(media_type_str),
            });
        }
        Ok(tasks)
    }

    async fn delete_download(&self, id: Uuid) -> Result<()> {
        sqlx::query("DELETE FROM download_tasks WHERE id = ?1")
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn clear_completed_downloads(&self) -> Result<u64> {
        let res = sqlx::query("DELETE FROM download_tasks WHERE status = 'completed'")
            .execute(&self.pool)
            .await?;
        Ok(res.rows_affected())
    }

    async fn add_subscription(&self, item: &SubscriptionItem) -> Result<()> {
        let ts = if item.subscribed_at > 0 {
            item.subscribed_at
        } else {
            now_unix_secs()
        };

        sqlx::query(
            "INSERT INTO subscriptions (channel_id, channel_name, channel_url, avatar_url, subscribed_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(channel_id) DO UPDATE SET
                 channel_name = excluded.channel_name,
                 channel_url = excluded.channel_url,
                 avatar_url = excluded.avatar_url,
                 subscribed_at = excluded.subscribed_at",
        )
        .bind(&item.channel_id)
        .bind(&item.channel_name)
        .bind(&item.channel_url)
        .bind(&item.avatar_url)
        .bind(ts)
        .execute(&self.pool)
        .await?;

        Ok(())
    }

    async fn remove_subscription(&self, channel_id: &str) -> Result<()> {
        sqlx::query("DELETE FROM subscriptions WHERE channel_id = ?1")
            .bind(channel_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn list_subscriptions(&self) -> Result<Vec<SubscriptionItem>> {
        let rows = sqlx::query(
            "SELECT channel_id, channel_name, channel_url, avatar_url, subscribed_at
             FROM subscriptions
             ORDER BY subscribed_at DESC, channel_name ASC",
        )
        .fetch_all(&self.pool)
        .await?;

        let mut items = Vec::with_capacity(rows.len());
        for row in rows {
            items.push(SubscriptionItem {
                channel_id: row.try_get("channel_id")?,
                channel_name: row.try_get("channel_name")?,
                channel_url: row.try_get("channel_url")?,
                avatar_url: row.try_get("avatar_url")?,
                subscribed_at: row.try_get("subscribed_at")?,
            });
        }
        Ok(items)
    }

    async fn is_subscribed(&self, channel_id: &str) -> Result<bool> {
        let row = sqlx::query("SELECT 1 FROM subscriptions WHERE channel_id = ?1 LIMIT 1")
            .bind(channel_id)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.is_some())
    }

    async fn add_watch_later(&self, item: &VideoItem) -> Result<()> {
        let json = serde_json::to_string(item)?;
        let now = now_unix_secs();

        sqlx::query(
            "INSERT INTO watch_later (video_id, video_json, added_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(video_id) DO UPDATE SET
                 video_json = excluded.video_json,
                 added_at = excluded.added_at",
        )
        .bind(&item.id)
        .bind(json)
        .bind(now)
        .execute(&self.pool)
        .await?;

        Ok(())
    }

    async fn remove_watch_later(&self, video_id: &str) -> Result<()> {
        sqlx::query("DELETE FROM watch_later WHERE video_id = ?1")
            .bind(video_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn list_watch_later(&self) -> Result<Vec<VideoItem>> {
        let rows = sqlx::query(
            "SELECT video_json FROM watch_later ORDER BY added_at DESC, rowid DESC",
        )
        .fetch_all(&self.pool)
        .await?;

        let mut items = Vec::with_capacity(rows.len());
        for row in rows {
            let json: String = row.try_get("video_json")?;
            items.push(serde_json::from_str(&json)?);
        }
        Ok(items)
    }

    async fn record_history(&self, entry: &HistoryEntry) -> Result<()> {
        let json = serde_json::to_string(&entry.video)?;
        let ts = if entry.watched_at > 0 {
            entry.watched_at
        } else {
            now_unix_secs()
        };

        sqlx::query(
            "INSERT INTO watch_history (video_id, video_json, last_position_secs, watched_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(video_id) DO UPDATE SET
                 video_json = excluded.video_json,
                 last_position_secs = excluded.last_position_secs,
                 watched_at = excluded.watched_at",
        )
        .bind(&entry.video.id)
        .bind(json)
        .bind(entry.last_position_secs as i64)
        .bind(ts)
        .execute(&self.pool)
        .await?;

        Ok(())
    }

    async fn list_history(&self, limit: u32) -> Result<Vec<HistoryEntry>> {
        let rows = sqlx::query(
            "SELECT video_json, last_position_secs, watched_at
             FROM watch_history
             ORDER BY watched_at DESC, rowid DESC
             LIMIT ?1",
        )
        .bind(limit as i64)
        .fetch_all(&self.pool)
        .await?;

        let mut entries = Vec::with_capacity(rows.len());
        for row in rows {
            let json: String = row.try_get("video_json")?;
            let pos: i64 = row.try_get("last_position_secs")?;
            let watched_at: i64 = row.try_get("watched_at")?;
            entries.push(HistoryEntry {
                video: serde_json::from_str(&json)?,
                last_position_secs: pos.max(0) as u64,
                watched_at,
            });
        }
        Ok(entries)
    }

    async fn clear_history(&self) -> Result<u64> {
        let res = sqlx::query("DELETE FROM watch_history")
            .execute(&self.pool)
            .await?;
        Ok(res.rows_affected())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core_types::MediaPlatform;

    fn sample_video(id: &str, title: &str) -> VideoItem {
        VideoItem {
            id: id.to_string(),
            title: title.to_string(),
            channel_name: "Systems Craft".to_string(),
            channel_id: "UC_sys_craft".to_string(),
            thumbnail_url: "mock://thumb".to_string(),
            duration_secs: 600,
            views_text: "100K views".to_string(),
            published_text: "1 day ago".to_string(),
            source_url: format!("https://www.youtube.com/watch?v={id}"),
            platform: MediaPlatform::YouTube,
        }
    }

    #[tokio::test]
    async fn schema_creation_is_idempotent() {
        let storage = SqliteStorage::open_in_memory().await.unwrap();
        // Re-running migrations must succeed cleanly without errors.
        storage.run_migrations().await.unwrap();
        assert_eq!(storage.db_path(), ":memory:");
        assert!(storage.thumbnail_cache_dir().exists());
        assert!(storage.rustypipe_cache_dir().exists());
    }

    #[tokio::test]
    async fn settings_defaults_save_reload_and_reset() {
        let storage = SqliteStorage::open_in_memory().await.unwrap();

        let defaults = storage.load_settings().await.unwrap();
        assert!(defaults.dark_mode);
        assert_eq!(defaults.default_video_quality, "1080p");
        assert_eq!(defaults.max_concurrent_downloads, 3);
        assert_eq!(defaults.max_threads_per_download, 8);

        let updated = AppSettings {
            download_dir: "/tmp/mediahub_custom".to_string(),
            filename_template: "{channel} - {title}.{ext}".to_string(),
            default_video_quality: "4K".to_string(),
            default_audio_format: "Opus".to_string(),
            one_click_download: true,
            max_concurrent_downloads: 99, // should clamp to 8
            max_threads_per_download: 0,  // should clamp to 1
            dark_mode: false,
            clipboard_monitor: false,
            auto_mux_ffmpeg: false,
            enable_ytdlp_fallback: false,
            auto_check_updates: false,
            auto_update_tools: false,
            onboarding_completed: true,
        };
        storage.save_settings(&updated).await.unwrap();

        let reloaded = storage.load_settings().await.unwrap();
        assert!(!reloaded.dark_mode);
        assert!(reloaded.one_click_download);
        assert_eq!(reloaded.default_video_quality, "4K");
        assert_eq!(reloaded.max_concurrent_downloads, 8);
        assert_eq!(reloaded.max_threads_per_download, 1);

        let reset = storage.reset_settings().await.unwrap();
        assert_eq!(reset, AppSettings::default());
        assert_eq!(storage.load_settings().await.unwrap(), AppSettings::default());
    }

    #[tokio::test]
    async fn download_tasks_crud_and_clear_completed() {
        let storage = SqliteStorage::open_in_memory().await.unwrap();

        let mut task_a = DownloadTask {
            id: Uuid::new_v4(),
            title: "First Video".to_string(),
            source_url: "https://example.com/a.mp4".to_string(),
            output_path: "/tmp/a.mp4".to_string(),
            format_label: "1080p · MP4".to_string(),
            status: DownloadStatus::Queued,
            bytes_downloaded: 0,
            total_bytes: Some(100_000),
            speed_bytes_per_sec: 0,
            active_threads: 4,
            video_stream_url: Some("https://cdn.example.com/video_1080p.mp4".to_string()),
            audio_stream_url: Some("https://cdn.example.com/audio_140.m4a".to_string()),
            headers: vec![("Referer".into(), "https://example.com/".into())],
            cookies: Some("session=abc123".into()),
            thumbnail_url: Some("https://example.com/thumb.jpg".into()),
            is_audio_only: false,
            needs_muxing: true,
            media_type: Some(DetectedMediaType::Mp4),
        };
        let task_b = DownloadTask {
            id: Uuid::new_v4(),
            title: "Second Video".to_string(),
            source_url: "https://example.com/b.m3u8".to_string(),
            output_path: "/tmp/b.mp4".to_string(),
            format_label: "720p · HLS".to_string(),
            status: DownloadStatus::Failed("Network reset".to_string()),
            bytes_downloaded: 12_000,
            total_bytes: Some(50_000),
            speed_bytes_per_sec: 0,
            active_threads: 0,
            video_stream_url: None,
            audio_stream_url: None,
            headers: Vec::new(),
            cookies: None,
            thumbnail_url: None,
            is_audio_only: false,
            needs_muxing: false,
            media_type: Some(DetectedMediaType::Hls),
        };

        storage.upsert_download(&task_a).await.unwrap();
        storage.upsert_download(&task_b).await.unwrap();

        let list = storage.list_downloads().await.unwrap();
        assert_eq!(list.len(), 2);
        // Most recently inserted appears first.
        assert_eq!(list[0].id, task_b.id);
        assert_eq!(
            list[0].status,
            DownloadStatus::Failed("Network reset".to_string())
        );
        assert_eq!(list[0].media_type, Some(DetectedMediaType::Hls));
        assert_eq!(
            list[1].video_stream_url.as_deref(),
            Some("https://cdn.example.com/video_1080p.mp4")
        );
        assert_eq!(
            list[1].audio_stream_url.as_deref(),
            Some("https://cdn.example.com/audio_140.m4a")
        );
        assert_eq!(list[1].headers, vec![("Referer".into(), "https://example.com/".into())]);
        assert_eq!(list[1].cookies.as_deref(), Some("session=abc123"));
        assert!(list[1].needs_muxing);
        assert_eq!(list[1].media_type, Some(DetectedMediaType::Mp4));

        // Update task_a to Completed and clear completed.
        task_a.status = DownloadStatus::Completed;
        task_a.bytes_downloaded = 100_000;
        storage.upsert_download(&task_a).await.unwrap();

        let cleared = storage.clear_completed_downloads().await.unwrap();
        assert_eq!(cleared, 1);

        let remaining = storage.list_downloads().await.unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, task_b.id);

        storage.delete_download(task_b.id).await.unwrap();
        assert!(storage.list_downloads().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn subscriptions_add_check_and_remove() {
        let storage = SqliteStorage::open_in_memory().await.unwrap();

        let sub = SubscriptionItem {
            channel_id: "UC_rust_123".to_string(),
            channel_name: "Rust Systems".to_string(),
            channel_url: "https://www.youtube.com/channel/UC_rust_123".to_string(),
            avatar_url: "mock://avatar".to_string(),
            subscribed_at: 1_700_000_000,
        };

        assert!(!storage.is_subscribed("UC_rust_123").await.unwrap());
        storage.add_subscription(&sub).await.unwrap();
        assert!(storage.is_subscribed("UC_rust_123").await.unwrap());

        let subs = storage.list_subscriptions().await.unwrap();
        assert_eq!(subs.len(), 1);
        assert_eq!(subs[0].channel_name, "Rust Systems");

        storage.remove_subscription("UC_rust_123").await.unwrap();
        assert!(!storage.is_subscribed("UC_rust_123").await.unwrap());
        assert!(storage.list_subscriptions().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn watch_later_and_watch_history_crud_and_clear() {
        let storage = SqliteStorage::open_in_memory().await.unwrap();
        let v1 = sample_video("vid_1", "GPUI Architecture");
        let v2 = sample_video("vid_2", "SQLite WAL Internals");

        storage.add_watch_later(&v1).await.unwrap();
        storage.add_watch_later(&v2).await.unwrap();
        let wl = storage.list_watch_later().await.unwrap();
        assert_eq!(wl.len(), 2);
        assert_eq!(wl[0].id, "vid_2");

        storage.remove_watch_later("vid_1").await.unwrap();
        let wl_after = storage.list_watch_later().await.unwrap();
        assert_eq!(wl_after.len(), 1);
        assert_eq!(wl_after[0].id, "vid_2");

        storage
            .record_history(&HistoryEntry {
                video: v1.clone(),
                last_position_secs: 120,
                watched_at: 1_700_000_100,
            })
            .await
            .unwrap();
        storage
            .record_history(&HistoryEntry {
                video: v2.clone(),
                last_position_secs: 45,
                watched_at: 1_700_000_200,
            })
            .await
            .unwrap();

        let history = storage.list_history(10).await.unwrap();
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].video.id, "vid_2");
        assert_eq!(history[1].last_position_secs, 120);

        let cleared = storage.clear_history().await.unwrap();
        assert_eq!(cleared, 2);
        assert!(storage.list_history(10).await.unwrap().is_empty());
    }
}
