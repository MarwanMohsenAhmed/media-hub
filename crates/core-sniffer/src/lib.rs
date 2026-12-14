//! Universal browser network media sniffer & filtering engine (Phase 6).

pub mod engine;
pub mod js_hook;

use anyhow::Result;
use async_channel::Receiver;
use async_trait::async_trait;
use core_types::{CoreError, DetectedMedia};

pub use engine::{
    SnifferEngine, SnifferIpcMessage, SnifferUpdate, classify_and_build_media,
    is_internal_browser_url,
};
pub use js_hook::SNIFFER_INIT_SCRIPT;

/// Async contract for intercepting HLS, DASH, MP4, and Audio media streams from browser traffic.
#[async_trait]
pub trait MediaSniffer: Send + Sync {
    async fn start_session(&self, target_url: &str) -> Result<()>;
    async fn stop_session(&self) -> Result<()>;
    async fn list_detected(&self) -> Result<Vec<DetectedMedia>>;
    fn subscribe_detected(&self) -> Receiver<DetectedMedia>;
}

/// Phase 1 placeholder implementation (kept for compatibility).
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
