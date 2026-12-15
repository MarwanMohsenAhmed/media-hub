#![allow(dead_code)] // Foundation: full surface consumed by later UI tasks.
//! Composition of the standalone engines into one GPUI global.
//! Construction wires engine inputs together (tool paths into the
//! downloader, saved settings into locale and limits); no engine
//! logic is duplicated here.

use anyhow::Result;
use gpui::{App, Global};
use mh_downloader::DownloadEngine;
use mh_downloader::types::DownloaderConfig;
use mh_storage::{StorageEngine, default_data_dir};
use mh_thumbnails::ThumbnailEngine;
use mh_tools::{ToolInfo, ToolManager};

use crate::state::StartupBundle;
use mh_youtube::{YouTubeConfig, YouTubeEngine};

/// Every engine the desktop app uses, cheap to clone: each engine
/// shares its state internally.
#[derive(Clone)]
pub struct Engines {
    pub tools: ToolManager,
    pub storage: StorageEngine,
    pub youtube: YouTubeEngine,
    pub downloader: DownloadEngine,
    pub thumbnails: ThumbnailEngine,
}

impl Global for Engines {}

impl Engines {
    pub fn global(cx: &App) -> &Self {
        cx.global::<Self>()
    }

    /// Build all engines. Runs on the Tokio bridge during
    /// bootstrap, never on the UI thread: opening storage and
    /// inspecting tools touch disk and spawn version probes.
    pub async fn build() -> Result<(Self, StartupBundle)> {
        let tools = ToolManager::new_default();
        let storage = StorageEngine::open_default().await?;
        // Hydrate everything concurrently: settings, history,
        // subscriptions, downloads, and toolchain state.
        let (settings, history, subscriptions, downloads, snapshot) = tokio::join!(
            storage.load_settings(),
            storage.list_history(200),
            storage.list_subscriptions(),
            storage.list_downloads(),
            tools.inspect_all(),
        );
        let settings = settings?;
        let bundle = StartupBundle {
            settings: settings.clone(),
            history: history?,
            subscriptions: subscriptions?,
            downloads: downloads?,
            toolchain: snapshot.clone(),
        };
        let ready_path = |info: &Option<ToolInfo>| {
            info.as_ref()
                .filter(|info| info.is_ready())
                .and_then(|info| info.path.clone())
        };
        let data_dir = default_data_dir();
        let youtube = YouTubeEngine::new(YouTubeConfig {
            cache_dir: data_dir.join("youtube-cache"),
            country: settings.country_code.clone(),
            language: settings.language_code.clone(),
        })?;
        let downloader = DownloadEngine::new(DownloaderConfig {
            ytdlp_path: ready_path(&snapshot.ytdlp),
            ffmpeg_path: ready_path(&snapshot.ffmpeg),
            deno_path: ready_path(&snapshot.deno),
            default_output_dir: settings.download_dir.clone(),
            max_concurrent: usize::from(settings.max_concurrent_downloads),
            ..DownloaderConfig::default()
        });
        let thumbnails = ThumbnailEngine::new(data_dir.join("thumbnails"))?;
        Ok((
            Self {
                tools,
                storage,
                youtube,
                downloader,
                thumbnails,
            },
            bundle,
        ))
    }
}
