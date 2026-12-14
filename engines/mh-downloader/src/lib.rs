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
use std::sync::Arc;

use tokio::sync::{RwLock, Semaphore, broadcast};

use runner::{ProgressTick, RunOutcome, run_ytdlp_download};
use types::{
    DownloadError, DownloadEvent, DownloadJob, DownloadRequest, DownloaderConfig, JobStatus,
    ProbedMedia,
};

/// Cancellation handle for running jobs, re-exported so callers do
/// not need their own `tokio-util` dependency to cancel downloads.
pub use tokio_util::sync::CancellationToken;

/// Bounded-concurrency download engine. Cheap to clone: clones
/// share configuration, jobs, cancellation tokens, the semaphore,
/// and the event channel.
#[derive(Clone)]
pub struct DownloadEngine {
    config: Arc<RwLock<DownloaderConfig>>,
    jobs: Arc<RwLock<HashMap<String, DownloadJob>>>,
    tokens: Arc<RwLock<HashMap<String, CancellationToken>>>,
    semaphore: Arc<RwLock<Arc<Semaphore>>>,
    events: broadcast::Sender<DownloadEvent>,
}

impl DownloadEngine {
    pub fn new(config: DownloaderConfig) -> Self {
        let permits = config.max_concurrent.clamp(1, 8);
        let (events, _) = broadcast::channel(256);
        Self {
            config: Arc::new(RwLock::new(config)),
            jobs: Arc::new(RwLock::new(HashMap::new())),
            tokens: Arc::new(RwLock::new(HashMap::new())),
            semaphore: Arc::new(RwLock::new(Arc::new(Semaphore::new(permits)))),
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
    /// `1..=8`). The semaphore is swapped cleanly: running jobs
    /// keep their permits, new jobs use the new limit.
    pub async fn update_preferences(&self, output_dir: PathBuf, max_concurrent: usize) {
        let permits = max_concurrent.clamp(1, 8);
        {
            let mut config = self.config.write().await;
            config.default_output_dir = output_dir;
            config.max_concurrent = permits;
        }
        *self.semaphore.write().await = Arc::new(Semaphore::new(permits));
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
        let (ytdlp, deno) = {
            let config = self.config.read().await;
            (config.ytdlp_path.clone(), config.deno_path.clone())
        };
        let ytdlp = ytdlp
            .ok_or_else(|| DownloadError::MissingYtDlp("yt-dlp path is not configured".into()))?;
        probe::probe_url(&ytdlp, deno.as_deref(), url).await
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
        self.tokens
            .write()
            .await
            .insert(job.id.clone(), CancellationToken::new());
        self.broadcast(&job);
        self.spawn_worker(job.id.clone());
        Ok(job)
    }

    /// Pause an active or queued job. The `.part` file stays for
    /// resume.
    pub async fn pause(&self, id: &str) -> Result<(), DownloadError> {
        if let Some(token) = self.tokens.read().await.get(id) {
            token.cancel();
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

    /// Resume a paused (or failed) job with a fresh token.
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
        self.tokens
            .write()
            .await
            .insert(id.to_string(), CancellationToken::new());
        let job = self
            .update_job(id, |job| {
                job.status = JobStatus::Queued;
                job.error = None;
                job.speed_bps = 0;
                job.eta_secs = None;
            })
            .await?;
        self.broadcast(&job);
        self.spawn_worker(id.to_string());
        Ok(())
    }

    /// Cancel a job. The `.part` file is left on disk.
    pub async fn cancel(&self, id: &str) -> Result<(), DownloadError> {
        if let Some(token) = self.tokens.read().await.get(id) {
            token.cancel();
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
        if let Some(token) = self.tokens.write().await.remove(id) {
            token.cancel();
        }
        self.jobs.write().await.remove(id);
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

    fn spawn_worker(&self, id: String) {
        let engine = self.clone();
        tokio::spawn(async move {
            engine.run_job(&id).await;
        });
    }

    async fn run_job(&self, id: &str) {
        let Some(token) = self.tokens.read().await.get(id).cloned() else {
            return;
        };
        let semaphore = self.semaphore.read().await.clone();
        // Wait for a concurrency permit, unless paused/cancelled
        // while queued.
        let _permit = tokio::select! {
            _ = token.cancelled() => return,
            permit = semaphore.acquire_owned() => match permit {
                Ok(permit) => permit,
                Err(_) => return,
            },
        };
        if token.is_cancelled() {
            return;
        }
        let Some(job) = self.jobs.read().await.get(id).cloned() else {
            return;
        };
        if job.status != JobStatus::Queued {
            return; // paused/cancelled/removed while waiting
        }
        let config = self.config.read().await.clone();
        let Some(ytdlp_path) = config.ytdlp_path.clone() else {
            self.finish_with_error(
                id,
                DownloadError::MissingYtDlp("yt-dlp path is not configured".into()),
            )
            .await;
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
        let on_progress = move |tick: ProgressTick| {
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
        let on_merging = move || {
            if let Ok(mut jobs) = merging_jobs.try_write()
                && let Some(job) = jobs.get_mut(&merging_id)
            {
                job.status = JobStatus::Merging;
                job.speed_bps = 0;
                job.eta_secs = None;
                let _ = merging_events.send(DownloadEvent { job: job.clone() });
            }
        };

        let outcome = run_ytdlp_download(
            &ytdlp_path,
            config.ffmpeg_path.as_deref(),
            config.deno_path.as_deref(),
            &job.url,
            &job.preset,
            &job.output_dir,
            config.concurrent_fragments,
            token,
            on_progress,
            on_merging,
        )
        .await;

        match outcome {
            Ok(RunOutcome::Completed { output_path }) => {
                if let Ok(updated) = self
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
            Err(error) => self.finish_with_error(id, error).await,
        }
        self.tokens.write().await.remove(id);
    }

    async fn finish_with_error(&self, id: &str, error: DownloadError) {
        if let Ok(updated) = self
            .update_job(id, |job| {
                if matches!(job.status, JobStatus::Downloading | JobStatus::Merging) {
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
        let final_job = final_job.expect("completed event received");
        assert_eq!(final_job.output_path, Some(PathBuf::from("/tmp/out.mp4")));
        assert_eq!(final_job.progress, 1.0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
