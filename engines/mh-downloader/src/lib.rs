//! MediaHub downloader engine: normal-user quality presets,
//! yt-dlp probing, and bounded-concurrency downloads with exact
//! progress events.
//!
//! Standalone by design: this crate must never depend on any other
//! workspace crate. Tool binary paths arrive via
//! [`types::DownloaderConfig`]; only apps may compose engines.

pub mod probe;
pub mod runner;
pub mod types;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use tokio::sync::{Notify, RwLock, broadcast, watch};

use runner::{ProgressTick, RunOutcome, run_ytdlp_download_with_options};
use types::{
    DownloadError, DownloadEvent, DownloadJob, DownloadOptions, DownloadRequest, DownloaderConfig,
    JobStatus, ProbedMedia,
};

/// Cancellation handle for running jobs, re-exported so callers do
/// not need their own `tokio-util` dependency to cancel downloads.
pub use tokio_util::sync::CancellationToken;

#[derive(Clone)]
struct ActiveRun {
    generation: u64,
    token: CancellationToken,
    done_tx: Arc<watch::Sender<bool>>,
}

struct DoneGuard(Arc<watch::Sender<bool>>);

impl Drop for DoneGuard {
    fn drop(&mut self) {
        let _ = self.0.send(true);
    }
}

struct LimiterState {
    active: usize,
    limit: usize,
}

/// Dynamic concurrency gate that never allows active jobs to exceed
/// the configured cap when preferences change at runtime.
struct ConcurrencyLimiter {
    state: Mutex<LimiterState>,
    notify: Notify,
}

struct ConcurrencyPermit {
    limiter: Arc<ConcurrencyLimiter>,
}

impl Drop for ConcurrencyPermit {
    fn drop(&mut self) {
        {
            let mut state = self
                .limiter
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            state.active = state.active.saturating_sub(1);
        }
        self.limiter.notify.notify_waiters();
    }
}

impl ConcurrencyLimiter {
    fn new(limit: usize) -> Self {
        Self {
            state: Mutex::new(LimiterState {
                active: 0,
                limit: limit.clamp(1, 8),
            }),
            notify: Notify::new(),
        }
    }

    fn set_limit(&self, new_limit: usize) {
        let clamped = new_limit.clamp(1, 8);
        let increased = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let old = state.limit;
            state.limit = clamped;
            clamped > old
        };
        if increased {
            self.notify.notify_waiters();
        }
    }

    async fn acquire(self: &Arc<Self>, token: &CancellationToken) -> Option<ConcurrencyPermit> {
        loop {
            let notified = self.notify.notified();
            tokio::pin!(notified);
            // Register waiter before inspecting state so we cannot
            // miss a wake-up between releasing the mutex and awaiting.
            notified.as_mut().enable();

            {
                if token.is_cancelled() {
                    return None;
                }
                let mut state = self
                    .state
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                if state.active < state.limit {
                    state.active += 1;
                    return Some(ConcurrencyPermit {
                        limiter: Arc::clone(self),
                    });
                }
            }

            tokio::select! {
                _ = token.cancelled() => return None,
                _ = notified => {}
            }
        }
    }
}

/// Bounded-concurrency download engine. Cheap to clone: clones
/// share configuration, jobs, cancellation tokens, the concurrency
/// limiter, and the event channel.
#[derive(Clone)]
pub struct DownloadEngine {
    config: Arc<RwLock<DownloaderConfig>>,
    jobs: Arc<RwLock<HashMap<String, DownloadJob>>>,
    active_runs: Arc<RwLock<HashMap<String, ActiveRun>>>,
    next_generation: Arc<AtomicU64>,
    limiter: Arc<ConcurrencyLimiter>,
    events: broadcast::Sender<DownloadEvent>,
}

impl DownloadEngine {
    pub fn new(config: DownloaderConfig) -> Self {
        let permits = config.max_concurrent.clamp(1, 8);
        let (events, _) = broadcast::channel(256);
        Self {
            config: Arc::new(RwLock::new(config)),
            jobs: Arc::new(RwLock::new(HashMap::new())),
            active_runs: Arc::new(RwLock::new(HashMap::new())),
            next_generation: Arc::new(AtomicU64::new(0)),
            limiter: Arc::new(ConcurrencyLimiter::new(permits)),
            events,
        }
    }

