//! Central GPUI state stores (`NavStore`, `SettingsStore`, `DownloadStore`, `LibraryStore`,
//! `FeedStore`), `StorageGlobal`, `YouTubeGlobal`, and `DownloadGlobal` (Phase 4).

use std::collections::HashMap;
use std::sync::Arc;

use core_downloader::DownloadManager;
use core_downloader::paths;
use core_storage::SqliteStorage;
use core_types::{
    AppRoute, AppSettings, ChannelPage, DetectedMedia, DetectedMediaType, DownloadProgressEvent,
    DownloadStatus, DownloadTask, FeedCategory, InspectorMode, PageCursor, PlaylistPage,
    SearchFilter, SearchResultItem, SubscriptionItem, VideoDetails, VideoItem,
};
use core_youtube::RustyPipeService;
use gpui::{App, Context, Entity, Global};
use uuid::Uuid;

use crate::theme::ThemeMode;

/// Global wrapper providing access to the initialized `SqliteStorage` engine.
#[derive(Clone)]
pub struct StorageGlobal(pub Arc<SqliteStorage>);

impl Global for StorageGlobal {}

impl StorageGlobal {
    pub fn init(storage: Arc<SqliteStorage>, cx: &mut App) {
        cx.set_global(Self(storage));
    }

    pub fn global(cx: &App) -> Arc<SqliteStorage> {
        cx.global::<Self>().0.clone()
    }
}

/// Global wrapper providing access to the live `RustyPipeService` YouTube engine.
#[derive(Clone)]
pub struct YouTubeGlobal(pub Arc<RustyPipeService>);

impl Global for YouTubeGlobal {}

impl YouTubeGlobal {
    pub fn init(service: Arc<RustyPipeService>, cx: &mut App) {
        cx.set_global(Self(service));
    }

    pub fn global(cx: &App) -> Arc<RustyPipeService> {
        cx.global::<Self>().0.clone()
    }
}

/// Global wrapper providing access to the live `DownloadManager` engine (Phase 4).
#[derive(Clone)]
pub struct DownloadGlobal(pub Arc<DownloadManager>);

impl Global for DownloadGlobal {}

impl DownloadGlobal {
    pub fn init(manager: Arc<DownloadManager>, cx: &mut App) {
        cx.set_global(Self(manager));
    }

    pub fn global(cx: &App) -> Arc<DownloadManager> {
        cx.global::<Self>().0.clone()
    }
}

/// Filter tabs for the full Download Manager view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadFilter {
    All,
    Active,
    Queued,
    Completed,
    Failed,
}

impl DownloadFilter {
    pub const ALL: [DownloadFilter; 5] = [
        DownloadFilter::All,
        DownloadFilter::Active,
        DownloadFilter::Queued,
        DownloadFilter::Completed,
        DownloadFilter::Failed,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            DownloadFilter::All => "All",
            DownloadFilter::Active => "Active",
            DownloadFilter::Queued => "Queued",
            DownloadFilter::Completed => "Completed",
            DownloadFilter::Failed => "Failed",
        }
    }
}

/// Filter tabs for the Local Library view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibraryFilter {
    All,
    Video,
    Audio,
}

impl LibraryFilter {
    pub const ALL: [LibraryFilter; 3] = [
        LibraryFilter::All,
        LibraryFilter::Video,
        LibraryFilter::Audio,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            LibraryFilter::All => "All Files",
            LibraryFilter::Video => "Videos",
            LibraryFilter::Audio => "Audio",
        }
    }
}

/// Sort order for Local Library items.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibrarySort {
    Newest,
    Largest,
    Name,
}

impl LibrarySort {
    pub const ALL: [LibrarySort; 3] = [
        LibrarySort::Newest,
        LibrarySort::Largest,
        LibrarySort::Name,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            LibrarySort::Newest => "Newest",
            LibrarySort::Largest => "Largest",
            LibrarySort::Name => "Name",
        }
    }
}

/// Shared Grid / List display mode across collection views.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    Grid,
    List,
}

pub type LibraryViewMode = ViewMode;

/// Snapshot loaded from SQLite during startup hydration.
pub struct InitialHydration {
    pub settings: AppSettings,
    pub downloads: Vec<DownloadTask>,
    pub subscriptions: Vec<SubscriptionItem>,
    pub watch_later: Vec<VideoItem>,
}

/// Generic async fetch lifecycle state for network-backed views.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadState {
    Idle,
    Loading,
    Loaded,
    Error(String),
}

