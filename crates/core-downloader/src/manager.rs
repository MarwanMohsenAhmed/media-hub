//! Concurrency-controlled DownloadManager with throttled progress events and 403 URL refresh.

use std::collections::{HashMap, HashSet, VecDeque};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use async_channel::{Receiver, Sender};
use async_trait::async_trait;
use core_types::{
    AppSettings, DetectedMediaType, DownloadProgressEvent, DownloadStatus, DownloadTask,
};
use reqwest::Client;
use tokio::sync::{Mutex as AsyncMutex, Notify};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::hls::{self, HlsDownloadParams};
use crate::muxer;
use crate::paths;
use crate::range::{self, PreferredIpFamily, RangeDownloadParams, RangeError};
use crate::{DownloadRequest, DownloadService};

/// Refreshed stream URLs and matching HTTP headers returned by `StreamUrlRefresher`.
#[derive(Debug, Clone, Default)]
pub struct RefreshedStreams {
    pub video_url: Option<String>,
    pub audio_url: Option<String>,
    pub headers: Vec<(String, String)>,
}

/// Optional hook for refreshing expired stream URLs (e.g., YouTube 403/410) via `core-youtube`.
#[async_trait]
pub trait StreamUrlRefresher: Send + Sync {
    /// Given a `DownloadTask`, returns refreshed stream URLs and matching headers if available.
    async fn refresh_stream_urls(&self, task: &DownloadTask) -> Result<RefreshedStreams>;
}

struct TaskRuntime {
    task: DownloadTask,
    cancel: CancellationToken,
    cancelled_by_user_delete: Arc<AtomicBool>,
    needs_url_refresh: bool,
}

struct SchedulerState {
    queue: VecDeque<Uuid>,
    active_count: usize,
    tasks: HashMap<Uuid, TaskRuntime>,
}

/// High-performance multi-threaded download manager & concurrency scheduler.
#[derive(Clone)]
pub struct DownloadManager {
    inner: Arc<DownloadManagerInner>,
}

struct DownloadManagerInner {
    client: Client,
    client_v4: Client,
    client_v6: Client,
    scheduler: AsyncMutex<SchedulerState>,
    notify: Notify,
    event_tx: Sender<DownloadProgressEvent>,
    event_rx: Receiver<DownloadProgressEvent>,
    max_concurrent: AtomicU8,
    max_threads: AtomicU8,
    auto_mux_ffmpeg: AtomicBool,
    refresher: RwLock<Option<Arc<dyn StreamUrlRefresher>>>,
}

impl DownloadManagerInner {
    /// Selects an HTTP client whose IP family matches YouTube's `ip=` query parameter when present.
    fn client_for_url(&self, url: &str) -> &Client {
        match range::preferred_ip_family_for_url(url) {
            PreferredIpFamily::V4 => &self.client_v4,
            PreferredIpFamily::V6 => &self.client_v6,
            PreferredIpFamily::Any => &self.client,
        }
    }
}

impl DownloadManager {
    /// Creates a new `DownloadManager` and spawns its background concurrency dispatcher on Tokio.
    pub fn new(max_concurrent: u8, max_threads: u8, auto_mux_ffmpeg: bool) -> Self {
        let client = Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(30))
            .pool_max_idle_per_host(16)
            .build()
            .unwrap_or_else(|_| Client::new());

