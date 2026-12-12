//! Single-Window 5-Zone MediaHub Desktop App Shell (Phase 2 — SQLite-Backed).
//!
//! Layout hierarchy:
//! - Zone 1: Top Smart Omni-Bar (~52px)
//! - Middle Row (`flex_row`, `flex_1`):
//!   - Zone 2: Collapsible Primary Navigation Sidebar (220px / 64px)
//!   - Zone 3: Main Stage (`flex_1`, `min_w_0`)
//!   - Zone 4: Docked Contextual Inspector Drawer (`340px`, flex sibling — NEVER an overlay)
//! - Zone 5: Persistent Bottom Bar (32px Status Bar / 68px Mini-Player)

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use core_router::classify_input;
use core_storage::StorageService;
use core_types::{
    AppRoute, AppSettings, DetectedMedia, DownloadStatus, FeedCategory, HistoryEntry,
    InspectorMode, MediaPlatform, RouteAction, SearchFilter, StreamFormat, SubscriptionItem,
    VideoItem, format_bytes, format_speed,
};
use core_youtube::YouTubeService;
use gpui::{
    App, Context, Entity, FocusHandle, Focusable, MouseButton, SharedString, Window, actions, div,
    prelude::*, px, relative, rgb,
};
use uuid::Uuid;

use crate::bridge::TokioBridge;
use crate::state::{
    DownloadStore, DownloadStoreEntity, FeedStore, FeedStoreEntity, InitialHydration, LibraryStore,
    LibraryStoreEntity, LoadState, NavStore, NavStoreEntity, SettingsStore, SettingsStoreEntity,
    StorageGlobal, ToastKind, YouTubeGlobal, mock_detected_media,
};
use crate::theme::{
    RADIUS_LG, RADIUS_MD, RADIUS_SM, SP_LG, SP_MD, SP_SM, SP_XL, SP_XS, TEXT_BASE, TEXT_LG,
    TEXT_SM, TEXT_XL, TEXT_XS, Theme, ThemeMode,
};
use crate::thumbnails::{ThumbnailCache, ThumbnailCacheEntity};
use crate::ui::text_input::{TextInput, TextInputEvent};
use crate::ui::views::channel::render_channel_view;
use crate::ui::views::home::render_home_view;
use crate::ui::views::playlist::render_playlist_view;
use crate::ui::views::search::render_search_view;
use crate::ui::views::settings::render_settings_view;
use crate::ui::views::{render_cached_thumbnail, render_error_card};

actions!(media_hub, [CloseInspector, ToggleSidebar, OpenDownloads]);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FormatTab {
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
    omni_input: Entity<TextInput>,
    picker_title_input: Entity<TextInput>,
    pub download_dir_input: Entity<TextInput>,
    detected_media: Vec<DetectedMedia>,
    format_tab: FormatTab,
    selected_format_id: String,
}

impl Focusable for AppShell {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl AppShell {
    pub fn new(hydration: InitialHydration, cx: &mut Context<Self>) -> Self {
        let initial_dark = hydration.settings.dark_mode;
        let initial_dl_dir = hydration.settings.download_dir.clone();

        let nav = cx.new(|_| NavStore::new(initial_dark));
        let settings = cx.new(|_| SettingsStore::new(hydration.settings));
        let downloads = cx.new(|_| DownloadStore::from_persisted(hydration.downloads));
        let library =
            cx.new(|_| LibraryStore::new(hydration.subscriptions, hydration.watch_later));
        let feed = cx.new(|_| FeedStore::new());
        let thumb_dir = StorageGlobal::global(cx).thumbnail_cache_dir();
        let thumbs = cx.new(|_| ThumbnailCache::new(thumb_dir));

        let omni_input = cx.new(|cx| {
            TextInput::new(
                "Search YouTube or paste any video / .m3u8 / .mp4 / site URL...",
                "",
                cx,
            )
        });
        let picker_title_input = cx.new(|cx| TextInput::new("Output title...", "", cx));
        let download_dir_input =
            cx.new(|cx| TextInput::new("Download folder path...", initial_dl_dir, cx));

        cx.observe(&nav, |_, _, cx| cx.notify()).detach();
        cx.observe(&settings, |_, _, cx| cx.notify()).detach();
        cx.observe(&downloads, |_, _, cx| cx.notify()).detach();
        cx.observe(&library, |_, _, cx| cx.notify()).detach();
        cx.observe(&feed, |_, _, cx| cx.notify()).detach();
        cx.observe(&thumbs, |_, _, cx| cx.notify()).detach();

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
            omni_input,
            picker_title_input,
            download_dir_input,
            detected_media: mock_detected_media(),
            format_tab: FormatTab::Video,
            selected_format_id: String::new(),
        };
        shell.load_home_feed(FeedCategory::Trending, false, cx);
        shell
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