    /// Subscribe to job progress/state events.
    pub fn subscribe(&self) -> broadcast::Receiver<DownloadEvent> {
        self.events.subscribe()
    }

    /// Replace tool binary paths at runtime. Passing `None`
    /// clears that path.
    pub async fn update_tool_paths(
        &self,
        ytdlp: Option<PathBuf>,
        ffmpeg: Option<PathBuf>,
        deno: Option<PathBuf>,
    ) {
        let mut config = self.config.write().await;
        config.ytdlp_path = ytdlp;
        config.ffmpeg_path = ffmpeg;
        config.deno_path = deno;
    }

    /// Update output directory and concurrency limit (clamped to
    /// `1..=8`). Active workers keep their slots; new jobs wait
    /// until `active < limit`, so the cap is never exceeded.
    pub async fn update_preferences(&self, output_dir: PathBuf, max_concurrent: usize) {
        let permits = max_concurrent.clamp(1, 8);
        {
            let mut config = self.config.write().await;
            config.default_output_dir = output_dir;
            config.max_concurrent = permits;
        }
        self.limiter.set_limit(permits);
    }

    /// Restore persisted jobs after a restart. Jobs that were
    /// queued or running become `Paused` (speed 0, no ETA) so the
    /// user can resume them from their `.part` files.
    pub async fn hydrate_jobs(&self, restored: Vec<DownloadJob>) {
        let mut jobs = self.jobs.write().await;
        for mut job in restored {
            if matches!(
                job.status,
                JobStatus::Queued | JobStatus::Downloading | JobStatus::Merging
            ) {
                job.status = JobStatus::Paused;
                job.speed_bps = 0;
                job.eta_secs = None;
            }
            jobs.insert(job.id.clone(), job);
        }
    }

    pub async fn list_jobs(&self) -> Vec<DownloadJob> {
        self.jobs.read().await.values().cloned().collect()
    }

    /// Probe a URL's metadata and formats with the configured
    /// yt-dlp.
    pub async fn probe(&self, url: &str) -> Result<ProbedMedia, DownloadError> {
        self.probe_with_options(url, &DownloadOptions::default())
            .await
    }

    /// Probe a URL's metadata and formats with auth/network options.
    pub async fn probe_with_options(
        &self,
        url: &str,
        options: &DownloadOptions,
    ) -> Result<ProbedMedia, DownloadError> {
        let (ytdlp, deno) = {
            let config = self.config.read().await;
            (config.ytdlp_path.clone(), config.deno_path.clone())
        };
        let ytdlp = ytdlp
            .ok_or_else(|| DownloadError::MissingYtDlp("yt-dlp path is not configured".into()))?;
        probe::probe_url_with_options(&ytdlp, deno.as_deref(), url, options).await
    }

    /// Validate and queue a download, broadcasting the queued job
    /// and spawning its worker.
    pub async fn enqueue(&self, req: DownloadRequest) -> Result<DownloadJob, DownloadError> {
        if !(req.url.starts_with("http://") || req.url.starts_with("https://")) {
            return Err(DownloadError::InvalidUrl(req.url.clone()));
        }
        let (ytdlp_configured, default_output_dir) = {
            let config = self.config.read().await;
            (
                config.ytdlp_path.is_some(),
                config.default_output_dir.clone(),
            )
        };
        if !ytdlp_configured {
            return Err(DownloadError::MissingYtDlp(
                "yt-dlp path is not configured".into(),
            ));
        }
        let output_dir = req.output_dir.clone().unwrap_or(default_output_dir);
        let job = DownloadJob::queued(&req, output_dir);
        self.jobs.write().await.insert(job.id.clone(), job.clone());
        let generation = self.register_run(&job.id).await;
        self.broadcast(&job);
        self.spawn_worker(job.id.clone(), generation);
        Ok(job)
    }

    /// Pause an active or queued job. The `.part` file stays for
    /// resume.
    pub async fn pause(&self, id: &str) -> Result<(), DownloadError> {
        if let Some(run) = self.active_runs.read().await.get(id) {
            run.token.cancel();
        }
        let job = self
            .update_job(id, |job| {
                if matches!(
                    job.status,
                    JobStatus::Queued | JobStatus::Downloading | JobStatus::Merging
                ) {
                    job.status = JobStatus::Paused;
                    job.speed_bps = 0;
                    job.eta_secs = None;
                }
            })
            .await?;
        self.broadcast(&job);
        Ok(())
    }