        let client_v4 = Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(30))
            .pool_max_idle_per_host(16)
            .local_address(IpAddr::V4(Ipv4Addr::UNSPECIFIED))
            .build()
            .unwrap_or_else(|_| client.clone());

        let client_v6 = Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(30))
            .pool_max_idle_per_host(16)
            .local_address(IpAddr::V6(Ipv6Addr::UNSPECIFIED))
            .build()
            .unwrap_or_else(|_| client.clone());

        let (event_tx, event_rx) = async_channel::bounded(256);

        let inner = Arc::new(DownloadManagerInner {
            client,
            client_v4,
            client_v6,
            scheduler: AsyncMutex::new(SchedulerState {
                queue: VecDeque::new(),
                active_count: 0,
                tasks: HashMap::new(),
            }),
            notify: Notify::new(),
            event_tx,
            event_rx,
            max_concurrent: AtomicU8::new(max_concurrent.clamp(1, 8)),
            max_threads: AtomicU8::new(max_threads.clamp(1, 16)),
            auto_mux_ffmpeg: AtomicBool::new(auto_mux_ffmpeg),
            refresher: RwLock::new(None),
        });

        let dispatcher = Arc::clone(&inner);
        tokio::spawn(async move {
            dispatcher_loop(dispatcher).await;
        });

        Self { inner }
    }

    /// Attaches an optional stream URL refresher (e.g., backed by `RustyPipeService` for YouTube 403 recovery).
    pub fn set_url_refresher(&self, refresher: Arc<dyn StreamUrlRefresher>) {
        if let Ok(mut guard) = self.inner.refresher.write() {
            *guard = Some(refresher);
        }
    }

    /// Updates live concurrency, per-download thread count, and FFmpeg auto-mux settings.
    pub fn update_limits(&self, max_concurrent: u8, max_threads: u8, auto_mux_ffmpeg: bool) {
        self.inner
            .max_concurrent
            .store(max_concurrent.clamp(1, 8), Ordering::Relaxed);
        self.inner
            .max_threads
            .store(max_threads.clamp(1, 16), Ordering::Relaxed);
        self.inner
            .auto_mux_ffmpeg
            .store(auto_mux_ffmpeg, Ordering::Relaxed);
        self.inner.notify.notify_one();
    }

    /// Registers persisted tasks loaded from SQLite on boot so Paused/Failed/Queued jobs can be resumed.
    pub async fn register_existing(&self, tasks: Vec<DownloadTask>) {
        let mut sched = self.inner.scheduler.lock().await;
        for task in tasks {
            let id = task.id;
            let should_queue = matches!(task.status, DownloadStatus::Queued);
            let needs_refresh = matches!(task.status, DownloadStatus::Failed(_));
            sched.tasks.entry(id).or_insert_with(|| TaskRuntime {
                task,
                cancel: CancellationToken::new(),
                cancelled_by_user_delete: Arc::new(AtomicBool::new(false)),
                needs_url_refresh: needs_refresh,
            });
            if should_queue && !sched.queue.contains(&id) {
                sched.queue.push_back(id);
            }
        }
        drop(sched);
        self.inner.notify.notify_one();
    }

    /// Returns a cloned receiver for throttled `DownloadProgressEvent` updates.
    pub fn subscribe(&self) -> Receiver<DownloadProgressEvent> {
        self.inner.event_rx.clone()
    }

    /// Enqueues a `DownloadTask` for immediate execution (respecting `max_concurrent_downloads`).
    /// Reserves output paths against both on-disk files AND concurrently queued tasks.
    pub async fn enqueue_task(&self, mut task: DownloadTask) -> Result<DownloadTask> {
        let id = task.id;
        {
            let mut sched = self.inner.scheduler.lock().await;

            // Collect normalized output paths of all other tracked tasks so concurrent jobs never collide.
            let reserved: HashSet<String> = sched
                .tasks
                .values()
                .filter(|rt| rt.task.id != id)
                .map(|rt| rt.task.output_path.to_ascii_lowercase())
                .collect();

            let requested_path = PathBuf::from(&task.output_path);
            let safe_path = paths::avoid_collision_with_reserved(&requested_path, |candidate| {
                candidate.exists()
                    || reserved.contains(&candidate.to_string_lossy().to_ascii_lowercase())
            });
            task.output_path = safe_path.to_string_lossy().into_owned();
            task.status = DownloadStatus::Queued;
            task.speed_bytes_per_sec = 0;
            task.active_threads = 0;

            sched.tasks.insert(
                id,
                TaskRuntime {
                    task: task.clone(),
                    cancel: CancellationToken::new(),
                    cancelled_by_user_delete: Arc::new(AtomicBool::new(false)),
                    needs_url_refresh: false,
                },
            );
            sched.queue.push_back(id);
        }

        emit_guaranteed(
            &self.inner.event_tx,
            DownloadProgressEvent {
                task_id: id,
                status: DownloadStatus::Queued,
                bytes_downloaded: task.bytes_downloaded,
                total_bytes: task.total_bytes,
                speed_bytes_per_sec: 0,
                active_threads: 0,
                eta_secs: None,
                output_path: Some(task.output_path.clone()),
                message: None,
            },
        )
        .await;

        self.inner.notify.notify_one();
        Ok(task)
    }

    /// Pauses an active or queued download cleanly, keeping `.part` and `.state.json` on disk.
    pub async fn pause(&self, task_id: Uuid) -> Result<()> {
        let mut sched = self.inner.scheduler.lock().await;
        sched.queue.retain(|&id| id != task_id);

        if let Some(rt) = sched.tasks.get_mut(&task_id) {
            if matches!(
                rt.task.status,
                DownloadStatus::Completed | DownloadStatus::Paused
            ) {
                return Ok(());
            }
            rt.cancelled_by_user_delete.store(false, Ordering::Relaxed);
            rt.cancel.cancel();
            rt.task.status = DownloadStatus::Paused;
            rt.task.speed_bytes_per_sec = 0;
            rt.task.active_threads = 0;

            let ev = DownloadProgressEvent {
                task_id,
                status: DownloadStatus::Paused,
                bytes_downloaded: rt.task.bytes_downloaded,
                total_bytes: rt.task.total_bytes,
                speed_bytes_per_sec: 0,
                active_threads: 0,
                eta_secs: None,
                output_path: Some(rt.task.output_path.clone()),
                message: Some("Paused".into()),
            };
            drop(sched);
            emit_guaranteed(&self.inner.event_tx, ev).await;
            self.inner.notify.notify_one();
            Ok(())
        } else {
            Err(anyhow!("download task {task_id} not found"))
        }
    }

    /// Resumes a Paused or Failed download task.
    /// Failed tasks are automatically flagged to refresh expired stream URLs & headers before retrying.
    pub async fn resume(&self, task_id: Uuid) -> Result<()> {
        let mut sched = self.inner.scheduler.lock().await;
        if let Some(rt) = sched.tasks.get_mut(&task_id) {
            if matches!(
                rt.task.status,
                DownloadStatus::Downloading | DownloadStatus::Muxing | DownloadStatus::Completed
            ) {
                return Ok(());
            }
            let was_failed = matches!(rt.task.status, DownloadStatus::Failed(_));
            if was_failed {
                rt.needs_url_refresh = true;
            }
            rt.cancel = CancellationToken::new();
            rt.cancelled_by_user_delete.store(false, Ordering::Relaxed);
            rt.task.status = DownloadStatus::Queued;
            rt.task.speed_bytes_per_sec = 0;
            rt.task.active_threads = 0;
            let ev = DownloadProgressEvent {
                task_id,
                status: DownloadStatus::Queued,
                bytes_downloaded: rt.task.bytes_downloaded,
                total_bytes: rt.task.total_bytes,
                speed_bytes_per_sec: 0,
                active_threads: 0,
                eta_secs: None,
                output_path: Some(rt.task.output_path.clone()),
                message: Some(if was_failed {
                    "Queued for retry (will refresh stream URLs)".into()
                } else {
                    "Queued for resume".into()
                }),
            };
            if !sched.queue.contains(&task_id) {
                sched.queue.push_back(task_id);
            }
            drop(sched);
            emit_guaranteed(&self.inner.event_tx, ev).await;
            self.inner.notify.notify_one();
            Ok(())
        } else {
            Err(anyhow!("download task {task_id} not found"))
        }
    }

    /// Retries a Failed download, forcing a fresh stream URL & header refresh before transfer.
    pub async fn retry(&self, task_id: Uuid) -> Result<()> {
        {
            let mut sched = self.inner.scheduler.lock().await;
            if let Some(rt) = sched.tasks.get_mut(&task_id) {
                rt.needs_url_refresh = true;
            }
        }
        self.resume(task_id).await
    }

    /// Cancels a download and optionally cleans up `.part`, `.state.json`, and temp HLS directories.
    pub async fn cancel(&self, task_id: Uuid, delete_partial: bool) -> Result<()> {
        let output_path = {
            let mut sched = self.inner.scheduler.lock().await;
            sched.queue.retain(|&id| id != task_id);
            if let Some(rt) = sched.tasks.remove(&task_id) {
                rt.cancelled_by_user_delete.store(true, Ordering::Relaxed);
                rt.cancel.cancel();
                Some(PathBuf::from(rt.task.output_path))
            } else {
                None
            }
        };

        if delete_partial {
            if let Some(path) = output_path {
                paths::cleanup_partial_artifacts(&path).await;
            }
        }
        self.inner.notify.notify_one();
        Ok(())
    }

    /// Pauses all active and queued downloads.
    pub async fn pause_all(&self) {
        let ids: Vec<Uuid> = {
            let sched = self.inner.scheduler.lock().await;
            sched
                .tasks
                .iter()
                .filter(|(_, rt)| {
                    matches!(
                        rt.task.status,
                        DownloadStatus::Queued | DownloadStatus::Downloading
                    )
                })
                .map(|(id, _)| *id)
                .collect()
        };
        for id in ids {
            let _ = self.pause(id).await;
        }
    }

    /// Resumes all paused and failed downloads.
    pub async fn resume_all(&self) {
        let ids: Vec<Uuid> = {
            let sched = self.inner.scheduler.lock().await;
            sched
                .tasks
                .iter()
                .filter(|(_, rt)| {
                    matches!(
                        rt.task.status,
                        DownloadStatus::Paused | DownloadStatus::Failed(_)
                    )
                })
                .map(|(id, _)| *id)
                .collect()
        };
        for id in ids {
            let _ = self.resume(id).await;
        }
    }
}

