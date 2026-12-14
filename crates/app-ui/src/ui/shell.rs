//! Single-Window 5-Zone MediaHub Desktop App Shell (Phase 2 — SQLite-Backed).
//!
//! Layout hierarchy:
//! - Zone 1: Top Smart Omni-Bar (~52px)
//! - Middle Row (`flex_row`, `flex_1`):
//!   - Zone 2: Collapsible Primary Navigation Sidebar (220px / 64px)
//!   - Zone 3: Main Stage (`flex_1`, `min_w_0`)
//!   - Zone 4: Docked Contextual Inspector Drawer (`340px`, flex sibling — NEVER an overlay)
//! - Zone 5: Persistent Bottom Bar (32px Status Bar / 68px Mini-Player)

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use core_downloader::FfmpegStatus;
use core_router::{classify_input, detect_platform};
use core_storage::StorageService;
use core_types::{
    AppRoute, AppSettings, DetectedMedia, DetectedMediaType, DoctorFixAction, DoctorReport,
    DoctorSeverity, DownloadStatus, FeedCategory, HistoryEntry, InspectorMode, ManagedToolId,
    MediaPlatform, RouteAction, SearchFilter, StreamFormat, SubscriptionItem, ToolProgressEvent,
    ToolUpdateStage, VideoItem, managed_bin_dir,
};
use core_youtube::{EngineStatus, YouTubeService};
use gpui::{
    App, Context, Entity, FocusHandle, Focusable, MouseButton, MouseMoveEvent, ScrollHandle,
    UniformListScrollHandle, Window, actions, div, point, prelude::*, px,
};
use uuid::Uuid;

use crate::bridge::TokioBridge;
use crate::browser_host::{self, BrowserBackend, BrowserIpcEvent, ViewportRect};
use crate::browser_store::{BrowserStore, BrowserStoreEntity};
use crate::ipc::{IpcCommand, IpcRequest, IpcResponse};
use crate::player_store::{PlayerStore, PlayerStoreEntity};
use crate::state::{
    DownloadFilter, DownloadGlobal, DownloadStore, DownloadStoreEntity, FeedStore, FeedStoreEntity,
    InitialHydration, LibraryFilter, LibrarySort, LibraryStore, LibraryStoreEntity,
    LibraryViewMode, LoadState, NavStore, NavStoreEntity, SettingsStore, SettingsStoreEntity,
    StorageGlobal, ToastKind, ViewMode, YouTubeGlobal, mock_detected_media,
};
use crate::theme::{RADIUS_SM, TEXT_SM, Theme, ThemeMode};
use crate::thumbnails::{ThumbnailCache, ThumbnailCacheEntity};
use crate::ui::components::scrollbar::ScrollbarDrag;
use crate::ui::text_input::{TextInput, TextInputEvent};
use crate::updater::{self, AppUpdateState};

actions!(
    media_hub,
    [
        CloseInspector,
        ToggleSidebar,
        OpenDownloads,
        PlayerTogglePlayPause,
        PlayerSeekBack,
        PlayerSeekFwd,
        PlayerToggleMute,
        PlayerToggleTheater
    ]
);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FormatTab {
    Video,
    Audio,
}

/// Root GPUI view implementing the 5-Zone App Shell with SQLite persistence.
pub struct AppShell {
    focus_handle: FocusHandle,
    pub nav: NavStoreEntity,
    pub settings: SettingsStoreEntity,
    pub downloads: DownloadStoreEntity,
    pub library: LibraryStoreEntity,
    pub feed: FeedStoreEntity,
    pub thumbs: ThumbnailCacheEntity,
    pub player: PlayerStoreEntity,
    pub browser: BrowserStoreEntity,
    pub browser_host: Rc<RefCell<Box<dyn BrowserBackend>>>,
    pub browser_viewport_bounds: Rc<Cell<Option<ViewportRect>>>,
    pub(crate) omni_input: Entity<TextInput>,
    pub(crate) browser_addr_input: Entity<TextInput>,
    pub(crate) picker_title_input: Entity<TextInput>,
    pub download_dir_input: Entity<TextInput>,
    pub(crate) detected_media: Vec<DetectedMedia>,
    pub(crate) format_tab: FormatTab,
    pub(crate) selected_format_id: String,
    pub download_filter: DownloadFilter,
    pub library_filter: LibraryFilter,
    pub library_sort: LibrarySort,
    pub library_view_mode: LibraryViewMode,
    pub downloads_view_mode: ViewMode,
    pub home_view_mode: ViewMode,
    pub search_view_mode: ViewMode,
    pub channel_view_mode: ViewMode,
    pub playlist_view_mode: ViewMode,
    pub watch_later_view_mode: ViewMode,
    pub subscriptions_view_mode: ViewMode,
    pub library_disk_cache: HashMap<Uuid, (bool, u64)>,
    last_db_flush: HashMap<Uuid, Instant>,
    pub engine_status: EngineStatus,
    pub ffmpeg_status: FfmpegStatus,
    pub tool_progress: HashMap<ManagedToolId, ToolProgressEvent>,
    pub latest_tool_versions: HashMap<ManagedToolId, String>,
    pub checking_tool_updates: bool,
    pub batch_updating_tools: bool,
    pub doctor_report: Option<DoctorReport>,
    pub doctor_running: bool,
    pub app_update: AppUpdateState,
    pub onboarding_step: Option<u8>,
    pub main_stage_scroll: ScrollHandle,
    pub inspector_scroll: ScrollHandle,
    pub home_scroll: UniformListScrollHandle,
    pub search_scroll: UniformListScrollHandle,
    pub channel_scroll: UniformListScrollHandle,
    pub playlist_scroll: UniformListScrollHandle,
    pub scrollbar_drag: Option<ScrollbarDrag>,
}

impl Focusable for AppShell {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl AppShell {
    pub fn new(
        hydration: InitialHydration,
        ipc_rx: Option<async_channel::Receiver<IpcRequest>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial_dark = hydration.settings.dark_mode;
        let initial_dl_dir = hydration.settings.download_dir.clone();
        let initial_onboarding_step = if !hydration.settings.onboarding_completed {
            Some(1)
        } else {
            None
        };

        let nav = cx.new(|_| NavStore::new(initial_dark));
        let settings = cx.new(|_| SettingsStore::new(hydration.settings));
        let downloads = cx.new(|_| DownloadStore::from_persisted(hydration.downloads));
        let library =
            cx.new(|_| LibraryStore::new(hydration.subscriptions, hydration.watch_later));
        let feed = cx.new(|_| FeedStore::new());
        let thumb_dir = StorageGlobal::global(cx).thumbnail_cache_dir();
        let thumbs = cx.new(|_| ThumbnailCache::new(thumb_dir));
        let player = cx.new(PlayerStore::new);
        let browser = cx.new(BrowserStore::new);
        let (browser_ipc_tx, browser_ipc_rx) = async_channel::bounded::<BrowserIpcEvent>(256);
        let browser_host = Rc::new(RefCell::new(browser_host::create_backend(browser_ipc_tx)));
        let browser_viewport_bounds = Rc::new(Cell::new(None));

        let omni_input = cx.new(|cx| {
            TextInput::new(
                "Search YouTube or paste any video / .m3u8 / .mp4 / site URL...",
                "",
                cx,
            )
        });
        let browser_addr_input =
            cx.new(|cx| TextInput::new("Enter URL or search web...", "", cx));
        let picker_title_input = cx.new(|cx| TextInput::new("Output title...", "", cx));
        let download_dir_input =
            cx.new(|cx| TextInput::new("Download folder path...", initial_dl_dir, cx));

        cx.observe(&nav, |_, _, cx| cx.notify()).detach();
        cx.observe(&settings, |_, _, cx| cx.notify()).detach();
        cx.observe(&downloads, |_, _, cx| cx.notify()).detach();
        cx.observe(&library, |_, _, cx| cx.notify()).detach();
        cx.observe(&feed, |_, _, cx| cx.notify()).detach();
        cx.observe(&thumbs, |_, _, cx| cx.notify()).detach();
        cx.observe(&player, |_, _, cx| cx.notify()).detach();
        cx.observe(&browser, |_, _, cx| cx.notify()).detach();

        cx.subscribe(
            &browser_addr_input,
            |this, _input, event: &TextInputEvent, cx| {
                if let TextInputEvent::Submit(raw) = event {
                    this.browser_navigate_active(raw, cx);
                }
            },
        )
        .detach();

        cx.subscribe(
            &omni_input,
            |this, _input, event: &TextInputEvent, cx| {
                if let TextInputEvent::Submit(raw) = event {
                    this.route_raw_input(raw, cx);
                }
            },
        )
        .detach();

        cx.subscribe(
            &download_dir_input,
            |this, _input, event: &TextInputEvent, cx| {
                if let TextInputEvent::Submit(_) = event {
                    this.apply_download_dir_from_input(cx);
                }
            },
        )
        .detach();

        let mut shell = Self {
            focus_handle: cx.focus_handle(),
            nav,
            settings,
            downloads,
            library,
            feed,
            thumbs,
            player,
            browser,
            browser_host,
            browser_viewport_bounds,
            omni_input,
            browser_addr_input,
            picker_title_input,
            download_dir_input,
            detected_media: mock_detected_media(),
            format_tab: FormatTab::Video,
            selected_format_id: String::new(),
            download_filter: DownloadFilter::All,
            library_filter: LibraryFilter::All,
            library_sort: LibrarySort::Newest,
            library_view_mode: LibraryViewMode::Grid,
            downloads_view_mode: ViewMode::List,
            home_view_mode: ViewMode::Grid,
            search_view_mode: ViewMode::List,
            channel_view_mode: ViewMode::Grid,
            playlist_view_mode: ViewMode::List,
            watch_later_view_mode: ViewMode::Grid,
            subscriptions_view_mode: ViewMode::Grid,
            library_disk_cache: HashMap::new(),
            last_db_flush: HashMap::new(),
            engine_status: EngineStatus::default(),
            ffmpeg_status: FfmpegStatus::default(),
            tool_progress: HashMap::new(),
            latest_tool_versions: HashMap::new(),
            checking_tool_updates: false,
            batch_updating_tools: false,
            doctor_report: None,
            doctor_running: false,
            app_update: AppUpdateState::Idle,
            onboarding_step: initial_onboarding_step,
            main_stage_scroll: ScrollHandle::new(),
            inspector_scroll: ScrollHandle::new(),
            home_scroll: UniformListScrollHandle::new(),
            search_scroll: UniformListScrollHandle::new(),
            channel_scroll: UniformListScrollHandle::new(),
            playlist_scroll: UniformListScrollHandle::new(),
            scrollbar_drag: None,
        };
        shell.start_download_event_loop(cx);
        shell.start_browser_ipc_loop(browser_ipc_rx, cx);
        if let Some(rx) = ipc_rx {
            shell.start_ipc_loop(rx, cx);
        }
        shell.refresh_engine_status(cx);
        shell.load_home_feed(FeedCategory::Trending, false, cx);
        shell.run_startup_auto_updates(cx);
        shell
    }

    pub fn complete_onboarding(&mut self, cx: &mut Context<Self>) {
        self.onboarding_step = None;
        self.mutate_and_save_settings(
            |s| s.onboarding_completed = true,
            "Welcome setup complete",
            cx,
        );
    }

