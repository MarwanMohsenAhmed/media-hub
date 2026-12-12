//! Central GPUI state stores (`NavStore`, `SettingsStore`, `DownloadStore`, `LibraryStore`,
//! `FeedStore`), `StorageGlobal`, and `YouTubeGlobal` (Phase 3).

use std::path::Path;
use std::sync::Arc;

use core_storage::SqliteStorage;
use core_types::{
    AppRoute, AppSettings, ChannelPage, DetectedMedia, DetectedMediaType, DownloadStatus,
    DownloadTask, FeedCategory, InspectorMode, PlaylistPage, SearchFilter, SearchResultItem,
    SubscriptionItem, VideoDetails, VideoItem,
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

    pub search_query: String,
    pub search_filter: SearchFilter,
    pub search_state: LoadState,
    pub search_results: Vec<SearchResultItem>,

    pub channel_id: Option<String>,
    pub channel_state: LoadState,
    pub channel_page: Option<ChannelPage>,

    pub playlist_id: Option<String>,
    pub playlist_state: LoadState,
    pub playlist_page: Option<PlaylistPage>,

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

            search_query: String::new(),
            search_filter: SearchFilter::All,
            search_state: LoadState::Idle,
            search_results: Vec::new(),

            channel_id: None,
            channel_state: LoadState::Idle,
            channel_page: None,

            playlist_id: None,
            playlist_state: LoadState::Idle,
            playlist_page: None,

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
            bridge_status: "Tokio Bridge: Idle".to_string(),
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

    pub fn toggle_mini_player_playback(&mut self, cx: &mut Context<Self>) {
        self.mini_player_playing = !self.mini_player_playing;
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

/// Central download queue store hydrated directly from SQLite (never re-seeded with fake data).
pub struct DownloadStore {
    pub tasks: Vec<DownloadTask>,
}

impl DownloadStore {
    pub fn from_persisted(tasks: Vec<DownloadTask>) -> Self {
        Self { tasks }
    }

    pub fn active_count(&self) -> usize {
        self.tasks.iter().filter(|t| t.status.is_active()).count()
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

    #[allow(clippy::too_many_arguments)]
    pub fn enqueue_task(
        &mut self,
        title: String,
        source_url: String,
        format_label: String,
        quality_token: &str,
        ext: &str,
        settings: &AppSettings,
        total_bytes: Option<u64>,
        video_stream_url: Option<String>,
        audio_stream_url: Option<String>,
        cx: &mut Context<Self>,
    ) -> DownloadTask {
        let filename = settings.render_output_filename(&title, quality_token, ext);
        let output_path = Path::new(&settings.download_dir)
            .join(filename)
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
        };
        self.tasks.insert(0, task.clone());
        cx.notify();
        task
    }

    pub fn remove_task(&mut self, id: Uuid, cx: &mut Context<Self>) {
        self.tasks.retain(|t| t.id != id);
        cx.notify();
    }

    pub fn clear_completed(&mut self, cx: &mut Context<Self>) -> usize {
        let before = self.tasks.len();
        self.tasks
            .retain(|t| !matches!(t.status, DownloadStatus::Completed));
        let removed = before.saturating_sub(self.tasks.len());
        cx.notify();
        removed
    }

    pub fn toggle_pause(&mut self, id: Uuid, cx: &mut Context<Self>) -> Option<DownloadTask> {
        let task = self.tasks.iter_mut().find(|t| t.id == id)?;
        match task.status {
            DownloadStatus::Downloading => {
                task.status = DownloadStatus::Paused;
                task.speed_bytes_per_sec = 0;
            }
            DownloadStatus::Paused | DownloadStatus::Queued => {
                task.status = DownloadStatus::Downloading;
                task.speed_bytes_per_sec = 4_200_000;
                task.active_threads = 6;
            }
            _ => return None,
        }
        let cloned = task.clone();
        cx.notify();
        Some(cloned)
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