#[async_trait]
impl DownloadService for DownloadManager {
    async fn enqueue(&self, request: DownloadRequest) -> Result<DownloadTask> {
        let settings = AppSettings {
            download_dir: request.output_dir.clone(),
            ..AppSettings::default()
        };
        let ext = if request.format.container.is_empty() {
            if request.format.is_audio_only {
                "m4a"
            } else {
                "mp4"
            }
        } else {
            &request.format.container
        };
        let out_path = paths::resolve_output_path(
            &settings,
            &request.title,
            "",
            &request.format.label,
            ext,
        );

        let task = DownloadTask {
            id: Uuid::new_v4(),
            title: request.title,
            source_url: request.source_url,
            output_path: out_path.to_string_lossy().into_owned(),
            format_label: request.format.label,
            status: DownloadStatus::Queued,
            bytes_downloaded: 0,
            total_bytes: request.format.filesize_bytes,
            speed_bytes_per_sec: 0,
            active_threads: 0,
            video_stream_url: request.format.video_url,
            audio_stream_url: request.format.audio_url,
            headers: request.format.headers,
            cookies: None,
            thumbnail_url: None,
            is_audio_only: request.format.is_audio_only,
            needs_muxing: request.format.needs_muxing,
            media_type: None,
        };
        self.enqueue_task(task).await
    }

    async fn pause(&self, task_id: Uuid) -> Result<()> {
        DownloadManager::pause(self, task_id).await
    }

