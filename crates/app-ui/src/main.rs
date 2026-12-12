mod bridge;
mod state;
mod theme;
mod thumbnails;
mod ui;

use std::sync::Arc;

use core_downloader::{DownloadService, StubDownloadService};
use core_sniffer::{MediaSniffer, StubMediaSniffer};
use core_storage::{SqliteStorage, StorageService};
use core_youtube::{RustyPipeService, YouTubeService};
use gpui::{
    App, Bounds, Focusable, Global, KeyBinding, TitlebarOptions, WindowBounds, WindowOptions,
    prelude::*, px, size,
};
use gpui_platform::application;

use crate::bridge::TokioBridge;
use crate::state::{InitialHydration, StorageGlobal, YouTubeGlobal};
use crate::theme::{Theme, ThemeMode};
use crate::ui::shell::{AppShell, CloseInspector, OpenDownloads, ToggleSidebar};

/// Global service registry holding trait-object backends (SQLite Phase 2 + RustyPipe Phase 3).
#[allow(dead_code)]
pub struct AppServices {
    pub storage: Arc<dyn StorageService>,
    pub youtube: Arc<dyn YouTubeService>,
    pub downloader: Arc<dyn DownloadService>,
    pub sniffer: Arc<dyn MediaSniffer>,
}

impl Global for AppServices {}

impl AppServices {
    fn init(storage: Arc<SqliteStorage>, youtube: Arc<RustyPipeService>, cx: &mut App) {
        cx.set_global(Self {
            storage,
            youtube,
            downloader: Arc::new(StubDownloadService),
            sniffer: Arc::new(StubMediaSniffer),
        });
    }
}

fn main() {
    application().run(|cx: &mut App| {
        // 1. Initialize multi-threaded Tokio runtime bridge.
        TokioBridge::init(cx);

        // 2. Open SQLite database & hydrate persisted state on boot via TokioBridge.
        let (storage, hydration) = TokioBridge::global(cx).block_on(async {
            let storage = Arc::new(
                SqliteStorage::open_default()
                    .await
                    .expect("failed to initialize MediaHub SQLite storage"),
            );
            let settings = storage.load_settings().await.unwrap_or_default();
            let downloads = storage.list_downloads().await.unwrap_or_default();
            let subscriptions = storage.list_subscriptions().await.unwrap_or_default();
            let watch_later = storage.list_watch_later().await.unwrap_or_default();
            (
                storage,
                InitialHydration {
                    settings,
                    downloads,
                    subscriptions,
                    watch_later,
                },
            )
        });

        eprintln!("[MediaHub] SQLite database ready at: {}", storage.db_path());

        // 3. Initialize live RustyPipeService with persistent cache directory.
        let rp_cache_dir = storage.rustypipe_cache_dir();
        let youtube = Arc::new(
            RustyPipeService::new(rp_cache_dir.clone())
                .expect("failed to initialize RustyPipeService"),
        );
        eprintln!(
            "[MediaHub] RustyPipe engine ready (cache: {}, botguard: {})",
            rp_cache_dir.display(),
            youtube.botguard_enabled()
        );

        // 4. Register globals and apply persisted Theme mode automatically.
        let initial_mode = if hydration.settings.dark_mode {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        StorageGlobal::init(storage.clone(), cx);
        YouTubeGlobal::init(youtube.clone(), cx);
        AppServices::init(storage, youtube, cx);
        Theme::init(cx);
        Theme::set_mode(initial_mode, cx);

        // 5. Register cross-platform global keyboard shortcuts.
        cx.bind_keys([
            KeyBinding::new("escape", CloseInspector, None),
            KeyBinding::new("ctrl-b", ToggleSidebar, None),
            KeyBinding::new("cmd-b", ToggleSidebar, None),
            KeyBinding::new("ctrl-d", OpenDownloads, None),
            KeyBinding::new("cmd-d", OpenDownloads, None),
        ]);

        let bounds = Bounds::centered(None, size(px(1280.0), px(820.0)), cx);

        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("MediaHub Desktop".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            |window, cx| {
                let shell = cx.new(|cx| AppShell::new(hydration, cx));
                window.focus(&shell.read(cx).focus_handle(cx), cx);
                shell
            },
        )
        .detach_and_log_err(cx);

        cx.activate(true);
    });
}