/// Central store holding live YouTube feed, search, channel, playlist, watch, and Format Picker state.
pub struct FeedStore {
    pub category: FeedCategory,
    pub home_state: LoadState,
    pub home_videos: Vec<VideoItem>,
    pub home_next_cursor: Option<PageCursor>,
    pub home_loading_more: bool,

    pub search_query: String,
    pub search_filter: SearchFilter,
    pub search_state: LoadState,
    pub search_results: Vec<SearchResultItem>,
    pub search_next_cursor: Option<PageCursor>,
    pub search_loading_more: bool,

    pub channel_id: Option<String>,
    pub channel_state: LoadState,
    pub channel_page: Option<ChannelPage>,
    pub channel_next_cursor: Option<PageCursor>,
    pub channel_loading_more: bool,

    pub playlist_id: Option<String>,
    pub playlist_state: LoadState,
    pub playlist_page: Option<PlaylistPage>,
    pub playlist_next_cursor: Option<PageCursor>,
    pub playlist_loading_more: bool,

    pub watch_video_id: Option<String>,
    pub watch_state: LoadState,
    pub watch_details: Option<VideoDetails>,

    pub picker_video_id: Option<String>,
    pub picker_state: LoadState,
    pub picker_details: Option<VideoDetails>,
}

impl FeedStore {
    pub fn new() -> Self {
        Self {
            category: FeedCategory::Trending,
            home_state: LoadState::Idle,
            home_videos: Vec::new(),
            home_next_cursor: None,
            home_loading_more: false,

            search_query: String::new(),
            search_filter: SearchFilter::All,
            search_state: LoadState::Idle,
            search_results: Vec::new(),
            search_next_cursor: None,
            search_loading_more: false,

            channel_id: None,
            channel_state: LoadState::Idle,
            channel_page: None,
            channel_next_cursor: None,
            channel_loading_more: false,

            playlist_id: None,
            playlist_state: LoadState::Idle,
            playlist_page: None,
            playlist_next_cursor: None,
            playlist_loading_more: false,

            watch_video_id: None,
            watch_state: LoadState::Idle,
            watch_details: None,

            picker_video_id: None,
            picker_state: LoadState::Idle,
            picker_details: None,
        }
    }
}

/// Severity level for transient toast notifications.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Warning,
}

/// Lightweight toast message displayed above the persistent bottom bar.
#[derive(Debug, Clone)]
pub struct ToastNotification {
    pub id: Uuid,
    pub message: String,
    pub kind: ToastKind,
}

/// Central navigation, shell layout, theme, and mini-player store.
pub struct NavStore {
    pub route: AppRoute,
    pub sidebar_collapsed: bool,
    pub inspector: InspectorMode,
    pub mini_player_video: Option<VideoItem>,
    pub mini_player_playing: bool,
    pub theme_mode: ThemeMode,
    pub toasts: Vec<ToastNotification>,
    pub browser_url: String,
    pub bridge_status: String,
    pub bridge_testing: bool,
}

impl NavStore {
    pub fn new(dark_mode: bool) -> Self {
        Self {
            route: AppRoute::Home,
            sidebar_collapsed: false,
            inspector: InspectorMode::Closed,
            mini_player_video: None,
            mini_player_playing: false,
            theme_mode: if dark_mode {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            },
            toasts: Vec::new(),
            browser_url: "https://www.twitch.tv/directory".to_string(),
            bridge_status: "Tokio Bridge: Ready".to_string(),
            bridge_testing: false,
        }
    }

    pub fn navigate(&mut self, route: AppRoute, cx: &mut Context<Self>) {
        self.route = route;
        cx.notify();
    }

    pub fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.sidebar_collapsed = !self.sidebar_collapsed;
        cx.notify();
    }

    pub fn set_inspector(&mut self, mode: InspectorMode, cx: &mut Context<Self>) {
        self.inspector = mode;
        cx.notify();
    }

    pub fn close_inspector(&mut self, cx: &mut Context<Self>) {
        if self.inspector.is_open() {
            self.inspector = InspectorMode::Closed;
            cx.notify();
        }
    }

    pub fn start_mini_player(&mut self, video: VideoItem, cx: &mut Context<Self>) {
        self.mini_player_video = Some(video);
        self.mini_player_playing = true;
        cx.notify();
    }

    pub fn close_mini_player(&mut self, cx: &mut Context<Self>) {
        self.mini_player_video = None;
        self.mini_player_playing = false;
        cx.notify();
    }

    pub fn push_toast(
        &mut self,
        message: impl Into<String>,
        kind: ToastKind,
        cx: &mut Context<Self>,
    ) -> Uuid {
        let id = Uuid::new_v4();
        self.toasts.push(ToastNotification {
            id,
            message: message.into(),
            kind,
        });
        if self.toasts.len() > 3 {
            self.toasts.remove(0);
        }
        cx.notify();
        id
    }

    pub fn dismiss_toast(&mut self, id: Uuid, cx: &mut Context<Self>) {
        self.toasts.retain(|t| t.id != id);
        cx.notify();
    }
}

