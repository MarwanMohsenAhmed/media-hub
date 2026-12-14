//! MediaHub downloader engine: normal-user quality presets and
//! yt-dlp/ffmpeg orchestration.
//!
//! Standalone by design: this crate must never depend on any other
//! workspace crate. Tool binary paths arrive via
//! [`types::DownloaderConfig`]; only apps may compose engines.

pub mod probe;
pub mod runner;
pub mod types;

/// Cancellation handle for running jobs, re-exported so callers do
/// not need their own `tokio-util` dependency to cancel downloads.
pub use tokio_util::sync::CancellationToken;
