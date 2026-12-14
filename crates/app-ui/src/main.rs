mod bridge;
mod browser_host;
mod browser_store;
mod cli;
mod doctor;
mod ipc;
mod player_store;
mod state;
mod theme;
mod thumbnails;
mod ui;
mod updater;

use std::sync::Arc;

use anyhow::Result;
use async_trait::async_trait;
use core_downloader::{DownloadManager, DownloadService, RefreshedStreams, StreamUrlRefresher};
use core_router::classify_input;
use core_sniffer::{MediaSniffer, StubMediaSniffer};
use core_storage::{SqliteStorage, StorageService};
use core_types::{DownloadStatus, DownloadTask, RouteAction};
use core_youtube::{RustyPipeService, YouTubeService};
use gpui::{
    App, Bounds, Focusable, Global, KeyBinding, TitlebarOptions, WindowBounds, WindowOptions,
    prelude::*, px, size,
};
use gpui_platform::application;

use crate::bridge::TokioBridge;
use crate::player_store::PlayerGlobal;
use crate::state::{DownloadGlobal, InitialHydration, StorageGlobal, YouTubeGlobal};
use crate::theme::{Theme, ThemeMode};
use crate::ui::shell::{
    AppShell, CloseInspector, OpenDownloads, PlayerSeekBack, PlayerSeekFwd, PlayerToggleMute,
    PlayerTogglePlayPause, PlayerToggleTheater, ToggleSidebar,
};

/// Refreshes expired YouTube stream URLs (HTTP 403/410) automatically via RustyPipe.
pub(crate) struct YouTubeUrlRefresher {
    pub(crate) youtube: Arc<RustyPipeService>,
}

#[async_trait]
impl StreamUrlRefresher for YouTubeUrlRefresher {
    async fn refresh_stream_urls(&self, task: &DownloadTask) -> Result<RefreshedStreams> {
        let formats = match classify_input(&task.source_url) {
            RouteAction::OpenYouTubeVideo(video_id) => {
                self.youtube
                    .extract_stream_formats_for_recovery(&video_id)
                    .await?
            }
            RouteAction::OpenInBrowserSniffer(url) => {
                self.youtube.extract_universal_url(&url).await?.formats
            }
            _ => return Ok(RefreshedStreams::default()),
        };
        let target_label = task.format_label.to_ascii_lowercase();

        // Match audio-only or video format by label/resolution.
        let picked = if task.is_audio_only {
            formats
                .iter()
                .find(|f| f.is_audio_only && target_label.contains(&f.label.to_ascii_lowercase()))
                .or_else(|| formats.iter().find(|f| f.is_audio_only))
        } else {
            formats
                .iter()
                .find(|f| !f.is_audio_only && target_label.contains(&f.label.to_ascii_lowercase()))
                .or_else(|| formats.iter().find(|f| !f.is_audio_only))
        };

        if let Some(fmt) = picked {
            Ok(RefreshedStreams {
                video_url: fmt.video_url.clone(),
                audio_url: fmt.audio_url.clone(),
                headers: fmt.headers.clone(),
            })
        } else {
            Ok(RefreshedStreams::default())
        }
    }
}

/// Global service registry holding trait-object backends (SQLite + RustyPipe + DownloadManager).
#[allow(dead_code)]
pub struct AppServices {
    pub storage: Arc<dyn StorageService>,
    pub youtube: Arc<dyn YouTubeService>,
    pub downloader: Arc<dyn DownloadService>,
    pub sniffer: Arc<dyn MediaSniffer>,
}

impl Global for AppServices {}

impl AppServices {
    fn init(
        storage: Arc<SqliteStorage>,
        youtube: Arc<RustyPipeService>,
        downloader: Arc<DownloadManager>,
        cx: &mut App,
    ) {
        cx.set_global(Self {
            storage,
            youtube,
            downloader,
            sniffer: Arc::new(StubMediaSniffer),
        });
    }
}