    async fn resume(&self, task_id: Uuid) -> Result<()> {
        DownloadManager::resume(self, task_id).await
    }

    async fn cancel(&self, task_id: Uuid) -> Result<()> {
        DownloadManager::cancel(self, task_id, true).await
    }

    fn subscribe_progress(&self) -> Receiver<DownloadTask> {
        let (_tx, rx) = async_channel::bounded(1);
        rx
    }
}

async fn dispatcher_loop(inner: Arc<DownloadManagerInner>) {
    loop {
        let next_job = {
            let mut sched = inner.scheduler.lock().await;
            let limit = inner.max_concurrent.load(Ordering::Relaxed).max(1) as usize;
            let mut picked = None;
            while sched.active_count < limit {
                if let Some(task_id) = sched.queue.pop_front() {
                    if let Some(rt) = sched.tasks.get_mut(&task_id) {
                        if matches!(rt.task.status, DownloadStatus::Queued) {
                            rt.task.status = DownloadStatus::Downloading;
                            let snapshot = rt.task.clone();
                            let cancel = rt.cancel.clone();
                            let deleted_flag = Arc::clone(&rt.cancelled_by_user_delete);
                            let needs_refresh = rt.needs_url_refresh;
                            rt.needs_url_refresh = false;
                            sched.active_count += 1;
                            picked = Some((snapshot, cancel, deleted_flag, needs_refresh));
                            break;
                        }
                    }
                } else {
                    break;
                }
            }
            picked
        };

        if let Some((task, cancel, deleted_flag, needs_refresh)) = next_job {
            let worker_inner = Arc::clone(&inner);
            tokio::spawn(async move {
                run_task_worker(worker_inner, task, cancel, deleted_flag, needs_refresh).await;
            });
            // Immediately check if another concurrency slot is available.
            continue;
        }

        inner.notify.notified().await;
    }
}

async fn reset_task_transfer_state(output_path: &Path) {
    let video_tmp = paths::video_track_path(output_path);
    let audio_tmp = paths::audio_track_path(output_path);
    for p in [output_path, video_tmp.as_path(), audio_tmp.as_path()] {
        let _ = tokio::fs::remove_file(paths::part_path(p)).await;
        let _ = tokio::fs::remove_file(paths::state_path(p)).await;
    }
    let _ = tokio::fs::remove_file(&video_tmp).await;
    let _ = tokio::fs::remove_file(&audio_tmp).await;
}

async fn apply_refreshed_streams(
    inner: &DownloadManagerInner,
    task: &mut DownloadTask,
    bytes_counter: &Arc<AtomicU64>,
    status_message: &str,
) -> bool {
    let refresher_opt = inner.refresher.read().ok().and_then(|g| g.clone());
    let Some(refresher) = refresher_opt else {
        return false;
    };

    emit_guaranteed(
        &inner.event_tx,
        DownloadProgressEvent {
            task_id: task.id,
            status: DownloadStatus::Downloading,
            bytes_downloaded: bytes_counter.load(Ordering::Relaxed),
            total_bytes: task.total_bytes,
            speed_bytes_per_sec: 0,
            active_threads: 0,
            eta_secs: None,
            output_path: Some(task.output_path.clone()),
            message: Some(status_message.to_string()),
        },
    )
    .await;

    match refresher.refresh_stream_urls(task).await {
        Ok(refreshed) => {
            let mut updated = false;
            if let Some(v) = refreshed.video_url {
                task.video_stream_url = Some(v);
                updated = true;
            }
            if let Some(a) = refreshed.audio_url {
                task.audio_stream_url = Some(a);
                updated = true;
            }
            if !refreshed.headers.is_empty() {
                task.headers = refreshed.headers;
                updated = true;
            }
            if updated {
                // Reset any partial/single-stream state from the previous expired/throttled URL
                // so the fresh URL gets a clean, full multi-threaded Range attempt.
                reset_task_transfer_state(Path::new(&task.output_path)).await;
                task.bytes_downloaded = 0;
                task.active_threads = 0;
                bytes_counter.store(0, Ordering::Relaxed);
            }
            updated
        }
        Err(err) => {
            eprintln!(
                "[core-downloader] stream URL refresh failed for '{}': {err}",
                task.title
            );
            false
        }
    }
}

