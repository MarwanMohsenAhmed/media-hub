//! UI state: navigation route, per-screen load states, and the
//! collections screens render. Pure data plus small helpers; all
//! fetching and persistence happens through the engines.

#![allow(dead_code)]

use std::collections::HashMap;
use std::path::{Path, PathBuf};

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
    pub thumb_cache_bytes: u64,
}

impl UiState {
    pub fn from_startup(bundle: StartupBundle) -> Self {
        let downloads = bundle
            .downloads
            .iter()
            .map(|stored| stored_to_job(stored, &bundle.settings.download_dir))
            .collect();
        Self {
            route: Route::Home,
            sidebar_collapsed: false,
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
            thumb_cache_bytes: 0,
        }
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
