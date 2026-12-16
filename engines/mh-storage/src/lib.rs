//! MediaHub storage engine: SQLite-backed settings, downloads,
//! watch history, subscriptions, and search history.
//!
//! Standalone by design: this crate must never depend on any other
//! workspace crate. Only apps may compose engines together.
//!
//! All queries use runtime `sqlx::query(...)`, never compile-time
//! `sqlx::query!` macros, so builds never require a `DATABASE_URL`
//! or a `.sqlx` cache.

pub mod types;

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use directories::ProjectDirs;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use sqlx::{Row, SqlitePool};
use thiserror::Error;

use crate::types::{StoredDownload, StoredHistoryItem, StoredSettings, StoredSubscription};

/// Errors from opening or using the storage database.
#[derive(Debug, Error)]
pub enum StorageError {
    #[error("database error: {0}")]
    Database(#[from] sqlx::Error),
    #[error("database migration error: {0}")]
    Migrate(#[from] sqlx::migrate::MigrateError),
    #[error("settings serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("file error: {0}")]
    Io(#[from] std::io::Error),
}

/// SQLite-backed storage for settings, downloads, history,
/// subscriptions, and searches. Cheap to clone: clones share the
/// same connection pool.
#[derive(Clone)]
pub struct StorageEngine {
    pool: SqlitePool,
}

impl StorageEngine {
    /// Open the database at its default location for this platform.
    pub async fn open_default() -> Result<Self, StorageError> {
        Self::open(&default_db_path()).await
    }

    /// Open (creating if needed) the database at `path`, creating
    /// parent directories and running migrations.
    ///
    /// If an existing database was written by an incompatible
    /// older build (migration checksum/version conflict), it is
    /// renamed aside as a timestamped backup — never deleted —
    /// and a fresh database is opened, so an upgrade can never
    /// strand the user on a startup error.
    pub async fn open(path: &Path) -> Result<Self, StorageError> {
        match Self::open_once(path).await {
            Ok(engine) => Ok(engine),
            Err(StorageError::Migrate(error)) if is_schema_conflict(&error) => {
                backup_database_files(path)?;
                Self::open_once(path).await
            }
            Err(error) => Err(error),
        }
    }

    async fn open_once(path: &Path) -> Result<Self, StorageError> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .busy_timeout(Duration::from_secs(5))
            .foreign_keys(true);
        let pool = SqlitePoolOptions::new()
            .max_connections(5)
            .connect_with(options)
            .await?;
        if let Err(error) = sqlx::migrate!("./migrations").run(&pool).await {
            pool.close().await;
            return Err(error.into());
        }
        Ok(Self { pool })
    }

    /// Open a private in-memory database with migrations applied.
    /// Used by tests; data vanishes when the engine is dropped.
    pub async fn open_in_memory() -> Result<Self, StorageError> {
        let options = SqliteConnectOptions::new().in_memory(true);
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await?;
        sqlx::migrate!("./migrations").run(&pool).await?;
        Ok(Self { pool })
    }

    /// Load saved settings, falling back to defaults when nothing
    /// was saved yet or the stored JSON is corrupted or from an
    /// older schema. A settings problem must never stop the app.
    pub async fn load_settings(&self) -> Result<StoredSettings, StorageError> {
        let stored: Option<String> =
            sqlx::query_scalar("SELECT value FROM settings WHERE key = 'app_settings'")
                .fetch_optional(&self.pool)
                .await?;
        Ok(stored
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default())
    }

    pub async fn save_settings(&self, settings: &StoredSettings) -> Result<(), StorageError> {
        let json = serde_json::to_string(settings)?;
        sqlx::query(
            "INSERT INTO settings (key, value) VALUES ('app_settings', ?)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        )
        .bind(json)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Insert or update a download. An update without an output
    /// path preserves the path already stored.
    pub async fn upsert_download(&self, item: &StoredDownload) -> Result<(), StorageError> {
        sqlx::query(
            "INSERT INTO downloads (
                 id, source_url, title, channel_name, thumbnail_url, preset,
                 status, progress, total_bytes, downloaded_bytes, output_path,
                 error_message, created_at, updated_at
             ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(id) DO UPDATE SET
                 source_url = excluded.source_url,
                 title = excluded.title,
                 channel_name = excluded.channel_name,
                 thumbnail_url = excluded.thumbnail_url,
                 preset = excluded.preset,
                 status = excluded.status,
                 progress = excluded.progress,
                 total_bytes = excluded.total_bytes,
                 downloaded_bytes = excluded.downloaded_bytes,
                 output_path = COALESCE(excluded.output_path, downloads.output_path),
                 error_message = excluded.error_message,
                 updated_at = excluded.updated_at",
        )
        .bind(&item.id)
        .bind(&item.source_url)
        .bind(&item.title)
        .bind(&item.channel_name)
        .bind(&item.thumbnail_url)
        .bind(&item.preset)
        .bind(&item.status)
        .bind(item.progress)
        .bind(item.total_bytes.map(i64_from_u64))
        .bind(i64_from_u64(item.downloaded_bytes))
        .bind(&item.output_path)
        .bind(&item.error_message)
        .bind(item.created_at)
        .bind(item.updated_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Most recently updated downloads first, capped at 200.
    pub async fn list_downloads(&self) -> Result<Vec<StoredDownload>, StorageError> {
        let rows = sqlx::query(
            "SELECT id, source_url, title, channel_name, thumbnail_url, preset,
                    status, progress, total_bytes, downloaded_bytes, output_path,
                    error_message, created_at, updated_at
             FROM downloads ORDER BY updated_at DESC LIMIT 200",
        )
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(download_from_row).collect()
    }

    pub async fn delete_download(&self, id: &str) -> Result<(), StorageError> {
        sqlx::query("DELETE FROM downloads WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Record a watched video, refreshing metadata and watch time
    /// instead of duplicating the row.
    pub async fn record_history(&self, item: &StoredHistoryItem) -> Result<(), StorageError> {
        sqlx::query(
            "INSERT INTO watch_history (
                 video_id, title, channel_name, channel_id, thumbnail_url,
                 duration_secs, source_url, watched_at
             ) VALUES (?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(video_id) DO UPDATE SET
                 title = excluded.title,
                 channel_name = excluded.channel_name,
                 channel_id = excluded.channel_id,
                 thumbnail_url = excluded.thumbnail_url,
                 duration_secs = excluded.duration_secs,
                 source_url = excluded.source_url,
                 watched_at = excluded.watched_at",
        )
        .bind(&item.video_id)
        .bind(&item.title)
        .bind(&item.channel_name)
        .bind(&item.channel_id)
        .bind(&item.thumbnail_url)
        .bind(i64_from_u64(item.duration_secs))
        .bind(&item.source_url)
        .bind(item.watched_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn list_history(&self, limit: i64) -> Result<Vec<StoredHistoryItem>, StorageError> {
        let rows = sqlx::query(
            "SELECT video_id, title, channel_name, channel_id, thumbnail_url,
                    duration_secs, source_url, watched_at
             FROM watch_history ORDER BY watched_at DESC LIMIT ?",
        )
        .bind(limit.max(0))
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(history_from_row).collect()
    }

    pub async fn clear_search_history(&self) -> Result<(), StorageError> {
        sqlx::query("DELETE FROM search_history")
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn clear_history(&self) -> Result<(), StorageError> {
        sqlx::query("DELETE FROM watch_history")
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn upsert_subscription(&self, sub: &StoredSubscription) -> Result<(), StorageError> {
        sqlx::query(
            "INSERT INTO subscriptions (channel_id, name, avatar_url, subscribed_at)
             VALUES (?, ?, ?, ?)
             ON CONFLICT(channel_id) DO UPDATE SET
                 name = excluded.name,
                 avatar_url = excluded.avatar_url,
                 subscribed_at = excluded.subscribed_at",
        )
        .bind(&sub.channel_id)
        .bind(&sub.name)
        .bind(&sub.avatar_url)
        .bind(sub.subscribed_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn remove_subscription(&self, channel_id: &str) -> Result<(), StorageError> {
        sqlx::query("DELETE FROM subscriptions WHERE channel_id = ?")
            .bind(channel_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Subscriptions sorted by name, case-insensitively.
    pub async fn list_subscriptions(&self) -> Result<Vec<StoredSubscription>, StorageError> {
        let rows = sqlx::query(
            "SELECT channel_id, name, avatar_url, subscribed_at
             FROM subscriptions ORDER BY name COLLATE NOCASE ASC",
        )
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(subscription_from_row).collect()
    }

    /// Remember a search query. Blank queries are ignored, and a
    /// repeated query refreshes its timestamp instead of duplicating.
    pub async fn record_search(&self, query: &str) -> Result<(), StorageError> {
        let query = query.trim();
        if query.is_empty() {
            return Ok(());
        }
        sqlx::query(
            "INSERT INTO search_history (query, searched_at) VALUES (?, ?)
             ON CONFLICT(query) DO UPDATE SET searched_at = excluded.searched_at",
        )
        .bind(query)
        .bind(now_epoch())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn recent_searches(&self, limit: i64) -> Result<Vec<String>, StorageError> {
        let searches: Vec<String> = sqlx::query_scalar(
            "SELECT query FROM search_history ORDER BY searched_at DESC LIMIT ?",
        )
        .bind(limit.max(0))
        .fetch_all(&self.pool)
        .await?;
        Ok(searches)
    }
}

fn is_schema_conflict(error: &sqlx::migrate::MigrateError) -> bool {
    use sqlx::migrate::MigrateError;
    matches!(
        error,
        MigrateError::VersionMismatch(_)
            | MigrateError::VersionMissing(_)
            | MigrateError::VersionNotPresent(_)
    )
}

/// Rename the database and its WAL/SHM sidecars to
/// `<name>.bak-<epoch>` siblings, preserving the old data.
fn backup_database_files(path: &Path) -> Result<(), StorageError> {
    let stamp = now_epoch();
    for suffix in ["", "-wal", "-shm"] {
        let source = PathBuf::from(format!("{}{suffix}", path.display()));
        if source.exists() {
            let target = PathBuf::from(format!("{}.bak-{stamp}{suffix}", path.display()));
            // Windows keeps file handles briefly after pool close;
            // retry the rename instead of failing recovery.
            let mut attempt = 0;
            loop {
                match std::fs::rename(&source, &target) {
                    Ok(()) => break,
                    Err(error) if attempt < 20 => {
                        attempt += 1;
                        std::thread::sleep(Duration::from_millis(100));
                        if attempt == 20 {
                            return Err(error.into());
                        }
                    }
                    Err(error) => return Err(error.into()),
                }
            }
        }
    }
    Ok(())
}

/// Default directory for MediaHub data on this platform.
pub fn default_data_dir() -> PathBuf {
    ProjectDirs::from("com", "MediaHub", "MediaHubV3")
        .map(|dirs| dirs.data_local_dir().to_path_buf())
        .unwrap_or_else(|| std::env::temp_dir().join("mediahub-v3"))
}

/// Default database file path.
pub fn default_db_path() -> PathBuf {
    default_data_dir().join("mediahub_v3.db")
}

/// Current Unix epoch time in seconds, the timestamp format used
/// throughout the schema.
pub fn now_epoch() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(elapsed) => i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX),
        Err(error) => -i64::try_from(error.duration().as_secs()).unwrap_or(i64::MAX),
    }
}

fn i64_from_u64(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

fn u64_from_i64(value: i64) -> u64 {
    u64::try_from(value.max(0)).unwrap_or(0)
}

fn download_from_row(row: &sqlx::sqlite::SqliteRow) -> Result<StoredDownload, StorageError> {
    Ok(StoredDownload {
        id: row.try_get("id")?,
        source_url: row.try_get("source_url")?,
        title: row.try_get("title")?,
        channel_name: row.try_get("channel_name")?,
        thumbnail_url: row.try_get("thumbnail_url")?,
        preset: row.try_get("preset")?,
        status: row.try_get("status")?,
        progress: row.try_get("progress")?,
        total_bytes: row
            .try_get::<Option<i64>, _>("total_bytes")?
            .map(u64_from_i64),
        downloaded_bytes: u64_from_i64(row.try_get("downloaded_bytes")?),
        output_path: row.try_get("output_path")?,
        error_message: row.try_get("error_message")?,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

fn history_from_row(row: &sqlx::sqlite::SqliteRow) -> Result<StoredHistoryItem, StorageError> {
    Ok(StoredHistoryItem {
        video_id: row.try_get("video_id")?,
        title: row.try_get("title")?,
        channel_name: row.try_get("channel_name")?,
        channel_id: row.try_get("channel_id")?,
        thumbnail_url: row.try_get("thumbnail_url")?,
        duration_secs: u64_from_i64(row.try_get("duration_secs")?),
        source_url: row.try_get("source_url")?,
        watched_at: row.try_get("watched_at")?,
    })
}

fn subscription_from_row(
    row: &sqlx::sqlite::SqliteRow,
) -> Result<StoredSubscription, StorageError> {
    Ok(StoredSubscription {
        channel_id: row.try_get("channel_id")?,
        name: row.try_get("name")?,
        avatar_url: row.try_get("avatar_url")?,
        subscribed_at: row.try_get("subscribed_at")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn download(id: &str, updated_at: i64) -> StoredDownload {
        StoredDownload {
            id: id.to_string(),
            source_url: format!("https://example.com/{id}"),
            title: format!("Video {id}"),
            channel_name: "Channel".to_string(),
            thumbnail_url: String::new(),
            preset: "best_1080p".to_string(),
            status: "queued".to_string(),
            progress: 0.0,
            total_bytes: Some(1_000),
            downloaded_bytes: 0,
            output_path: None,
            error_message: None,
            created_at: updated_at,
            updated_at,
        }
    }

    fn history(video_id: &str, watched_at: i64) -> StoredHistoryItem {
        StoredHistoryItem {
            video_id: video_id.to_string(),
            title: format!("Video {video_id}"),
            channel_name: "Channel".to_string(),
            channel_id: "UC1".to_string(),
            thumbnail_url: String::new(),
            duration_secs: 60,
            source_url: format!("https://example.com/{video_id}"),
            watched_at,
        }
    }

    #[tokio::test]
    async fn settings_default_save_load_and_corrupt_fallback() {
        let engine = StorageEngine::open_in_memory().await.unwrap();
        assert_eq!(
            engine.load_settings().await.unwrap(),
            StoredSettings::default()
        );

        let custom = StoredSettings {
            download_dir: PathBuf::from("/tmp/mediahub-downloads"),
            default_preset: "audio_only".to_string(),
            max_concurrent_downloads: 5,
            dark_mode: false,
            country_code: "EG".to_string(),
            language_code: "ar".to_string(),
            check_tool_updates: false,
            auto_update_ytdlp: true,
            topbar_theme: "midnight".to_string(),
            logo_style: "macos".to_string(),
            sidebar_style: "macos".to_string(),
            window_buttons_style: "macos".to_string(),
            canvas_theme: "macos".to_string(),
        };
        engine.save_settings(&custom).await.unwrap();
        assert_eq!(engine.load_settings().await.unwrap(), custom);

        // Corrupted stored JSON falls back to defaults, never errors.
        sqlx::query("UPDATE settings SET value = 'not json' WHERE key = 'app_settings'")
            .execute(&engine.pool)
            .await
            .unwrap();
        assert_eq!(
            engine.load_settings().await.unwrap(),
            StoredSettings::default()
        );
    }

    #[tokio::test]
    async fn downloads_upsert_preserves_output_path_orders_and_deletes() {
        let engine = StorageEngine::open_in_memory().await.unwrap();
        let mut first = download("a", 100);
        first.output_path = Some("/tmp/a.mp4".to_string());
        engine.upsert_download(&first).await.unwrap();
        engine.upsert_download(&download("b", 200)).await.unwrap();

        // Update without an output path keeps the stored one.
        let mut update = download("a", 300);
        update.status = "completed".to_string();
        update.progress = 1.0;
        engine.upsert_download(&update).await.unwrap();

        let listed = engine.list_downloads().await.unwrap();
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].id, "a");
        assert_eq!(listed[0].output_path.as_deref(), Some("/tmp/a.mp4"));
        assert_eq!(listed[0].status, "completed");
        assert_eq!(listed[1].id, "b");

        engine.delete_download("a").await.unwrap();
        let listed = engine.list_downloads().await.unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, "b");
    }

    #[tokio::test]
    async fn history_upsert_dedupes_orders_limits_and_clears() {
        let engine = StorageEngine::open_in_memory().await.unwrap();
        engine.record_history(&history("v1", 100)).await.unwrap();
        engine.record_history(&history("v2", 200)).await.unwrap();
        // Re-watching v1 refreshes it instead of duplicating.
        engine.record_history(&history("v1", 300)).await.unwrap();

        let listed = engine.list_history(10).await.unwrap();
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].video_id, "v1");
        assert_eq!(listed[1].video_id, "v2");
        assert_eq!(engine.list_history(1).await.unwrap().len(), 1);

        engine.clear_history().await.unwrap();
        assert!(engine.list_history(10).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn subscriptions_sort_case_insensitively_and_remove() {
        let engine = StorageEngine::open_in_memory().await.unwrap();
        for (id, name) in [("c2", "beta"), ("c1", "Alpha")] {
            engine
                .upsert_subscription(&StoredSubscription {
                    channel_id: id.to_string(),
                    name: name.to_string(),
                    avatar_url: String::new(),
                    subscribed_at: 100,
                })
                .await
                .unwrap();
        }
        let names: Vec<String> = engine
            .list_subscriptions()
            .await
            .unwrap()
            .into_iter()
            .map(|sub| sub.name)
            .collect();
        assert_eq!(names, ["Alpha", "beta"]);

        engine.remove_subscription("c1").await.unwrap();
        assert_eq!(engine.list_subscriptions().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn search_history_ignores_blank_dedupes_and_limits() {
        let engine = StorageEngine::open_in_memory().await.unwrap();
        engine.record_search("").await.unwrap();
        engine.record_search("   ").await.unwrap();
        engine.record_search("rust").await.unwrap();
        engine.record_search("lofi").await.unwrap();
        engine.record_search("rust").await.unwrap();

        let recent = engine.recent_searches(10).await.unwrap();
        assert_eq!(recent.len(), 2);
        assert!(recent.contains(&"rust".to_string()));
        assert!(recent.contains(&"lofi".to_string()));
        assert_eq!(engine.recent_searches(1).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn file_backed_open_creates_dirs_wal_and_persists() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("mh-storage-test-{}-{nanos}", std::process::id()));
        let path = dir.join("nested").join("mediahub_v3.db");

        let engine = StorageEngine::open(&path).await.unwrap();
        let journal: String = sqlx::query_scalar("PRAGMA journal_mode")
            .fetch_one(&engine.pool)
            .await
            .unwrap();
        assert_eq!(journal.to_lowercase(), "wal");
        engine.record_search("persisted").await.unwrap();
        drop(engine);

        let reopened = StorageEngine::open(&path).await.unwrap();
        assert_eq!(
            reopened.recent_searches(10).await.unwrap(),
            ["persisted".to_string()]
        );
        reopened.pool.close().await;
        drop(reopened);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn schema_conflict_backs_up_old_db_and_opens_fresh() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "mh-storage-conflict-{}-{nanos}",
            std::process::id()
        ));
        let path = dir.join("mediahub_v3.db");

        let engine = StorageEngine::open(&path).await.unwrap();
        engine.record_search("old build").await.unwrap();
        // Simulate a database written by an incompatible older
        // build: the recorded migration checksum no longer
        // matches the shipped migration.
        sqlx::query("UPDATE _sqlx_migrations SET checksum = zeroblob(48)")
            .execute(&engine.pool)
            .await
            .unwrap();
        engine.pool.close().await;
        drop(engine);

        let recovered = StorageEngine::open(&path).await.unwrap();
        assert!(recovered.recent_searches(10).await.unwrap().is_empty());
        recovered.record_search("new build").await.unwrap();
        recovered.pool.close().await;
        drop(recovered);

        let backups: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.file_name().to_string_lossy().contains(".bak-"))
            .collect();
        assert!(!backups.is_empty(), "old database must be preserved");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn path_and_time_helpers() {
        assert!(default_db_path().ends_with("mediahub_v3.db"));
        assert!(now_epoch() > 1_700_000_000);
    }
}