async fn run_task_worker(
    inner: Arc<DownloadManagerInner>,
    mut task: DownloadTask,
    cancel: CancellationToken,
    deleted_flag: Arc<AtomicBool>,
    mut needs_url_refresh: bool,
) {
    let task_id = task.id;
    eprintln!(
        "[core-downloader] Starting task '{}' ({}) -> {}",
        task.title, task.format_label, task.output_path
    );
    let bytes_counter = Arc::new(AtomicU64::new(task.bytes_downloaded));
    let total_counter = Arc::new(AtomicU64::new(0));
    let active_threads = Arc::new(AtomicU8::new(0));
    let ticker_stop = CancellationToken::new();

    // Emit initial Downloading transition.
    emit_guaranteed(
        &inner.event_tx,
        DownloadProgressEvent {
            task_id,
            status: DownloadStatus::Downloading,
            bytes_downloaded: task.bytes_downloaded,
            total_bytes: task.total_bytes,
            speed_bytes_per_sec: 0,
            active_threads: 0,
            eta_secs: None,
            output_path: Some(task.output_path.clone()),
            message: None,
        },
    )
    .await;

    // Spawn 150ms throttled progress reporter.
    let reporter_handle = {
        let tx = inner.event_tx.clone();
        let bytes_c = Arc::clone(&bytes_counter);
        let total_c = Arc::clone(&total_counter);
        let threads_c = Arc::clone(&active_threads);
        let stop = ticker_stop.clone();
        let fallback_total = task.total_bytes;
        let out_path = task.output_path.clone();

        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_millis(150));
            let mut last_bytes = bytes_c.load(Ordering::Relaxed);
            let mut last_tick = Instant::now();
            let mut ema_speed = 0.0_f64;

            loop {
                tokio::select! {
                    _ = stop.cancelled() => break,
                    _ = interval.tick() => {
                        let now = Instant::now();
                        let elapsed = now.duration_since(last_tick).as_secs_f64().max(0.05);
                        let cur_bytes = bytes_c.load(Ordering::Relaxed);
                        let delta = cur_bytes.saturating_sub(last_bytes);
                        let inst_speed = delta as f64 / elapsed;
                        ema_speed = if ema_speed == 0.0 {
                            inst_speed
                        } else {
                            ema_speed * 0.65 + inst_speed * 0.35
                        };
                        last_bytes = cur_bytes;
                        last_tick = now;

                        let speed_u64 = ema_speed.round() as u64;
                        let measured_total = total_c.load(Ordering::Relaxed);
                        let total = if measured_total > 0 {
                            Some(measured_total)
                        } else {
                            fallback_total
                        };
                        let eta_secs = match (total, speed_u64) {
                            (Some(t), s) if s > 0 && t > cur_bytes => Some((t - cur_bytes) / s),
                            _ => None,
                        };

                        let _ = tx.try_send(DownloadProgressEvent {
                            task_id,
                            status: DownloadStatus::Downloading,
                            bytes_downloaded: cur_bytes,
                            total_bytes: total,
                            speed_bytes_per_sec: speed_u64,
                            active_threads: threads_c.load(Ordering::Relaxed),
                            eta_secs,
                            output_path: Some(out_path.clone()),
                            message: None,
                        });
                    }
                }
            }
        })
    };

    // If this is a Retry of a previously failed task, proactively refresh stream URLs & headers first.
    let mut refreshed_once = false;
    if needs_url_refresh {
        needs_url_refresh = false;
        let _ = needs_url_refresh;
        if apply_refreshed_streams(
            &inner,
            &mut task,
            &bytes_counter,
            "Refreshing stream URLs before retry...",
        )
        .await
        {
            refreshed_once = true;
        }
    }

    // Execute the actual download (with 1 automatic 403/410 URL refresh retry if not already refreshed).
    let mut outcome = execute_task_pipeline(
        &inner,
        &task,
        Arc::clone(&bytes_counter),
        Arc::clone(&total_counter),
        Arc::clone(&active_threads),
        cancel.clone(),
        &ticker_stop,
    )
    .await;

    let is_yt_stream = range::is_googlevideo_url(&task.source_url)
        || task
            .video_stream_url
            .as_deref()
            .is_some_and(range::is_googlevideo_url);
    let should_refresh = !refreshed_once
        && !is_tiktok_task(&task)
        && (matches!(outcome, Err(RangeError::ExpiredUrl { .. }))
            || (is_yt_stream && outcome.is_err() && !matches!(outcome, Err(RangeError::Paused))));

    if should_refresh {
        if apply_refreshed_streams(
            &inner,
            &mut task,
            &bytes_counter,
            "Refreshing stream URL after transfer error...",
        )
        .await
        {
            total_counter.store(0, Ordering::Relaxed);
            active_threads.store(0, Ordering::Relaxed);
            outcome = execute_task_pipeline(
                &inner,
                &task,
                Arc::clone(&bytes_counter),
                Arc::clone(&total_counter),
                Arc::clone(&active_threads),
                cancel.clone(),
                &ticker_stop,
            )
            .await;
        }
    }

    if matches!(outcome, Err(RangeError::ExpiredUrl { .. })) && !is_youtube_task(&task) {
        if let Some(ytdlp_bin) = resolve_managed_ytdlp() {
            eprintln!(
                "[core-downloader] Non-YouTube HTTP 403 fallback via yt-dlp for '{}'",
                task.title
            );
            outcome = download_via_ytdlp_fallback(
                &ytdlp_bin,
                &task,
                Arc::clone(&bytes_counter),
                Arc::clone(&total_counter),
                Arc::clone(&active_threads),
                cancel.clone(),
            )
            .await;
        }
    }

    ticker_stop.cancel();
    let _ = reporter_handle.await;

    let final_bytes = bytes_counter.load(Ordering::Relaxed);
    let measured_total = total_counter.load(Ordering::Relaxed);
    let final_total = if measured_total > 0 {
        Some(measured_total)
    } else {
        task.total_bytes
    };

    // Update scheduler state and decrement active count.
    let was_deleted = deleted_flag.load(Ordering::Relaxed);
    let final_event = {
        let mut sched = inner.scheduler.lock().await;
        sched.active_count = sched.active_count.saturating_sub(1);

        if was_deleted {
            None
        } else {
            let (new_status, done_bytes, done_total, msg) = match outcome {
                Ok(written_total) => {
                    let final_sz = written_total.max(final_bytes);
                    eprintln!(
                        "[core-downloader] Completed '{}' ({} bytes)",
                        task.title, final_sz
                    );
                    (
                        DownloadStatus::Completed,
                        final_sz,
                        Some(final_sz),
                        Some("Download complete".into()),
                    )
                }
                Err(RangeError::Paused) => {
                    eprintln!("[core-downloader] Paused '{}'", task.title);
                    (
                        DownloadStatus::Paused,
                        final_bytes,
                        final_total,
                        Some("Paused".into()),
                    )
                }
                Err(err) => {
                    let clean_err = range::sanitize_error_message(&err.to_string());
                    eprintln!("[core-downloader] Failed '{}': {clean_err}", task.title);
                    (
                        DownloadStatus::Failed(clean_err.clone()),
                        final_bytes,
                        final_total,
                        Some(clean_err),
                    )
                }
            };

            if let Some(rt) = sched.tasks.get_mut(&task_id) {
                rt.task.status = new_status.clone();
                rt.task.bytes_downloaded = done_bytes;
                rt.task.total_bytes = done_total;
                rt.task.speed_bytes_per_sec = 0;
                rt.task.active_threads = 0;
                rt.task.video_stream_url = task.video_stream_url.clone();
                rt.task.audio_stream_url = task.audio_stream_url.clone();
                rt.task.headers = task.headers.clone();
            }

            Some(DownloadProgressEvent {
                task_id,
                status: new_status,
                bytes_downloaded: done_bytes,
                total_bytes: done_total,
                speed_bytes_per_sec: 0,
                active_threads: 0,
                eta_secs: None,
                output_path: Some(task.output_path.clone()),
                message: msg,
            })
        }
    };

    if let Some(ev) = final_event {
        emit_guaranteed(&inner.event_tx, ev).await;
    }

    inner.notify.notify_one();
}