    /// Pause an active or queued job and wait for its worker and
    /// child process tree to finish cleaning up.
    pub async fn pause_and_wait(&self, id: &str) -> Result<(), DownloadError> {
        let done_rx = self
            .active_runs
            .read()
            .await
            .get(id)
            .map(|run| run.done_tx.subscribe());
        self.pause(id).await?;
        if let Some(mut rx) = done_rx {
            let _ = rx.wait_for(|done| *done).await;
        }
        Ok(())
    }

    /// Resume a paused (or failed) job with a fresh generation token.
    pub async fn resume(&self, id: &str) -> Result<(), DownloadError> {
        let current = self
            .jobs
            .read()
            .await
            .get(id)
            .cloned()
            .ok_or_else(|| DownloadError::NotFound(id.to_string()))?;
        if matches!(
            current.status,
            JobStatus::Queued | JobStatus::Downloading | JobStatus::Merging
        ) {
            return Ok(()); // already active; never spawn twice
        }
        let generation = self.register_run(id).await;
        let job = self
            .update_job(id, |job| {
                job.status = JobStatus::Queued;
                job.error = None;
                job.speed_bps = 0;
                job.eta_secs = None;
            })
            .await?;
        self.broadcast(&job);
        self.spawn_worker(id.to_string(), generation);
        Ok(())
    }

    /// Cancel a job. The `.part` file is left on disk.
    pub async fn cancel(&self, id: &str) -> Result<(), DownloadError> {
        if let Some(run) = self.active_runs.read().await.get(id) {
            run.token.cancel();
        }
        let job = self
            .update_job(id, |job| {
                job.status = JobStatus::Cancelled;
                job.speed_bps = 0;
                job.eta_secs = None;
            })
            .await?;
        self.broadcast(&job);
        Ok(())
    }

    /// Remove a job from the engine, cancelling it first if
    /// active. Downloaded files are not touched.
    pub async fn remove(&self, id: &str) {
        if let Some(run) = self.active_runs.write().await.remove(id) {
            run.token.cancel();
        }
        self.jobs.write().await.remove(id);
    }

    async fn register_run(&self, id: &str) -> u64 {
        let generation = self.next_generation.fetch_add(1, Ordering::Relaxed) + 1;
        let (done_tx, _) = watch::channel(false);
        let run = ActiveRun {
            generation,
            token: CancellationToken::new(),
            done_tx: Arc::new(done_tx),
        };
        if let Some(previous) = self.active_runs.write().await.insert(id.to_string(), run) {
            previous.token.cancel();
        }
        generation
    }

    async fn is_current_run(&self, id: &str, generation: u64) -> bool {
        self.active_runs
            .read()
            .await
            .get(id)
            .is_some_and(|run| run.generation == generation)
    }

    async fn clear_run_if_current(&self, id: &str, generation: u64) {
        let mut runs = self.active_runs.write().await;
        if runs.get(id).is_some_and(|run| run.generation == generation) {
            runs.remove(id);
        }
    }

    fn broadcast(&self, job: &DownloadJob) {
        let _ = self.events.send(DownloadEvent { job: job.clone() });
    }

    async fn update_job(
        &self,
        id: &str,
        update: impl FnOnce(&mut DownloadJob),
    ) -> Result<DownloadJob, DownloadError> {
        let mut jobs = self.jobs.write().await;
        let job = jobs
            .get_mut(id)
            .ok_or_else(|| DownloadError::NotFound(id.to_string()))?;
        update(job);
        Ok(job.clone())
    }

    fn spawn_worker(&self, id: String, generation: u64) {
        let engine = self.clone();
        tokio::spawn(async move {
            engine.run_job(&id, generation).await;
        });
    }