    fn toggle_theme(&mut self, cx: &mut Context<Self>) {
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

    // --- Downloads / Library / History Persistence Helpers ---

    fn enqueue_persisted_download(
        &mut self,
        title: String,
        source_url: String,
        format_label: String,
        cx: &mut Context<Self>,
    ) {
        self.enqueue_persisted_download_with_streams(
            title,
            source_url,
            format_label,
            "best",
            "mp4",
            None,
            None,
            None,
            cx,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn enqueue_persisted_download_with_streams(
        &mut self,
        title: String,
        source_url: String,
        format_label: String,
        quality_token: &str,
        ext: &str,
        total_bytes: Option<u64>,
        video_stream_url: Option<String>,
        audio_stream_url: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let settings = self.settings.read(cx).settings.clone();
        let task = self.downloads.update(cx, |store, cx| {
            store.enqueue_task(
                title.clone(),
                source_url,
                format_label.clone(),
                quality_token,
                ext,
                &settings,
                total_bytes,
                video_stream_url,
                audio_stream_url,
                cx,
            )
        });

        let storage = StorageGlobal::global(cx);
        TokioBridge::spawn_for_entity(
            cx,
            async move { storage.upsert_download(&task).await },
            move |shell, result, cx| match result {
                Ok(()) => shell.push_auto_toast(
                    format!("Queued & saved '{title}' ({format_label})"),
                    ToastKind::Success,
                    cx,
                ),
                Err(err) => shell.push_auto_toast(
                    format!("DB error saving download: {err}"),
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
        let fmt_label = format!("{quality} · MP4");
        let count = videos.len();
        let mut tasks = Vec::with_capacity(count);

        self.downloads.update(cx, |store, cx| {
            for v in videos {
                let task = store.enqueue_task(
                    v.title,
                    v.source_url,
                    fmt_label.clone(),
                    &quality,
                    "mp4",
                    &settings,
                    None,
                    None,
                    None,
                    cx,
                );
                tasks.push(task);
            }
        });

        let storage = StorageGlobal::global(cx);
        TokioBridge::spawn_for_entity(
            cx,
            async move {
                for t in &tasks {
                    storage.upsert_download(t).await?;
                }
                Ok::<usize, anyhow::Error>(tasks.len())
            },
            move |shell, result, cx| match result {
                Ok(n) => {
                    shell.push_auto_toast(
                        format!("Queued {n} playlist videos ({quality})"),
                        ToastKind::Success,
                        cx,
                    );
                    shell.nav.update(cx, |nav, cx| {
                        nav.set_inspector(InspectorMode::QuickQueue, cx);
                    });
                }
                Err(err) => shell.push_auto_toast(
                    format!("Playlist queue error: {err}"),
                    ToastKind::Warning,
                    cx,
                ),
            },
        );
    }

    fn delete_persisted_download(&mut self, id: Uuid, cx: &mut Context<Self>) {
        self.downloads.update(cx, |store, cx| store.remove_task(id, cx));
        let storage = StorageGlobal::global(cx);
        TokioBridge::spawn_for_entity(
            cx,
            async move { storage.delete_download(id).await },
            |shell, result, cx| match result {
                Ok(()) => shell.push_auto_toast("Download removed", ToastKind::Info, cx),
                Err(err) => {
                    shell.push_auto_toast(format!("Remove failed: {err}"), ToastKind::Warning, cx)
                }
            },
        );
    }

    fn toggle_pause_persisted_download(&mut self, id: Uuid, cx: &mut Context<Self>) {
        if let Some(updated) = self
            .downloads
            .update(cx, |store, cx| store.toggle_pause(id, cx))
        {
            let storage = StorageGlobal::global(cx);
            TokioBridge::spawn_detached(cx, async move {
                let _ = storage.upsert_download(&updated).await;
            });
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

    fn toggle_subscription(&mut self, video: &VideoItem, cx: &mut Context<Self>) {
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
            if force {
                feed.home_videos.clear();
            }
            cx.notify();
        });

        let yt = YouTubeGlobal::global(cx);
        TokioBridge::spawn_for_entity(
            cx,
            async move { yt.fetch_feed(category).await },
            move |shell, result, cx| {
                shell.feed.update(cx, |feed, cx| {
                    if feed.category != category {
                        return;
                    }
                    match result {
                        Ok(videos) => {
                            feed.home_videos = videos;
                            feed.home_state = LoadState::Loaded;
                        }
                        Err(err) => {
                            feed.home_state = LoadState::Error(err.to_string());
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
            cx.notify();
        });

        let yt = YouTubeGlobal::global(cx);
        let q_for_task = trimmed.clone();
        TokioBridge::spawn_for_entity(
            cx,
            async move { yt.search(&q_for_task, filter).await },
            move |shell, result, cx| {
                shell.feed.update(cx, |feed, cx| {
                    if feed.search_query != trimmed || feed.search_filter != filter {
                        return;
                    }
                    match result {
                        Ok(items) => {
                            feed.search_results = items;
                            feed.search_state = LoadState::Loaded;
                        }
                        Err(err) => {
                            feed.search_state = LoadState::Error(err.to_string());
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
            cx.notify();
        });

        let yt = YouTubeGlobal::global(cx);
        let cid_task = channel_id.clone();
        TokioBridge::spawn_for_entity(
            cx,
            async move { yt.get_channel(&cid_task).await },
            move |shell, result, cx| {
                shell.feed.update(cx, |feed, cx| {
                    if feed.channel_id.as_deref() != Some(channel_id.as_str()) {
                        return;
                    }
                    match result {
                        Ok(page) => {
                            feed.channel_page = Some(page);
                            feed.channel_state = LoadState::Loaded;
                        }
                        Err(err) => {
                            feed.channel_state = LoadState::Error(err.to_string());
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
            cx.notify();
        });

        let yt = YouTubeGlobal::global(cx);
        let pid_task = playlist_id.clone();
        TokioBridge::spawn_for_entity(
            cx,
            async move { yt.get_playlist(&pid_task).await },
            move |shell, result, cx| {
                shell.feed.update(cx, |feed, cx| {
                    if feed.playlist_id.as_deref() != Some(playlist_id.as_str()) {
                        return;
                    }
                    match result {
                        Ok(page) => {
                            feed.playlist_page = Some(page);
                            feed.playlist_state = LoadState::Loaded;
                        }
                        Err(err) => {
                            feed.playlist_state = LoadState::Error(err.to_string());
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

        let yt = YouTubeGlobal::global(cx);
        let vid_task = video_id.clone();
        TokioBridge::spawn_for_entity(
            cx,
            async move { yt.get_video_details(&vid_task).await },
            move |shell, result, cx| {
                shell.feed.update(cx, |feed, cx| {
                    if feed.watch_video_id.as_deref() != Some(video_id.as_str()) {
                        return;
                    }
                    match result {
                        Ok(details) => {
                            feed.watch_details = Some(details);
                            feed.watch_state = LoadState::Loaded;
                        }
                        Err(err) => {
                            feed.watch_state = LoadState::Error(err.to_string());
                        }
                    }
                    cx.notify();
                });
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

    fn route_raw_input(&mut self, raw: &str, cx: &mut Context<Self>) {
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
                self.nav.update(cx, |nav, cx| {
                    nav.browser_url = url;
                    nav.navigate(AppRoute::Browser, cx);
                    nav.set_inspector(InspectorMode::MediaSniffer, cx);
                });
                self.push_auto_toast(
                    "Opened in Universal Browser with Media Sniffer",
                    ToastKind::Info,
                    cx,
                );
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
            let fmt = format!("{quality} · MP4");
            self.enqueue_persisted_download_with_streams(
                video.title,
                video.source_url,
                fmt,
                &quality,
                "mp4",
                None,
                None,
                None,
                cx,
            );
            self.nav.update(cx, |nav, cx| {
                nav.set_inspector(InspectorMode::QuickQueue, cx);
            });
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

    fn trigger_quick_paste(&mut self, cx: &mut Context<Self>) {
        if let Some(clip) = cx.read_from_clipboard().and_then(|item| item.text()) {
            let trimmed = clip.trim().to_string();
            if !trimmed.is_empty() {
                self.omni_input
                    .update(cx, |input, cx| input.set_value(trimmed.clone(), cx));
                self.route_raw_input(&trimmed, cx);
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
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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

    fn on_open_downloads(
        &mut self,
        _: &OpenDownloads,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.nav
            .update(cx, |nav, cx| nav.navigate(AppRoute::Downloads, cx));
    }

    // --- Zone 1: Top Smart Omni-Bar (~52px) ---

    fn render_omni_bar(&self, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let nav = self.nav.read(cx);
        let is_browser = matches!(nav.route, AppRoute::Browser);
        let theme_label = match nav.theme_mode {
            ThemeMode::Dark => "Light",
            ThemeMode::Light => "Dark",
        };

        div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(52.0))
            .px(px(SP_MD))
            .gap(px(SP_MD))
            .bg(theme.surface_bg)
            .border_b_1()
            .border_color(theme.border)
            .flex_shrink_0()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(SP_SM))
                    .child(
                        div()
                            .id("btn-sidebar-toggle")
                            .flex()
                            .items_center()
                            .justify_center()
                            .w(px(32.0))
                            .h(px(32.0))
                            .rounded(px(RADIUS_SM))
                            .bg(theme.card_bg)
                            .hover(|s| s.bg(theme.card_hover_bg))
                            .cursor_pointer()
                            .text_size(px(TEXT_BASE))
                            .text_color(theme.text_primary)
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.nav.update(cx, |nav, cx| nav.toggle_sidebar(cx));
                                }),
                            )
                            .child("☰"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .w(px(10.0))
                                    .h(px(10.0))
                                    .rounded(px(3.0))
                                    .bg(theme.accent),
                            )
                            .child(
                                div()
                                    .text_size(px(TEXT_BASE))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(theme.text_primary)
                                    .child("MediaHub"),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_1()
                    .max_w(px(680.0))
                    .gap(px(SP_SM))
                    .child(self.omni_input.clone())
                    .child(
                        div()
                            .id("btn-omni-go")
                            .px(px(SP_MD))
                            .h(px(34.0))
                            .flex()
                            .items_center()
                            .rounded(px(RADIUS_SM))
                            .bg(theme.accent)
                            .hover(|s| s.bg(theme.accent_hover))
                            .cursor_pointer()
                            .text_size(px(TEXT_SM))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(theme.accent_text)
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    let val = this.omni_input.read(cx).value().to_string();
                                    this.route_raw_input(&val, cx);
                                }),
                            )
                            .child("Go"),
                    )
                    .child(
                        div()
                            .id("btn-quick-paste")
                            .px(px(SP_MD))
                            .h(px(34.0))
                            .flex()
                            .items_center()
                            .rounded(px(RADIUS_SM))
                            .bg(theme.card_bg)
                            .border_1()
                            .border_color(theme.border)
                            .hover(|s| s.bg(theme.card_hover_bg))
                            .cursor_pointer()
                            .text_size(px(TEXT_SM))
                            .text_color(theme.text_primary)
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.trigger_quick_paste(cx);
                                }),
                            )
                            .child("Quick Paste"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(SP_SM))
                    .child(
                        div()
                            .id("btn-quick-browser")
                            .px(px(SP_MD))
                            .h(px(32.0))
                            .flex()
                            .items_center()
                            .rounded(px(RADIUS_SM))
                            .bg(if is_browser {
                                theme.accent
                            } else {
                                theme.card_bg
                            })
                            .border_1()
                            .border_color(if is_browser {
                                theme.accent
                            } else {
                                theme.border
                            })
                            .cursor_pointer()
                            .text_size(px(TEXT_SM))
                            .text_color(if is_browser {
                                theme.accent_text
                            } else {
                                theme.text_primary
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    let next =
                                        if matches!(this.nav.read(cx).route, AppRoute::Browser) {
                                            AppRoute::Home
                                        } else {
                                            AppRoute::Browser
                                        };
                                    this.nav.update(cx, |nav, cx| nav.navigate(next, cx));
                                }),
                            )
                            .child("Browser"),
                    )
                    .child(
                        div()
                            .id("btn-theme-toggle")
                            .px(px(SP_MD))
                            .h(px(32.0))
                            .flex()
                            .items_center()
                            .rounded(px(RADIUS_SM))
                            .bg(theme.card_bg)
                            .border_1()
                            .border_color(theme.border)
                            .hover(|s| s.bg(theme.card_hover_bg))
                            .cursor_pointer()
                            .text_size(px(TEXT_SM))
                            .text_color(theme.text_primary)
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.toggle_theme(cx);
                                }),
                            )
                            .child(format!("Theme: {theme_label}")),
                    ),
            )
    }

    // --- Zone 2: Collapsible Primary Navigation Sidebar (220px / 64px) ---

    fn render_sidebar(&self, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let nav = self.nav.read(cx);
        let collapsed = nav.sidebar_collapsed;
        let current_route = nav.route.clone();
        let dl_badge_count = self.downloads.read(cx).queued_or_active_count();
        let wl_count = self.library.read(cx).watch_later.len();
        let sub_count = self.library.read(cx).subscriptions.len();
        let width = if collapsed { px(64.0) } else { px(220.0) };

        div()
            .flex()
            .flex_col()
            .justify_between()
            .w(width)
            .flex_shrink_0()
            .bg(theme.surface_bg)
            .border_r_1()
            .border_color(theme.border)
            .py(px(SP_MD))
            .px(px(SP_SM))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(SP_MD))
                    .child(self.render_sidebar_section(
                        "CONTENT",
                        collapsed,
                        theme,
                        vec![
                            self.render_nav_item(
                                "nav-home",
                                "HM",
                                "Home",
                                None,
                                current_route == AppRoute::Home,
                                collapsed,
                                theme,
                                AppRoute::Home,
                                cx,
                            ),
                            self.render_nav_item(
                                "nav-subs",
                                "SB",
                                "Subscriptions",
                                (sub_count > 0).then(|| sub_count.to_string()),
                                current_route == AppRoute::Subscriptions,
                                collapsed,
                                theme,
                                AppRoute::Subscriptions,
                                cx,
                            ),
                            self.render_nav_item(
                                "nav-wl",
                                "WL",
                                "Watch Later",
                                (wl_count > 0).then(|| wl_count.to_string()),
                                current_route == AppRoute::WatchLater,
                                collapsed,
                                theme,
                                AppRoute::WatchLater,
                                cx,
                            ),
                        ],
                    ))
                    .child(self.render_sidebar_section(
                        "ALL SITES",
                        collapsed,
                        theme,
                        vec![self.render_nav_item(
                            "nav-browser",
                            "BR",
                            "Universal Browser",
                            None,
                            current_route == AppRoute::Browser,
                            collapsed,
                            theme,
                            AppRoute::Browser,
                            cx,
                        )],
                    ))
                    .child(self.render_sidebar_section(
                        "FILES",
                        collapsed,
                        theme,
                        vec![
                            self.render_nav_item(
                                "nav-downloads",
                                "DL",
                                "Downloads",
                                (dl_badge_count > 0).then(|| dl_badge_count.to_string()),
                                current_route == AppRoute::Downloads,
                                collapsed,
                                theme,
                                AppRoute::Downloads,
                                cx,
                            ),
                            self.render_nav_item(
                                "nav-library",
                                "LB",
                                "Local Library",
                                None,
                                current_route == AppRoute::Library,
                                collapsed,
                                theme,
                                AppRoute::Library,
                                cx,
                            ),
                        ],
                    )),
            )
            .child(
                div()
                    .pt(px(SP_SM))
                    .border_t_1()
                    .border_color(theme.border)
                    .child(self.render_nav_item(
                        "nav-settings",
                        "ST",
                        "Settings",
                        None,
                        current_route == AppRoute::Settings,
                        collapsed,
                        theme,
                        AppRoute::Settings,
                        cx,
                    )),
            )
    }

    fn render_sidebar_section(
        &self,
        title: &'static str,
        collapsed: bool,
        theme: Theme,
        items: Vec<gpui::AnyElement>,
    ) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap(px(SP_XS))
            .when(!collapsed, |el| {
                el.child(
                    div()
                        .px(px(SP_SM))
                        .pb(px(2.0))
                        .text_size(px(TEXT_XS))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(theme.text_muted)
                        .child(title),
                )
            })
            .children(items)
    }

    #[allow(clippy::too_many_arguments)]
    fn render_nav_item(
        &self,
        id: &'static str,
        icon: &'static str,
        label: &'static str,
        badge: Option<String>,
        active: bool,
        collapsed: bool,
        theme: Theme,
        target: AppRoute,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        div()
            .id(id)
            .flex()
            .items_center()
            .justify_between()
            .h(px(36.0))
            .px(px(SP_SM))
            .rounded(px(RADIUS_SM))
            .bg(if active {
                theme.card_bg
            } else {
                gpui::transparent_black()
            })
            .hover(|s| s.bg(theme.card_hover_bg))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    let route = target.clone();
                    this.nav.update(cx, |nav, cx| nav.navigate(route, cx));
                }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(SP_SM))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .w(px(28.0))
                            .h(px(24.0))
                            .rounded(px(4.0))
                            .bg(if active {
                                theme.accent
                            } else {
                                theme.badge_bg
                            })
                            .text_size(px(TEXT_XS))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(if active {
                                theme.accent_text
                            } else {
                                theme.text_secondary
                            })
                            .child(icon),
                    )
                    .when(!collapsed, |el| {
                        el.child(
                            div()
                                .text_size(px(TEXT_SM + 1.0))
                                .font_weight(if active {
                                    gpui::FontWeight::SEMIBOLD
                                } else {
                                    gpui::FontWeight::NORMAL
                                })
                                .text_color(if active {
                                    theme.text_primary
                                } else {
                                    theme.text_secondary
                                })
                                .child(label),
                        )
                    }),
            )
            .when(!collapsed, |el| {
                el.when_some(badge, |el, count| {
                    el.child(
                        div()
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded(px(999.0))
                            .bg(theme.accent)
                            .text_size(px(TEXT_XS))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(theme.accent_text)
                            .child(count),
                    )
                })
            })
            .into_any_element()
    }

    // --- Zone 3: Main Stage (`flex_1`, `min_w_0`) ---

    fn render_main_stage(&mut self, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let route = self.nav.read(cx).route.clone();

        // Virtualized `uniform_list` routes own their viewport height directly (no outer scroll wrapper).
        match route {
            AppRoute::Home => div()
                .id("main-stage")
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .overflow_hidden()
                .bg(theme.canvas_bg)
                .child(render_home_view(self, cx)),
            AppRoute::Search(ref q) => div()
                .id("main-stage")
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .overflow_hidden()
                .bg(theme.canvas_bg)
                .child(render_search_view(self, q, cx)),
            AppRoute::Channel(ref cid) => div()
                .id("main-stage")
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .overflow_hidden()
                .bg(theme.canvas_bg)
                .child(render_channel_view(self, cid, cx)),
            AppRoute::Playlist(ref pid) => div()
                .id("main-stage")
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .overflow_hidden()
                .bg(theme.canvas_bg)
                .child(render_playlist_view(self, pid, cx)),
            other_route => div()
                .id("main-stage")
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .overflow_y_scroll()
                .bg(theme.canvas_bg)
                .p(px(SP_XL))
                .gap(px(SP_LG))
                .child(match other_route {
                    AppRoute::Subscriptions => {
                        self.render_subscriptions_view(theme, cx).into_any_element()
                    }
                    AppRoute::WatchLater => {
                        self.render_watch_later_view(theme, cx).into_any_element()
                    }
                    AppRoute::Browser => self.render_browser_view(theme, cx).into_any_element(),
                    AppRoute::Watch(video_id) => {
                        self.render_watch_view(&video_id, theme, cx).into_any_element()
                    }
                    AppRoute::Downloads => self.render_downloads_view(theme, cx).into_any_element(),
                    AppRoute::Settings => render_settings_view(self, theme, cx).into_any_element(),
                    other => self.render_generic_route_view(&other, theme).into_any_element(),
                }),
        }
    }

    fn render_watch_later_view(&self, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let items = self.library.read(cx).watch_later.clone();

        div()
            .flex()
            .flex_col()
            .gap(px(SP_LG))
            .child(
                div()
                    .text_size(px(TEXT_XL))
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(theme.text_primary)
                    .child(format!("Watch Later ({})", items.len())),
            )
            .child(if items.is_empty() {
                self.render_empty_state(
                    "No videos saved to Watch Later",
                    "Click '+ Later' on any video card in Home to bookmark it into SQLite.",
                    theme,
                )
                .into_any_element()
            } else {
                let mut rows = Vec::with_capacity(items.len());
                for (i, video) in items.into_iter().enumerate() {
                    let v_watch = video.clone();
                    let v_dl = video.clone();
                    let v_rm = video.clone();
                    let v_dur = video.formatted_duration();
                    rows.push(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(SP_MD))
                            .p(px(SP_MD))
                            .rounded(px(RADIUS_MD))
                            .bg(theme.card_bg)
                            .border_1()
                            .border_color(theme.border)
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .text_size(px(TEXT_BASE))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(theme.text_primary)
                                            .child(video.title),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(TEXT_XS))
                                            .text_color(theme.text_secondary)
                                            .child(format!(
                                                "{} · {}",
                                                video.channel_name,
                                                v_dur
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(SP_SM))
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("wl-play-{i}")))
                                            .px(px(10.0))
                                            .h(px(30.0))
                                            .flex()
                                            .items_center()
                                            .rounded(px(RADIUS_SM))
                                            .bg(theme.surface_bg)
                                            .border_1()
                                            .border_color(theme.border)
                                            .cursor_pointer()
                                            .text_size(px(TEXT_XS))
                                            .text_color(theme.text_primary)
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    this.open_watch_video(v_watch.clone(), cx);
                                                }),
                                            )
                                            .child("▶ Watch"),
                                    )
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("wl-dl-{i}")))
                                            .px(px(10.0))
                                            .h(px(30.0))
                                            .flex()
                                            .items_center()
                                            .rounded(px(RADIUS_SM))
                                            .bg(theme.accent)
                                            .cursor_pointer()
                                            .text_size(px(TEXT_XS))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(theme.accent_text)
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    this.handle_quick_download(v_dl.clone(), cx);
                                                }),
                                            )
                                            .child("↓ Download"),
                                    )
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("wl-rm-{i}")))
                                            .px(px(10.0))
                                            .h(px(30.0))
                                            .flex()
                                            .items_center()
                                            .rounded(px(RADIUS_SM))
                                            .bg(theme.surface_bg)
                                            .border_1()
                                            .border_color(theme.border)
                                            .cursor_pointer()
                                            .text_size(px(TEXT_XS))
                                            .text_color(theme.status_error)
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    this.toggle_watch_later(v_rm.clone(), cx);
                                                }),
                                            )
                                            .child("Remove"),
                                    ),
                            ),
                    );
                }
                div()
                    .flex()
                    .flex_col()
                    .gap(px(SP_SM))
                    .children(rows)
                    .into_any_element()
            })
    }

    fn render_subscriptions_view(&self, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let subs = self.library.read(cx).subscriptions.clone();

        div()
            .flex()
            .flex_col()
            .gap(px(SP_LG))
            .child(
                div()
                    .text_size(px(TEXT_XL))
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(theme.text_primary)
                    .child(format!("Subscriptions ({})", subs.len())),
            )
            .child(if subs.is_empty() {
                self.render_empty_state(
                    "No channel subscriptions yet",
                    "Open any video in Watch view and click 'Subscribe' to persist channels in SQLite.",
                    theme,
                )
                .into_any_element()
            } else {
                let mut rows = Vec::with_capacity(subs.len());
                for (i, sub) in subs.into_iter().enumerate() {
                    let cid = sub.channel_id.clone();
                    let cname = sub.channel_name.clone();
                    rows.push(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .p(px(SP_MD))
                            .rounded(px(RADIUS_MD))
                            .bg(theme.card_bg)
                            .border_1()
                            .border_color(theme.border)
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child({
                                        let open_cid = sub.channel_id.clone();
                                        div()
                                            .id(SharedString::from(format!("sub-open-{i}")))
                                            .text_size(px(TEXT_BASE))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(theme.accent)
                                            .hover(move |s| s.text_color(theme.accent_hover))
                                            .cursor_pointer()
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    this.open_channel(open_cid.clone(), cx);
                                                }),
                                            )
                                            .child(sub.channel_name)
                                    })
                                    .child(
                                        div()
                                            .text_size(px(TEXT_XS))
                                            .text_color(theme.text_secondary)
                                            .child(sub.channel_url),
                                    ),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("sub-rm-{i}")))
                                    .px(px(10.0))
                                    .h(px(30.0))
                                    .flex()
                                    .items_center()
                                    .rounded(px(RADIUS_SM))
                                    .bg(theme.surface_bg)
                                    .border_1()
                                    .border_color(theme.border)
                                    .cursor_pointer()
                                    .text_size(px(TEXT_XS))
                                    .text_color(theme.status_error)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            let cid_inner = cid.clone();
                                            let cname_inner = cname.clone();
                                            this.library.update(cx, |lib, cx| {
                                                lib.remove_subscription(&cid_inner, cx);
                                            });
                                            let storage = StorageGlobal::global(cx);
                                            TokioBridge::spawn_for_entity(
                                                cx,
                                                async move {
                                                    storage.remove_subscription(&cid_inner).await
                                                },
                                                move |shell, _, cx| {
                                                    shell.push_auto_toast(
                                                        format!("Unsubscribed from {cname_inner}"),
                                                        ToastKind::Info,
                                                        cx,
                                                    );
                                                },
                                            );
                                        }),
                                    )
                                    .child("Unsubscribe"),
                            ),
                    );
                }
                div()
                    .flex()
                    .flex_col()
                    .gap(px(SP_SM))
                    .children(rows)
                    .into_any_element()
            })
    }

    fn render_browser_view(&self, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let browser_url = self.nav.read(cx).browser_url.clone();
        let detected_count = self.detected_media.len();

        div()
            .flex()
            .flex_col()
            .flex_1()
            .gap(px(SP_LG))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .p(px(SP_MD))
                    .rounded(px(RADIUS_MD))
                    .bg(theme.surface_bg)
                    .border_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(SP_SM))
                            .child(
                                div()
                                    .px(px(8.0))
                                    .py(px(3.0))
                                    .rounded(px(RADIUS_SM))
                                    .bg(theme.badge_bg)
                                    .text_size(px(TEXT_XS))
                                    .text_color(theme.text_secondary)
                                    .child("WEBVIEW HOST"),
                            )
                            .child(
                                div()
                                    .text_size(px(TEXT_SM))
                                    .text_color(theme.text_primary)
                                    .child(browser_url),
                            ),
                    )
                    .child(
                        div()
                            .id("btn-detected-media-badge")
                            .px(px(SP_MD))
                            .h(px(32.0))
                            .flex()
                            .items_center()
                            .gap(px(SP_SM))
                            .rounded(px(RADIUS_SM))
                            .bg(theme.accent)
                            .hover(|s| s.bg(theme.accent_hover))
                            .cursor_pointer()
                            .text_size(px(TEXT_SM))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(theme.accent_text)
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.nav.update(cx, |nav, cx| {
                                        nav.set_inspector(InspectorMode::MediaSniffer, cx);
                                    });
                                }),
                            )
                            .child(format!("Detected Media ({detected_count})")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(360.0))
                    .items_center()
                    .justify_center()
                    .gap(px(SP_SM))
                    .rounded(px(RADIUS_LG))
                    .bg(theme.card_bg)
                    .border_1()
                    .border_color(theme.border)
                    .p(px(SP_XL))
                    .child(
                        div()
                            .text_size(px(TEXT_LG))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(theme.text_primary)
                            .child("Universal Browser Viewport (Phase 6 WebView Placeholder)"),
                    )
                    .child(
                        div()
                            .text_size(px(TEXT_SM))
                            .text_color(theme.text_secondary)
                            .child("Clicking 'Detected Media (2)' docks the Right Inspector Drawer as a flex sibling, preventing WebView2 airspace overlap."),
                    ),
            )
    }

    fn render_watch_view(
        &mut self,
        video_id: &str,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (watch_state, details_opt) = {
            let feed = self.feed.read(cx);
            (feed.watch_state.clone(), feed.watch_details.clone())
        };

        let video = details_opt
            .as_ref()
            .filter(|d| d.item.id == video_id)
            .map(|d| d.item.clone())
            .or_else(|| {
                self.feed
                    .read(cx)
                    .home_videos
                    .iter()
                    .find(|v| v.id == video_id)
                    .cloned()
            })
            .or_else(|| self.nav.read(cx).mini_player_video.clone())
            .unwrap_or_else(|| VideoItem {
                id: video_id.to_string(),
                title: format!("YouTube Video ({video_id})"),
                channel_name: "YouTube".to_string(),
                channel_id: String::new(),
                thumbnail_url: format!("https://i.ytimg.com/vi/{video_id}/hqdefault.jpg"),
                duration_secs: 0,
                views_text: "Loading...".to_string(),
                published_text: String::new(),
                source_url: format!("https://www.youtube.com/watch?v={video_id}"),
                platform: MediaPlatform::YouTube,
            });

        let is_subbed = self.library.read(cx).is_subscribed(&video.channel_id);
        let video_for_sub = video.clone();
        let video_for_picker = video.clone();
        let chan_id = video.channel_id.clone();

        let thumb_preview = render_cached_thumbnail(
            self,
            &video.thumbnail_url,
            320.0,
            Some(video.formatted_duration()),
            cx,
        );

        let desc_text = details_opt
            .as_ref()
            .map(|d| d.description.chars().take(400).collect::<String>())
            .unwrap_or_default();
        let likes_meta = details_opt
            .as_ref()
            .and_then(|d| d.likes_text.clone())
            .unwrap_or_default();
        let related_items = details_opt
            .as_ref()
            .map(|d| d.related.iter().take(6).cloned().collect::<Vec<_>>())
            .unwrap_or_default();

        let mut root = div()
            .flex()
            .flex_col()
            .gap(px(SP_LG))
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(px(320.0))
                    .rounded(px(RADIUS_LG))
                    .overflow_hidden()
                    .border_1()
                    .border_color(theme.border)
                    .child(thumb_preview)
                    .child(
                        div()
                            .absolute()
                            .bottom(px(12.0))
                            .left(px(12.0))
                            .px(px(10.0))
                            .py(px(4.0))
                            .rounded(px(RADIUS_SM))
                            .bg(rgb(0x0B0D12))
                            .text_size(px(TEXT_XS))
                            .text_color(rgb(0xFFFFFF))
                            .child("Native Video Player arrives in Phase 5 · Live metadata & formats ready"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .p(px(SP_LG))
                    .rounded(px(RADIUS_MD))
                    .bg(theme.card_bg)
                    .border_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(px(TEXT_LG))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(theme.text_primary)
                                    .child(video.title),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .id("watch-chan-link")
                                            .text_size(px(TEXT_SM))
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(theme.accent)
                                            .cursor_pointer()
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    if !chan_id.is_empty() {
                                                        this.open_channel(chan_id.clone(), cx);
                                                    }
                                                }),
                                            )
                                            .child(video.channel_name),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(TEXT_SM))
                                            .text_color(theme.text_secondary)
                                            .child(if likes_meta.is_empty() {
                                                format!("· {} · {}", video.views_text, video.published_text)
                                            } else {
                                                format!(
                                                    "· {} · {} · {}",
                                                    video.views_text, likes_meta, video.published_text
                                                )
                                            }),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(SP_SM))
                            .child(
                                div()
                                    .id("btn-watch-subscribe")
                                    .px(px(SP_MD))
                                    .h(px(34.0))
                                    .flex()
                                    .items_center()
                                    .rounded(px(RADIUS_SM))
                                    .bg(if is_subbed {
                                        theme.status_active
                                    } else {
                                        theme.surface_bg
                                    })
                                    .border_1()
                                    .border_color(if is_subbed {
                                        theme.status_active
                                    } else {
                                        theme.border
                                    })
                                    .cursor_pointer()
                                    .text_size(px(TEXT_SM))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(if is_subbed {
                                        theme.accent_text
                                    } else {
                                        theme.text_primary
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            this.toggle_subscription(&video_for_sub, cx);
                                        }),
                                    )
                                    .child(if is_subbed { "✓ Subscribed" } else { "+ Subscribe" }),
                            )
                            .child(
                                div()
                                    .id("btn-watch-download")
                                    .px(px(SP_MD))
                                    .h(px(34.0))
                                    .flex()
                                    .items_center()
                                    .rounded(px(RADIUS_SM))
                                    .bg(theme.accent)
                                    .hover(|s| s.bg(theme.accent_hover))
                                    .cursor_pointer()
                                    .text_size(px(TEXT_SM))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(theme.accent_text)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            this.open_format_picker(video_for_picker.clone(), cx);
                                        }),
                                    )
                                    .child("↓ Download Formats"),
                            ),
                    ),
            );

        if let LoadState::Error(err) = watch_state {
            let vid_retry = video_id.to_string();
            root = root.child(render_error_card(
                "Could not load full video details",
                err,
                "watch-retry-btn",
                move |this, cx| this.load_watch_details(vid_retry.clone(), true, cx),
                cx,
            ));
        } else if !desc_text.is_empty() {
            root = root.child(
                div()
                    .p(px(SP_MD))
                    .rounded(px(RADIUS_MD))
                    .bg(theme.card_bg)
                    .border_1()
                    .border_color(theme.border)
                    .text_size(px(TEXT_SM))
                    .text_color(theme.text_secondary)
                    .child(desc_text),
            );
        }

        if !related_items.is_empty() {
            let mut rel_rows = Vec::with_capacity(related_items.len());
            for (idx, rel) in related_items.into_iter().enumerate() {
                let rel_watch = rel.clone();
                let rel_dl = rel.clone();
                let rel_dur = rel.formatted_duration();
                rel_rows.push(
                    div()
                        .id(("watch-rel", idx))
                        .p(px(SP_SM))
                        .rounded(px(RADIUS_SM))
                        .bg(theme.card_bg)
                        .border_1()
                        .border_color(theme.border)
                        .hover(move |s| s.border_color(theme.accent))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(SP_MD))
                        .child(
                            div()
                                .id(("watch-rel-open", idx))
                                .flex_1()
                                .min_w_0()
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        this.open_watch_video(rel_watch.clone(), cx);
                                    }),
                                )
                                .child(
                                    div()
                                        .text_size(px(TEXT_SM))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(theme.text_primary)
                                        .child(rel.title),
                                )
                                .child(
                                    div()
                                        .text_size(px(TEXT_XS))
                                        .text_color(theme.text_muted)
                                        .child(format!(
                                            "{} · {} · {}",
                                            rel.channel_name,
                                            rel.views_text,
                                            rel_dur
                                        )),
                                ),
                        )
                        .child(
                            div()
                                .id(("watch-rel-dl", idx))
                                .px(px(10.0))
                                .py(px(5.0))
                                .rounded(px(RADIUS_SM))
                                .bg(theme.accent)
                                .text_size(px(TEXT_XS))
                                .text_color(theme.accent_text)
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        this.handle_quick_download(rel_dl.clone(), cx);
                                    }),
                                )
                                .child("↓"),
                        ),
                );
            }

            root = root.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(SP_SM))
                    .child(
                        div()
                            .text_size(px(TEXT_BASE))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(theme.text_primary)
                            .child("Related Videos"),
                    )
                    .children(rel_rows),
            );
        }

        root
    }

    fn render_downloads_view(&self, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let tasks = self.downloads.read(cx).tasks.clone();

        div()
            .flex()
            .flex_col()
            .gap(px(SP_LG))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(TEXT_XL))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(theme.text_primary)
                            .child(format!("Downloads ({})", tasks.len())),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(SP_SM))
                            .child(
                                div()
                                    .id("btn-dl-clear-completed")
                                    .px(px(SP_MD))
                                    .h(px(30.0))
                                    .flex()
                                    .items_center()
                                    .rounded(px(RADIUS_SM))
                                    .bg(theme.card_bg)
                                    .border_1()
                                    .border_color(theme.border)
                                    .hover(|s| s.bg(theme.card_hover_bg))
                                    .cursor_pointer()
                                    .text_size(px(TEXT_XS + 1.0))
                                    .text_color(theme.text_primary)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.clear_completed_downloads(cx);
                                        }),
                                    )
                                    .child("Clear Completed"),
                            ),
                    ),
            )
            .child(if tasks.is_empty() {
                self.render_empty_state(
                    "No downloads in queue",
                    "Queue any video from Home, the Format Picker, or the Media Sniffer — downloads persist in SQLite.",
                    theme,
                )
                .into_any_element()
            } else {
                let mut rows = Vec::with_capacity(tasks.len());
                for (idx, task) in tasks.into_iter().enumerate() {
                    let ratio = task.progress_ratio();
                    let pct = (ratio * 100.0).round() as u32;
                    let task_id = task.id;
                    let status_color = match task.status {
                        DownloadStatus::Downloading | DownloadStatus::Completed => {
                            theme.status_active
                        }
                        DownloadStatus::Muxing | DownloadStatus::Paused => theme.status_warning,
                        DownloadStatus::Failed(_) => theme.status_error,
                        DownloadStatus::Queued => theme.text_secondary,
                    };
                    let action_label = match task.status {
                        DownloadStatus::Downloading => Some("Pause"),
                        DownloadStatus::Paused | DownloadStatus::Queued => Some("Resume"),
                        _ => None,
                    };

                    rows.push(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(SP_SM))
                            .p(px(SP_LG))
                            .rounded(px(RADIUS_MD))
                            .bg(theme.card_bg)
                            .border_1()
                            .border_color(theme.border)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(2.0))
                                            .child(
                                                div()
                                                    .text_size(px(TEXT_BASE))
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(theme.text_primary)
                                                    .child(task.title),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(TEXT_XS))
                                                    .text_color(theme.text_secondary)
                                                    .child(format!(
                                                        "{} · {}",
                                                        task.format_label, task.output_path
                                                    )),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(SP_SM))
                                            .child(
                                                div()
                                                    .text_size(px(TEXT_SM))
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(status_color)
                                                    .child(task.status.label()),
                                            )
                                            .when_some(action_label, |el, lbl| {
                                                el.child(
                                                    div()
                                                        .id(SharedString::from(format!(
                                                            "dl-toggle-{idx}"
                                                        )))
                                                        .px(px(10.0))
                                                        .py(px(4.0))
                                                        .rounded(px(RADIUS_SM))
                                                        .bg(theme.surface_bg)
                                                        .border_1()
                                                        .border_color(theme.border)
                                                        .hover(|s| s.bg(theme.card_hover_bg))
                                                        .cursor_pointer()
                                                        .text_size(px(TEXT_XS))
                                                        .text_color(theme.text_primary)
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(move |this, _, _, cx| {
                                                                this.toggle_pause_persisted_download(
                                                                    task_id, cx,
                                                                );
                                                            }),
                                                        )
                                                        .child(lbl),
                                                )
                                            })
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "dl-remove-{idx}"
                                                    )))
                                                    .px(px(10.0))
                                                    .py(px(4.0))
                                                    .rounded(px(RADIUS_SM))
                                                    .bg(theme.surface_bg)
                                                    .border_1()
                                                    .border_color(theme.border)
                                                    .hover(|s| s.bg(theme.card_hover_bg))
                                                    .cursor_pointer()
                                                    .text_size(px(TEXT_XS))
                                                    .text_color(theme.status_error)
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |this, _, _, cx| {
                                                            this.delete_persisted_download(
                                                                task_id, cx,
                                                            );
                                                        }),
                                                    )
                                                    .child("Remove"),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .h(px(6.0))
                                    .rounded(px(999.0))
                                    .bg(theme.surface_bg)
                                    .overflow_hidden()
                                    .child(div().h_full().w(relative(ratio)).bg(status_color)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .text_size(px(TEXT_XS))
                                    .text_color(theme.text_secondary)
                                    .child(format!(
                                        "{} / {} ({pct}%)",
                                        format_bytes(task.bytes_downloaded),
                                        task.total_bytes
                                            .map(format_bytes)
                                            .unwrap_or_else(|| "Queued".to_string())
                                    ))
                                    .child(if task.speed_bytes_per_sec > 0 {
                                        format!(
                                            "{} · {} threads",
                                            format_speed(task.speed_bytes_per_sec),
                                            task.active_threads
                                        )
                                    } else {
                                        "Idle".to_string()
                                    }),
                            ),
                    );
                }
                div()
                    .flex()
                    .flex_col()
                    .gap(px(SP_MD))
                    .children(rows)
                    .into_any_element()
            })
    }

    fn render_empty_state(
        &self,
        title: &'static str,
        subtitle: &'static str,
        theme: Theme,
    ) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(SP_SM))
            .p(px(SP_XL * 1.5))
            .rounded(px(RADIUS_LG))
            .bg(theme.card_bg)
            .border_1()
            .border_color(theme.border)
            .child(
                div()
                    .text_size(px(TEXT_LG))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child(title),
            )
            .child(
                div()
                    .text_size(px(TEXT_SM))
                    .text_color(theme.text_secondary)
                    .child(subtitle),
            )
    }

    fn render_generic_route_view(&self, route: &AppRoute, theme: Theme) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap(px(SP_MD))
            .p(px(SP_XL))
            .rounded(px(RADIUS_LG))
            .bg(theme.card_bg)
            .border_1()
            .border_color(theme.border)
            .child(
                div()
                    .text_size(px(TEXT_XL))
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(theme.text_primary)
                    .child(route.title()),
            )
            .child(
                div()
                    .text_size(px(TEXT_BASE))
                    .text_color(theme.text_secondary)
                    .child("Styled route placeholder — ready to connect to YouTube / local media services in upcoming phases."),
            )
    }

    // --- Zone 4: Docked Contextual Inspector Drawer (340px, flex sibling) ---

    fn render_inspector_drawer(
        &mut self,
        mode: &InspectorMode,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let header_title = match mode {
            InspectorMode::FormatPicker(_) => "Format Picker",
            InspectorMode::MediaSniffer => "Media Sniffer",
            InspectorMode::QuickQueue => "Quick Queue",
            InspectorMode::Closed => "",
        };

        div()
            .flex()
            .flex_col()
            .w(px(340.0))
            .flex_shrink_0()
            .bg(theme.surface_bg)
            .border_l_1()
            .border_color(theme.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .h(px(48.0))
                    .px(px(SP_LG))
                    .border_b_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .text_size(px(TEXT_BASE))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(theme.text_primary)
                            .child(header_title),
                    )
                    .child(
                        div()
                            .id("btn-close-inspector")
                            .px(px(8.0))
                            .py(px(4.0))
                            .rounded(px(RADIUS_SM))
                            .bg(theme.card_bg)
                            .hover(|s| s.bg(theme.card_hover_bg))
                            .cursor_pointer()
                            .text_size(px(TEXT_XS))
                            .text_color(theme.text_secondary)
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.nav.update(cx, |nav, cx| nav.close_inspector(cx));
                                }),
                            )
                            .child("✕ Esc"),
                    ),
            )
            .child(
                div()
                    .id("inspector-scroll")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(px(SP_LG))
                    .gap(px(SP_MD))
                    .child(match mode {
                        InspectorMode::FormatPicker(video) => {
                            self.render_format_picker(video, theme, cx).into_any_element()
                        }
                        InspectorMode::MediaSniffer => {
                            self.render_media_sniffer(theme, cx).into_any_element()
                        }
                        InspectorMode::QuickQueue => {
                            self.render_quick_queue(theme, cx).into_any_element()
                        }
                        InspectorMode::Closed => div().into_any_element(),
                    }),
            )
    }

    fn render_format_picker(
        &mut self,
        video: &VideoItem,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let is_video_tab = self.format_tab == FormatTab::Video;
        let (picker_state, picker_details) = {
            let feed = self.feed.read(cx);
            let matches_video = feed.picker_video_id.as_deref() == Some(video.id.as_str());
            if matches_video {
                (feed.picker_state.clone(), feed.picker_details.clone())
            } else {
                (LoadState::Idle, None)
            }
        };

        let all_formats: Vec<StreamFormat> = picker_details
            .as_ref()
            .map(|d| d.formats.clone())
            .unwrap_or_default();

        let filtered_formats: Vec<StreamFormat> = all_formats
            .iter()
            .filter(|f| f.is_audio_only == !is_video_tab)
            .cloned()
            .collect();

        let active_video = picker_details
            .as_ref()
            .map(|d| d.item.clone())
            .unwrap_or_else(|| video.clone());

        let selected_fmt = all_formats
            .iter()
            .find(|f| f.format_id == self.selected_format_id)
            .or_else(|| filtered_formats.first())
            .or_else(|| all_formats.first())
            .cloned();

        let thumb_el = render_cached_thumbnail(
            self,
            &active_video.thumbnail_url,
            152.0,
            Some(active_video.formatted_duration()),
            cx,
        );

        let all_for_video_tab = all_formats.clone();
        let all_for_audio_tab = all_formats.clone();

        let mut content = div()
            .flex()
            .flex_col()
            .gap(px(SP_MD))
            .child(
                div()
                    .w_full()
                    .rounded(px(RADIUS_MD))
                    .overflow_hidden()
                    .border_1()
                    .border_color(theme.border)
                    .child(thumb_el),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(SP_XS))
                    .child(
                        div()
                            .text_size(px(TEXT_XS))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(theme.text_secondary)
                            .child("OUTPUT TITLE"),
                    )
                    .child(self.picker_title_input.clone()),
            )
            .child(
                div()
                    .flex()
                    .gap(px(SP_SM))
                    .child(
                        div()
                            .id("tab-video")
                            .flex_1()
                            .h(px(32.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(RADIUS_SM))
                            .bg(if is_video_tab {
                                theme.accent
                            } else {
                                theme.card_bg
                            })
                            .cursor_pointer()
                            .text_size(px(TEXT_SM))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(if is_video_tab {
                                theme.accent_text
                            } else {
                                theme.text_secondary
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.format_tab = FormatTab::Video;
                                    if let Some(f) =
                                        all_for_video_tab.iter().find(|f| !f.is_audio_only)
                                    {
                                        this.selected_format_id = f.format_id.clone();
                                    }
                                    cx.notify();
                                }),
                            )
                            .child("Video"),
                    )
                    .child(
                        div()
                            .id("tab-audio")
                            .flex_1()
                            .h(px(32.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(RADIUS_SM))
                            .bg(if !is_video_tab {
                                theme.accent
                            } else {
                                theme.card_bg
                            })
                            .cursor_pointer()
                            .text_size(px(TEXT_SM))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(if !is_video_tab {
                                theme.accent_text
                            } else {
                                theme.text_secondary
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.format_tab = FormatTab::Audio;
                                    if let Some(f) =
                                        all_for_audio_tab.iter().find(|f| f.is_audio_only)
                                    {
                                        this.selected_format_id = f.format_id.clone();
                                    }
                                    cx.notify();
                                }),
                            )
                            .child("Audio Only"),
                    ),
            );

        // Live format list / loading / error state
        let formats_section = match picker_state {
            LoadState::Loading => div()
                .p(px(SP_MD))
                .rounded(px(RADIUS_SM))
                .bg(theme.card_bg)
                .border_1()
                .border_color(theme.border)
                .text_size(px(TEXT_SM))
                .text_color(theme.text_secondary)
                .child("Extracting live YouTube stream formats via RustyPipe...")
                .into_any_element(),
            LoadState::Error(err) => {
                let vid_retry = video.id.clone();
                render_error_card(
                    "Format extraction failed",
                    err,
                    "picker-retry-btn",
                    move |this, cx| this.load_picker_details(vid_retry.clone(), true, cx),
                    cx,
                )
            }
            _ if filtered_formats.is_empty() => div()
                .p(px(SP_MD))
                .rounded(px(RADIUS_SM))
                .bg(theme.card_bg)
                .border_1()
                .border_color(theme.border)
                .text_size(px(TEXT_XS))
                .text_color(theme.text_muted)
                .child(if video.platform == MediaPlatform::YouTube {
                    "No streams available for this tab (YouTube may require BotGuard/PO token for this video). You can still queue using default settings."
                } else {
                    "Direct stream URL ready to queue."
                })
                .into_any_element(),
            _ => {
                let mut rows = Vec::with_capacity(filtered_formats.len());
                for (i, fmt) in filtered_formats.into_iter().enumerate() {
                    let is_selected = selected_fmt
                        .as_ref()
                        .map(|s| s.format_id == fmt.format_id)
                        .unwrap_or(false);
                    let fmt_id = fmt.format_id.clone();
                    let codec_info = fmt
                        .codec
                        .clone()
                        .unwrap_or_else(|| fmt.container.clone());

                    let mut title_row = div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(px(TEXT_SM + 1.0))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(theme.text_primary)
                                .child(format!("{} · {}", fmt.label, fmt.container)),
                        );

                    if fmt.needs_muxing {
                        title_row = title_row.child(
                            div()
                                .px(px(5.0))
                                .py(px(1.0))
                                .rounded(px(4.0))
                                .bg(theme.badge_bg)
                                .text_size(px(10.0))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(theme.status_warning)
                                .child("Mux"),
                        );
                    }

                    rows.push(
                        div()
                            .id(SharedString::from(format!("fmt-row-{i}")))
                            .flex()
                            .items_center()
                            .justify_between()
                            .p(px(SP_MD))
                            .rounded(px(RADIUS_SM))
                            .bg(if is_selected {
                                theme.card_hover_bg
                            } else {
                                theme.card_bg
                            })
                            .border_1()
                            .border_color(if is_selected {
                                theme.accent
                            } else {
                                theme.border
                            })
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.selected_format_id = fmt_id.clone();
                                    cx.notify();
                                }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(title_row)
                                    .child(
                                        div()
                                            .text_size(px(TEXT_XS))
                                            .text_color(theme.text_secondary)
                                            .child(format!(
                                                "{codec_info} · {}",
                                                if fmt.needs_muxing {
                                                    "Adaptive + Best Audio"
                                                } else {
                                                    "Direct stream"
                                                }
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(TEXT_XS))
                                    .text_color(theme.text_secondary)
                                    .child(fmt.formatted_size()),
                            ),
                    );
                }

                div()
                    .flex()
                    .flex_col()
                    .gap(px(SP_SM))
                    .children(rows)
                    .into_any_element()
            }
        };

        content = content.child(formats_section);

        let source_url_now = active_video.source_url.clone();
        let source_url_queue = active_video.source_url.clone();
        let fmt_now = selected_fmt.clone();
        let fmt_queue = selected_fmt;

        content.child(
            div()
                .flex()
                .flex_row()
                .gap(px(SP_SM))
                .child(
                    div()
                        .id("btn-download-now")
                        .flex_1()
                        .h(px(38.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(RADIUS_SM))
                        .bg(theme.accent)
                        .hover(|s| s.bg(theme.accent_hover))
                        .cursor_pointer()
                        .text_size(px(TEXT_SM))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(theme.accent_text)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                let custom_title =
                                    this.picker_title_input.read(cx).value().to_string();
                                let title = if custom_title.trim().is_empty() {
                                    "Untitled Media".to_string()
                                } else {
                                    custom_title
                                };
                                if let Some(f) = &fmt_now {
                                    let ext = f.container.to_ascii_lowercase();
                                    this.enqueue_persisted_download_with_streams(
                                        title,
                                        source_url_now.clone(),
                                        format!("{} · {}", f.label, f.container),
                                        &f.label,
                                        &ext,
                                        f.filesize_bytes,
                                        f.video_url.clone(),
                                        f.audio_url.clone(),
                                        cx,
                                    );
                                } else {
                                    let q = this.settings.read(cx).settings.default_video_quality.clone();
                                    this.enqueue_persisted_download_with_streams(
                                        title,
                                        source_url_now.clone(),
                                        format!("{q} · MP4"),
                                        &q,
                                        "mp4",
                                        None,
                                        None,
                                        None,
                                        cx,
                                    );
                                }
                                this.nav.update(cx, |nav, cx| {
                                    nav.set_inspector(InspectorMode::QuickQueue, cx);
                                });
                            }),
                        )
                        .child("Download Now"),
                )
                .child(
                    div()
                        .id("btn-add-to-queue")
                        .px(px(12.0))
                        .h(px(38.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(RADIUS_SM))
                        .bg(theme.card_bg)
                        .border_1()
                        .border_color(theme.border)
                        .hover(|s| s.bg(theme.card_hover_bg))
                        .cursor_pointer()
                        .text_size(px(TEXT_SM))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(theme.text_primary)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                let custom_title =
                                    this.picker_title_input.read(cx).value().to_string();
                                let title = if custom_title.trim().is_empty() {
                                    "Untitled Media".to_string()
                                } else {
                                    custom_title
                                };
                                if let Some(f) = &fmt_queue {
                                    let ext = f.container.to_ascii_lowercase();
                                    this.enqueue_persisted_download_with_streams(
                                        title,
                                        source_url_queue.clone(),
                                        format!("{} · {}", f.label, f.container),
                                        &f.label,
                                        &ext,
                                        f.filesize_bytes,
                                        f.video_url.clone(),
                                        f.audio_url.clone(),
                                        cx,
                                    );
                                } else {
                                    let q = this.settings.read(cx).settings.default_video_quality.clone();
                                    this.enqueue_persisted_download_with_streams(
                                        title,
                                        source_url_queue.clone(),
                                        format!("{q} · MP4"),
                                        &q,
                                        "mp4",
                                        None,
                                        None,
                                        None,
                                        cx,
                                    );
                                }
                            }),
                        )
                        .child("+ Queue"),
                ),
        )
    }

    fn render_media_sniffer(&self, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap(px(SP_MD))
            .child(
                div()
                    .text_size(px(TEXT_SM))
                    .text_color(theme.text_secondary)
                    .child("Intercepted network streams (clicking Download queues and persists to SQLite):"),
            )
            .children(self.detected_media.iter().enumerate().map(|(i, media)| {
                let title = media.title_hint.clone();
                let url = media.url.clone();
                let format_label = format!(
                    "{} · {}",
                    media.media_type.badge(),
                    media.quality_hint.as_deref().unwrap_or("Auto")
                );

                div()
                    .flex()
                    .flex_col()
                    .gap(px(SP_SM))
                    .p(px(SP_MD))
                    .rounded(px(RADIUS_MD))
                    .bg(theme.card_bg)
                    .border_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .px(px(6.0))
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .bg(theme.badge_bg)
                                    .text_size(px(TEXT_XS))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(theme.status_active)
                                    .child(media.media_type.badge()),
                            )
                            .child(
                                div()
                                    .text_size(px(TEXT_XS))
                                    .text_color(theme.text_secondary)
                                    .child(
                                        media
                                            .size_bytes
                                            .map(format_bytes)
                                            .unwrap_or_else(|| "Stream".to_string()),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(TEXT_SM + 1.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(theme.text_primary)
                            .child(media.title_hint.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(TEXT_XS))
                            .text_color(theme.text_muted)
                            .child(media.quality_hint.clone().unwrap_or_default()),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("btn-sniff-dl-{i}")))
                            .h(px(30.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(RADIUS_SM))
                            .bg(theme.accent)
                            .hover(|s| s.bg(theme.accent_hover))
                            .cursor_pointer()
                            .text_size(px(TEXT_SM))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(theme.accent_text)
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.enqueue_persisted_download(
                                        title.clone(),
                                        url.clone(),
                                        format_label.clone(),
                                        cx,
                                    );
                                }),
                            )
                            .child("Add to Queue"),
                    )
            }))
    }

    fn render_quick_queue(&self, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let tasks = self.downloads.read(cx).tasks.clone();

        div()
            .flex()
            .flex_col()
            .gap(px(SP_SM))
            .child(if tasks.is_empty() {
                div()
                    .p(px(SP_MD))
                    .rounded(px(RADIUS_SM))
                    .bg(theme.card_bg)
                    .border_1()
                    .border_color(theme.border)
                    .text_size(px(TEXT_SM))
                    .text_color(theme.text_secondary)
                    .child("Queue is empty. Add a download from Home or Media Sniffer.")
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(SP_SM))
                    .children(tasks.into_iter().map(|task| {
                        let ratio = task.progress_ratio();
                        let pct = (ratio * 100.0).round() as u32;
                        let bar_color = match task.status {
                            DownloadStatus::Downloading | DownloadStatus::Completed => {
                                theme.status_active
                            }
                            DownloadStatus::Muxing | DownloadStatus::Paused => theme.status_warning,
                            DownloadStatus::Failed(_) => theme.status_error,
                            DownloadStatus::Queued => theme.text_muted,
                        };

                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .p(px(SP_MD))
                            .rounded(px(RADIUS_SM))
                            .bg(theme.card_bg)
                            .border_1()
                            .border_color(theme.border)
                            .child(
                                div()
                                    .text_size(px(TEXT_SM))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(theme.text_primary)
                                    .child(task.title),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .h(px(5.0))
                                    .rounded(px(999.0))
                                    .bg(theme.surface_bg)
                                    .overflow_hidden()
                                    .child(div().h_full().w(relative(ratio)).bg(bar_color)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .text_size(px(TEXT_XS))
                                    .text_color(theme.text_secondary)
                                    .child(format!("{} · {pct}%", task.status.label()))
                                    .child(if task.speed_bytes_per_sec > 0 {
                                        format_speed(task.speed_bytes_per_sec)
                                    } else {
                                        task.format_label
                                    }),
                            )
                    }))
                    .into_any_element()
            })
            .child(
                div()
                    .id("btn-open-all-downloads")
                    .mt(px(SP_SM))
                    .h(px(32.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(RADIUS_SM))
                    .bg(theme.card_bg)
                    .border_1()
                    .border_color(theme.border)
                    .hover(|s| s.bg(theme.card_hover_bg))
                    .cursor_pointer()
                    .text_size(px(TEXT_SM))
                    .text_color(theme.text_primary)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.nav
                                .update(cx, |nav, cx| nav.navigate(AppRoute::Downloads, cx));
                        }),
                    )
                    .child("Open Full Downloads View →"),
            )
    }

    // --- Zone 5: Persistent Bottom Bar (32px Status Bar / 68px Mini-Player) ---

    fn render_bottom_bar(&self, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let nav = self.nav.read(cx);
        let dl = self.downloads.read(cx);
        let agg_speed = format_speed(dl.aggregate_speed_bytes_per_sec());
        let active_count = dl.active_count();
        let queued_count = dl.queued_or_active_count();
        let bridge_status = nav.bridge_status.clone();
        let mini_video = nav.mini_player_video.clone();
        let is_playing = nav.mini_player_playing;

        if let Some(video) = mini_video {
            let expand_id = video.id.clone();
            div()
                .flex()
                .items_center()
                .justify_between()
                .h(px(68.0))
                .px(px(SP_LG))
                .bg(theme.surface_bg)
                .border_t_1()
                .border_color(theme.border)
                .flex_shrink_0()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(SP_MD))
                        .child(
                            div()
                                .w(px(72.0))
                                .h(px(44.0))
                                .rounded(px(RADIUS_SM))
                                .bg(theme.thumb_bg)
                                .border_1()
                                .border_color(theme.border)
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(TEXT_XS))
                                .text_color(theme.accent)
                                .child(if is_playing { "▶" } else { "❚❚" }),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(TEXT_SM + 1.0))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(theme.text_primary)
                                        .child(video.title),
                                )
                                .child(
                                    div()
                                        .text_size(px(TEXT_XS))
                                        .text_color(theme.text_secondary)
                                        .child(format!(
                                            "{} · {}",
                                            video.channel_name,
                                            if is_playing { "Playing" } else { "Paused" }
                                        )),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(SP_SM))
                        .child(
                            div()
                                .id("btn-mini-playpause")
                                .px(px(SP_MD))
                                .h(px(32.0))
                                .flex()
                                .items_center()
                                .rounded(px(RADIUS_SM))
                                .bg(theme.accent)
                                .hover(|s| s.bg(theme.accent_hover))
                                .cursor_pointer()
                                .text_size(px(TEXT_SM))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(theme.accent_text)
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.nav.update(cx, |nav, cx| {
                                            nav.toggle_mini_player_playback(cx);
                                        });
                                    }),
                                )
                                .child(if is_playing { "Pause" } else { "Play" }),
                        )
                        .child(
                            div()
                                .id("btn-mini-expand")
                                .px(px(SP_MD))
                                .h(px(32.0))
                                .flex()
                                .items_center()
                                .rounded(px(RADIUS_SM))
                                .bg(theme.card_bg)
                                .border_1()
                                .border_color(theme.border)
                                .hover(|s| s.bg(theme.card_hover_bg))
                                .cursor_pointer()
                                .text_size(px(TEXT_SM))
                                .text_color(theme.text_primary)
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        let id = expand_id.clone();
                                        this.nav.update(cx, |nav, cx| {
                                            nav.navigate(AppRoute::Watch(id), cx);
                                        });
                                    }),
                                )
                                .child("Expand"),
                        )
                        .child(
                            div()
                                .id("btn-mini-close")
                                .px(px(10.0))
                                .h(px(32.0))
                                .flex()
                                .items_center()
                                .rounded(px(RADIUS_SM))
                                .bg(theme.card_bg)
                                .hover(|s| s.bg(theme.card_hover_bg))
                                .cursor_pointer()
                                .text_size(px(TEXT_SM))
                                .text_color(theme.text_secondary)
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.nav
                                            .update(cx, |nav, cx| nav.close_mini_player(cx));
                                    }),
                                )
                                .child("✕"),
                        ),
                )
                .child(self.render_speed_pill(agg_speed, active_count, queued_count, theme, cx))
                .into_any_element()
        } else {
            div()
                .flex()
                .items_center()
                .justify_between()
                .h(px(32.0))
                .px(px(SP_MD))
                .bg(theme.surface_bg)
                .border_t_1()
                .border_color(theme.border)
                .flex_shrink_0()
                .child(self.render_speed_pill(agg_speed, active_count, queued_count, theme, cx))
                .child(
                    div()
                        .id("btn-status-tokio-pill")
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .px(px(8.0))
                        .py(px(2.0))
                        .rounded(px(4.0))
                        .hover(|s| s.bg(theme.card_bg))
                        .cursor_pointer()
                        .text_size(px(TEXT_XS))
                        .text_color(theme.text_secondary)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| this.trigger_tokio_smoke_test(cx)),
                        )
                        .child(
                            div()
                                .w(px(7.0))
                                .h(px(7.0))
                                .rounded(px(999.0))
                                .bg(theme.status_active),
                        )
                        .child(bridge_status),
                )
                .into_any_element()
        }
    }

    fn render_speed_pill(
        &self,
        agg_speed: String,
        active_count: usize,
        queued_count: usize,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let label = if active_count > 0 {
            format!("↓ {agg_speed} · {active_count} active")
        } else if queued_count > 0 {
            format!("↓ Idle · {queued_count} queued")
        } else {
            "↓ Idle · 0 active".to_string()
        };

        div()
            .id("btn-status-queue-pill")
            .flex()
            .items_center()
            .gap(px(6.0))
            .px(px(8.0))
            .py(px(2.0))
            .rounded(px(4.0))
            .hover(|s| s.bg(theme.card_bg))
            .cursor_pointer()
            .text_size(px(TEXT_XS))
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(theme.text_primary)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    let is_queue =
                        matches!(this.nav.read(cx).inspector, InspectorMode::QuickQueue);
                    this.nav.update(cx, |nav, cx| {
                        if is_queue {
                            nav.close_inspector(cx);
                        } else {
                            nav.set_inspector(InspectorMode::QuickQueue, cx);
                        }
                    });
                }),
            )
            .child(label)
    }
}

impl Render for AppShell {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *Theme::global(cx);
        let nav = self.nav.read(cx);
        let inspector = nav.inspector.clone();
        let toasts = nav.toasts.clone();

        div()
            .id("media-hub-root")
            .key_context("MediaHub")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::on_close_inspector))
            .on_action(cx.listener(Self::on_toggle_sidebar))
            .on_action(cx.listener(Self::on_open_downloads))
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(theme.canvas_bg)
            .text_color(theme.text_primary)
            .child(self.render_omni_bar(theme, cx))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .child(self.render_sidebar(theme, cx))
                    .child(self.render_main_stage(theme, cx))
                    .when(inspector.is_open(), |el| {
                        el.child(self.render_inspector_drawer(&inspector, theme, cx))
                    }),
            )
            .child(self.render_bottom_bar(theme, cx))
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
    }
}

fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