    fn start_ipc_loop(
        &mut self,
        rx: async_channel::Receiver<IpcRequest>,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |weak_shell, cx| {
            while let Ok((cmd, reply_tx)) = rx.recv().await {
                let res = weak_shell.update(cx, |shell, cx| {
                    let resp = shell.handle_ipc_command(cmd, cx);
                    let _ = reply_tx.send(resp);
                });
                if res.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn handle_ipc_command(&mut self, cmd: IpcCommand, cx: &mut Context<Self>) -> IpcResponse {
        match cmd {
            IpcCommand::Open { input } => {
                self.omni_input
                    .update(cx, |ti, cx| ti.set_value(input.clone(), cx));
                self.route_raw_input(&input, cx);
                IpcResponse::ok(format!("Opened '{input}'"))
            }
            IpcCommand::Navigate { route } => {
                let target = match route.to_ascii_lowercase().as_str() {
                    "home" => AppRoute::Home,
                    "subscriptions" | "subs" => AppRoute::Subscriptions,
                    "watch-later" | "watchlater" | "later" => AppRoute::WatchLater,
                    "browser" => AppRoute::Browser,
                    "downloads" | "dl" => AppRoute::Downloads,
                    "library" | "lib" => AppRoute::Library,
                    "settings" => AppRoute::Settings,
                    other => {
                        return IpcResponse::err(format!("unknown route '{other}'"));
                    }
                };
                self.nav.update(cx, |nav, cx| nav.navigate(target, cx));
                IpcResponse::ok(format!("Navigated to {route}"))
            }
            IpcCommand::PauseAll => {
                self.pause_all_downloads(cx);
                IpcResponse::ok("Paused all active/queued downloads")
            }
            IpcCommand::ResumeAll => {
                self.resume_all_downloads(cx);
                IpcResponse::ok("Resumed paused/failed downloads")
            }
            IpcCommand::Theme { mode } => match mode.to_ascii_lowercase().as_str() {
                "toggle" => {
                    self.toggle_theme(cx);
                    let current = if matches!(self.nav.read(cx).theme_mode, ThemeMode::Dark) {
                        "dark"
                    } else {
                        "light"
                    };
                    IpcResponse::ok(format!("Theme switched to {current}"))
                }
                "dark" => {
                    if !matches!(self.nav.read(cx).theme_mode, ThemeMode::Dark) {
                        self.toggle_theme(cx);
                    }
                    IpcResponse::ok("Theme set to dark")
                }
                "light" => {
                    if !matches!(self.nav.read(cx).theme_mode, ThemeMode::Light) {
                        self.toggle_theme(cx);
                    }
                    IpcResponse::ok("Theme set to light")
                }
                other => IpcResponse::err(format!("unknown theme mode '{other}'")),
            },
            IpcCommand::Status => {
                let route_title = self.nav.read(cx).route.title().to_string();
                let theme = if matches!(self.nav.read(cx).theme_mode, ThemeMode::Dark) {
                    "dark"
                } else {
                    "light"
                };
                let dl = self.downloads.read(cx);
                let data = serde_json::json!({
                    "route": route_title,
                    "theme": theme,
                    "active_downloads": dl.active_count(),
                    "queued_downloads": dl.queued_count(),
                    "total_downloads": dl.tasks.len(),
                    "speed_bytes_per_sec": dl.aggregate_speed_bytes_per_sec(),
                });
                IpcResponse::with_data("MediaHub GUI is running", data)
            }
            IpcCommand::SyncDownloads => {
                let storage = StorageGlobal::global(cx);
                TokioBridge::spawn_for_entity(
                    cx,
                    async move { storage.list_downloads().await },
                    |shell, res, cx| {
                        if let Ok(db_tasks) = res {
                            shell.downloads.update(cx, |store, cx| {
                                // Keep any actively downloading/muxing in-memory task state,
                                // and merge external CLI additions/completions/removals from SQLite.
                                let active_map: std::collections::HashMap<Uuid, core_types::DownloadTask> = store
                                    .tasks
                                    .iter()
                                    .filter(|t| {
                                        matches!(
                                            t.status,
                                            DownloadStatus::Downloading | DownloadStatus::Muxing
                                        )
                                    })
                                    .map(|t| (t.id, t.clone()))
                                    .collect();
                                store.tasks = db_tasks
                                    .into_iter()
                                    .map(|t| active_map.get(&t.id).cloned().unwrap_or(t))
                                    .collect();
                                cx.notify();
                            });
                            shell.library_disk_cache.clear();
                            cx.notify();
                        }
                    },
                );
                IpcResponse::ok("Synced downloads from SQLite")
            }
        }
    }

    /// Consumes throttled `DownloadProgressEvent`s from `core-downloader` on the GPUI foreground
    /// executor without ever blocking UI frames.
    fn start_download_event_loop(&mut self, cx: &mut Context<Self>) {
        let rx = DownloadGlobal::global(cx).subscribe();
        cx.spawn(async move |weak_shell, cx| {
            while let Ok(ev) = rx.recv().await {
                let updated = weak_shell.update(cx, |shell, cx| {
                    let applied = shell
                        .downloads
                        .update(cx, |store, cx| store.apply_progress_event(&ev, cx));

                    if let Some((task, status_changed)) = applied {
                        let now = Instant::now();
                        let should_flush = status_changed
                            || shell
                                .last_db_flush
                                .get(&task.id)
                                .map(|prev| now.duration_since(*prev) >= Duration::from_secs(2))
                                .unwrap_or(true);

                        if should_flush {
                            shell.last_db_flush.insert(task.id, now);
                            let storage = StorageGlobal::global(cx);
                            let task_for_db = task.clone();
                            TokioBridge::spawn_detached(cx, async move {
                                let _ = storage.upsert_download(&task_for_db).await;
                            });
                        }

                        if status_changed {
                            match &task.status {
                                DownloadStatus::Completed => {
                                    shell.push_auto_toast(
                                        format!("Completed '{}'", task.title),
                                        ToastKind::Success,
                                        cx,
                                    );
                                }
                                DownloadStatus::Failed(reason) => {
                                    shell.push_auto_toast(
                                        format!("Failed '{}': {reason}", task.title),
                                        ToastKind::Warning,
                                        cx,
                                    );
                                }
                                _ => {}
                            }
                        }
                    }
                });
                if updated.is_err() {
                    break;
                }
            }
        })
        .detach();
    }


    pub fn is_tool_busy(&self, tool: ManagedToolId) -> bool {
        self.tool_progress
            .get(&tool)
            .map(ToolProgressEvent::is_active)
            .unwrap_or(false)
    }

    pub fn any_tool_busy(&self) -> bool {
        self.batch_updating_tools
            || self.checking_tool_updates
            || self.tool_progress.values().any(ToolProgressEvent::is_active)
    }

    pub fn check_for_tool_updates(&mut self, cx: &mut Context<Self>) {
        if self.any_tool_busy() {
            return;
        }
        self.checking_tool_updates = true;
        cx.notify();

        let yt = YouTubeGlobal::global(cx);
        TokioBridge::spawn_for_entity(
            cx,
            async move {
                let (mut yt_versions, ffmpeg_ver, engine, ffmpeg) = tokio::join!(
                    core_youtube::check_latest_youtube_tool_versions(),
                    core_downloader::check_latest_ffmpeg_version(),
                    yt.engine_status(),
                    core_downloader::inspect_ffmpeg_status(),
                );
                if let Some(ver) = ffmpeg_ver {
                    yt_versions.insert(ManagedToolId::Ffmpeg, ver);
                }
                (yt_versions, engine, ffmpeg)
            },
            |shell, (versions, engine, ffmpeg), cx| {
                shell.checking_tool_updates = false;
                shell.engine_status = engine;
                shell.ffmpeg_status = ffmpeg;
                shell.latest_tool_versions = versions;

                let updates_count = [
                    (
                        shell.engine_status.ytdlp_version.as_deref(),
                        shell.latest_tool_versions.get(&ManagedToolId::YtDlp).map(String::as_str),
                        shell.engine_status.ytdlp_path.is_some(),
                    ),
                    (
                        shell.ffmpeg_status.version.as_deref(),
                        shell.latest_tool_versions.get(&ManagedToolId::Ffmpeg).map(String::as_str),
                        shell.ffmpeg_status.path.is_some(),
                    ),
                    (
                        shell.engine_status.deno_version.as_deref(),
                        shell.latest_tool_versions.get(&ManagedToolId::Deno).map(String::as_str),
                        shell.engine_status.deno_path.is_some(),
                    ),
                    (
                        shell.engine_status.botguard_version.as_deref(),
                        shell.latest_tool_versions.get(&ManagedToolId::BotGuard).map(String::as_str),
                        shell.engine_status.botguard_path.is_some(),
                    ),
                ]
                .into_iter()
                .filter(|(local, remote, installed)| {
                    *installed
                        && matches!(
                            (local, remote),
                            (Some(l), Some(r)) if !core_youtube::versions_match(l, r) && !r.starts_with(l)
                        )
                })
                .count();

                let msg = if updates_count == 0 {
                    "Checked versions: installed libraries are up to date".to_string()
                } else if updates_count == 1 {
                    "1 library update available".to_string()
                } else {
                    format!("{updates_count} library updates available")
                };
                eprintln!("[MediaHub] {msg} (latest={:?})", shell.latest_tool_versions);
                shell.push_auto_toast(msg, ToastKind::Info, cx);
                cx.notify();
            },
        );
    }

    pub fn outdated_tool_count(&self) -> usize {
        [
            (
                self.engine_status.ytdlp_version.as_deref(),
                self.latest_tool_versions
                    .get(&ManagedToolId::YtDlp)
                    .map(String::as_str),
                self.engine_status.ytdlp_path.is_some(),
            ),
            (
                self.engine_status.deno_version.as_deref(),
                self.latest_tool_versions
                    .get(&ManagedToolId::Deno)
                    .map(String::as_str),
                self.engine_status.deno_path.is_some(),
            ),
            (
                self.engine_status.botguard_version.as_deref(),
                self.latest_tool_versions
                    .get(&ManagedToolId::BotGuard)
                    .map(String::as_str),
                self.engine_status.botguard_path.is_some(),
            ),
        ]
        .into_iter()
        .filter(|(local, remote, installed)| {
            *installed
                && matches!(
                    (local, remote),
                    (Some(l), Some(r)) if !core_youtube::versions_match(l, r) && !r.starts_with(l)
                )
        })
        .count()
    }

    pub fn check_app_update(&mut self, manual: bool, cx: &mut Context<Self>) {
        if matches!(
            self.app_update,
            AppUpdateState::Checking | AppUpdateState::Downloading { .. }
        ) {
            return;
        }
        self.app_update = AppUpdateState::Checking;
        cx.notify();

        TokioBridge::spawn_for_entity(
            cx,
            async move { updater::check_latest_app_release().await },
            move |shell, result, cx| {
                match result {
                    Ok(Some(info)) => {
                        let ver = info.version.clone();
                        shell.app_update = AppUpdateState::Available(info);
                        shell.push_auto_toast(
                            format!("MediaHub v{ver} is available — open Settings to update"),
                            ToastKind::Info,
                            cx,
                        );
                    }
                    Ok(None) => {
                        shell.app_update = AppUpdateState::UpToDate;
                        if manual {
                            shell.push_auto_toast(
                                format!("MediaHub v{} is up to date", updater::CURRENT_APP_VERSION),
                                ToastKind::Success,
                                cx,
                            );
                        }
                    }
                    Err(err) => {
                        shell.app_update = AppUpdateState::Error(err.to_string());
                        if manual {
                            shell.push_auto_toast(
                                format!("App update check failed: {err}"),
                                ToastKind::Warning,
                                cx,
                            );
                        }
                    }
                }
                cx.notify();
            },
        );
    }

    pub fn install_app_update(&mut self, cx: &mut Context<Self>) {
        let info = match &self.app_update {
            AppUpdateState::Available(info) => info.clone(),
            _ => return,
        };
        let (tx, rx) = async_channel::bounded::<(u64, Option<u64>)>(32);
        self.app_update = AppUpdateState::Downloading {
            downloaded_bytes: 0,
            total_bytes: Some(info.size_bytes).filter(|&s| s > 0),
        };
        cx.notify();

        cx.spawn(async move |weak_shell, cx| {
            while let Ok((downloaded, total)) = rx.recv().await {
                let res = weak_shell.update(cx, |shell, cx| {
                    if matches!(shell.app_update, AppUpdateState::Downloading { .. }) {
                        shell.app_update = AppUpdateState::Downloading {
                            downloaded_bytes: downloaded,
                            total_bytes: total,
                        };
                        cx.notify();
                    }
                });
                if res.is_err() {
                    break;
                }
            }
        })
        .detach();

        let ver = info.version.clone();
        TokioBridge::spawn_for_entity(
            cx,
            async move {
                updater::download_and_stage_app_update(&info, move |dl, tot| {
                    let _ = tx.try_send((dl, tot));
                })
                .await
            },
            move |shell, result, cx| {
                match result {
                    Ok(path) => {
                        shell.app_update = AppUpdateState::ReadyToRestart(path);
                        shell.push_auto_toast(
                            format!("MediaHub v{ver} ready — click Restart to apply"),
                            ToastKind::Success,
                            cx,
                        );
                    }
                    Err(err) => {
                        shell.app_update = AppUpdateState::Error(err.to_string());
                        shell.push_auto_toast(
                            format!("App update failed: {err}"),
                            ToastKind::Warning,
                            cx,
                        );
                    }
                }
                cx.notify();
            },
        );
    }

    pub fn restart_after_update(&mut self, cx: &mut Context<Self>) {
        if let AppUpdateState::ReadyToRestart(ref exe_path) = self.app_update {
            let _ = std::process::Command::new(exe_path).spawn();
            cx.quit();
        }
    }

    pub fn run_startup_auto_updates(&mut self, cx: &mut Context<Self>) {
        let settings = self.settings.read(cx).settings.clone();
        if !settings.auto_check_updates {
            return;
        }
        let auto_update_tools = settings.auto_update_tools;
        let yt = YouTubeGlobal::global(cx);

        TokioBridge::spawn_for_entity(
            cx,
            async move {
                tokio::time::sleep(Duration::from_secs(2)).await;
                let (app_res, versions, engine, ffmpeg) = tokio::join!(
                    updater::check_latest_app_release(),
                    core_youtube::check_latest_youtube_tool_versions(),
                    yt.engine_status(),
                    core_downloader::inspect_ffmpeg_status(),
                );
                (app_res, versions, engine, ffmpeg)
            },
            move |shell, (app_res, versions, engine, ffmpeg), cx| {
                shell.engine_status = engine;
                shell.ffmpeg_status = ffmpeg;
                shell.latest_tool_versions = versions;

                if let Ok(Some(info)) = app_res {
                    let ver = info.version.clone();
                    shell.app_update = AppUpdateState::Available(info);
                    shell.push_auto_toast(
                        format!("Update available: MediaHub v{ver} — open Settings"),
                        ToastKind::Info,
                        cx,
                    );
                }

                let outdated = shell.outdated_tool_count();
                if outdated > 0 {
                    if auto_update_tools && !shell.any_tool_busy() {
                        shell.push_auto_toast(
                            format!("Auto-updating {outdated} media engine(s)..."),
                            ToastKind::Info,
                            cx,
                        );
                        shell.install_missing_or_update_all_tools(cx);
                    } else {
                        shell.push_auto_toast(
                            format!("{outdated} engine update(s) available (yt-dlp/Deno/BotGuard)"),
                            ToastKind::Info,
                            cx,
                        );
                    }
                }
                cx.notify();
            },
        );
    }

    pub fn refresh_engine_status(&mut self, cx: &mut Context<Self>) {
        let yt = YouTubeGlobal::global(cx);
        TokioBridge::spawn_for_entity(
            cx,
            async move {
                tokio::join!(
                    yt.engine_status(),
                    core_downloader::inspect_ffmpeg_status(),
                )
            },
            |shell, (engine, ffmpeg), cx| {
                shell.engine_status = engine;
                shell.ffmpeg_status = ffmpeg;
                cx.notify();
            },
        );
    }

    pub fn install_or_update_tool(&mut self, tool: ManagedToolId, cx: &mut Context<Self>) {
        if self.is_tool_busy(tool) || self.batch_updating_tools {
            return;
        }

        self.tool_progress.insert(
            tool,
            ToolProgressEvent {
                tool,
                stage: ToolUpdateStage::CheckingVersion,
            },
        );
        cx.notify();

        let (tx, rx) = async_channel::bounded::<ToolProgressEvent>(32);
        cx.spawn(async move |weak_shell, cx| {
            while let Ok(ev) = rx.recv().await {
                let updated = weak_shell.update(cx, |shell, cx| {
                    shell.tool_progress.insert(ev.tool, ev);
                    cx.notify();
                });
                if updated.is_err() {
                    break;
                }
            }
        })
        .detach();

        let yt = YouTubeGlobal::global(cx);
        TokioBridge::spawn_for_entity(
            cx,
            async move {
                match tool {
                    ManagedToolId::Ffmpeg => {
                        let res = core_downloader::install_or_update_ffmpeg_with_progress(Some(tx)).await;
                        let engine = yt.engine_status().await;
                        res.map(|ffmpeg| (engine, ffmpeg))
                    }
                    other => {
                        let res = yt.install_or_update_tool(other, Some(tx)).await;
                        let ffmpeg = core_downloader::inspect_ffmpeg_status().await;
                        res.map(|engine| (engine, ffmpeg))
                    }
                }
            },
            move |shell, result, cx| {
                match result {
                    Ok((engine, ffmpeg)) => {
                        shell.engine_status = engine;
                        shell.ffmpeg_status = ffmpeg;
                        let is_up_to_date = matches!(
                            shell.tool_progress.get(&tool).map(|e| &e.stage),
                            Some(ToolUpdateStage::UpToDate { .. })
                        );
                        let ver = match tool {
                            ManagedToolId::YtDlp => shell.engine_status.ytdlp_version.clone(),
                            ManagedToolId::Ffmpeg => shell.ffmpeg_status.version.clone(),
                            ManagedToolId::Deno => shell.engine_status.deno_version.clone(),
                            ManagedToolId::BotGuard => shell.engine_status.botguard_version.clone(),
                        }
                        .unwrap_or_else(|| "ready".to_string());

                        let msg = if is_up_to_date {
                            format!("{} is already up to date ({ver})", tool.display_name())
                        } else {
                            format!("{} ready ({ver})", tool.display_name())
                        };
                        eprintln!("[MediaHub] {msg}");
                        shell.push_auto_toast(msg, ToastKind::Success, cx);
                    }
                    Err(err) => {
                        eprintln!(
                            "[MediaHub] Failed to update {}: {err}",
                            tool.display_name()
                        );
                        shell.push_auto_toast(
                            format!("Failed to update {}: {err}", tool.display_name()),
                            ToastKind::Warning,
                            cx,
                        );
                    }
                }
                cx.notify();
            },
        );
    }

    pub fn install_missing_or_update_all_tools(&mut self, cx: &mut Context<Self>) {
        if self.any_tool_busy() {
            return;
        }

        let missing: Vec<ManagedToolId> = [
            (
                ManagedToolId::YtDlp,
                self.engine_status.ytdlp_path.is_some(),
            ),
            (ManagedToolId::Ffmpeg, self.ffmpeg_status.path.is_some()),
            (ManagedToolId::Deno, self.engine_status.deno_path.is_some()),
            (
                ManagedToolId::BotGuard,
                self.engine_status.botguard_path.is_some(),
            ),
        ]
        .into_iter()
        .filter_map(|(id, present)| (!present).then_some(id))
        .collect();

        let targets = if missing.is_empty() {
            ManagedToolId::ALL.to_vec()
        } else {
            missing
        };

        self.batch_updating_tools = true;
        for &tool in &targets {
            self.tool_progress.insert(
                tool,
                ToolProgressEvent {
                    tool,
                    stage: ToolUpdateStage::CheckingVersion,
                },
            );
        }
        cx.notify();

        let (tx, rx) = async_channel::bounded::<ToolProgressEvent>(64);
        cx.spawn(async move |weak_shell, cx| {
            while let Ok(ev) = rx.recv().await {
                let updated = weak_shell.update(cx, |shell, cx| {
                    shell.tool_progress.insert(ev.tool, ev);
                    cx.notify();
                });
                if updated.is_err() {
                    break;
                }
            }
        })
        .detach();

        let yt = YouTubeGlobal::global(cx);
        TokioBridge::spawn_for_entity(
            cx,
            async move {
                let mut errors: Vec<String> = Vec::new();
                for tool in targets {
                    let res = match tool {
                        ManagedToolId::Ffmpeg => {
                            core_downloader::install_or_update_ffmpeg_with_progress(Some(tx.clone()))
                                .await
                                .map(|_| ())
                        }
                        other => yt
                            .install_or_update_tool(other, Some(tx.clone()))
                            .await
                            .map(|_| ()),
                    };
                    if let Err(err) = res {
                        errors.push(format!("{}: {err}", tool.display_name()));
                    }
                }
                let (engine, ffmpeg) = tokio::join!(
                    yt.engine_status(),
                    core_downloader::inspect_ffmpeg_status(),
                );
                (engine, ffmpeg, errors)
            },
            |shell, (engine, ffmpeg, errors), cx| {
                shell.batch_updating_tools = false;
                shell.engine_status = engine;
                shell.ffmpeg_status = ffmpeg;
                if errors.is_empty() {
                    eprintln!("[MediaHub] Batch library update completed: all libraries ready");
                    shell.push_auto_toast(
                        "All runtime libraries are ready".to_string(),
                        ToastKind::Success,
                        cx,
                    );
                } else {
                    eprintln!(
                        "[MediaHub] Batch library update finished with errors: {}",
                        errors.join("; ")
                    );
                    shell.push_auto_toast(
                        format!("Some library updates failed: {}", errors.join("; ")),
                        ToastKind::Warning,
                        cx,
                    );
                }
                cx.notify();
            },
        );
    }

    pub fn settings_snapshot(&self, cx: &App) -> AppSettings {
        self.settings.read(cx).settings.clone()
    }

    // --- Settings Persistence Helpers ---

    pub fn mutate_and_save_settings(
        &mut self,
        mutate: impl FnOnce(&mut AppSettings),
        toast_msg: &'static str,
        cx: &mut Context<Self>,
    ) {
        let mut next = self.settings.read(cx).settings.clone();
        mutate(&mut next);
        let sanitized = next.sanitized();

        self.settings
            .update(cx, |store, cx| store.update_settings(sanitized.clone(), cx));
        DownloadGlobal::global(cx).update_limits(
            sanitized.max_concurrent_downloads,
            sanitized.max_threads_per_download,
            sanitized.auto_mux_ffmpeg,
        );
        YouTubeGlobal::global(cx).set_ytdlp_fallback_enabled(sanitized.enable_ytdlp_fallback);

        let storage = StorageGlobal::global(cx);
        TokioBridge::spawn_for_entity(
            cx,
            async move { storage.save_settings(&sanitized).await },
            move |shell, result, cx| match result {
                Ok(()) => shell.push_auto_toast(toast_msg, ToastKind::Success, cx),
                Err(err) => {
                    shell.push_auto_toast(format!("Save failed: {err}"), ToastKind::Warning, cx)
                }
            },
        );
    }

    pub fn apply_dark_mode(&mut self, dark_mode: bool, cx: &mut Context<Self>) {
        let mode = if dark_mode {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        Theme::set_mode(mode, cx);
        self.nav.update(cx, |nav, cx| {
            nav.theme_mode = mode;
            cx.notify();
        });
        self.mutate_and_save_settings(|s| s.dark_mode = dark_mode, "Settings saved", cx);
    }

    pub(crate) fn toggle_theme(&mut self, cx: &mut Context<Self>) {
        let next_dark = !self.settings.read(cx).settings.dark_mode;
        self.apply_dark_mode(next_dark, cx);
    }

    pub fn apply_download_dir_from_input(&mut self, cx: &mut Context<Self>) {
        let raw = self.download_dir_input.read(cx).value().trim().to_string();
        if raw.is_empty() {
            self.push_auto_toast("Download path cannot be empty", ToastKind::Warning, cx);
            return;
        }
        let path = PathBuf::from(&raw);
        if let Err(err) = std::fs::create_dir_all(&path) {
            self.push_auto_toast(
                format!("Invalid folder path: {err}"),
                ToastKind::Warning,
                cx,
            );
            return;
        }
        self.mutate_and_save_settings(
            move |s| s.download_dir = raw,
            "Download folder updated & saved",
            cx,
        );
    }

    pub fn reset_settings_to_defaults(&mut self, cx: &mut Context<Self>) {
        let storage = StorageGlobal::global(cx);
        TokioBridge::spawn_for_entity(
            cx,
            async move { storage.reset_settings().await },
            |shell, result, cx| match result {
                Ok(defaults) => {
                    let mode = if defaults.dark_mode {
                        ThemeMode::Dark
                    } else {
                        ThemeMode::Light
                    };
                    Theme::set_mode(mode, cx);
                    shell.nav.update(cx, |nav, cx| {
                        nav.theme_mode = mode;
                        cx.notify();
                    });
                    let dl_dir = defaults.download_dir.clone();
                    shell
                        .download_dir_input
                        .update(cx, |input, cx| input.set_value(dl_dir, cx));
                    DownloadGlobal::global(cx).update_limits(
                        defaults.max_concurrent_downloads,
                        defaults.max_threads_per_download,
                        defaults.auto_mux_ffmpeg,
                    );
                    shell
                        .settings
                        .update(cx, |store, cx| store.update_settings(defaults, cx));
                    shell.push_auto_toast("Settings reset to defaults", ToastKind::Info, cx);
                }
                Err(err) => {
                    shell.push_auto_toast(format!("Reset failed: {err}"), ToastKind::Warning, cx)
                }
            },
        );
    }

    // --- Live Downloads / Library / History Persistence Helpers (Phase 4) ---

    pub(crate) fn enqueue_detected_media(&mut self, media: &DetectedMedia, cx: &mut Context<Self>) {
        let ext = match media.media_type {
            DetectedMediaType::Hls | DetectedMediaType::Mp4 | DetectedMediaType::Dash => "mp4",
            DetectedMediaType::Audio => "m4a",
        };
        let is_audio = matches!(media.media_type, DetectedMediaType::Audio);
        let format_label = format!(
            "{} · {}",
            media.media_type.badge(),
            media.quality_hint.as_deref().unwrap_or("Auto")
        );
        self.enqueue_live_download(
            media.title_hint.clone(),
            "",
            media.url.clone(),
            format_label,
            media.quality_hint.as_deref().unwrap_or("best"),
            ext,
            media.size_bytes,
            if is_audio { None } else { Some(media.url.clone()) },
            if is_audio { Some(media.url.clone()) } else { None },
            media.headers.clone(),
            media.cookies.clone(),
            None,
            is_audio,
            false,
            Some(media.media_type),
            cx,
        );
    }

    pub(crate) fn play_detected_media(&mut self, media: &DetectedMedia, cx: &mut Context<Self>) {
        self.player.update(cx, |p, cx| p.play_detected_media(media, cx));
        self.nav.update(cx, |nav, cx| {
            nav.navigate(AppRoute::Watch("direct-media".to_string()), cx);
        });
    }

    fn start_browser_ipc_loop(
        &mut self,
        rx: async_channel::Receiver<BrowserIpcEvent>,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |weak_shell, cx| {
            while let Ok(ev) = rx.recv().await {
                let res = weak_shell.update(cx, |shell, cx| {
                    let is_media = shell.browser.update(cx, |b, cx| {
                        b.ingest_ipc(&ev.tab_id, &ev.payload, cx)
                    });
                    if !is_media {
                        let active_url = {
                            let b = shell.browser.read(cx);
                            if b.active_tab_id == ev.tab_id {
                                b.active_tab().map(|t| t.url.clone())
                            } else {
                                None
                            }
                        };
                        if let Some(u) = active_url {
                            let shown = if u == "about:blank" { String::new() } else { u };
                            if shell.browser_addr_input.read(cx).value() != shown {
                                shell.browser_addr_input.update(cx, |inp, cx| inp.set_value(shown, cx));
                            }
                        }
                    }
                });
                if res.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    pub(crate) fn browser_open_url(&mut self, url: &str, new_tab: bool, cx: &mut Context<Self>) {
        let tab_id = if new_tab {
            self.browser
                .update(cx, |b, cx| b.new_tab(Some(url.to_string()), cx))
        } else {
            let norm = self
                .browser
                .update(cx, |b, cx| b.navigate_active(url, cx));
            let active_id = self.browser.read(cx).active_tab_id.clone();
            if let Ok(mut host) = self.browser_host.try_borrow_mut() {
                host.navigate(&active_id, &norm);
            }
            active_id
        };
        let active_url = self
            .browser
            .read(cx)
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| t.url.clone())
            .unwrap_or_default();
        let shown = if active_url == "about:blank" {
            String::new()
        } else {
            active_url
        };
        self.browser_addr_input
            .update(cx, |inp, cx| inp.set_value(shown, cx));
    }

    pub(crate) fn browser_navigate_active(&mut self, raw: &str, cx: &mut Context<Self>) {
        let norm = self.browser.update(cx, |b, cx| b.navigate_active(raw, cx));
        let active_id = self.browser.read(cx).active_tab_id.clone();
        if let Ok(mut host) = self.browser_host.try_borrow_mut() {
            host.navigate(&active_id, &norm);
        }
        let shown = if norm == "about:blank" {
            String::new()
        } else {
            norm
        };
        self.browser_addr_input
            .update(cx, |inp, cx| inp.set_value(shown, cx));
    }

    pub(crate) fn browser_select_tab(&mut self, tab_id: &str, cx: &mut Context<Self>) {
        self.browser.update(cx, |b, cx| b.select_tab(tab_id, cx));
        let active_url = self
            .browser
            .read(cx)
            .active_tab()
            .map(|t| t.url.clone())
            .unwrap_or_default();
        let shown = if active_url == "about:blank" {
            String::new()
        } else {
            active_url
        };
        self.browser_addr_input
            .update(cx, |inp, cx| inp.set_value(shown, cx));
    }

    pub(crate) fn browser_close_tab(&mut self, tab_id: &str, cx: &mut Context<Self>) {
        if let Some(closed_id) = self.browser.update(cx, |b, cx| b.close_tab(tab_id, cx)) {
            if let Ok(mut host) = self.browser_host.try_borrow_mut() {
                host.close_tab(&closed_id);
            }
        }
        let active_url = self
            .browser
            .read(cx)
            .active_tab()
            .map(|t| t.url.clone())
            .unwrap_or_default();
        let shown = if active_url == "about:blank" {
            String::new()
        } else {
            active_url
        };
        self.browser_addr_input
            .update(cx, |inp, cx| inp.set_value(shown, cx));
    }

    pub(crate) fn browser_go_back(&mut self, cx: &mut Context<Self>) {
        let active_id = self.browser.read(cx).active_tab_id.clone();
        if let Ok(mut host) = self.browser_host.try_borrow_mut() {
            host.go_back(&active_id);
        }
    }

    pub(crate) fn browser_go_forward(&mut self, cx: &mut Context<Self>) {
        let active_id = self.browser.read(cx).active_tab_id.clone();
        if let Ok(mut host) = self.browser_host.try_borrow_mut() {
            host.go_forward(&active_id);
        }
    }

    pub(crate) fn browser_reload(&mut self, cx: &mut Context<Self>) {
        let (active_id, active_url) = {
            let b = self.browser.read(cx);
            (
                b.active_tab_id.clone(),
                b.active_tab().map(|t| t.url.clone()),
            )
        };
        if let Ok(mut host) = self.browser_host.try_borrow_mut() {
            host.reload(&active_id, active_url.as_deref());
        }
    }

    pub(crate) fn extract_universal_url_into_picker(
        &mut self,
        url: String,
        cx: &mut Context<Self>,
    ) {
        let platform = detect_platform(&url);
        let synthetic = VideoItem {
            id: url.clone(),
            title: format!("Extracting {} stream…", platform.label()),
            channel_name: platform.label().to_string(),
            channel_id: String::new(),
            thumbnail_url: String::new(),
            duration_secs: 0,
            views_text: "Universal Extractor".to_string(),
            published_text: String::new(),
            source_url: url.clone(),
            platform,
        };
        self.feed.update(cx, |feed, cx| {
            feed.picker_video_id = Some(url.clone());
            feed.picker_state = LoadState::Loading;
            feed.picker_details = None;
            cx.notify();
        });
        self.picker_title_input
            .update(cx, |inp, cx| inp.set_value(synthetic.title.clone(), cx));
        self.nav.update(cx, |nav, cx| {
            nav.set_inspector(InspectorMode::FormatPicker(synthetic), cx);
        });

        let yt = YouTubeGlobal::global(cx);
        let key = url.clone();
        eprintln!("[MediaHub] Extracting universal URL via yt-dlp: {url}");
        TokioBridge::spawn_for_entity(
            cx,
            async move { yt.extract_universal_url(&url).await },
            move |shell, result, cx| {
                let mut picked_title = None;
                let mut picked_fmt_id = None;
                shell.feed.update(cx, |feed, cx| {
                    if feed.picker_video_id.as_deref() != Some(key.as_str()) {
                        return;
                    }
                    match result {
                        Ok(details) => {
                            eprintln!(
                                "[MediaHub] Universal extraction ready for {key}: {} formats",
                                details.formats.len()
                            );
                            picked_title = Some(details.item.title.clone());
                            let pref_q = &shell.settings.read(cx).settings.default_video_quality;
                            picked_fmt_id = pick_preferred_format(&details.formats, pref_q)
                                .map(|f| f.format_id.clone());
                            feed.picker_details = Some(details);
                            feed.picker_state = LoadState::Loaded;
                        }
                        Err(err) => {
                            eprintln!("[MediaHub] Universal extraction failed for {key}: {err}");
                            feed.picker_state = LoadState::Error(err.to_string());
                        }
                    }
                    cx.notify();
                });
                if let Some(title) = picked_title {
                    shell
                        .picker_title_input
                        .update(cx, |inp, cx| inp.set_value(title, cx));
                }
                if let Some(fid) = picked_fmt_id {
                    shell.selected_format_id = fid;
                }
            },
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn enqueue_live_download(
        &mut self,
        title: String,
        channel: &str,
        source_url: String,
        format_label: String,
        quality_token: &str,
        ext: &str,
        total_bytes: Option<u64>,
        video_stream_url: Option<String>,
        audio_stream_url: Option<String>,
        headers: Vec<(String, String)>,
        cookies: Option<String>,
        thumbnail_url: Option<String>,
        is_audio_only: bool,
        needs_muxing: bool,
        media_type: Option<DetectedMediaType>,
        cx: &mut Context<Self>,
    ) {
        let settings = self.settings.read(cx).settings.clone();
        let task = self.downloads.update(cx, |store, cx| {
            store.create_task(
                title.clone(),
                channel,
                source_url,
                format_label.clone(),
                quality_token,
                ext,
                &settings,
                total_bytes,
                video_stream_url,
                audio_stream_url,
                headers,
                cookies,
                thumbnail_url,
                is_audio_only,
                needs_muxing,
                media_type,
                cx,
            )
        });

        let storage = StorageGlobal::global(cx);
        let downloader = DownloadGlobal::global(cx);
        TokioBridge::spawn_for_entity(
            cx,
            async move {
                let enqueued = downloader.enqueue_task(task).await?;
                storage.upsert_download(&enqueued).await?;
                Ok::<(), anyhow::Error>(())
            },
            move |shell, result, cx| match result {
                Ok(()) => shell.push_auto_toast(
                    format!("Started '{title}' ({format_label})"),
                    ToastKind::Success,
                    cx,
                ),
                Err(err) => shell.push_auto_toast(
                    format!("Failed to start download: {err}"),
                    ToastKind::Warning,
                    cx,
                ),
            },
        );
    }

    pub fn queue_all_playlist_videos(&mut self, videos: Vec<VideoItem>, cx: &mut Context<Self>) {
        if videos.is_empty() {
            return;
        }
        let settings = self.settings.read(cx).settings.clone();
        let quality = settings.default_video_quality.clone();
        let count = videos.len();
        self.push_auto_toast(
            format!("Resolving streams for {count} playlist video(s)..."),
            ToastKind::Info,
            cx,
        );
        self.nav.update(cx, |nav, cx| {
            nav.set_inspector(InspectorMode::QuickQueue, cx);
        });

        let yt = YouTubeGlobal::global(cx);
        let storage = StorageGlobal::global(cx);
        let downloader = DownloadGlobal::global(cx);
        let quality_for_task = quality.clone();

        TokioBridge::spawn_for_entity(
            cx,
            async move {
                let mut created = Vec::new();
                for v in videos {
                    let details = match yt.get_video_details(&v.id).await {
                        Ok(d) => d,
                        Err(_) => continue,
                    };
                    let fmt = pick_preferred_format(&details.formats, &quality_for_task);
                    if let Some(f) = fmt {
                        let ext = f.container.to_ascii_lowercase();
                        let out_path = core_downloader::paths::resolve_output_path(
                            &settings,
                            &v.title,
                            &v.channel_name,
                            &f.label,
                            &ext,
                        )
                        .to_string_lossy()
                        .into_owned();
                        let task = core_types::DownloadTask {
                            id: Uuid::new_v4(),
                            title: v.title.clone(),
                            source_url: v.source_url.clone(),
                            output_path: out_path,
                            format_label: format!("{} · {}", f.label, f.container),
                            status: DownloadStatus::Queued,
                            bytes_downloaded: 0,
                            total_bytes: f.filesize_bytes,
                            speed_bytes_per_sec: 0,
                            active_threads: 0,
                            video_stream_url: f.video_url.clone(),
                            audio_stream_url: f.audio_url.clone(),
                            headers: f.headers.clone(),
                            cookies: None,
                            thumbnail_url: Some(v.thumbnail_url.clone()),
                            is_audio_only: f.is_audio_only,
                            needs_muxing: f.needs_muxing,
                            media_type: f.media_type.or(Some(DetectedMediaType::Mp4)),
                        };
                        if let Ok(enqueued) = downloader.enqueue_task(task).await {
                            let _ = storage.upsert_download(&enqueued).await;
                            created.push(enqueued);
                        }
                    }
                }
                created
            },
            move |shell, tasks, cx| {
                let n = tasks.len();
                if n > 0 {
                    shell.downloads.update(cx, |store, cx| {
                        for t in tasks.into_iter().rev() {
                            store.tasks.insert(0, t);
                        }
                        cx.notify();
                    });
                    shell.push_auto_toast(
                        format!("Queued {n} playlist video(s) ({quality})"),
                        ToastKind::Success,
                        cx,
                    );
                } else {
                    shell.push_auto_toast(
                        "Could not resolve downloadable streams for playlist",
                        ToastKind::Warning,
                        cx,
                    );
                }
            },
        );
    }

    pub fn pause_download(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let downloader = DownloadGlobal::global(cx);
        TokioBridge::spawn_detached(cx, async move {
            let _ = downloader.pause(id).await;
        });
    }

    pub fn resume_download(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let downloader = DownloadGlobal::global(cx);
        TokioBridge::spawn_detached(cx, async move {
            let _ = downloader.resume(id).await;
        });
    }

    pub fn pause_all_downloads(&mut self, cx: &mut Context<Self>) {
        let downloader = DownloadGlobal::global(cx);
        TokioBridge::spawn_detached(cx, async move {
            downloader.pause_all().await;
        });
        self.push_auto_toast("Paused active downloads", ToastKind::Info, cx);
    }

    pub fn resume_all_downloads(&mut self, cx: &mut Context<Self>) {
        let downloader = DownloadGlobal::global(cx);
        TokioBridge::spawn_detached(cx, async move {
            downloader.resume_all().await;
        });
        self.push_auto_toast("Resumed paused downloads", ToastKind::Info, cx);
    }

    pub fn delete_persisted_download(&mut self, id: Uuid, cx: &mut Context<Self>) {
        self.downloads.update(cx, |store, cx| store.remove_task(id, cx));
        let storage = StorageGlobal::global(cx);
        let downloader = DownloadGlobal::global(cx);
        TokioBridge::spawn_for_entity(
            cx,
            async move {
                let _ = downloader.cancel(id, true).await;
                storage.delete_download(id).await
            },
            |shell, result, cx| match result {
                Ok(()) => shell.push_auto_toast("Download removed", ToastKind::Info, cx),
                Err(err) => {
                    shell.push_auto_toast(format!("Remove failed: {err}"), ToastKind::Warning, cx)
                }
            },
        );
    }

    pub fn open_local_file(&mut self, path: &str, cx: &mut Context<Self>) {
        if !Path::new(path).exists() {
            self.push_auto_toast("File no longer exists on disk", ToastKind::Warning, cx);
            return;
        }
        if let Err(err) = open::that(path) {
            self.push_auto_toast(format!("Could not open file: {err}"), ToastKind::Warning, cx);
        }
    }

    pub fn reveal_in_folder(&mut self, path: &str, cx: &mut Context<Self>) {
        let target = Path::new(path)
            .parent()
            .filter(|p| p.exists())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from(&self.settings.read(cx).settings.download_dir));
        if let Err(err) = open::that(&target) {
            self.push_auto_toast(
                format!("Could not open folder: {err}"),
                ToastKind::Warning,
                cx,
            );
        }
    }

    pub fn open_downloads_folder(&mut self, cx: &mut Context<Self>) {
        let dir = self.settings.read(cx).settings.download_dir.clone();
        let _ = std::fs::create_dir_all(&dir);
        if let Err(err) = open::that(&dir) {
            self.push_auto_toast(
                format!("Could not open Downloads folder: {err}"),
                ToastKind::Warning,
                cx,
            );
        }
    }

    pub fn clear_completed_downloads(&mut self, cx: &mut Context<Self>) {
        self.downloads
            .update(cx, |store, cx| store.clear_completed(cx));
        let storage = StorageGlobal::global(cx);
        TokioBridge::spawn_for_entity(
            cx,
            async move { storage.clear_completed_downloads().await },
            |shell, result, cx| match result {
                Ok(count) => shell.push_auto_toast(
                    format!("Cleared {count} completed download(s)"),
                    ToastKind::Info,
                    cx,
                ),
                Err(err) => {
                    shell.push_auto_toast(format!("Clear failed: {err}"), ToastKind::Warning, cx)
                }
            },
        );
    }

    pub fn clear_watch_history(&mut self, cx: &mut Context<Self>) {
        let storage = StorageGlobal::global(cx);
        TokioBridge::spawn_for_entity(
            cx,
            async move { storage.clear_history().await },
            |shell, result, cx| match result {
                Ok(count) => shell.push_auto_toast(
                    format!("Cleared {count} watch history item(s)"),
                    ToastKind::Info,
                    cx,
                ),
                Err(err) => {
                    shell.push_auto_toast(format!("Clear failed: {err}"), ToastKind::Warning, cx)
                }
            },
        );
    }

    pub fn toggle_watch_later(&mut self, video: VideoItem, cx: &mut Context<Self>) {
        let already_saved = self.library.read(cx).is_in_watch_later(&video.id);
        let storage = StorageGlobal::global(cx);

        if already_saved {
            let vid_id = video.id.clone();
            self.library
                .update(cx, |lib, cx| lib.remove_watch_later(&vid_id, cx));
            TokioBridge::spawn_for_entity(
                cx,
                async move { storage.remove_watch_later(&vid_id).await },
                |shell, result, cx| match result {
                    Ok(()) => shell.push_auto_toast("Removed from Watch Later", ToastKind::Info, cx),
                    Err(err) => shell.push_auto_toast(
                        format!("Watch Later error: {err}"),
                        ToastKind::Warning,
                        cx,
                    ),
                },
            );
        } else {
            let item = video.clone();
            self.library
                .update(cx, |lib, cx| lib.add_watch_later(video, cx));
            TokioBridge::spawn_for_entity(
                cx,
                async move { storage.add_watch_later(&item).await },
                |shell, result, cx| match result {
                    Ok(()) => shell.push_auto_toast("Saved to Watch Later", ToastKind::Success, cx),
                    Err(err) => shell.push_auto_toast(
                        format!("Watch Later error: {err}"),
                        ToastKind::Warning,
                        cx,
                    ),
                },
            );
        }
    }

    pub fn toggle_channel_subscription(
        &mut self,
        channel_id: String,
        channel_name: String,
        avatar_url: String,
        cx: &mut Context<Self>,
    ) {
        if channel_id.is_empty() {
            return;
        }
        let already = self.library.read(cx).is_subscribed(&channel_id);
        let storage = StorageGlobal::global(cx);

        if already {
            let cid = channel_id.clone();
            let cname = channel_name.clone();
            self.library
                .update(cx, |lib, cx| lib.remove_subscription(&cid, cx));
            TokioBridge::spawn_for_entity(
                cx,
                async move { storage.remove_subscription(&cid).await },
                move |shell, result, cx| match result {
                    Ok(()) => shell.push_auto_toast(
                        format!("Unsubscribed from {cname}"),
                        ToastKind::Info,
                        cx,
                    ),
                    Err(err) => shell.push_auto_toast(
                        format!("Subscription error: {err}"),
                        ToastKind::Warning,
                        cx,
                    ),
                },
            );
        } else {
            let sub = SubscriptionItem {
                channel_id: channel_id.clone(),
                channel_name: channel_name.clone(),
                channel_url: format!("https://www.youtube.com/channel/{channel_id}"),
                avatar_url,
                subscribed_at: now_unix_secs(),
            };
            let cname = sub.channel_name.clone();
            let sub_clone = sub.clone();
            self.library
                .update(cx, |lib, cx| lib.add_subscription(sub, cx));
            TokioBridge::spawn_for_entity(
                cx,
                async move { storage.add_subscription(&sub_clone).await },
                move |shell, result, cx| match result {
                    Ok(()) => shell.push_auto_toast(
                        format!("Subscribed to {cname}"),
                        ToastKind::Success,
                        cx,
                    ),
                    Err(err) => shell.push_auto_toast(
                        format!("Subscription error: {err}"),
                        ToastKind::Warning,
                        cx,
                    ),
                },
            );
        }
    }

    pub(crate) fn toggle_subscription(&mut self, video: &VideoItem, cx: &mut Context<Self>) {
        let already = self.library.read(cx).is_subscribed(&video.channel_id);
        let storage = StorageGlobal::global(cx);

        if already {
            let cid = video.channel_id.clone();
            let cname = video.channel_name.clone();
            self.library
                .update(cx, |lib, cx| lib.remove_subscription(&cid, cx));
            TokioBridge::spawn_for_entity(
                cx,
                async move { storage.remove_subscription(&cid).await },
                move |shell, result, cx| match result {
                    Ok(()) => shell.push_auto_toast(
                        format!("Unsubscribed from {cname}"),
                        ToastKind::Info,
                        cx,
                    ),
                    Err(err) => shell.push_auto_toast(
                        format!("Subscription error: {err}"),
                        ToastKind::Warning,
                        cx,
                    ),
                },
            );
        } else {
            let sub = SubscriptionItem {
                channel_id: video.channel_id.clone(),
                channel_name: video.channel_name.clone(),
                channel_url: format!("https://www.youtube.com/channel/{}", video.channel_id),
                avatar_url: String::new(),
                subscribed_at: now_unix_secs(),
            };
            let cname = sub.channel_name.clone();
            let sub_clone = sub.clone();
            self.library
                .update(cx, |lib, cx| lib.add_subscription(sub, cx));
            TokioBridge::spawn_for_entity(
                cx,
                async move { storage.add_subscription(&sub_clone).await },
                move |shell, result, cx| match result {
                    Ok(()) => shell.push_auto_toast(
                        format!("Subscribed to {cname}"),
                        ToastKind::Success,
                        cx,
                    ),
                    Err(err) => shell.push_auto_toast(
                        format!("Subscription error: {err}"),
                        ToastKind::Warning,
                        cx,
                    ),
                },
            );
        }
    }

    // --- Live YouTube Async Loaders (Phase 3) ---

    pub fn load_home_feed(&mut self, category: FeedCategory, force: bool, cx: &mut Context<Self>) {
        {
            let feed = self.feed.read(cx);
            if !force
                && feed.category == category
                && matches!(feed.home_state, LoadState::Loading | LoadState::Loaded)
            {
                return;
            }
        }

        self.feed.update(cx, |feed, cx| {
            feed.category = category;
            feed.home_state = LoadState::Loading;
            feed.home_next_cursor = None;
            feed.home_loading_more = false;
            if force {
                feed.home_videos.clear();
            }
            cx.notify();
        });

        eprintln!("[MediaHub] Loading Home feed: category={category:?}, force={force}");
        let yt = YouTubeGlobal::global(cx);
        TokioBridge::spawn_for_entity(
            cx,
            async move { yt.fetch_feed_paged(category).await },
            move |shell, result, cx| {
                shell.feed.update(cx, |feed, cx| {
                    if feed.category != category {
                        return;
                    }
                    match result {
                        Ok(paged) => {
                            eprintln!(
                                "[MediaHub] Home feed {category:?} loaded: {} videos (has_more={})",
                                paged.items.len(),
                                paged.next_cursor.is_some()
                            );
                            feed.home_videos = paged.items;
                            feed.home_next_cursor = paged.next_cursor;
                            feed.home_state = LoadState::Loaded;
                        }
                        Err(err) => {
                            eprintln!("[MediaHub] Home feed {category:?} failed: {err}");
                            feed.home_state = LoadState::Error(err.to_string());
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    pub fn load_more_home(&mut self, cx: &mut Context<Self>) {
        let (category, cursor) = {
            let feed = self.feed.read(cx);
            if feed.home_loading_more || !matches!(feed.home_state, LoadState::Loaded) {
                return;
            }
            let Some(cursor) = feed.home_next_cursor.clone() else {
                return;
            };
            (feed.category, cursor)
        };

        self.feed.update(cx, |feed, cx| {
            feed.home_loading_more = true;
            cx.notify();
        });

        let yt = YouTubeGlobal::global(cx);
        TokioBridge::spawn_for_entity(
            cx,
            async move { yt.continue_videos(cursor).await },
            move |shell, result, cx| {
                shell.feed.update(cx, |feed, cx| {
                    if feed.category != category {
                        return;
                    }
                    feed.home_loading_more = false;
                    match result {
                        Ok(paged) => {
                            let existing: std::collections::HashSet<String> =
                                feed.home_videos.iter().map(|v| v.id.clone()).collect();
                            let mut added = 0usize;
                            for v in paged.items {
                                if !existing.contains(&v.id) {
                                    feed.home_videos.push(v);
                                    added += 1;
                                }
                            }
                            feed.home_next_cursor = if added == 0 && paged.next_cursor.is_none() {
                                None
                            } else {
                                paged.next_cursor
                            };
                            eprintln!(
                                "[MediaHub] Home {category:?} loaded +{added} videos (total={}, has_more={})",
                                feed.home_videos.len(),
                                feed.home_next_cursor.is_some()
                            );
                        }
                        Err(err) => {
                            eprintln!("[MediaHub] Home {category:?} load more failed: {err}");
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    pub fn run_search(
        &mut self,
        query: String,
        filter: SearchFilter,
        force: bool,
        cx: &mut Context<Self>,
    ) {
        let trimmed = query.trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        {
            let feed = self.feed.read(cx);
            if !force
                && feed.search_query == trimmed
                && feed.search_filter == filter
                && matches!(feed.search_state, LoadState::Loading | LoadState::Loaded)
            {
                return;
            }
        }

        self.feed.update(cx, |feed, cx| {
            feed.search_query = trimmed.clone();
            feed.search_filter = filter;
            feed.search_state = LoadState::Loading;
            feed.search_results.clear();
            feed.search_next_cursor = None;
            feed.search_loading_more = false;
            cx.notify();
        });

        eprintln!("[MediaHub] Searching YouTube: query={trimmed:?}, filter={filter:?}");
        let yt = YouTubeGlobal::global(cx);
        let q_for_task = trimmed.clone();
        TokioBridge::spawn_for_entity(
            cx,
            async move { yt.search_paged(&q_for_task, filter).await },
            move |shell, result, cx| {
                shell.feed.update(cx, |feed, cx| {
                    if feed.search_query != trimmed || feed.search_filter != filter {
                        return;
                    }
                    match result {
                        Ok(paged) => {
                            eprintln!(
                                "[MediaHub] Search {trimmed:?} returned {} results (has_more={})",
                                paged.items.len(),
                                paged.next_cursor.is_some()
                            );
                            feed.search_results = paged.items;
                            feed.search_next_cursor = paged.next_cursor;
                            feed.search_state = LoadState::Loaded;
                        }
                        Err(err) => {
                            eprintln!("[MediaHub] Search {trimmed:?} failed: {err}");
                            feed.search_state = LoadState::Error(err.to_string());
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    pub fn load_more_search(&mut self, cx: &mut Context<Self>) {
        let (query, filter, cursor) = {
            let feed = self.feed.read(cx);
            if feed.search_loading_more || !matches!(feed.search_state, LoadState::Loaded) {
                return;
            }
            let Some(cursor) = feed.search_next_cursor.clone() else {
                return;
            };
            (feed.search_query.clone(), feed.search_filter, cursor)
        };

        self.feed.update(cx, |feed, cx| {
            feed.search_loading_more = true;
            cx.notify();
        });

        let yt = YouTubeGlobal::global(cx);
        TokioBridge::spawn_for_entity(
            cx,
            async move { yt.continue_search(cursor, filter).await },
            move |shell, result, cx| {
                shell.feed.update(cx, |feed, cx| {
                    if feed.search_query != query || feed.search_filter != filter {
                        return;
                    }
                    feed.search_loading_more = false;
                    match result {
                        Ok(paged) => {
                            let added = paged.items.len();
                            feed.search_results.extend(paged.items);
                            feed.search_next_cursor = paged.next_cursor;
                            eprintln!(
                                "[MediaHub] Search {query:?} loaded +{added} results (total={}, has_more={})",
                                feed.search_results.len(),
                                feed.search_next_cursor.is_some()
                            );
                        }
                        Err(err) => {
                            eprintln!("[MediaHub] Search {query:?} load more failed: {err}");
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    pub fn open_channel(&mut self, channel_id: String, cx: &mut Context<Self>) {
        if channel_id.is_empty() {
            return;
        }
        self.nav.update(cx, |nav, cx| {
            nav.navigate(AppRoute::Channel(channel_id.clone()), cx);
        });
        self.load_channel(channel_id, false, cx);
    }

    pub fn load_channel(&mut self, channel_id: String, force: bool, cx: &mut Context<Self>) {
        {
            let feed = self.feed.read(cx);
            if !force
                && feed.channel_id.as_deref() == Some(channel_id.as_str())
                && matches!(feed.channel_state, LoadState::Loading | LoadState::Loaded)
            {
                return;
            }
        }

        self.feed.update(cx, |feed, cx| {
            feed.channel_id = Some(channel_id.clone());
            feed.channel_state = LoadState::Loading;
            feed.channel_page = None;
            feed.channel_next_cursor = None;
            feed.channel_loading_more = false;
            cx.notify();
        });

        eprintln!("[MediaHub] Loading channel: {channel_id}");
        let yt = YouTubeGlobal::global(cx);
        let cid_task = channel_id.clone();
        TokioBridge::spawn_for_entity(
            cx,
            async move { yt.get_channel_paged(&cid_task).await },
            move |shell, result, cx| {
                shell.feed.update(cx, |feed, cx| {
                    if feed.channel_id.as_deref() != Some(channel_id.as_str()) {
                        return;
                    }
                    match result {
                        Ok((page, next_cursor)) => {
                            eprintln!(
                                "[MediaHub] Channel {channel_id} loaded ({} videos, has_more={})",
                                page.videos.len(),
                                next_cursor.is_some()
                            );
                            feed.channel_page = Some(page);
                            feed.channel_next_cursor = next_cursor;
                            feed.channel_state = LoadState::Loaded;
                        }
                        Err(err) => {
                            eprintln!("[MediaHub] Channel {channel_id} failed: {err}");
                            feed.channel_state = LoadState::Error(err.to_string());
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    pub fn load_more_channel(&mut self, cx: &mut Context<Self>) {
        let (channel_id, cursor) = {
            let feed = self.feed.read(cx);
            if feed.channel_loading_more || !matches!(feed.channel_state, LoadState::Loaded) {
                return;
            }
            let (Some(cid), Some(cursor)) =
                (feed.channel_id.clone(), feed.channel_next_cursor.clone())
            else {
                return;
            };
            (cid, cursor)
        };

        self.feed.update(cx, |feed, cx| {
            feed.channel_loading_more = true;
            cx.notify();
        });

        let yt = YouTubeGlobal::global(cx);
        TokioBridge::spawn_for_entity(
            cx,
            async move { yt.continue_videos(cursor).await },
            move |shell, result, cx| {
                shell.feed.update(cx, |feed, cx| {
                    if feed.channel_id.as_deref() != Some(channel_id.as_str()) {
                        return;
                    }
                    feed.channel_loading_more = false;
                    match result {
                        Ok(paged) => {
                            if let Some(ref mut page) = feed.channel_page {
                                let existing: std::collections::HashSet<String> =
                                    page.videos.iter().map(|v| v.id.clone()).collect();
                                let mut added = 0usize;
                                for v in paged.items {
                                    if !existing.contains(&v.id) {
                                        page.videos.push(v);
                                        added += 1;
                                    }
                                }
                                feed.channel_next_cursor = paged.next_cursor;
                                eprintln!(
                                    "[MediaHub] Channel {channel_id} loaded +{added} videos (total={}, has_more={})",
                                    page.videos.len(),
                                    feed.channel_next_cursor.is_some()
                                );
                            }
                        }
                        Err(err) => {
                            eprintln!("[MediaHub] Channel {channel_id} load more failed: {err}");
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    pub fn open_playlist(&mut self, playlist_id: String, cx: &mut Context<Self>) {
        if playlist_id.is_empty() {
            return;
        }
        self.nav.update(cx, |nav, cx| {
            nav.navigate(AppRoute::Playlist(playlist_id.clone()), cx);
        });
        self.load_playlist(playlist_id, false, cx);
    }

    pub fn load_playlist(&mut self, playlist_id: String, force: bool, cx: &mut Context<Self>) {
        {
            let feed = self.feed.read(cx);
            if !force
                && feed.playlist_id.as_deref() == Some(playlist_id.as_str())
                && matches!(feed.playlist_state, LoadState::Loading | LoadState::Loaded)
            {
                return;
            }
        }

        self.feed.update(cx, |feed, cx| {
            feed.playlist_id = Some(playlist_id.clone());
            feed.playlist_state = LoadState::Loading;
            feed.playlist_page = None;
            feed.playlist_next_cursor = None;
            feed.playlist_loading_more = false;
            cx.notify();
        });

        eprintln!("[MediaHub] Loading playlist: {playlist_id}");
        let yt = YouTubeGlobal::global(cx);
        let pid_task = playlist_id.clone();
        TokioBridge::spawn_for_entity(
            cx,
            async move { yt.get_playlist_paged(&pid_task).await },
            move |shell, result, cx| {
                shell.feed.update(cx, |feed, cx| {
                    if feed.playlist_id.as_deref() != Some(playlist_id.as_str()) {
                        return;
                    }
                    match result {
                        Ok((page, next_cursor)) => {
                            eprintln!(
                                "[MediaHub] Playlist {playlist_id} loaded ({} videos, has_more={})",
                                page.videos.len(),
                                next_cursor.is_some()
                            );
                            feed.playlist_page = Some(page);
                            feed.playlist_next_cursor = next_cursor;
                            feed.playlist_state = LoadState::Loaded;
                        }
                        Err(err) => {
                            eprintln!("[MediaHub] Playlist {playlist_id} failed: {err}");
                            feed.playlist_state = LoadState::Error(err.to_string());
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    pub fn load_more_playlist(&mut self, cx: &mut Context<Self>) {
        let (playlist_id, cursor) = {
            let feed = self.feed.read(cx);
            if feed.playlist_loading_more || !matches!(feed.playlist_state, LoadState::Loaded) {
                return;
            }
            let (Some(pid), Some(cursor)) =
                (feed.playlist_id.clone(), feed.playlist_next_cursor.clone())
            else {
                return;
            };
            (pid, cursor)
        };

        self.feed.update(cx, |feed, cx| {
            feed.playlist_loading_more = true;
            cx.notify();
        });

        let yt = YouTubeGlobal::global(cx);
        TokioBridge::spawn_for_entity(
            cx,
            async move { yt.continue_videos(cursor).await },
            move |shell, result, cx| {
                shell.feed.update(cx, |feed, cx| {
                    if feed.playlist_id.as_deref() != Some(playlist_id.as_str()) {
                        return;
                    }
                    feed.playlist_loading_more = false;
                    match result {
                        Ok(paged) => {
                            if let Some(ref mut page) = feed.playlist_page {
                                let existing: std::collections::HashSet<String> =
                                    page.videos.iter().map(|v| v.id.clone()).collect();
                                let mut added = 0usize;
                                for v in paged.items {
                                    if !existing.contains(&v.id) {
                                        page.videos.push(v);
                                        added += 1;
                                    }
                                }
                                feed.playlist_next_cursor = paged.next_cursor;
                                eprintln!(
                                    "[MediaHub] Playlist {playlist_id} loaded +{added} videos (total={}, has_more={})",
                                    page.videos.len(),
                                    feed.playlist_next_cursor.is_some()
                                );
                            }
                        }
                        Err(err) => {
                            eprintln!("[MediaHub] Playlist {playlist_id} load more failed: {err}");
                        }
                    }
                    cx.notify();
                });
            },
        );
    }

    pub fn load_watch_details(&mut self, video_id: String, force: bool, cx: &mut Context<Self>) {
        {
            let feed = self.feed.read(cx);
            if !force
                && feed.watch_video_id.as_deref() == Some(video_id.as_str())
                && matches!(feed.watch_state, LoadState::Loading | LoadState::Loaded)
            {
                return;
            }
        }

        self.feed.update(cx, |feed, cx| {
            feed.watch_video_id = Some(video_id.clone());
            feed.watch_state = LoadState::Loading;
            feed.watch_details = None;
            cx.notify();
        });

        eprintln!("[MediaHub] Fetching video details & streams: {video_id}");
        let yt = YouTubeGlobal::global(cx);
        let vid_task = video_id.clone();
        TokioBridge::spawn_for_entity(
            cx,
            async move { yt.get_video_details(&vid_task).await },
            move |shell, result, cx| {
                let mut loaded_details = None;
                shell.feed.update(cx, |feed, cx| {
                    if feed.watch_video_id.as_deref() != Some(video_id.as_str()) {
                        return;
                    }
                    match result {
                        Ok(details) => {
                            eprintln!(
                                "[MediaHub] Watch details ready for {video_id} ({} formats)",
                                details.formats.len()
                            );
                            loaded_details = Some(details.clone());
                            feed.watch_details = Some(details);
                            feed.watch_state = LoadState::Loaded;
                        }
                        Err(err) => {
                            eprintln!("[MediaHub] Watch details failed for {video_id}: {err}");
                            feed.watch_state = LoadState::Error(err.to_string());
                        }
                    }
                    cx.notify();
                });
                if let Some(details) = loaded_details {
                    let pref_q = shell.settings.read(cx).settings.default_video_quality.clone();
                    shell.player.update(cx, |p, cx| {
                        p.play_youtube_details(&details, &pref_q, cx);
                    });
                }
            },
        );
    }

    pub fn load_picker_details(&mut self, video_id: String, force: bool, cx: &mut Context<Self>) {
        {
            let feed = self.feed.read(cx);
            if !force
                && feed.picker_video_id.as_deref() == Some(video_id.as_str())
                && matches!(feed.picker_state, LoadState::Loading | LoadState::Loaded)
            {
                return;
            }
        }

        self.feed.update(cx, |feed, cx| {
            feed.picker_video_id = Some(video_id.clone());
            feed.picker_state = LoadState::Loading;
            feed.picker_details = None;
            cx.notify();
        });

        let yt = YouTubeGlobal::global(cx);
        let vid_task = video_id.clone();
        TokioBridge::spawn_for_entity(
            cx,
            async move { yt.get_video_details(&vid_task).await },
            move |shell, result, cx| {
                let mut loaded_title: Option<String> = None;
                let mut first_video_fmt: Option<String> = None;
                let mut first_any_fmt: Option<String> = None;

                shell.feed.update(cx, |feed, cx| {
                    if feed.picker_video_id.as_deref() != Some(video_id.as_str()) {
                        return;
                    }
                    match result {
                        Ok(details) => {
                            loaded_title = Some(details.item.title.clone());
                            first_video_fmt = details
                                .formats
                                .iter()
                                .find(|f| !f.is_audio_only)
                                .map(|f| f.format_id.clone());
                            first_any_fmt = details.formats.first().map(|f| f.format_id.clone());
                            feed.picker_details = Some(details);
                            feed.picker_state = LoadState::Loaded;
                        }
                        Err(err) => {
                            feed.picker_state = LoadState::Error(err.to_string());
                        }
                    }
                    cx.notify();
                });

                if let Some(title) = loaded_title {
                    shell
                        .picker_title_input
                        .update(cx, |input, cx| input.set_value(title, cx));
                }
                if let Some(fmt_id) = first_video_fmt.or(first_any_fmt) {
                    shell.format_tab = FormatTab::Video;
                    shell.selected_format_id = fmt_id;
                    cx.notify();
                }
            },
        );
    }

    // --- Routing & Playback Helpers ---

    pub(crate) fn route_raw_input(&mut self, raw: &str, cx: &mut Context<Self>) {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return;
        }

        match classify_input(trimmed) {
            RouteAction::OpenYouTubeVideo(video_id) => {
                let video = self
                    .feed
                    .read(cx)
                    .home_videos
                    .iter()
                    .find(|v| v.id == video_id)
                    .cloned()
                    .unwrap_or_else(|| VideoItem {
                        id: video_id.clone(),
                        title: format!("Loading YouTube video ({video_id})..."),
                        channel_name: "YouTube".to_string(),
                        channel_id: String::new(),
                        thumbnail_url: format!("https://i.ytimg.com/vi/{video_id}/hqdefault.jpg"),
                        duration_secs: 0,
                        views_text: "Fetching...".to_string(),
                        published_text: String::new(),
                        source_url: format!("https://www.youtube.com/watch?v={video_id}"),
                        platform: MediaPlatform::YouTube,
                    });
                self.open_format_picker(video, cx);
                self.push_auto_toast(
                    format!("Fetching live formats for {video_id}..."),
                    ToastKind::Info,
                    cx,
                );
            }
            RouteAction::OpenYouTubePlaylist(playlist_id) => {
                self.open_playlist(playlist_id.clone(), cx);
                self.push_auto_toast(
                    format!("Loading YouTube playlist: {playlist_id}"),
                    ToastKind::Info,
                    cx,
                );
            }
            RouteAction::DirectMediaDownload(url) => {
                let synthetic = VideoItem {
                    id: "direct-media".to_string(),
                    title: url
                        .rsplit('/')
                        .next()
                        .unwrap_or("Direct Media Stream")
                        .to_string(),
                    channel_name: "Direct Stream".to_string(),
                    channel_id: "direct".to_string(),
                    thumbnail_url: String::new(),
                    duration_secs: 0,
                    views_text: "Direct URL".to_string(),
                    published_text: "Ready".to_string(),
                    source_url: url,
                    platform: MediaPlatform::Generic,
                };
                self.open_format_picker(synthetic, cx);
                self.push_auto_toast(
                    "Direct media URL detected — opened Format Picker",
                    ToastKind::Success,
                    cx,
                );
            }
            RouteAction::OpenInBrowserSniffer(url) => {
                let platform = detect_platform(&url);
                self.browser_open_url(&url, false, cx);
                self.nav.update(cx, |nav, cx| {
                    nav.browser_url = url.clone();
                    nav.navigate(AppRoute::Browser, cx);
                    nav.set_inspector(InspectorMode::MediaSniffer, cx);
                });
                if platform != MediaPlatform::Generic {
                    self.extract_universal_url_into_picker(url, cx);
                    self.push_auto_toast(
                        format!(
                            "Opened {} in Browser & started universal extraction",
                            platform.label()
                        ),
                        ToastKind::Info,
                        cx,
                    );
                } else {
                    self.push_auto_toast(
                        "Opened in Universal Browser with Media Sniffer",
                        ToastKind::Info,
                        cx,
                    );
                }
            }
            RouteAction::SearchYouTube(query) => {
                self.nav.update(cx, |nav, cx| {
                    nav.navigate(AppRoute::Search(query.clone()), cx);
                });
                self.run_search(query, SearchFilter::All, true, cx);
            }
        }
    }

    pub fn open_watch_video(&mut self, video: VideoItem, cx: &mut Context<Self>) {
        let video_id = video.id.clone();
        let history_entry = HistoryEntry {
            video: video.clone(),
            last_position_secs: 0,
            watched_at: now_unix_secs(),
        };
        let storage = StorageGlobal::global(cx);
        TokioBridge::spawn_detached(cx, async move {
            let _ = storage.record_history(&history_entry).await;
        });

        self.nav.update(cx, |nav, cx| {
            nav.navigate(AppRoute::Watch(video_id.clone()), cx);
            nav.start_mini_player(video, cx);
        });
        if !video_id.is_empty() && video_id != "direct-media" {
            self.load_watch_details(video_id, false, cx);
        }
    }

    pub fn handle_quick_download(&mut self, video: VideoItem, cx: &mut Context<Self>) {
        let settings = self.settings.read(cx).settings.clone();
        if settings.one_click_download {
            let quality = settings.default_video_quality.clone();
            let title_preview = video.title.clone();
            self.push_auto_toast(
                format!("Resolving {quality} stream for '{title_preview}'..."),
                ToastKind::Info,
                cx,
            );
            self.nav.update(cx, |nav, cx| {
                nav.set_inspector(InspectorMode::QuickQueue, cx);
            });

            let yt = YouTubeGlobal::global(cx);
            let vid = video.clone();
            TokioBridge::spawn_for_entity(
                cx,
                async move { yt.get_video_details(&vid.id).await },
                move |shell, result, cx| match result {
                    Ok(details) => {
                        if let Some(f) = pick_preferred_format(&details.formats, &quality) {
                            let ext = f.container.to_ascii_lowercase();
                            shell.enqueue_live_download(
                                details.item.title,
                                &details.item.channel_name,
                                details.item.source_url,
                                format!("{} · {}", f.label, f.container),
                                &f.label,
                                &ext,
                                f.filesize_bytes,
                                f.video_url.clone(),
                                f.audio_url.clone(),
                                f.headers.clone(),
                                None,
                                Some(details.item.thumbnail_url),
                                f.is_audio_only,
                                f.needs_muxing,
                                Some(DetectedMediaType::Mp4),
                                cx,
                            );
                        } else {
                            shell.push_auto_toast(
                                "No downloadable stream formats found",
                                ToastKind::Warning,
                                cx,
                            );
                        }
                    }
                    Err(err) => {
                        shell.push_auto_toast(
                            format!("Stream lookup failed: {err}"),
                            ToastKind::Warning,
                            cx,
                        );
                    }
                },
            );
        } else {
            self.open_format_picker(video, cx);
        }
    }

    pub fn open_format_picker(&mut self, video: VideoItem, cx: &mut Context<Self>) {
        let title = video.title.clone();
        let vid_id = video.id.clone();
        let is_yt = video.platform == MediaPlatform::YouTube && !vid_id.is_empty();
        self.picker_title_input
            .update(cx, |input, cx| input.set_value(title, cx));
        self.nav.update(cx, |nav, cx| {
            nav.set_inspector(InspectorMode::FormatPicker(video), cx);
        });
        if is_yt {
            self.load_picker_details(vid_id, false, cx);
        }
    }

    pub(crate) fn trigger_quick_paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(clip) = cx.read_from_clipboard().and_then(|item| item.text()) {
            let trimmed = clip.trim().to_string();
            if !trimmed.is_empty() {
                self.omni_input
                    .update(cx, |input, cx| input.set_value(trimmed, cx));
                let focus_handle = self.omni_input.read(cx).focus_handle(cx);
                window.focus(&focus_handle, cx);
                return;
            }
        }
        self.push_auto_toast("Clipboard is empty", ToastKind::Warning, cx);
    }

    pub fn trigger_tokio_smoke_test(&mut self, cx: &mut Context<Self>) {
        if self.nav.read(cx).bridge_testing {
            return;
        }
        self.nav.update(cx, |nav, cx| {
            nav.bridge_testing = true;
            nav.bridge_status = "Tokio Bridge: Running 300ms async task...".to_string();
            cx.notify();
        });

        let nav_entity = self.nav.clone();
        TokioBridge::spawn_for_entity(
            cx,
            TokioBridge::smoke_test_task(),
            move |shell, (elapsed_ms, thread_name), cx| {
                nav_entity.update(cx, |nav, cx| {
                    nav.bridge_testing = false;
                    nav.bridge_status = format!("Tokio OK ({elapsed_ms}ms on {thread_name})");
                    cx.notify();
                });
                shell.push_auto_toast(
                    format!("Tokio bridge verified in {elapsed_ms}ms ({thread_name})"),
                    ToastKind::Success,
                    cx,
                );
            },
        );
    }

    pub fn run_doctor(&mut self, cx: &mut Context<Self>) {
        if self.doctor_running {
            return;
        }
        self.doctor_running = true;
        cx.notify();

        let storage = StorageGlobal::global(cx);
        let youtube = YouTubeGlobal::global(cx);
        let settings = self.settings_snapshot(cx);

        TokioBridge::spawn_for_entity(
            cx,
            crate::doctor::run_doctor_checks(storage, youtube, settings),
            |shell, report, cx| {
                let kind = match report.overall_status() {
                    DoctorSeverity::Pass => ToastKind::Success,
                    DoctorSeverity::Warn => ToastKind::Info,
                    DoctorSeverity::Fail => ToastKind::Warning,
                };
                let summary = format!(
                    "Doctor: {} passed, {} warning(s), {} failed",
                    report.pass_count, report.warn_count, report.fail_count
                );
                shell.doctor_running = false;
                shell.doctor_report = Some(report);
                shell.push_auto_toast(summary, kind, cx);
                cx.notify();
            },
        );
    }

    pub fn apply_doctor_fix(&mut self, action: DoctorFixAction, cx: &mut Context<Self>) {
        eprintln!("[doctor] Applying remediation action: {action:?}");
        match action {
            DoctorFixAction::None => {}
            DoctorFixAction::InstallTool(tool) => {
                self.install_or_update_tool(tool, cx);
            }
            DoctorFixAction::CreateDownloadDir => {
                let dir = self.settings_snapshot(cx).download_dir;
                TokioBridge::spawn_for_entity(
                    cx,
                    async move { tokio::fs::create_dir_all(&dir).await },
                    |shell, res, cx| {
                        match res {
                            Ok(()) => {
                                shell.push_auto_toast(
                                    "Created download folder",
                                    ToastKind::Success,
                                    cx,
                                );
                                shell.run_doctor(cx);
                            }
                            Err(err) => {
                                shell.push_auto_toast(
                                    format!("Failed creating download folder: {err}"),
                                    ToastKind::Warning,
                                    cx,
                                );
                            }
                        }
                        cx.notify();
                    },
                );
            }
            DoctorFixAction::CleanStaleParts => {
                let bin_dir = managed_bin_dir();
                TokioBridge::spawn_for_entity(
                    cx,
                    async move {
                        tokio::task::spawn_blocking(move || {
                            crate::doctor::clean_stale_part_files(&bin_dir)
                        })
                        .await
                        .unwrap_or(0)
                    },
                    |shell, removed, cx| {
                        shell.push_auto_toast(
                            format!("Removed {removed} temporary file(s)"),
                            ToastKind::Success,
                            cx,
                        );
                        shell.run_doctor(cx);
                        cx.notify();
                    },
                );
            }
        }
    }

    pub fn push_auto_toast(
        &mut self,
        msg: impl Into<String>,
        kind: ToastKind,
        cx: &mut Context<Self>,
    ) {
        let toast_id = self
            .nav
            .update(cx, |nav, cx| nav.push_toast(msg, kind, cx));
        let nav_entity = self.nav.clone();
        TokioBridge::spawn_for_entity(
            cx,
            async move {
                tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                toast_id
            },
            move |_shell, id, cx| {
                nav_entity.update(cx, |nav, cx| nav.dismiss_toast(id, cx));
            },
        );
    }

    // --- Keyboard Shortcut Handlers ---

    fn on_close_inspector(
        &mut self,
        _: &CloseInspector,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.player.read(cx).quality_menu_open {
            self.player.update(cx, |p, cx| p.close_quality_menu(cx));
            return;
        }
        if window.is_fullscreen() && matches!(self.nav.read(cx).route, AppRoute::Watch(_)) {
            window.toggle_fullscreen();
            return;
        }
        self.nav.update(cx, |nav, cx| nav.close_inspector(cx));
    }

    fn on_toggle_sidebar(
        &mut self,
        _: &ToggleSidebar,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.nav.update(cx, |nav, cx| nav.toggle_sidebar(cx));
    }

    pub fn play_library_task(
        &mut self,
        task: &core_types::DownloadTask,
        cx: &mut Context<Self>,
    ) {
        let is_audio = task.is_audio_only;
        self.player.update(cx, |p, cx| p.play_local_file(task, cx));
        if !is_audio {
            self.nav
                .update(cx, |nav, cx| nav.navigate(AppRoute::Watch("local-media".into()), cx));
        }
    }

    fn is_text_input_focused(&self, window: &Window, cx: &App) -> bool {
        self.omni_input.read(cx).focus_handle(cx).is_focused(window)
            || self
                .picker_title_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
            || self
                .download_dir_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
    }

    fn on_player_toggle_play_pause(
        &mut self,
        _: &PlayerTogglePlayPause,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_text_input_focused(window, cx) || !self.player.read(cx).is_loaded() {
            return;
        }
        self.player.update(cx, |p, cx| p.toggle_play_pause(cx));
    }

    fn on_player_seek_back(
        &mut self,
        _: &PlayerSeekBack,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_text_input_focused(window, cx) || !self.player.read(cx).is_loaded() {
            return;
        }
        self.player.update(cx, |p, cx| p.seek_relative(-5.0, cx));
    }

    fn on_player_seek_fwd(
        &mut self,
        _: &PlayerSeekFwd,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_text_input_focused(window, cx) || !self.player.read(cx).is_loaded() {
            return;
        }
        self.player.update(cx, |p, cx| p.seek_relative(5.0, cx));
    }

    fn on_player_toggle_mute(
        &mut self,
        _: &PlayerToggleMute,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_text_input_focused(window, cx) || !self.player.read(cx).is_loaded() {
            return;
        }
        self.player.update(cx, |p, cx| p.toggle_mute(cx));
    }

    fn on_player_toggle_theater(
        &mut self,
        _: &PlayerToggleTheater,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_text_input_focused(window, cx) || !self.player.read(cx).is_loaded() {
            return;
        }
        self.player.update(cx, |p, cx| p.toggle_theater_mode(cx));
    }

    fn on_open_downloads(
        &mut self,
        _: &OpenDownloads,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.nav
            .update(cx, |nav, cx| nav.navigate(AppRoute::Downloads, cx));
    }
}

impl Render for AppShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *Theme::global(cx);
        let nav = self.nav.read(cx);
        let inspector = nav.inspector.clone();
        let toasts = nav.toasts.clone();
        let is_watch_fullscreen = window.is_fullscreen() && matches!(nav.route, AppRoute::Watch(_));
        let is_browser_route = matches!(nav.route, AppRoute::Browser);
        let is_speed_dial = self
            .browser
            .read(cx)
            .active_tab()
            .map(|t| t.is_speed_dial())
            .unwrap_or(true);

        if self.onboarding_step.is_some() || is_watch_fullscreen || !is_browser_route || is_speed_dial {
            if let Ok(mut host) = self.browser_host.try_borrow_mut() {
                host.sync_viewport(window, None, None, None, false);
            }
        }

        div()
            .id("media-hub-root")
            .key_context("MediaHub")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::on_close_inspector))
            .on_action(cx.listener(Self::on_toggle_sidebar))
            .on_action(cx.listener(Self::on_open_downloads))
            .on_action(cx.listener(Self::on_player_toggle_play_pause))
            .on_action(cx.listener(Self::on_player_seek_back))
            .on_action(cx.listener(Self::on_player_seek_fwd))
            .on_action(cx.listener(Self::on_player_toggle_mute))
            .on_action(cx.listener(Self::on_player_toggle_theater))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _window, cx| {
                if let Some(drag) = &this.scrollbar_drag {
                    let dy = (event.position.y / px(1.0)) - drag.start_mouse_y;
                    let next_scroll_y = (drag.start_scroll_y
                        + (dy / drag.track_travel) * drag.max_offset_y)
                        .clamp(0.0, drag.max_offset_y);
                    let cur_x = drag.handle.offset().x;
                    drag.handle.set_offset(point(cur_x, px(-next_scroll_y)));
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.scrollbar_drag.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.scrollbar_drag.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(theme.canvas_bg)
            .text_color(theme.text_primary)
            .when(!is_watch_fullscreen, |el| {
                el.child(self.render_titlebar(theme, window, cx))
                    .child(self.render_omni_bar(theme, window, cx))
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .when(!is_watch_fullscreen, |el| {
                        el.child(self.render_sidebar(theme, cx))
                    })
                    .child(self.render_main_stage(theme, window, cx))
                    .when(!is_watch_fullscreen && inspector.is_open(), |el| {
                        el.child(self.render_inspector_drawer(&inspector, theme, cx))
                    }),
            )
            .when(!is_watch_fullscreen, |el| {
                el.child(self.render_bottom_bar(theme, cx))
            })
            .when(!toasts.is_empty(), |el| {
                el.child(
                    div()
                        .absolute()
                        .bottom(px(44.0))
                        .right(px(16.0))
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .children(toasts.into_iter().map(|toast| {
                            let dot = match toast.kind {
                                ToastKind::Info => theme.accent,
                                ToastKind::Success => theme.status_active,
                                ToastKind::Warning => theme.status_warning,
                            };
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .px(px(12.0))
                                .py(px(8.0))
                                .rounded(px(RADIUS_SM))
                                .bg(theme.card_bg)
                                .border_1()
                                .border_color(theme.border)
                                .shadow_md()
                                .child(div().w(px(8.0)).h(px(8.0)).rounded(px(999.0)).bg(dot))
                                .child(
                                    div()
                                        .text_size(px(TEXT_SM))
                                        .text_color(theme.text_primary)
                                        .child(toast.message),
                                )
                        })),
                )
            })
            .when_some(self.onboarding_step, |el, step| {
                el.child(self.render_onboarding_modal(step, theme, cx))
            })
    }
}

pub(crate) fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn pick_preferred_format<'a>(
    formats: &'a [StreamFormat],
    preferred_quality: &str,
) -> Option<&'a StreamFormat> {
    let pref = preferred_quality.to_ascii_lowercase();
    let target_h: Option<u32> = if pref.contains("4k") || pref.contains("2160") {
        Some(2160)
    } else if pref.contains("1440") {
        Some(1440)
    } else if pref.contains("1080") {
        Some(1080)
    } else if pref.contains("720") {
        Some(720)
    } else if pref.contains("480") {
        Some(480)
    } else {
        None
    };

    if let Some(h) = target_h {
        if let Some(exact) = formats
            .iter()
            .find(|f| !f.is_audio_only && f.height == Some(h))
        {
            return Some(exact);
        }
        if let Some(best_under) = formats
            .iter()
            .filter(|f| !f.is_audio_only && f.height.unwrap_or(0) <= h)
            .max_by_key(|f| f.height.unwrap_or(0))
        {
            return Some(best_under);
        }
    }

    formats
        .iter()
        .find(|f| !f.is_audio_only)
        .or_else(|| formats.first())
}