    async fn run_job(&self, id: &str, generation: u64) {
        let Some(run) = self
            .active_runs
            .read()
            .await
            .get(id)
            .filter(|run| run.generation == generation)
            .cloned()
        else {
            return;
        };
        let _done_guard = DoneGuard(run.done_tx.clone());
        let token = run.token;

        // Wait for a concurrency slot, unless paused/cancelled
        // while queued.
        let Some(_permit) = self.limiter.acquire(&token).await else {
            self.clear_run_if_current(id, generation).await;
            return;
        };
        if token.is_cancelled() || !self.is_current_run(id, generation).await {
            self.clear_run_if_current(id, generation).await;
            return;
        }
        let Some(job) = self.jobs.read().await.get(id).cloned() else {
            self.clear_run_if_current(id, generation).await;
            return;
        };
        if job.status != JobStatus::Queued {
            self.clear_run_if_current(id, generation).await;
            return; // paused/cancelled/removed while waiting
        }
        let config = self.config.read().await.clone();
        let Some(ytdlp_path) = config.ytdlp_path.clone() else {
            self.finish_with_error(
                id,
                generation,
                DownloadError::MissingYtDlp("yt-dlp path is not configured".into()),
            )
            .await;
            self.clear_run_if_current(id, generation).await;
            return;
        };
        if let Ok(updated) = self
            .update_job(id, |job| job.status = JobStatus::Downloading)
            .await
        {
            self.broadcast(&updated);
        }

        let progress_jobs = self.jobs.clone();
        let progress_events = self.events.clone();
        let progress_id = id.to_string();
        let progress_token = token.clone();
        let on_progress = move |tick: ProgressTick| {
            if progress_token.is_cancelled() {
                return;
            }
            // Non-blocking: a contended lock skips one tick rather
            // than stalling the download process reader.
            if let Ok(mut jobs) = progress_jobs.try_write()
                && let Some(job) = jobs.get_mut(&progress_id)
                && job.status == JobStatus::Downloading
            {
                job.downloaded_bytes = tick.downloaded_bytes;
                job.total_bytes = tick.total_bytes;
                job.progress = tick.progress;
                job.speed_bps = tick.speed_bps;
                job.eta_secs = tick.eta_secs;
                let _ = progress_events.send(DownloadEvent { job: job.clone() });
            }
        };
        let merging_jobs = self.jobs.clone();
        let merging_events = self.events.clone();
        let merging_id = id.to_string();
        let merging_token = token.clone();
        let on_merging = move |merge_progress: f32| {
            let merging_jobs = merging_jobs.clone();
            let merging_events = merging_events.clone();
            let merging_id = merging_id.clone();
            let merging_token = merging_token.clone();
            async move {
                if merging_token.is_cancelled() {
                    return;
                }
                let mut jobs = merging_jobs.write().await;
                if let Some(job) = jobs.get_mut(&merging_id)
                    && matches!(job.status, JobStatus::Downloading | JobStatus::Merging)
                {
                    job.status = JobStatus::Merging;
                    job.progress = job.progress.max(merge_progress).clamp(0.0, 1.0);
                    job.speed_bps = 0;
                    job.eta_secs = None;
                    let _ = merging_events.send(DownloadEvent { job: job.clone() });
                }
            }
        };

        let outcome = run_ytdlp_download_with_options(
            &ytdlp_path,
            config.ffmpeg_path.as_deref(),
            config.deno_path.as_deref(),
            &job.url,
            &job.preset,
            &job.options,
            &job.output_dir,
            config.concurrent_fragments,
            token.clone(),
            on_progress,
            on_merging,
        )
        .await;

        match outcome {
            Ok(RunOutcome::Completed { output_path }) => {
                if !token.is_cancelled()
                    && self.is_current_run(id, generation).await
                    && let Ok(updated) = self
                        .update_job(id, |job| {
                            job.status = JobStatus::Completed;
                            job.progress = 1.0;
                            job.speed_bps = 0;
                            job.eta_secs = None;
                            job.output_path = output_path;
                            job.error = None;
                        })
                        .await
                {
                    self.broadcast(&updated);
                }
            }
            Ok(RunOutcome::Cancelled) => {
                // pause()/cancel() already set the visible status.
            }
            Err(error) => {
                if !token.is_cancelled() {
                    self.finish_with_error(id, generation, error).await;
                }
            }
        }
        self.clear_run_if_current(id, generation).await;
    }