/// Persistent application settings entity hydrated from SQLite.
pub struct SettingsStore {
    pub settings: AppSettings,
}

impl SettingsStore {
    pub fn new(settings: AppSettings) -> Self {
        Self { settings }
    }

    pub fn update_settings(&mut self, next: AppSettings, cx: &mut Context<Self>) {
        self.settings = next.sanitized();
        cx.notify();
    }
}

/// Persisted Subscriptions and Watch Later collections hydrated from SQLite.
pub struct LibraryStore {
    pub subscriptions: Vec<SubscriptionItem>,
    pub watch_later: Vec<VideoItem>,
}

impl LibraryStore {
    pub fn new(subscriptions: Vec<SubscriptionItem>, watch_later: Vec<VideoItem>) -> Self {
        Self {
            subscriptions,
            watch_later,
        }
    }

    pub fn is_in_watch_later(&self, video_id: &str) -> bool {
        self.watch_later.iter().any(|v| v.id == video_id)
    }

    pub fn is_subscribed(&self, channel_id: &str) -> bool {
        self.subscriptions.iter().any(|s| s.channel_id == channel_id)
    }

    pub fn add_watch_later(&mut self, item: VideoItem, cx: &mut Context<Self>) {
        self.watch_later.retain(|v| v.id != item.id);
        self.watch_later.insert(0, item);
        cx.notify();
    }

    pub fn remove_watch_later(&mut self, video_id: &str, cx: &mut Context<Self>) {
        self.watch_later.retain(|v| v.id != video_id);
        cx.notify();
    }

    pub fn add_subscription(&mut self, item: SubscriptionItem, cx: &mut Context<Self>) {
        self.subscriptions.retain(|s| s.channel_id != item.channel_id);
        self.subscriptions.insert(0, item);
        cx.notify();
    }

    pub fn remove_subscription(&mut self, channel_id: &str, cx: &mut Context<Self>) {
        self.subscriptions.retain(|s| s.channel_id != channel_id);
        cx.notify();
    }
}

/// Central download queue store hydrated from SQLite and updated by live `DownloadProgressEvent`s.
pub struct DownloadStore {
    pub tasks: Vec<DownloadTask>,
    pub eta_secs: HashMap<Uuid, u64>,
    pub status_messages: HashMap<Uuid, String>,
}

impl DownloadStore {
    pub fn from_persisted(tasks: Vec<DownloadTask>) -> Self {
        Self {
            tasks,
            eta_secs: HashMap::new(),
            status_messages: HashMap::new(),
        }
    }

    pub fn active_count(&self) -> usize {
        self.tasks.iter().filter(|t| t.status.is_active()).count()
    }

    pub fn queued_count(&self) -> usize {
        self.tasks
            .iter()
            .filter(|t| matches!(t.status, DownloadStatus::Queued))
            .count()
    }

    pub fn queued_or_active_count(&self) -> usize {
        self.tasks
            .iter()
            .filter(|t| {
                matches!(
                    t.status,
                    DownloadStatus::Queued | DownloadStatus::Downloading | DownloadStatus::Muxing
                )
            })
            .count()
    }

    pub fn aggregate_speed_bytes_per_sec(&self) -> u64 {
        self.tasks
            .iter()
            .filter(|t| matches!(t.status, DownloadStatus::Downloading))
            .map(|t| t.speed_bytes_per_sec)
            .sum()
    }

    pub fn eta_for(&self, id: Uuid) -> Option<u64> {
        self.eta_secs.get(&id).copied()
    }

    pub fn message_for(&self, id: Uuid) -> Option<&str> {
        self.status_messages.get(&id).map(String::as_str)
    }