async fn execute_task_pipeline(
    inner: &DownloadManagerInner,
    task: &DownloadTask,
    bytes_counter: Arc<AtomicU64>,
    total_counter: Arc<AtomicU64>,
    active_threads: Arc<AtomicU8>,
    cancel: CancellationToken,
    ticker_stop: &CancellationToken,
) -> std::result::Result<u64, RangeError> {
    let output_path = Path::new(&task.output_path);
    let max_threads = inner.max_threads.load(Ordering::Relaxed).clamp(1, 16);
    let auto_mux = inner.auto_mux_ffmpeg.load(Ordering::Relaxed);

    let primary_url = task
        .video_stream_url
        .as_deref()
        .or(task.audio_stream_url.as_deref())
        .unwrap_or(&task.source_url);

    // 1. HLS (.m3u8) pipeline
    let is_hls = matches!(task.media_type, Some(DetectedMediaType::Hls))
        || primary_url.to_ascii_lowercase().contains(".m3u8");
    if is_hls {
        let total = hls::download_hls(HlsDownloadParams {
            client: inner.client_for_url(primary_url),
            playlist_url: primary_url,
            output_path,
            headers: &task.headers,
            cookies: task.cookies.as_deref(),
            max_threads,
            auto_mux_ffmpeg: auto_mux,
            bytes_counter,
            total_counter,
            active_threads,
            cancel: cancel.clone(),
        })
        .await
        .map_err(|e| {
            if cancel.is_cancelled() || e.to_string().contains("paused_or_cancelled") {
                RangeError::Paused
            } else {
                RangeError::Other(e)
            }
        })?;
        return Ok(total);
    }

    // 2. Dual-stream Adaptive Video + Audio -> FFmpeg Muxing pipeline
    if !task.is_audio_only
        && task.video_stream_url.is_some()
        && task.audio_stream_url.is_some()
        && (task.needs_muxing || task.video_stream_url != task.audio_stream_url)
    {
        let video_url = task.video_stream_url.as_deref().unwrap();
        let audio_url = task.audio_stream_url.as_deref().unwrap();
        let video_tmp = paths::video_track_path(output_path);
        let audio_tmp = paths::audio_track_path(output_path);

        let video_bytes = if video_tmp.exists() {
            tokio::fs::metadata(&video_tmp)
                .await
                .map(|m| m.len())
                .unwrap_or(0)
        } else {
            range::download_file(RangeDownloadParams {
                client: inner.client_for_url(video_url),
                url: video_url,
                target_path: &video_tmp,
                headers: &task.headers,
                cookies: task.cookies.as_deref(),
                max_threads,
                bytes_counter: Arc::clone(&bytes_counter),
                base_bytes: 0,
                total_counter: Arc::clone(&total_counter),
                active_threads: Arc::clone(&active_threads),
                cancel: cancel.clone(),
            })
            .await?
        };

        let audio_bytes = if audio_tmp.exists() {
            tokio::fs::metadata(&audio_tmp)
                .await
                .map(|m| m.len())
                .unwrap_or(0)
        } else {
            range::download_file(RangeDownloadParams {
                client: inner.client_for_url(audio_url),
                url: audio_url,
                target_path: &audio_tmp,
                headers: &task.headers,
                cookies: task.cookies.as_deref(),
                max_threads: max_threads.min(4),
                bytes_counter: Arc::clone(&bytes_counter),
                base_bytes: video_bytes,
                total_counter: Arc::clone(&total_counter),
                active_threads: Arc::clone(&active_threads),
                cancel: cancel.clone(),
            })
            .await?
        };

        if cancel.is_cancelled() {
            return Err(RangeError::Paused);
        }

        // Stop the progress reporter before emitting Muxing so no stale Downloading tick arrives after.
        ticker_stop.cancel();

        // Transition UI to Muxing
        emit_guaranteed(
            &inner.event_tx,
            DownloadProgressEvent {
                task_id: task.id,
                status: DownloadStatus::Muxing,
                bytes_downloaded: video_bytes + audio_bytes,
                total_bytes: Some(video_bytes + audio_bytes),
                speed_bytes_per_sec: 0,
                active_threads: 0,
                eta_secs: None,
                output_path: Some(task.output_path.clone()),
                message: Some("Muxing video + audio with FFmpeg...".into()),
            },
        )
        .await;

        if auto_mux {
            muxer::mux_video_audio(&video_tmp, &audio_tmp, output_path)
                .await
                .map_err(RangeError::Other)?;
            let _ = tokio::fs::remove_file(&video_tmp).await;
            let _ = tokio::fs::remove_file(&audio_tmp).await;
            let final_size = tokio::fs::metadata(output_path)
                .await
                .map(|m| m.len())
                .unwrap_or(video_bytes + audio_bytes);
            return Ok(final_size);
        } else {
            // If auto-mux is explicitly disabled, move the video track to output_path.
            tokio::fs::rename(&video_tmp, output_path)
                .await
                .map_err(|e| RangeError::Other(e.into()))?;
            let _ = tokio::fs::remove_file(&audio_tmp).await;
            return Ok(video_bytes);
        }
    }

    // 3. Single-stream download (progressive MP4, direct file, or audio-only)
    let wants_mp3 = task.is_audio_only
        && output_path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("mp3"))
            .unwrap_or(false);

    if wants_mp3 && auto_mux {
        let raw_audio_tmp = paths::audio_track_path(output_path);
        let downloaded = range::download_file(RangeDownloadParams {
            client: inner.client_for_url(primary_url),
            url: primary_url,
            target_path: &raw_audio_tmp,
            headers: &task.headers,
            cookies: task.cookies.as_deref(),
            max_threads,
            bytes_counter: Arc::clone(&bytes_counter),
            base_bytes: 0,
            total_counter: Arc::clone(&total_counter),
            active_threads,
            cancel: cancel.clone(),
        })
        .await?;

        ticker_stop.cancel();
        emit_guaranteed(
            &inner.event_tx,
            DownloadProgressEvent {
                task_id: task.id,
                status: DownloadStatus::Muxing,
                bytes_downloaded: downloaded,
                total_bytes: Some(downloaded),
                speed_bytes_per_sec: 0,
                active_threads: 0,
                eta_secs: None,
                output_path: Some(task.output_path.clone()),
                message: Some("Converting audio to MP3...".into()),
            },
        )
        .await;

        muxer::convert_to_mp3(&raw_audio_tmp, output_path, 320)
            .await
            .map_err(RangeError::Other)?;
        let _ = tokio::fs::remove_file(&raw_audio_tmp).await;
        let final_size = tokio::fs::metadata(output_path)
            .await
            .map(|m| m.len())
            .unwrap_or(downloaded);
        return Ok(final_size);
    }

    range::download_file(RangeDownloadParams {
        client: inner.client_for_url(primary_url),
        url: primary_url,
        target_path: output_path,
        headers: &task.headers,
        cookies: task.cookies.as_deref(),
        max_threads,
        bytes_counter,
        base_bytes: 0,
        total_counter,
        active_threads,
        cancel,
    })
    .await
}

