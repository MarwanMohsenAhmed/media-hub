//! UI state: navigation route, per-screen load states, and the
//! collections screens render. Pure data plus small helpers; all
//! fetching and persistence happens through the engines.

#![allow(dead_code)]

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::theme::{
    CanvasTheme, LogoStyle, ShellThemePreset, SidebarStyle, TopbarTheme, WindowButtonsStyle,
};
use crate::ui::components::ios_button::{
    DISCLOSURE_BOUNCE, DISCLOSURE_DURATION, SEGMENT_BOUNCE, SEGMENT_DURATION, Spring1D,
};
use mh_downloader::types::{DownloadJob, JobStatus, ProbedMedia, QualityPreset};
use mh_storage::types::{StoredDownload, StoredHistoryItem, StoredSettings, StoredSubscription};
use mh_tools::{InstallProgress, ToolKind, ToolchainSnapshot};
use mh_youtube::{
    ChannelInfo, FeedCategory, PageCursor, Paged, PlaylistInfo, SearchFilter, SearchItem,
    VideoCard, VideoInfo,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    Home,
    Search { query: String },
    Watch { video_id: String },
    ExternalUrl { url: String },
    Channel { channel_ref: String },
    Playlist { playlist_id: String },
    Downloads,
    Library,
    Settings,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub enum LoadState<T> {
    #[default]
    Idle,
    Loading,
    Ready(T),
    Error(String),
}

impl<T> LoadState<T> {
    pub fn is_loading(&self) -> bool {
        matches!(self, Self::Loading)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolActionFeedback {
    UpToDate,
    Installed,
    Updated,
    NeedsApproval,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Toast {
    pub kind: ToastKind,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DownloadTab {
    #[default]
    All,
    Active,
    Completed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LibraryTab {
    #[default]
    History,
    Subscriptions,
}

/// Everything loaded concurrently at bootstrap.
pub struct StartupBundle {
    pub settings: StoredSettings,
    pub history: Vec<StoredHistoryItem>,
    pub subscriptions: Vec<StoredSubscription>,
    pub downloads: Vec<StoredDownload>,
    pub toolchain: ToolchainSnapshot,
}

pub struct UiState {
    pub route: Route,
    pub sidebar_collapsed: bool,
    /// Split Apple WWDC23 damped harmonic oscillator springs:
    /// underdamped for geometry (width/thumb), critically damped (bounce=0) for opacity.
    pub sidebar_spring: Spring1D,
    pub sidebar_opacity_spring: Spring1D,
    pub switch_check_updates_spring: Spring1D,
    pub switch_auto_ytdlp_spring: Spring1D,
    pub toast: Option<Toast>,
    pub feed: LoadState<Paged<VideoCard>>,
    pub feed_category: FeedCategory,
    pub feed_cursor: Option<PageCursor>,
    pub feed_loading_more: bool,
    pub search: LoadState<Paged<SearchItem>>,
    pub search_query: String,
    pub search_filter: SearchFilter,
    pub search_cursor: Option<PageCursor>,
    pub channel_cursor: Option<PageCursor>,
    pub channel_loading_more: bool,
    pub playlist_cursor: Option<PageCursor>,
    pub playlist_loading_more: bool,
    pub watch: LoadState<VideoInfo>,
    pub watch_desc_expanded: bool,
    pub probe: LoadState<ProbedMedia>,
    pub channel: LoadState<ChannelInfo>,
    pub playlist: LoadState<PlaylistInfo>,
    pub downloads: Vec<DownloadJob>,
    pub download_tab: DownloadTab,
    pub library_tab: LibraryTab,
    pub history: Vec<StoredHistoryItem>,
    pub subscriptions: Vec<StoredSubscription>,
    pub settings: StoredSettings,
    pub toolchain: ToolchainSnapshot,
    pub tool_installs: HashMap<ToolKind, InstallProgress>,
    pub tool_updates: HashMap<ToolKind, String>,
    pub tool_feedback: HashMap<ToolKind, ToolActionFeedback>,
    pub toolchain_checking: bool,
    pub updates_checking: bool,
    pub updates_last_result: Option<String>,
    pub recently_queued: HashSet<String>,
    pub loading_bar_progress: f32,
    pub skeleton_pulse: bool,
    pub thumb_cache_bytes: u64,
    pub appearance_customize_expanded: bool,
    pub customize_spring: Spring1D,
    pub button_springs: HashMap<String, Spring1D>,
    pub hover_springs: HashMap<String, Spring1D>,
    pub seg_theme_spring: Spring1D,
    pub seg_lang_spring: Spring1D,
    pub seg_concurrent_spring: Spring1D,
}

impl UiState {
    pub fn from_startup(bundle: StartupBundle) -> Self {
        let downloads = bundle
            .downloads
            .iter()
            .map(|stored| stored_to_job(stored, &bundle.settings.download_dir))
            .collect();
        let check_init = if bundle.settings.check_tool_updates {
            1.0
        } else {
            0.0
        };
        let auto_init = if bundle.settings.auto_update_ytdlp {
            1.0
        } else {
            0.0
        };
        let is_custom_theme = ShellThemePreset::detect(
            CanvasTheme::from_key(&bundle.settings.canvas_theme),
            TopbarTheme::from_key(&bundle.settings.topbar_theme),
            LogoStyle::from_key(&bundle.settings.logo_style),
            SidebarStyle::from_key(&bundle.settings.sidebar_style),
            WindowButtonsStyle::from_key(&bundle.settings.window_buttons_style),
        )
        .is_none();
        let seg_theme_init = if bundle.settings.dark_mode { 0.0 } else { 1.0 };
        let seg_lang_init = if bundle.settings.language_code == "ar" {
            1.0
        } else {
            0.0
        };
        let seg_conc_init = bundle.settings.max_concurrent_downloads.saturating_sub(1).min(4) as f32;
        Self {
            route: Route::Home,
            sidebar_collapsed: false,
            sidebar_spring: Spring1D::new(1.0, 0.34, 0.14),
            sidebar_opacity_spring: Spring1D::new(1.0, 0.24, 0.0),
            switch_check_updates_spring: Spring1D::new(check_init, 0.32, 0.15),
            switch_auto_ytdlp_spring: Spring1D::new(auto_init, 0.32, 0.15),
            toast: None,
            feed: LoadState::Idle,
            feed_category: FeedCategory::Trending,
            feed_cursor: None,
            feed_loading_more: false,
            search: LoadState::Idle,
            search_query: String::new(),
            search_filter: SearchFilter::All,
            search_cursor: None,
            channel_cursor: None,
            channel_loading_more: false,
            playlist_cursor: None,
            playlist_loading_more: false,
            watch: LoadState::Idle,
            watch_desc_expanded: false,
            probe: LoadState::Idle,
            channel: LoadState::Idle,
            playlist: LoadState::Idle,
            downloads,
            download_tab: DownloadTab::All,
            library_tab: LibraryTab::History,
            history: bundle.history,
            subscriptions: bundle.subscriptions,
            settings: bundle.settings,
            toolchain: bundle.toolchain,
            tool_installs: HashMap::new(),
            tool_updates: HashMap::new(),
            tool_feedback: HashMap::new(),
            toolchain_checking: false,
            updates_checking: false,
            updates_last_result: None,
            recently_queued: HashSet::new(),
            loading_bar_progress: 0.0,
            skeleton_pulse: false,
            thumb_cache_bytes: 0,
            appearance_customize_expanded: is_custom_theme,
            customize_spring: Spring1D::new(
                if is_custom_theme { 1.0 } else { 0.0 },
                DISCLOSURE_DURATION,
                DISCLOSURE_BOUNCE,
            ),
            button_springs: HashMap::new(),
            hover_springs: HashMap::new(),
            seg_theme_spring: Spring1D::new(seg_theme_init, SEGMENT_DURATION, SEGMENT_BOUNCE),
            seg_lang_spring: Spring1D::new(seg_lang_init, SEGMENT_DURATION, SEGMENT_BOUNCE),
            seg_concurrent_spring: Spring1D::new(seg_conc_init, SEGMENT_DURATION, SEGMENT_BOUNCE),
        }
    }

    /// True whenever any page fetch, pagination, probe, or tool
    /// check/install is in flight — drives the YouTube top slider.
    pub fn is_any_loading(&self) -> bool {
        self.feed.is_loading()
            || self.feed_loading_more
            || self.search.is_loading()
            || self.channel.is_loading()
            || self.channel_loading_more
            || self.playlist.is_loading()
            || self.playlist_loading_more
            || self.watch.is_loading()
            || self.probe.is_loading()
            || self.toolchain_checking
            || self.updates_checking
            || !self.tool_installs.is_empty()
    }

    /// True while any spring-interpolated UI control (sidebar or iOS switches)
    /// has not yet settled on its target value.
    pub fn has_active_spring_anims(&self) -> bool {
        !self.sidebar_spring.is_settled()
            || !self.sidebar_opacity_spring.is_settled()
            || !self.switch_check_updates_spring.is_settled()
            || !self.switch_auto_ytdlp_spring.is_settled()
            || !self.customize_spring.is_settled()
            || !self.seg_theme_spring.is_settled()
            || !self.seg_lang_spring.is_settled()
            || !self.seg_concurrent_spring.is_settled()
            || self.button_springs.values().any(|s| !s.is_settled())
            || self.hover_springs.values().any(|s| !s.is_settled())
    }

    pub fn active_download_count(&self) -> usize {
        self.downloads
            .iter()
            .filter(|job| {
                matches!(
                    job.status,
                    JobStatus::Queued | JobStatus::Downloading | JobStatus::Merging
                )
            })
            .count()
    }

    pub fn is_subscribed(&self, channel_id: &str) -> bool {
        self.subscriptions
            .iter()
            .any(|sub| sub.channel_id == channel_id)
    }

    pub fn upsert_job(&mut self, job: DownloadJob) {
        if let Some(existing) = self.downloads.iter_mut().find(|item| item.id == job.id) {
            *existing = job;
        } else {
            self.downloads.insert(0, job);
        }
    }
}

fn stored_to_job(stored: &StoredDownload, fallback_dir: &Path) -> DownloadJob {
    let output_path = stored.output_path.as_ref().map(PathBuf::from);
    let output_dir = output_path
        .as_ref()
        .and_then(|path| path.parent().map(PathBuf::from))
        .unwrap_or_else(|| fallback_dir.to_path_buf());
    DownloadJob {
        id: stored.id.clone(),
        url: stored.source_url.clone(),
        title: stored.title.clone(),
        channel_name: stored.channel_name.clone(),
        thumbnail_url: stored.thumbnail_url.clone(),
        preset: QualityPreset::from_key(&stored.preset),
        output_dir,
        // Interrupted work restarts paused, never phantom-active.
        status: match JobStatus::from_str_lossy(&stored.status) {
            JobStatus::Queued | JobStatus::Downloading | JobStatus::Merging => JobStatus::Paused,
            other => other,
        },
        progress: stored.progress,
        downloaded_bytes: stored.downloaded_bytes,
        total_bytes: stored.total_bytes,
        speed_bps: 0,
        eta_secs: None,
        output_path,
        error: stored.error_message.clone(),
        options: Default::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bundle() -> StartupBundle {
        StartupBundle {
            settings: StoredSettings::default(),
            history: Vec::new(),
            subscriptions: vec![StoredSubscription {
                channel_id: "UC1".to_string(),
                name: "Chan".to_string(),
                avatar_url: String::new(),
                subscribed_at: 0,
            }],
            downloads: Vec::new(),
            toolchain: ToolchainSnapshot::default(),
        }
    }

    #[test]
    fn helpers_count_subscribe_and_upsert() {
        let mut state = UiState::from_startup(bundle());
        assert!(state.is_subscribed("UC1"));
        assert!(!state.is_subscribed("UC2"));
        assert_eq!(state.active_download_count(), 0);
        assert!(!state.is_any_loading());
        assert!(!state.has_active_spring_anims());
        state.sidebar_spring.set_target(0.0);
        assert!(state.has_active_spring_anims());
        state.feed = LoadState::Loading;
        assert!(state.is_any_loading());
        let job = DownloadJob {
            id: "job-1".to_string(),
            url: "https://youtu.be/x".to_string(),
            title: String::new(),
            channel_name: String::new(),
            thumbnail_url: String::new(),
            preset: QualityPreset::Video1080p,
            output_dir: PathBuf::from("/tmp"),
            status: JobStatus::Downloading,
            progress: 0.5,
            downloaded_bytes: 10,
            total_bytes: Some(20),
            speed_bps: 1,
            eta_secs: Some(10),
            output_path: None,
            error: None,
            options: Default::default(),
        };
        state.upsert_job(job.clone());
        assert_eq!(state.active_download_count(), 1);
        let mut done = job;
        done.status = JobStatus::Completed;
        state.upsert_job(done);
        assert_eq!(state.downloads.len(), 1);
        assert_eq!(state.active_download_count(), 0);
    }
}