    async fn finish_with_error(&self, id: &str, generation: u64, error: DownloadError) {
        if !self.is_current_run(id, generation).await {
            return;
        }
        if let Ok(updated) = self
            .update_job(id, |job| {
                if matches!(
                    job.status,
                    JobStatus::Queued | JobStatus::Downloading | JobStatus::Merging
                ) {
                    job.status = JobStatus::Failed;
                    job.speed_bps = 0;
                    job.eta_secs = None;
                    job.error = Some(error.to_string());
                }
            })
            .await
        {
            self.broadcast(&updated);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::QualityPreset;
    use std::time::Duration;

    fn request(url: &str) -> DownloadRequest {
        DownloadRequest {
            url: url.to_string(),
            title: "Sample".to_string(),
            channel_name: "Channel".to_string(),
            thumbnail_url: String::new(),
            preset: QualityPreset::Video720p,
            output_dir: None,
            options: DownloadOptions::default(),
        }
    }

    #[tokio::test]
    async fn rejects_invalid_url_and_missing_ytdlp() {
        let engine = DownloadEngine::new(DownloaderConfig::default());
        let error = engine
            .enqueue(request("ftp://example.com/video"))
            .await
            .expect_err("non-http URL rejected");
        assert!(matches!(error, DownloadError::InvalidUrl(_)));

        let error = engine
            .enqueue(request("https://example.com/video"))
            .await
            .expect_err("missing yt-dlp rejected");
        assert!(matches!(error, DownloadError::MissingYtDlp(_)));
        assert!(engine.list_jobs().await.is_empty());
    }

    #[tokio::test]
    async fn hydrate_jobs_pauses_interrupted_jobs_and_keeps_completed() {
        let engine = DownloadEngine::new(DownloaderConfig::default());
        let mut downloading =
            DownloadJob::queued(&request("https://example.com/a"), PathBuf::from("/tmp"));
        downloading.status = JobStatus::Downloading;
        downloading.speed_bps = 123_456;
        downloading.eta_secs = Some(42);
        let mut completed =
            DownloadJob::queued(&request("https://example.com/b"), PathBuf::from("/tmp"));
        completed.status = JobStatus::Completed;
        completed.progress = 1.0;
        engine
            .hydrate_jobs(vec![downloading.clone(), completed.clone()])
            .await;
        let jobs = engine.list_jobs().await;
        let restored = jobs
            .iter()
            .find(|job| job.id == downloading.id)
            .expect("downloading job restored");
        assert_eq!(restored.status, JobStatus::Paused);
        assert_eq!(restored.speed_bps, 0);
        assert_eq!(restored.eta_secs, None);
        let kept = jobs
            .iter()
            .find(|job| job.id == completed.id)
            .expect("completed job restored");
        assert_eq!(kept.status, JobStatus::Completed);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn fake_ytdlp_end_to_end_progress_and_completion() {
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(format!("mh-downloader-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let script = dir.join("fake-yt-dlp.sh");
        std::fs::write(
            &script,
            "#!/bin/sh\n\
             echo 'MH_PROG|524288|1048576|1048576|262144|2'\n\
             sleep 0.05\n\
             echo 'MH_PROG|1048576|1048576|1048576|262144|0'\n\
             echo '[Merger] Merging formats into \"/tmp/out.mp4\"'\n\
             echo 'MH_FILE|/tmp/out.mp4'\n",
        )
        .expect("write fake yt-dlp");
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))
            .expect("chmod fake yt-dlp");

        let engine = DownloadEngine::new(DownloaderConfig {
            ytdlp_path: Some(script),
            default_output_dir: dir.clone(),
            ..DownloaderConfig::default()
        });
        let mut events = engine.subscribe();
        let job = engine
            .enqueue(request("https://example.com/video"))
            .await
            .expect("enqueue succeeds");

        let mut statuses: Vec<JobStatus> = Vec::new();
        let mut merging_progress = None;
        let mut final_job = None;
        for _ in 0..32 {
            let event = tokio::time::timeout(Duration::from_secs(10), events.recv())
                .await
                .expect("event before timeout")
                .expect("event channel open");
            assert_eq!(event.job.id, job.id);
            if statuses.last() != Some(&event.job.status) {
                statuses.push(event.job.status);
            }
            if event.job.status == JobStatus::Merging {
                merging_progress = Some(event.job.progress);
            }
            if event.job.status == JobStatus::Completed {
                final_job = Some(event.job);
                break;
            }
        }
        assert_eq!(
            statuses,
            [
                JobStatus::Queued,
                JobStatus::Downloading,
                JobStatus::Merging,
                JobStatus::Completed
            ]
        );
        assert!(
            merging_progress.is_some_and(|p| p >= 0.95),
            "merging event should apply 0.95 progress: {merging_progress:?}"
        );
        let final_job = final_job.expect("completed event received");
        assert_eq!(final_job.output_path, Some(PathBuf::from("/tmp/out.mp4")));
        assert_eq!(final_job.progress, 1.0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn rapid_pause_resume_preserves_new_run_token_and_completes() {
        use std::os::unix::fs::PermissionsExt;

        let dir =
            std::env::temp_dir().join(format!("mh-downloader-race-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let counter_file = dir.join("runs.txt");
        let script = dir.join("slow-then-fast.sh");
        // First run sleeps so pause cancels it while unwinding;
        // subsequent run emits progress and completes.
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\n\
                 echo x >> \"{}\"\n\
                 count=$(wc -l < \"{}\")\n\
                 if [ \"$count\" -eq 1 ]; then\n\
                     echo 'MH_PROG|100|1000|1000|100|9'\n\
                     sleep 30\n\
                 else\n\
                     sleep 0.05\n\
                     echo 'MH_PROG|1000|1000|1000|500|0'\n\
                     echo 'MH_FILE|/tmp/resumed.mp4'\n\
                 fi\n",
                counter_file.display(),
                counter_file.display(),
            ),
        )
        .expect("write script");
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))
            .expect("chmod script");

        let engine = DownloadEngine::new(DownloaderConfig {
            ytdlp_path: Some(script),
            default_output_dir: dir.clone(),
            ..DownloaderConfig::default()
        });
        let mut events = engine.subscribe();
        let job = engine
            .enqueue(request("https://example.com/race"))
            .await
            .expect("enqueue");

        // Wait until first run is actively downloading.
        loop {
            let ev = tokio::time::timeout(Duration::from_secs(5), events.recv())
                .await
                .expect("downloading event")
                .expect("channel open");
            if ev.job.status == JobStatus::Downloading && ev.job.downloaded_bytes > 0 {
                break;
            }
        }

        // Rapid pause -> immediate resume while old worker is still unwinding.
        engine.pause(&job.id).await.expect("pause");
        engine.resume(&job.id).await.expect("resume");

        // Wait for resumed run to reach Completed without being stranded or losing its token.
        let mut completed = None;
        for _ in 0..64 {
            let ev = tokio::time::timeout(Duration::from_secs(5), events.recv())
                .await
                .expect("resumed completion before timeout")
                .expect("channel open");
            if ev.job.id == job.id && ev.job.status == JobStatus::Completed {
                completed = Some(ev.job);
                break;
            }
        }
        let completed = completed.expect("resumed job completed");
        assert_eq!(
            completed.output_path,
            Some(PathBuf::from("/tmp/resumed.mp4"))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn queued_job_transitions_to_failed_when_ytdlp_cleared() {
        use std::os::unix::fs::PermissionsExt;

        let dir =
            std::env::temp_dir().join(format!("mh-downloader-queued-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let script = dir.join("blocker.sh");
        std::fs::write(
            &script,
            "#!/bin/sh\n\
             echo 'MH_PROG|10|100|100|10|5'\n\
             sleep 0.25\n\
             echo 'MH_FILE|/tmp/first.mp4'\n",
        )
        .expect("write blocker");
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))
            .expect("chmod blocker");

        let engine = DownloadEngine::new(DownloaderConfig {
            ytdlp_path: Some(script),
            default_output_dir: dir.clone(),
            max_concurrent: 1,
            ..DownloaderConfig::default()
        });
        let mut events = engine.subscribe();

        let first = engine
            .enqueue(request("https://example.com/first"))
            .await
            .expect("enqueue first");
        let second = engine
            .enqueue(request("https://example.com/second"))
            .await
            .expect("enqueue second");

        // Wait until first is running so second is waiting in Queued.
        loop {
            let ev = tokio::time::timeout(Duration::from_secs(5), events.recv())
                .await
                .expect("first downloading")
                .expect("channel open");
            if ev.job.id == first.id && ev.job.status == JobStatus::Downloading {
                break;
            }
        }

        // Clear yt-dlp while second is still Queued.
        engine.update_tool_paths(None, None, None).await;

        let mut failed_second = None;
        for _ in 0..64 {
            let ev = tokio::time::timeout(Duration::from_secs(5), events.recv())
                .await
                .expect("second failed before timeout")
                .expect("channel open");
            if ev.job.id == second.id && ev.job.status == JobStatus::Failed {
                failed_second = Some(ev.job);
                break;
            }
        }
        let failed_second = failed_second.expect("second job marked Failed");
        assert!(
            failed_second
                .error
                .as_deref()
                .is_some_and(|e| e.contains("yt-dlp")),
            "expected missing yt-dlp error, got: {:?}",
            failed_second.error
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn concurrency_limiter_never_exceeds_cap_across_preference_updates() {
        let limiter = Arc::new(ConcurrencyLimiter::new(2));
        let token = CancellationToken::new();

        let p1 = limiter.acquire(&token).await.expect("permit 1");
        let p2 = limiter.acquire(&token).await.expect("permit 2");

        // Re-setting limit to 2 (e.g. changing output_dir only) or lowering to 1
        // must NOT allow a 3rd job to acquire a slot while 2 are active.
        limiter.set_limit(2);
        let blocked = tokio::time::timeout(
            Duration::from_millis(40),
            limiter.acquire(&token),
        )
        .await;
        assert!(blocked.is_err(), "3rd acquire must block while 2 active");

        limiter.set_limit(1);
        drop(p1); // active drops from 2 -> 1, still == limit(1)
        let still_blocked = tokio::time::timeout(
            Duration::from_millis(40),
            limiter.acquire(&token),
        )
        .await;
        assert!(
            still_blocked.is_err(),
            "acquire must stay blocked when active == lowered limit"
        );

        // Raising limit from 1 -> 2 must immediately wake a waiter.
        let limiter_clone = Arc::clone(&limiter);
        let token_clone = token.clone();
        let waiter = tokio::spawn(async move { limiter_clone.acquire(&token_clone).await });
        tokio::task::yield_now().await;
        limiter.set_limit(2);
        let p3 = tokio::time::timeout(Duration::from_secs(1), waiter)
            .await
            .expect("waiter woke on limit increase")
            .expect("join ok")
            .expect("permit 3");
        drop(p2);
        drop(p3);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn pause_and_wait_drains_worker_and_process_tree() {
        use std::os::unix::fs::PermissionsExt;

        let dir =
            std::env::temp_dir().join(format!("mh-downloader-drain-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let script = dir.join("sleep-child.sh");
        std::fs::write(
            &script,
            "#!/bin/sh
             echo 'MH_PROG|10|100|100|10|9|137|/tmp/a.f137.mp4'
             sleep 30 &
             wait
",
        )
        .expect("write script");
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))
            .expect("chmod script");

        let engine = DownloadEngine::new(DownloaderConfig {
            ytdlp_path: Some(script),
            default_output_dir: dir.clone(),
            ..DownloaderConfig::default()
        });
        let mut events = engine.subscribe();
        let job = engine
            .enqueue(request("https://example.com/drain"))
            .await
            .expect("enqueue");

        loop {
            let ev = tokio::time::timeout(Duration::from_secs(5), events.recv())
                .await
                .expect("progress before timeout")
                .expect("channel open");
            if ev.job.downloaded_bytes > 0 {
                break;
            }
        }

        tokio::time::timeout(Duration::from_secs(5), engine.pause_and_wait(&job.id))
            .await
            .expect("pause_and_wait completes promptly")
            .expect("pause_and_wait succeeds");

        assert!(
            engine.active_runs.read().await.get(&job.id).is_none(),
            "active run entry must be cleared after pause_and_wait"
        );
        let paused = engine
            .list_jobs()
            .await
            .into_iter()
            .find(|j| j.id == job.id)
            .expect("job still listed");
        assert_eq!(paused.status, JobStatus::Paused);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