    /// Constructs a new `DownloadTask` with collision-safe output path and inserts it at the top.
    #[allow(clippy::too_many_arguments)]
    pub fn create_task(
        &mut self,
        title: String,
        channel: &str,
        source_url: String,
        format_label: String,
        quality_token: &str,
        ext: &str,
        settings: &AppSettings,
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
    ) -> DownloadTask {
        let existing_paths: std::collections::HashSet<String> = self
            .tasks
            .iter()
            .map(|t| t.output_path.to_ascii_lowercase())
            .collect();
        let output_path = paths::resolve_output_path_with_reserved(
            settings,
            &title,
            channel,
            quality_token,
            ext,
            |candidate| {
                candidate.exists()
                    || existing_paths.contains(&candidate.to_string_lossy().to_ascii_lowercase())
            },
        )
        .to_string_lossy()
        .into_owned();

        let task = DownloadTask {
            id: Uuid::new_v4(),
            title,
            source_url,
            output_path,
            format_label,
            status: DownloadStatus::Queued,
            bytes_downloaded: 0,
            total_bytes,
            speed_bytes_per_sec: 0,
            active_threads: 0,
            video_stream_url,
            audio_stream_url,
            headers,
            cookies,
            thumbnail_url,
            is_audio_only,
            needs_muxing,
            media_type,
        };
        self.tasks.insert(0, task.clone());
        cx.notify();
        task
    }

    /// Applies a live throttled `DownloadProgressEvent` from `core-downloader`.
    /// Returns `(updated_task, status_changed)` so the shell can persist and toast transitions.
    pub fn apply_progress_event(
        &mut self,
        ev: &DownloadProgressEvent,
        cx: &mut Context<Self>,
    ) -> Option<(DownloadTask, bool)> {
        let task = self.tasks.iter_mut().find(|t| t.id == ev.task_id)?;
        let status_changed = task.status != ev.status;

        task.status = ev.status.clone();
        task.bytes_downloaded = ev.bytes_downloaded;
        if ev.total_bytes.is_some() {
            task.total_bytes = ev.total_bytes;
        }
        task.speed_bytes_per_sec = ev.speed_bytes_per_sec;
        task.active_threads = ev.active_threads;
        if let Some(ref path) = ev.output_path {
            task.output_path = path.clone();
        }

        if let Some(eta) = ev.eta_secs {
            self.eta_secs.insert(ev.task_id, eta);
        } else {
            self.eta_secs.remove(&ev.task_id);
        }

        if let Some(ref msg) = ev.message {
            self.status_messages.insert(ev.task_id, msg.clone());
        } else if matches!(ev.status, DownloadStatus::Downloading) {
            self.status_messages.remove(&ev.task_id);
        }

        let snapshot = task.clone();
        cx.notify();
        Some((snapshot, status_changed))
    }

    pub fn remove_task(&mut self, id: Uuid, cx: &mut Context<Self>) {
        self.tasks.retain(|t| t.id != id);
        self.eta_secs.remove(&id);
        self.status_messages.remove(&id);
        cx.notify();
    }

    pub fn clear_completed(&mut self, cx: &mut Context<Self>) -> usize {
        let before = self.tasks.len();
        let mut removed_ids = Vec::new();
        self.tasks.retain(|t| {
            let keep = !matches!(t.status, DownloadStatus::Completed);
            if !keep {
                removed_ids.push(t.id);
            }
            keep
        });
        for id in removed_ids {
            self.eta_secs.remove(&id);
            self.status_messages.remove(&id);
        }
        let removed = before.saturating_sub(self.tasks.len());
        cx.notify();
        removed
    }
}

pub type NavStoreEntity = Entity<NavStore>;
pub type SettingsStoreEntity = Entity<SettingsStore>;
pub type DownloadStoreEntity = Entity<DownloadStore>;
pub type LibraryStoreEntity = Entity<LibraryStore>;
pub type FeedStoreEntity = Entity<FeedStore>;

/// Placeholder intercepted streams for the Phase 6 MediaSniffer drawer.
pub fn mock_detected_media() -> Vec<DetectedMedia> {
    vec![
        DetectedMedia {
            id: Uuid::new_v4(),
            url: "https://cdn-edge.example.com/hls/live_1080p/master.m3u8".to_string(),
            title_hint: "Live Stream Capture — Master Playlist".to_string(),
            media_type: DetectedMediaType::Hls,
            quality_hint: Some("1080p · 60fps".to_string()),
            size_bytes: Some(248_000_000),
            headers: vec![("Referer".to_string(), "https://www.twitch.tv/".to_string())],
            cookies: None,
        },
        DetectedMedia {
            id: Uuid::new_v4(),
            url: "https://video.cdn.example.net/clips/clip_720p_h264.mp4".to_string(),
            title_hint: "Embedded Highlight Clip".to_string(),
            media_type: DetectedMediaType::Mp4,
            quality_hint: Some("720p · H.264".to_string()),
            size_bytes: Some(46_800_000),
            headers: vec![("Origin".to_string(), "https://example.net".to_string())],
            cookies: None,
        },
    ]
}