async fn emit_guaranteed(tx: &Sender<DownloadProgressEvent>, event: DownloadProgressEvent) {
    let _ = tx.send(event).await;
}

fn is_youtube_task(task: &DownloadTask) -> bool {
    let lower = task.source_url.to_ascii_lowercase();
    lower.contains("youtube.com/")
        || lower.contains("youtu.be/")
        || range::is_googlevideo_url(&task.source_url)
}

fn is_tiktok_task(task: &DownloadTask) -> bool {
    task.source_url.to_ascii_lowercase().contains("tiktok.com")
}

fn resolve_managed_ytdlp() -> Option<PathBuf> {
    let bin_name = if cfg!(windows) { "yt-dlp.exe" } else { "yt-dlp" };
    let managed = core_types::managed_bin_dir().join(bin_name);
    if managed.is_file() {
        return Some(managed);
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let cand = dir.join(bin_name);
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    None
}

async fn download_via_ytdlp_fallback(
    ytdlp_bin: &Path,
    task: &DownloadTask,
    bytes_counter: Arc<AtomicU64>,
    total_counter: Arc<AtomicU64>,
    active_threads: Arc<AtomicU8>,
    cancel: CancellationToken,
) -> std::result::Result<u64, RangeError> {
    use tokio::io::{AsyncBufReadExt, BufReader};

    let out_path = PathBuf::from(&task.output_path);
    if let Some(parent) = out_path.parent() {
        let _ = tokio::fs::create_dir_all(parent).await;
    }

    let mut cmd = tokio::process::Command::new(ytdlp_bin);
    cmd.args(["--no-playlist", "--newline", "--no-part", "--no-warnings"]);
    if task.is_audio_only {
        cmd.args(["-f", "bestaudio/best"]);
    } else {
        // Prefer progressive MP4 first to avoid unnecessary FFmpeg remux delays at 100%.
        cmd.args(["-f", "b[ext=mp4]/bv*[ext=mp4]+ba[ext=m4a]/bv*+ba/b"]);
    }
    cmd.arg("-o").arg(&out_path).arg(&task.source_url);
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    {
        cmd.creation_flags(0x0800_0000);
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| RangeError::Other(anyhow!("failed to spawn yt-dlp fallback: {e}")))?;

    active_threads.store(1, Ordering::Relaxed);
    let stdout = child.stdout.take();
    // Drain stderr asynchronously so yt-dlp/ffmpeg never deadlock on a full 4KB/64KB pipe.
    let stderr_handle = child.stderr.take().map(|err| {
        tokio::spawn(async move {
            let mut lines = BufReader::new(err).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if !line.trim().is_empty() {
                    eprintln!("[core-downloader][yt-dlp] {line}");
                }
            }
        })
    });

    if let Some(out) = stdout {
        let mut lines = BufReader::new(out).lines();
        loop {
            tokio::select! {
                _ = cancel.cancelled() => {
                    let _ = child.kill().await;
                    active_threads.store(0, Ordering::Relaxed);
                    return Err(RangeError::Paused);
                }
                line_res = lines.next_line() => {
                    match line_res {
                        Ok(Some(line)) => {
                            if let Some((pct, total_b)) = parse_ytdlp_progress_line(&line) {
                                if total_b > 0 {
                                    total_counter.store(total_b, Ordering::Relaxed);
                                    let done = ((pct / 100.0) * total_b as f64).round() as u64;
                                    bytes_counter.store(done.min(total_b), Ordering::Relaxed);
                                }
                            }
                        }
                        Ok(None) | Err(_) => break,
                    }
                }
            }
        }
    }

    let status = tokio::select! {
        _ = cancel.cancelled() => {
            let _ = child.kill().await;
            active_threads.store(0, Ordering::Relaxed);
            return Err(RangeError::Paused);
        }
        res = child.wait() => res.map_err(|e| RangeError::Other(anyhow!("yt-dlp wait failed: {e}")))?,
    };
    if let Some(h) = stderr_handle {
        let _ = h.await;
    }
    active_threads.store(0, Ordering::Relaxed);

    if !status.success() {
        return Err(RangeError::Other(anyhow!(
            "yt-dlp fallback exited with status {}",
            status
        )));
    }

    let meta = tokio::fs::metadata(&out_path)
        .await
        .map_err(|e| RangeError::Other(anyhow!("yt-dlp output missing: {e}")))?;
    let len = meta.len();
    total_counter.store(len, Ordering::Relaxed);
    bytes_counter.store(len, Ordering::Relaxed);
    Ok(len)
}

