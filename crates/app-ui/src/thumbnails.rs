//! Non-blocking local disk thumbnail cache for GPUI (Phase 3).
//!
//! Maps remote thumbnail URLs to deterministic SHA-256 filenames inside
//! `SqliteStorage::thumbnail_cache_dir()`, deduplicates concurrent `reqwest`
//! downloads, writes atomically via temp-file-then-rename, and triggers GPUI
//! re-renders via `cx.notify()` when images land on disk.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use gpui::{Context, Entity};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::bridge::TokioBridge;

/// Lifecycle state of a cached thumbnail URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThumbnailState {
    Loading,
    Ready(PathBuf),
    Failed,
}

/// Non-blocking GPUI entity managing on-disk thumbnail downloads and lookups.
pub struct ThumbnailCache {
    cache_dir: PathBuf,
    client: reqwest::Client,
    entries: HashMap<String, ThumbnailState>,
}

impl ThumbnailCache {
    pub fn new(cache_dir: PathBuf) -> Self {
        let _ = std::fs::create_dir_all(&cache_dir);
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .user_agent("MediaHubDesktop/0.1 (ThumbnailCache)")
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());

        Self {
            cache_dir,
            client,
            entries: HashMap::new(),
        }
    }

    /// Computes a deterministic local cache path from the SHA-256 hash of `url`.
    pub fn cache_path_for(&self, url: &str) -> PathBuf {
        let mut hasher = Sha256::new();
        hasher.update(url.as_bytes());
        let digest = hasher.finalize();
        let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();

        let ext = guess_image_extension(url);
        self.cache_dir.join(format!("{hex}.{ext}"))
    }

    /// Returns the current state for `url` without blocking the UI thread.
    /// If not yet cached, checks disk first, and otherwise spawns a single deduplicated
    /// background download via `TokioBridge`.
    pub fn get_or_request(&mut self, url: &str, cx: &mut Context<Self>) -> ThumbnailState {
        let trimmed = url.trim();
        if trimmed.is_empty()
            || (!trimmed.starts_with("http://") && !trimmed.starts_with("https://"))
        {
            return ThumbnailState::Failed;
        }

        if let Some(existing) = self.entries.get(trimmed) {
            return existing.clone();
        }

        let target_path = self.cache_path_for(trimmed);
        if target_path.is_file() {
            let state = ThumbnailState::Ready(target_path);
            self.entries.insert(trimmed.to_string(), state.clone());
            return state;
        }

        self.entries
            .insert(trimmed.to_string(), ThumbnailState::Loading);

        let url_owned = trimmed.to_string();
        let url_key = url_owned.clone();
        let client = self.client.clone();
        let dest = target_path.clone();
        let cache_dir = self.cache_dir.clone();

        TokioBridge::spawn_for_entity(
            cx,
            async move { download_thumbnail_atomic(&client, &url_owned, &cache_dir, &dest).await },
            move |cache, result, cx| {
                let next_state = match result {
                    Ok(path) => ThumbnailState::Ready(path),
                    Err(_) => ThumbnailState::Failed,
                };
                cache.entries.insert(url_key, next_state);
                cx.notify();
            },
        );

        ThumbnailState::Loading
    }

    /// Read-only peek for rendering without mutating if already known.
    #[allow(dead_code)]
    pub fn peek(&self, url: &str) -> Option<&ThumbnailState> {
        self.entries.get(url.trim())
    }
}

fn guess_image_extension(url: &str) -> &'static str {
    let path_part = url.split('?').next().unwrap_or(url).to_ascii_lowercase();
    if path_part.ends_with(".png") {
        "png"
    } else if path_part.ends_with(".webp") {
        "webp"
    } else {
        "jpg"
    }
}

async fn download_thumbnail_atomic(
    client: &reqwest::Client,
    url: &str,
    cache_dir: &PathBuf,
    dest: &PathBuf,
) -> anyhow::Result<PathBuf> {
    let resp = client.get(url).send().await?.error_for_status()?;
    let bytes = resp.bytes().await?;
    if bytes.is_empty() {
        anyhow::bail!("empty thumbnail response");
    }

    let tmp_name = format!(".tmp_{}", Uuid::new_v4());
    let tmp_path = cache_dir.join(tmp_name);

    tokio::fs::write(&tmp_path, &bytes).await?;
    if let Err(err) = tokio::fs::rename(&tmp_path, dest).await {
        let _ = tokio::fs::remove_file(&tmp_path).await;
        return Err(err.into());
    }

    Ok(dest.clone())
}

pub type ThumbnailCacheEntity = Entity<ThumbnailCache>;