fn main() {
    updater::cleanup_old_binary();
    if let Some(exit_code) = cli::try_run_from_args() {
        std::process::exit(exit_code);
    }

    application().run(|cx: &mut App| {
        // 1. Initialize multi-threaded Tokio runtime bridge.
        TokioBridge::init(cx);

        // 2. Open SQLite database, normalize interrupted downloads, and initialize live services.
        let (storage, youtube, downloader, hydration, ipc_rx) =
            TokioBridge::global(cx).block_on(async {
            let storage = Arc::new(
                SqliteStorage::open_default()
                    .await
                    .expect("failed to initialize MediaHub SQLite storage"),
            );
            let settings = storage.load_settings().await.unwrap_or_default();
            let mut downloads = storage.list_downloads().await.unwrap_or_default();

            // Normalize any tasks interrupted mid-transfer during a prior exit to Paused.
            for task in &mut downloads {
                if matches!(
                    task.status,
                    DownloadStatus::Downloading | DownloadStatus::Muxing
                ) {
                    task.status = DownloadStatus::Paused;
                    task.speed_bytes_per_sec = 0;
                    task.active_threads = 0;
                    let _ = storage.upsert_download(task).await;
                }
            }

            let subscriptions = storage.list_subscriptions().await.unwrap_or_default();
            let watch_later = storage.list_watch_later().await.unwrap_or_default();

            let rp_cache_dir = storage.rustypipe_cache_dir();
            let youtube = Arc::new(
                RustyPipeService::new(rp_cache_dir.clone())
                    .expect("failed to initialize RustyPipeService"),
            );
            youtube.set_ytdlp_fallback_enabled(settings.enable_ytdlp_fallback);

            let downloader = Arc::new(DownloadManager::new(
                settings.max_concurrent_downloads,
                settings.max_threads_per_download,
                settings.auto_mux_ffmpeg,
            ));
            downloader.set_url_refresher(Arc::new(YouTubeUrlRefresher {
                youtube: youtube.clone(),
            }));
            downloader.register_existing(downloads.clone()).await;
            let ipc_rx = ipc::start_ipc_server().await.ok();

            (
                storage,
                youtube,
                downloader,
                InitialHydration {
                    settings,
                    downloads,
                    subscriptions,
                    watch_later,
                },
                ipc_rx,
            )
        });

        eprintln!("[MediaHub] SQLite database ready at: {}", storage.db_path());
        eprintln!(
            "[MediaHub] RustyPipe engine ready (cache: {}, botguard: {})",
            storage.rustypipe_cache_dir().display(),
            youtube.botguard_enabled()
        );
        eprintln!(
            "[MediaHub] DownloadManager ready (max_concurrent: {}, max_threads: {}, auto_mux: {})",
            hydration.settings.max_concurrent_downloads,
            hydration.settings.max_threads_per_download,
            hydration.settings.auto_mux_ffmpeg
        );

        // 3. Register globals and apply persisted Theme mode automatically.
        let initial_mode = if hydration.settings.dark_mode {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        StorageGlobal::init(storage.clone(), cx);
        YouTubeGlobal::init(youtube.clone(), cx);
        DownloadGlobal::init(downloader.clone(), cx);
        PlayerGlobal::init(Arc::new(core_player::PlayerEngine::new()), cx);
        AppServices::init(storage, youtube, downloader, cx);
        Theme::init(cx);
        Theme::set_mode(initial_mode, cx);

        // 4. Register cross-platform global keyboard shortcuts.
        cx.bind_keys([
            KeyBinding::new("escape", CloseInspector, None),
            KeyBinding::new("ctrl-b", ToggleSidebar, None),
            KeyBinding::new("cmd-b", ToggleSidebar, None),
            KeyBinding::new("ctrl-d", OpenDownloads, None),
            KeyBinding::new("cmd-d", OpenDownloads, None),
            KeyBinding::new("space", PlayerTogglePlayPause, None),
            KeyBinding::new("left", PlayerSeekBack, None),
            KeyBinding::new("right", PlayerSeekFwd, None),
            KeyBinding::new("m", PlayerToggleMute, None),
            KeyBinding::new("t", PlayerToggleTheater, None),
        ]);

        let bounds = Bounds::centered(None, size(px(1280.0), px(820.0)), cx);

        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("MediaHub".into()),
                    appears_transparent: true,
                    traffic_light_position: None,
                }),
                is_minimizable: true,
                is_resizable: true,
                is_movable: true,
                ..Default::default()
            },
            |window, cx| {
                let shell = cx.new(|cx| AppShell::new(hydration, ipc_rx, cx));
                window.focus(&shell.read(cx).focus_handle(cx), cx);
                shell
            },
        )
        .detach_and_log_err(cx);

        cx.activate(true);
    });
}