fn parse_ytdlp_progress_line(line: &str) -> Option<(f64, u64)> {
    // Example: "[download]  40.7% of    1.23MiB at  256.74KiB/s ETA 00:02"
    let trimmed = line.trim();
    if !trimmed.starts_with("[download]") || !trimmed.contains('%') {
        return None;
    }
    let after_tag = trimmed.strip_prefix("[download]")?.trim();
    let pct_idx = after_tag.find('%')?;
    let pct = after_tag[..pct_idx].trim().parse::<f64>().ok()?;
    let after_of = after_tag[pct_idx + 1..].split("of").nth(1)?.trim();
    let size_tok = after_of.split_whitespace().next()?;
    let total_bytes = parse_human_size_bytes(size_tok)?;
    Some((pct.clamp(0.0, 100.0), total_bytes))
}

fn parse_human_size_bytes(tok: &str) -> Option<u64> {
    let clean = tok.trim().trim_start_matches('~');
    let split_idx = clean
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(clean.len());
    let num = clean[..split_idx].parse::<f64>().ok()?;
    let unit = clean[split_idx..].trim().to_ascii_lowercase();
    let mult = match unit.as_str() {
        "b" | "" => 1.0,
        "kib" => 1024.0,
        "kb" => 1000.0,
        "mib" => 1024.0 * 1024.0,
        "mb" => 1_000_000.0,
        "gib" => 1024.0 * 1024.0 * 1024.0,
        "gb" => 1_000_000_000.0,
        _ => return None,
    };
    Some((num * mult).round() as u64)
}
