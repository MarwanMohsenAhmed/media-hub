//! Multi-threaded download & muxing engine contract (implemented in Phase 4).

use anyhow::Result;
use async_channel::Receiver;
use async_trait::async_trait;
use core_types::{CoreError, DownloadTask, StreamFormat};
use uuid::Uuid;

/// Request payload for enqueueing a new download job.
#[derive(Debug, Clone)]
pub struct DownloadRequest {
    pub title: String,
    pub source_url: String,
    pub format: StreamFormat,
    pub output_dir: String,
    pub max_threads: u8,
}

/// Async download manager contract.
#[async_trait]
pub trait DownloadService: Send + Sync {
    async fn enqueue(&self, request: DownloadRequest) -> Result<DownloadTask>;
    async fn pause(&self, task_id: Uuid) -> Result<()>;
    async fn resume(&self, task_id: Uuid) -> Result<()>;
    async fn cancel(&self, task_id: Uuid) -> Result<()>;
    fn subscribe_progress(&self) -> Receiver<DownloadTask>;
}

/// Phase 1 placeholder implementation.
#[derive(Debug, Default)]
pub struct StubDownloadService;

#[async_trait]
impl DownloadService for StubDownloadService {
    async fn enqueue(&self, _request: DownloadRequest) -> Result<DownloadTask> {
        Err(CoreError::NotImplemented("DownloadService::enqueue (Phase 4)").into())
    }

    async fn pause(&self, _task_id: Uuid) -> Result<()> {
        Err(CoreError::NotImplemented("DownloadService::pause (Phase 4)").into())
    }

    async fn resume(&self, _task_id: Uuid) -> Result<()> {
        Err(CoreError::NotImplemented("DownloadService::resume (Phase 4)").into())
    }

    async fn cancel(&self, _task_id: Uuid) -> Result<()> {
        Err(CoreError::NotImplemented("DownloadService::cancel (Phase 4)").into())
    }

    fn subscribe_progress(&self) -> Receiver<DownloadTask> {
        let (_tx, rx) = async_channel::bounded(1);
        rx
    }
}
