//! Universal browser network media sniffer contract (implemented in Phase 6).

use anyhow::Result;
use async_channel::Receiver;
use async_trait::async_trait;
use core_types::{CoreError, DetectedMedia};

/// Async contract for intercepting HLS, DASH, and direct MP4 media streams from browser traffic.
#[async_trait]
pub trait MediaSniffer: Send + Sync {
    async fn start_session(&self, target_url: &str) -> Result<()>;
    async fn stop_session(&self) -> Result<()>;
    async fn list_detected(&self) -> Result<Vec<DetectedMedia>>;
    fn subscribe_detected(&self) -> Receiver<DetectedMedia>;
}

/// Phase 1 placeholder implementation.
#[derive(Debug, Default)]
pub struct StubMediaSniffer;

#[async_trait]
impl MediaSniffer for StubMediaSniffer {
    async fn start_session(&self, _target_url: &str) -> Result<()> {
        Err(CoreError::NotImplemented("MediaSniffer::start_session (Phase 6)").into())
    }

    async fn stop_session(&self) -> Result<()> {
        Err(CoreError::NotImplemented("MediaSniffer::stop_session (Phase 6)").into())
    }

    async fn list_detected(&self) -> Result<Vec<DetectedMedia>> {
        Err(CoreError::NotImplemented("MediaSniffer::list_detected (Phase 6)").into())
    }

    fn subscribe_detected(&self) -> Receiver<DetectedMedia> {
        let (_tx, rx) = async_channel::bounded(1);
        rx
    }
}
