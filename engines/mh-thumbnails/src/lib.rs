//! MediaHub thumbnail engine: an async disk cache for remote
//! thumbnail images.
//!
//! Standalone by design: this crate must never depend on any other
//! workspace crate. Only apps may compose engines together.
//!
//! Design goals: fast synchronous disk hits for the UI, coalesced
//! in-flight downloads (one HTTP request per URL no matter how many
//! callers ask at once), atomic writes (a partial image is never
//! visible), and bounded disk usage via oldest-first pruning.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sha2::{Digest, Sha256};
use thiserror::Error;
use tokio::sync::{Semaphore, broadcast};

/// Largest thumbnail payload accepted: 10 MiB. Anything bigger is
/// almost certainly not a thumbnail, and rejecting it protects RAM
/// and disk from a bad URL.
const MAX_THUMBNAIL_BYTES: u64 = 10 * 1024 * 1024;
const MAX_CONCURRENT_FETCHES: usize = 6;

/// Errors from fetching or caching a thumbnail.
#[derive(Debug, Error)]
pub enum ThumbnailError {
    #[error("invalid thumbnail URL: {0}")]
    InvalidUrl(String),
    #[error("thumbnail request failed: {0}")]
    Http(#[from] reqwest::Error),
    #[error("thumbnail response was empty")]
    EmptyResponse,
    #[error("thumbnail download failed: {0}")]
    DownloadFailed(String),
    #[error("thumbnail file error: {0}")]
    Io(#[from] std::io::Error),
}

type SharedResult = Result<PathBuf, String>;

/// Async disk thumbnail cache. Cheap to clone: clones share the
/// HTTP client and the in-flight download registry.
#[derive(Clone)]
pub struct ThumbnailEngine {
    cache_dir: PathBuf,
    http: reqwest::Client,
    in_flight: Arc<Mutex<HashMap<String, broadcast::Sender<SharedResult>>>>,
    /// Caps parallel thumbnail downloads so a fresh grid cannot
    /// saturate network and CPU on weak devices.
    fetch_slots: Arc<Semaphore>,
}

impl ThumbnailEngine {
    /// Create an engine caching into `cache_dir`, creating the
    /// directory if it does not exist yet.
    pub fn new(cache_dir: PathBuf) -> Result<Self, ThumbnailError> {
        std::fs::create_dir_all(&cache_dir)?;
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(12))
            .connect_timeout(Duration::from_secs(5))
            .user_agent("MediaHub/3.0 (ThumbnailEngine)")
            .build()?;
        Ok(Self {
            cache_dir,
            http,
            in_flight: Arc::new(Mutex::new(HashMap::new())),
            fetch_slots: Arc::new(Semaphore::new(MAX_CONCURRENT_FETCHES)),
        })
    }

    pub fn cache_dir(&self) -> &Path {
        &self.cache_dir
    }

    /// Deterministic cache path for a URL: lowercase hex SHA-256 of
    /// the trimmed URL, with an extension guessed from the URL path
    /// (`.png` / `.webp`, default `jpg`). The same URL always maps
    /// to the same file.
    pub fn path_for(&self, url: &str) -> PathBuf {
        let trimmed = url.trim();
        let digest = Sha256::digest(trimmed.as_bytes());
        self.cache_dir
            .join(format!("{digest:x}.{}", guessed_extension(trimmed)))
    }

    /// Instant synchronous cache check for the UI: `Some(path)` iff
    /// the thumbnail is already on disk. Never touches the network.
    pub fn peek_cached(&self, url: &str) -> Option<PathBuf> {
        let trimmed = url.trim();
        if !is_http_url(trimmed) {
            return None;
        }
        let path = self.path_for(trimmed);
        path.is_file().then_some(path)
    }

    /// Return the cached thumbnail path, downloading it first if
    /// needed. Concurrent calls for the same URL share one HTTP
    /// request; waiters receive the primary fetch's outcome.
    pub async fn get_or_fetch(&self, url: &str) -> Result<PathBuf, ThumbnailError> {
        let trimmed = url.trim();
        if !is_http_url(trimmed) {
            return Err(ThumbnailError::InvalidUrl(trimmed.to_string()));
        }
        let target = self.path_for(trimmed);
        if target.is_file() {
            return Ok(target);
        }

        // Join an in-flight download for this URL, or become the
        // primary fetcher everyone else waits on. The lock is only
        // held for the registry lookup, never across an await.
        enum Role {
            Waiter(broadcast::Receiver<SharedResult>),
            Primary(broadcast::Sender<SharedResult>),
        }
        let role = {
            let mut in_flight = self.in_flight.lock().unwrap_or_else(|e| e.into_inner());
            match in_flight.get(trimmed) {
                Some(existing) => Role::Waiter(existing.subscribe()),
                None => {
                    let (sender, _) = broadcast::channel(1);
                    in_flight.insert(trimmed.to_string(), sender.clone());
                    Role::Primary(sender)
                }
            }
        };
        let sender = match role {
            Role::Waiter(mut receiver) => {
                return match receiver.recv().await {
                    Ok(Ok(path)) => Ok(path),
                    Ok(Err(message)) => Err(ThumbnailError::DownloadFailed(message)),
                    Err(_) => Err(ThumbnailError::DownloadFailed(
                        "thumbnail download was interrupted".to_string(),
                    )),
                };
            }
            Role::Primary(sender) => sender,
        };

        let result = {
            // Waiters above never consume a slot; only the primary
            // fetcher does, and only while bytes are moving.
            let _permit = self.fetch_slots.acquire().await;
            self.fetch_and_store(trimmed, &target).await
        };

        {
            let mut in_flight = self.in_flight.lock().unwrap_or_else(|e| e.into_inner());
            in_flight.remove(trimmed);
        }
        // Wake any waiters; no receivers is fine.
        let _ = sender.send(
            result
                .as_ref()
                .map(|path| path.clone())
                .map_err(|error| error.to_string()),
        );
        result
    }

    /// Download `url` and store it at `target` atomically: bytes go
    /// to a `.tmp_<uuid>` file inside the cache directory first and
    /// are renamed into place, so a partial image is never visible.
    async fn fetch_and_store(&self, url: &str, target: &Path) -> Result<PathBuf, ThumbnailError> {
        let response = self.http.get(url).send().await?.error_for_status()?;
        if let Some(length) = response.content_length()
            && length > MAX_THUMBNAIL_BYTES
        {
            return Err(ThumbnailError::DownloadFailed(format!(
                "thumbnail is too large ({length} bytes)"
            )));
        }
        let bytes = response.bytes().await?;
        if bytes.is_empty() {
            return Err(ThumbnailError::EmptyResponse);
        }
        if bytes.len() as u64 > MAX_THUMBNAIL_BYTES {
            return Err(ThumbnailError::DownloadFailed(format!(
                "thumbnail is too large ({} bytes)",
                bytes.len()
            )));
        }

        let temp = self
            .cache_dir
            .join(format!(".tmp_{}", uuid::Uuid::new_v4()));
        let store = async {
            tokio::fs::write(&temp, &bytes).await?;
            tokio::fs::rename(&temp, target).await
        }
        .await;
        match store {
            Ok(()) => Ok(target.to_path_buf()),
            Err(error) => {
                let _ = tokio::fs::remove_file(&temp).await;
                // Another writer may have landed the file first
                // (rename over an existing file fails on Windows).
                if target.is_file() {
                    Ok(target.to_path_buf())
                } else {
                    Err(error.into())
                }
            }
        }
    }

    /// Delete oldest-modified cached thumbnails until the total
    /// cached size is at most `max_bytes`. Returns how many files
    /// were deleted. Subdirectories and in-flight `.tmp_*` files
    /// are ignored. Directory work runs on a blocking thread so it
    /// never stalls async tasks.
    /// Total bytes of cached thumbnails on disk.
    pub async fn cache_size_bytes(&self) -> u64 {
        let cache_dir = self.cache_dir.clone();
        tokio::task::spawn_blocking(move || {
            std::fs::read_dir(&cache_dir)
                .map(|entries| {
                    entries
                        .filter_map(|entry| entry.ok())
                        .filter(|entry| !entry.file_name().to_string_lossy().starts_with(".tmp_"))
                        .filter_map(|entry| entry.metadata().ok())
                        .filter(|metadata| metadata.is_file())
                        .map(|metadata| metadata.len())
                        .sum()
                })
                .unwrap_or(0)
        })
        .await
        .unwrap_or(0)
    }

    /// Delete every cached thumbnail file. Returns how many
    /// files were removed.
    pub async fn clear_cache(&self) -> Result<usize, ThumbnailError> {
        let cache_dir = self.cache_dir.clone();
        tokio::task::spawn_blocking(move || {
            let mut removed = 0;
            for entry in std::fs::read_dir(&cache_dir)? {
                let entry = entry?;
                if entry.file_type()?.is_file() {
                    std::fs::remove_file(entry.path())?;
                    removed += 1;
                }
            }
            Ok(removed)
        })
        .await
        .map_err(|error| {
            ThumbnailError::Io(std::io::Error::other(format!(
                "clear cache task failed: {error}"
            )))
        })?
    }

    pub async fn prune_to_max_bytes(&self, max_bytes: u64) -> Result<usize, ThumbnailError> {
        let cache_dir = self.cache_dir.clone();
        tokio::task::spawn_blocking(move || prune_dir(&cache_dir, max_bytes))
            .await
            .map_err(|error| {
                ThumbnailError::Io(std::io::Error::other(format!("prune task failed: {error}")))
            })?
    }
}

fn prune_dir(cache_dir: &Path, max_bytes: u64) -> Result<usize, ThumbnailError> {
    let mut files: Vec<(PathBuf, u64, std::time::SystemTime)> = Vec::new();
    let mut total: u64 = 0;
    for entry in std::fs::read_dir(cache_dir)? {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        if entry.file_name().to_string_lossy().starts_with(".tmp_") {
            continue;
        }
        let metadata = entry.metadata()?;
        total += metadata.len();
        files.push((
            entry.path(),
            metadata.len(),
            metadata
                .modified()
                .unwrap_or(std::time::SystemTime::UNIX_EPOCH),
        ));
    }
    if total <= max_bytes {
        return Ok(0);
    }
    files.sort_by_key(|(_, _, modified)| *modified);
    let mut deleted = 0;
    for (path, size, _) in files {
        if total <= max_bytes {
            break;
        }
        std::fs::remove_file(&path)?;
        total -= size;
        deleted += 1;
    }
    Ok(deleted)
}

fn is_http_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

fn guessed_extension(url: &str) -> &'static str {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".png") {
        "png"
    } else if lower.ends_with(".webp") {
        "webp"
    } else {
        "jpg"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn temp_engine() -> (ThumbnailEngine, PathBuf) {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("mh-thumbnails-test-{}-{nanos}", std::process::id()));
        let engine = ThumbnailEngine::new(dir.clone()).unwrap();
        (engine, dir)
    }

    /// Tiny loopback HTTP server: counts requests, optionally
    /// delays, and always responds 200 with `body`. Fully offline.
    async fn spawn_loopback_server(
        body: Vec<u8>,
        delay: Duration,
    ) -> (String, Arc<AtomicUsize>, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let count = Arc::new(AtomicUsize::new(0));
        let server_count = count.clone();
        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let body = body.clone();
                let count = server_count.clone();
                tokio::spawn(async move {
                    // Read the request headers before responding.
                    let mut buf = [0u8; 1024];
                    let mut seen = Vec::new();
                    loop {
                        match socket.read(&mut buf).await {
                            Ok(0) | Err(_) => break,
                            Ok(n) => {
                                seen.extend_from_slice(&buf[..n]);
                                if seen.windows(4).any(|w| w == b"\r\n\r\n") {
                                    break;
                                }
                            }
                        }
                    }
                    count.fetch_add(1, Ordering::SeqCst);
                    if !delay.is_zero() {
                        tokio::time::sleep(delay).await;
                    }
                    let header = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = socket.write_all(header.as_bytes()).await;
                    let _ = socket.write_all(&body).await;
                    let _ = socket.shutdown().await;
                });
            }
        });
        (format!("http://{addr}/thumb.jpg"), count, handle)
    }

    #[test]
    fn deterministic_path_and_extension_guessing() {
        let (engine, dir) = temp_engine();
        let url = "https://example.com/poster.png?w=100";
        assert_eq!(engine.path_for(url), engine.path_for(url));
        assert!(engine.path_for(url).to_string_lossy().ends_with(".png"));
        // Whitespace around the URL is trimmed before hashing.
        assert_eq!(engine.path_for(&format!("  {url}  ")), engine.path_for(url));
        assert!(
            engine
                .path_for("https://example.com/poster.webp")
                .to_string_lossy()
                .ends_with(".webp")
        );
        assert!(
            engine
                .path_for("https://example.com/poster.jpg")
                .to_string_lossy()
                .ends_with(".jpg")
        );
        // Unknown or missing extensions default to jpg.
        assert!(
            engine
                .path_for("https://example.com/poster")
                .to_string_lossy()
                .ends_with(".jpg")
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn rejects_invalid_and_non_http_urls() {
        let (engine, dir) = temp_engine();
        for bad in [
            "",
            "   ",
            "file:///etc/passwd",
            "just some text",
            "ftp://x/y.jpg",
        ] {
            assert_eq!(engine.peek_cached(bad), None, "peek: {bad:?}");
            assert!(
                matches!(
                    engine.get_or_fetch(bad).await,
                    Err(ThumbnailError::InvalidUrl(_))
                ),
                "fetch: {bad:?}"
            );
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn prune_to_max_bytes_evicts_oldest_and_skips_temp_files() {
        let (engine, dir) = temp_engine();
        let write_at = |name: &str, size: usize, mtime_secs: u64| {
            let path = dir.join(name);
            std::fs::write(&path, vec![0u8; size]).unwrap();
            let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
            file.set_modified(std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(mtime_secs))
                .unwrap();
        };
        write_at("oldest.jpg", 100, 100);
        write_at("middle.jpg", 100, 200);
        write_at("newest.jpg", 100, 300);
        write_at(".tmp_inflight", 500, 50);

        // 300 cached bytes, budget 150: oldest two go, newest stays.
        assert_eq!(engine.prune_to_max_bytes(150).await.unwrap(), 2);
        assert!(!dir.join("oldest.jpg").exists());
        assert!(!dir.join("middle.jpg").exists());
        assert!(dir.join("newest.jpg").is_file());
        assert!(dir.join(".tmp_inflight").is_file());
        // Already under budget: nothing more to delete.
        assert_eq!(engine.prune_to_max_bytes(150).await.unwrap(), 0);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn coalesces_concurrent_fetches_via_loopback_http() {
        let (engine, dir) = temp_engine();
        let body = b"fake-jpeg-bytes".to_vec();
        let (url, count, server) =
            spawn_loopback_server(body.clone(), Duration::from_millis(50)).await;

        let (r1, r2, r3, r4, r5) = tokio::join!(
            engine.get_or_fetch(&url),
            engine.get_or_fetch(&url),
            engine.get_or_fetch(&url),
            engine.get_or_fetch(&url),
            engine.get_or_fetch(&url),
        );
        let path = r1.unwrap();
        for result in [r2, r3, r4, r5] {
            assert_eq!(result.unwrap(), path);
        }
        assert_eq!(std::fs::read(&path).unwrap(), body);
        // Five callers, exactly one HTTP request.
        assert_eq!(count.load(Ordering::SeqCst), 1);

        // Cached now: peek hits synchronously, no new requests.
        assert_eq!(engine.peek_cached(&url), Some(path));
        assert_eq!(count.load(Ordering::SeqCst), 1);

        server.abort();
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn empty_response_returns_error_and_leaves_no_file() {
        let (engine, dir) = temp_engine();
        let (url, _count, server) = spawn_loopback_server(Vec::new(), Duration::ZERO).await;

        assert!(matches!(
            engine.get_or_fetch(&url).await,
            Err(ThumbnailError::EmptyResponse)
        ));
        assert_eq!(engine.peek_cached(&url), None);
        // No cached file and no leftover .tmp_ file.
        let leftovers: Vec<_> = std::fs::read_dir(&dir).unwrap().collect();
        assert!(leftovers.is_empty(), "leftovers: {leftovers:?}");

        server.abort();
        std::fs::remove_dir_all(dir).unwrap();
    }
}
