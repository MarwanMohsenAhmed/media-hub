use std::path::PathBuf;

use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

/// Shared domain error type for MediaHub core services.
#[derive(Debug, Error)]
pub enum CoreError {
    #[error("invalid URL or input: {0}")]
    InvalidInput(String),

    #[error("resource not found: {0}")]
    NotFound(String),

    #[error("service not yet implemented: {0}")]
    NotImplemented(&'static str),

    #[error("storage error: {0}")]
    Storage(String),

    #[error("network error: {0}")]
    Network(String),

    #[error("download error: {0}")]
    Download(String),
}

/// Top-level navigation routes rendered inside the Main Stage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AppRoute {
    Home,
    Subscriptions,
    WatchLater,
    Search(String),
    Watch(String),
    Channel(String),
    Playlist(String),
    Browser,
    Downloads,
    Library,
    Settings,
}

impl AppRoute {
    pub fn title(&self) -> String {
        match self {
            AppRoute::Home => "Home".to_string(),
            AppRoute::Subscriptions => "Subscriptions".to_string(),
            AppRoute::WatchLater => "Watch Later".to_string(),
            AppRoute::Search(q) => format!("Search: {q}"),
            AppRoute::Watch(id) => format!("Watch ({id})"),
            AppRoute::Channel(id) => format!("Channel ({id})"),
            AppRoute::Playlist(id) => format!("Playlist ({id})"),
            AppRoute::Browser => "Universal Browser".to_string(),
            AppRoute::Downloads => "Downloads".to_string(),
            AppRoute::Library => "Local Library".to_string(),
            AppRoute::Settings => "Settings".to_string(),
        }
    }
}

/// Supported source platforms for media items.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MediaPlatform {
    YouTube,
    TikTok,
    Instagram,
    X,
    Facebook,
    Reddit,
    Twitch,
    Generic,
}

impl MediaPlatform {
    pub fn label(&self) -> &'static str {
        match self {
            MediaPlatform::YouTube => "YouTube",
            MediaPlatform::TikTok => "TikTok",
            MediaPlatform::Instagram => "Instagram",
            MediaPlatform::X => "X",
            MediaPlatform::Facebook => "Facebook",
            MediaPlatform::Reddit => "Reddit",
            MediaPlatform::Twitch => "Twitch",
            MediaPlatform::Generic => "Web",
        }
    }
}

/// Home feed category pills for anonymous YouTube discovery.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FeedCategory {
    Trending,
    Music,
    Gaming,
    News,
    Tech,
}

impl FeedCategory {
    pub const ALL: [FeedCategory; 5] = [
        FeedCategory::Trending,
        FeedCategory::Music,
        FeedCategory::Gaming,
        FeedCategory::News,
        FeedCategory::Tech,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            FeedCategory::Trending => "Trending",
            FeedCategory::Music => "Music",
            FeedCategory::Gaming => "Gaming",
            FeedCategory::News => "News",
            FeedCategory::Tech => "Tech",
        }
    }
}

/// Search item-type filter tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SearchFilter {
    All,
    Videos,
    Channels,
    Playlists,
}

impl SearchFilter {
    pub const ALL: [SearchFilter; 4] = [
        SearchFilter::All,
        SearchFilter::Videos,
        SearchFilter::Channels,
        SearchFilter::Playlists,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            SearchFilter::All => "All",
            SearchFilter::Videos => "Videos",
            SearchFilter::Channels => "Channels",
            SearchFilter::Playlists => "Playlists",
        }
    }
}

/// Unified media item representation across feeds, watch views, and pickers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoItem {
    pub id: String,
    pub title: String,
    pub channel_name: String,
    pub channel_id: String,
    pub thumbnail_url: String,
    pub duration_secs: u64,
    pub views_text: String,
    pub published_text: String,
    pub source_url: String,
    pub platform: MediaPlatform,
}

impl VideoItem {
    /// Formats `duration_secs` into `MM:SS`, `HH:MM:SS`, or `LIVE` when 0 for live streams.
    pub fn formatted_duration(&self) -> String {
        if self.duration_secs == 0 {
            return "LIVE".to_string();
        }
        let hours = self.duration_secs / 3600;
        let minutes = (self.duration_secs % 3600) / 60;
        let seconds = self.duration_secs % 60;
        if hours > 0 {
            format!("{hours}:{minutes:02}:{seconds:02}")
        } else {
            format!("{minutes}:{seconds:02}")
        }
    }
}

/// Polymorphic search result returned by `YouTubeService::search`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SearchResultItem {
    Video(VideoItem),
    Channel {
        channel_id: String,
        name: String,
        avatar_url: String,
        subscriber_count: Option<String>,
        description: String,
    },
    Playlist {
        playlist_id: String,
        title: String,
        channel_name: String,
        thumbnail_url: String,
        video_count: Option<u64>,
    },
}

/// Full video metadata, stream formats, and related videos for Watch & Format Picker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoDetails {
    pub item: VideoItem,
    pub description: String,
    pub likes_text: Option<String>,
    pub subscriber_count_text: Option<String>,
    pub formats: Vec<StreamFormat>,
    pub related: Vec<VideoItem>,
}

/// YouTube channel profile and uploaded videos list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelPage {
    pub channel_id: String,
    pub name: String,
    pub avatar_url: String,
    pub banner_url: Option<String>,
    pub subscriber_count: Option<String>,
    pub description: String,
    pub videos: Vec<VideoItem>,
}

/// YouTube playlist metadata and ordered video list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaylistPage {
    pub playlist_id: String,
    pub title: String,
    pub channel_name: String,
    pub video_count: Option<u64>,
    pub videos: Vec<VideoItem>,
}

/// Persisted channel subscription entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubscriptionItem {
    pub channel_id: String,
    pub channel_name: String,
    pub channel_url: String,
    pub avatar_url: String,
    pub subscribed_at: i64,
}

/// Persisted watch history entry with playback resume position.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub video: VideoItem,
    pub last_position_secs: u64,
    pub watched_at: i64,
}

/// Persistent application settings stored in SQLite.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppSettings {
    pub download_dir: String,
    pub filename_template: String,
    pub default_video_quality: String,
    pub default_audio_format: String,
    pub one_click_download: bool,
    pub max_concurrent_downloads: u8,
    pub max_threads_per_download: u8,
    pub dark_mode: bool,
    pub clipboard_monitor: bool,
    pub auto_mux_ffmpeg: bool,
    #[serde(default = "default_true")]
    pub enable_ytdlp_fallback: bool,
    #[serde(default = "default_true")]
    pub auto_check_updates: bool,
    #[serde(default = "default_true")]
    pub auto_update_tools: bool,
    #[serde(default)]
    pub onboarding_completed: bool,
}

fn default_true() -> bool {
    true
}

impl Default for AppSettings {
    fn default() -> Self {
        let download_dir = directories::UserDirs::new()
            .and_then(|u| {
                u.download_dir()
                    .map(|p| p.join("MediaHub").to_string_lossy().into_owned())
            })
            .unwrap_or_else(|| "./Downloads/MediaHub".to_string());

        Self {
            download_dir,
            filename_template: "{title} [{quality}].{ext}".to_string(),
            default_video_quality: "1080p".to_string(),
            default_audio_format: "MP3 320kbps".to_string(),
            one_click_download: false,
            max_concurrent_downloads: 3,
            max_threads_per_download: 8,
            dark_mode: true,
            clipboard_monitor: true,
            auto_mux_ffmpeg: true,
            enable_ytdlp_fallback: true,
            auto_check_updates: true,
            auto_update_tools: true,
            onboarding_completed: false,
        }
    }
}

impl AppSettings {
    /// Clamps numeric settings into their valid runtime bounds.
    pub fn sanitized(mut self) -> Self {
        self.max_concurrent_downloads = self.max_concurrent_downloads.clamp(1, 8);
        self.max_threads_per_download = self.max_threads_per_download.clamp(1, 16);
        self
    }

    /// Formats an output filename using `filename_template` and safe filesystem characters.
    pub fn render_output_filename(&self, title: &str, quality: &str, ext: &str) -> String {
        self.render_output_filename_with_channel(title, "", quality, ext)
    }

    /// Formats an output filename supporting `{title}`, `{channel}`, `{quality}`, and `{ext}`.
    pub fn render_output_filename_with_channel(
        &self,
        title: &str,
        channel: &str,
        quality: &str,
        ext: &str,
    ) -> String {
        let sanitize = |s: &str, fallback: &str| -> String {
            let cleaned: String = s
                .chars()
                .map(|c| match c {
                    '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
                    c if c.is_control() => '_',
                    c => c,
                })
                .collect();
            let trimmed = cleaned.trim().trim_matches('.');
            if trimmed.is_empty() {
                fallback.to_string()
            } else {
                trimmed.chars().take(120).collect()
            }
        };

        let clean_title = sanitize(title, "media");
        let clean_channel = sanitize(channel, "MediaHub");
        let clean_quality = sanitize(quality, "best");
        let clean_ext = ext.trim().trim_start_matches('.').to_ascii_lowercase();
        let clean_ext = if clean_ext.is_empty() {
            "mp4".to_string()
        } else {
            clean_ext
        };

        self.filename_template
            .replace("{title}", &clean_title)
            .replace("{channel}", &clean_channel)
            .replace("{quality}", &clean_quality)
            .replace("{ext}", &clean_ext)
    }
}

/// Contextual state for the docked Right Inspector Drawer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum InspectorMode {
    Closed,
    FormatPicker(VideoItem),
    MediaSniffer,
    QuickQueue,
}

impl InspectorMode {
    pub fn is_open(&self) -> bool {
        !matches!(self, InspectorMode::Closed)
    }
}

/// Available downloadable stream format for a video/audio asset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamFormat {
    pub format_id: String,
    pub label: String,
    pub container: String,
    pub is_audio_only: bool,
    pub needs_muxing: bool,
    pub filesize_bytes: Option<u64>,
    pub bitrate_kbps: Option<u32>,
    #[serde(default)]
    pub video_url: Option<String>,
    #[serde(default)]
    pub audio_url: Option<String>,
    #[serde(default)]
    pub mime_type: String,
    #[serde(default)]
    pub width: Option<u32>,
    #[serde(default)]
    pub height: Option<u32>,
    #[serde(default)]
    pub fps: Option<u32>,
    #[serde(default)]
    pub codec: Option<String>,
    #[serde(default)]
    pub headers: Vec<(String, String)>,
    #[serde(default)]
    pub media_type: Option<DetectedMediaType>,
}

impl StreamFormat {
    pub fn formatted_size(&self) -> String {
        match self.filesize_bytes {
            Some(bytes) if bytes > 0 => format_bytes(bytes),
            _ => "Unknown size".to_string(),
        }
    }
}

/// Media stream container/manifest protocol detected by the browser sniffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum DetectedMediaType {
    #[default]
    Mp4,
    Hls,
    Dash,
    Audio,
}

impl DetectedMediaType {
    pub fn badge(&self) -> &'static str {
        match self {
            DetectedMediaType::Mp4 => "MP4",
            DetectedMediaType::Hls => "HLS (.m3u8)",
            DetectedMediaType::Dash => "DASH (.mpd)",
            DetectedMediaType::Audio => "Audio",
        }
    }
}

/// Stream candidate intercepted from the Universal Browser.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectedMedia {
    pub id: Uuid,
    pub url: String,
    pub title_hint: String,
    pub media_type: DetectedMediaType,
    pub quality_hint: Option<String>,
    pub size_bytes: Option<u64>,
    pub headers: Vec<(String, String)>,
    pub cookies: Option<String>,
}

/// Lifecycle state of a download task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DownloadStatus {
    Queued,
    Downloading,
    Paused,
    Muxing,
    Completed,
    Failed(String),
}

impl DownloadStatus {
    pub fn is_active(&self) -> bool {
        matches!(self, DownloadStatus::Downloading | DownloadStatus::Muxing)
    }

    pub fn label(&self) -> String {
        match self {
            DownloadStatus::Queued => "Queued".to_string(),
            DownloadStatus::Downloading => "Downloading".to_string(),
            DownloadStatus::Paused => "Paused".to_string(),
            DownloadStatus::Muxing => "Muxing".to_string(),
            DownloadStatus::Completed => "Completed".to_string(),
            DownloadStatus::Failed(reason) => format!("Failed: {reason}"),
        }
    }
}

/// Active, queued, or completed download job.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadTask {
    pub id: Uuid,
    pub title: String,
    pub source_url: String,
    pub output_path: String,
    pub format_label: String,
    pub status: DownloadStatus,
    pub bytes_downloaded: u64,
    pub total_bytes: Option<u64>,
    pub speed_bytes_per_sec: u64,
    pub active_threads: u8,
    #[serde(default)]
    pub video_stream_url: Option<String>,
    #[serde(default)]
    pub audio_stream_url: Option<String>,
    #[serde(default)]
    pub headers: Vec<(String, String)>,
    #[serde(default)]
    pub cookies: Option<String>,
    #[serde(default)]
    pub thumbnail_url: Option<String>,
    #[serde(default)]
    pub is_audio_only: bool,
    #[serde(default)]
    pub needs_muxing: bool,
    #[serde(default)]
    pub media_type: Option<DetectedMediaType>,
}

impl DownloadTask {
    /// Returns download progress in `0.0..=1.0`.
    pub fn progress_ratio(&self) -> f32 {
        if matches!(self.status, DownloadStatus::Completed) {
            return 1.0;
        }
        match self.total_bytes {
            Some(total) if total > 0 => {
                (self.bytes_downloaded as f64 / total as f64).clamp(0.0, 1.0) as f32
            }
            _ => 0.0,
        }
    }
}

/// Throttled real-time progress and status event emitted by `core-downloader`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadProgressEvent {
    pub task_id: Uuid,
    pub status: DownloadStatus,
    pub bytes_downloaded: u64,
    pub total_bytes: Option<u64>,
    pub speed_bytes_per_sec: u64,
    pub active_threads: u8,
    pub eta_secs: Option<u64>,
    #[serde(default)]
    pub output_path: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
}

/// Classification outcome produced by `core-router::classify_input`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RouteAction {
    OpenYouTubeVideo(String),
    OpenYouTubePlaylist(String),
    SearchYouTube(String),
    DirectMediaDownload(String),
    OpenInBrowserSniffer(String),
}

/// Human-readable byte formatter (e.g., `12.4 MB`).
pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;

    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

/// Human-readable speed formatter (e.g., `12.4 MB/s`).
pub fn format_speed(bytes_per_sec: u64) -> String {
    format!("{}/s", format_bytes(bytes_per_sec))
}

/// Human-readable ETA formatter (e.g., `14s`, `3m 12s`, `1h 05m`).
pub fn format_eta(secs: u64) -> String {
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        let m = secs / 60;
        let s = secs % 60;
        format!("{m}m {s:02}s")
    } else {
        let h = secs / 3600;
        let m = (secs % 3600) / 60;
        format!("{h}h {m:02}m")
    }
}

/// Human-readable count formatter (e.g., `1.4M`, `284K`, `950`).
pub fn format_compact_count(count: u64) -> String {
    if count >= 1_000_000_000 {
        format!("{:.1}B", count as f64 / 1_000_000_000.0)
    } else if count >= 1_000_000 {
        format!("{:.1}M", count as f64 / 1_000_000.0)
    } else if count >= 1_000 {
        format!("{:.1}K", count as f64 / 1_000.0)
    } else {
        count.to_string()
    }
}

/// Returns MediaHub's managed binary directory (`<app_data_dir>/bin/`).
pub fn managed_bin_dir() -> PathBuf {
    if let Some(proj) = ProjectDirs::from("com", "MediaHub", "MediaHub") {
        return proj.data_dir().join("bin");
    }
    PathBuf::from(".mediahub").join("bin")
}

/// External runtime tools/libraries managed by MediaHub.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ManagedToolId {
    YtDlp,
    Ffmpeg,
    Deno,
    BotGuard,
}

impl ManagedToolId {
    pub const ALL: [ManagedToolId; 4] = [
        ManagedToolId::YtDlp,
        ManagedToolId::Ffmpeg,
        ManagedToolId::Deno,
        ManagedToolId::BotGuard,
    ];

    pub fn display_name(self) -> &'static str {
        match self {
            ManagedToolId::YtDlp => "yt-dlp",
            ManagedToolId::Ffmpeg => "FFmpeg",
            ManagedToolId::Deno => "Deno",
            ManagedToolId::BotGuard => "rustypipe-botguard",
        }
    }
}

/// Lifecycle stages emitted while checking, downloading, extracting, or verifying a managed tool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolUpdateStage {
    CheckingVersion,
    Downloading {
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
        speed_bytes_per_sec: u64,
    },
    Extracting,
    Verifying,
    UpToDate {
        version: Option<String>,
    },
    Completed {
        version: Option<String>,
    },
    Failed(String),
}

/// Progress update emitted during managed library install/update operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolProgressEvent {
    pub tool: ManagedToolId,
    pub stage: ToolUpdateStage,
}

impl ToolProgressEvent {
    pub fn is_finished(&self) -> bool {
        matches!(
            self.stage,
            ToolUpdateStage::UpToDate { .. }
                | ToolUpdateStage::Completed { .. }
                | ToolUpdateStage::Failed(_)
        )
    }

    pub fn is_active(&self) -> bool {
        !self.is_finished()
    }

    /// Returns normalized progress (`0.0..=1.0`) when determinate, or `None` when indeterminate.
    pub fn progress_ratio(&self) -> Option<f32> {
        match &self.stage {
            ToolUpdateStage::CheckingVersion => None,
            ToolUpdateStage::Downloading {
                downloaded_bytes,
                total_bytes: Some(total),
                ..
            } if *total > 0 => Some((*downloaded_bytes as f32 / *total as f32).clamp(0.0, 1.0)),
            ToolUpdateStage::Downloading { .. } => None,
            ToolUpdateStage::Extracting => Some(0.92),
            ToolUpdateStage::Verifying => Some(0.97),
            ToolUpdateStage::UpToDate { .. } | ToolUpdateStage::Completed { .. } => Some(1.0),
            ToolUpdateStage::Failed(_) => Some(0.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_progress_ratio_handles_determinate_and_indeterminate() {
        let ev_check = ToolProgressEvent {
            tool: ManagedToolId::YtDlp,
            stage: ToolUpdateStage::CheckingVersion,
        };
        assert_eq!(ev_check.progress_ratio(), None);
        assert!(ev_check.is_active());

        let ev_dl_unknown = ToolProgressEvent {
            tool: ManagedToolId::Deno,
            stage: ToolUpdateStage::Downloading {
                downloaded_bytes: 512_000,
                total_bytes: None,
                speed_bytes_per_sec: 100_000,
            },
        };
        assert_eq!(ev_dl_unknown.progress_ratio(), None);

        let ev_dl = ToolProgressEvent {
            tool: ManagedToolId::Ffmpeg,
            stage: ToolUpdateStage::Downloading {
                downloaded_bytes: 50,
                total_bytes: Some(200),
                speed_bytes_per_sec: 100,
            },
        };
        assert_eq!(ev_dl.progress_ratio(), Some(0.25));

        let ev_done = ToolProgressEvent {
            tool: ManagedToolId::BotGuard,
            stage: ToolUpdateStage::Completed {
                version: Some("v0.1.2".into()),
            },
        };
        assert_eq!(ev_done.progress_ratio(), Some(1.0));
        assert!(ev_done.is_finished());
    }
}

/// Severity level for a MediaHub Doctor diagnostic check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DoctorSeverity {
    Pass,
    Warn,
    Fail,
}

/// Optional one-click remediation action attached to a Doctor check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DoctorFixAction {
    None,
    InstallTool(ManagedToolId),
    CreateDownloadDir,
    CleanStaleParts,
}

/// Single diagnostic check result produced by MediaHub Doctor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DoctorCheckItem {
    pub id: &'static str,
    pub title: &'static str,
    pub status: DoctorSeverity,
    pub summary: String,
    pub detail: Option<String>,
    pub fix_action: DoctorFixAction,
}

/// Aggregated MediaHub Doctor report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DoctorReport {
    pub checks: Vec<DoctorCheckItem>,
    pub pass_count: usize,
    pub warn_count: usize,
    pub fail_count: usize,
}

impl DoctorReport {
    pub fn from_checks(checks: Vec<DoctorCheckItem>) -> Self {
        let mut pass_count = 0;
        let mut warn_count = 0;
        let mut fail_count = 0;
        for c in &checks {
            match c.status {
                DoctorSeverity::Pass => pass_count += 1,
                DoctorSeverity::Warn => warn_count += 1,
                DoctorSeverity::Fail => fail_count += 1,
            }
        }
        Self {
            checks,
            pass_count,
            warn_count,
            fail_count,
        }
    }

    pub fn overall_status(&self) -> DoctorSeverity {
        if self.fail_count > 0 {
            DoctorSeverity::Fail
        } else if self.warn_count > 0 {
            DoctorSeverity::Warn
        } else {
            DoctorSeverity::Pass
        }
    }
}

/// Endpoint kind for RustyPipe continuation pagination.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PageEndpoint {
    Browse,
    Search,
    Next,
    MusicBrowse,
    MusicSearch,
    MusicNext,
}

/// Continuation cursor for fetching subsequent YouTube pages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageCursor {
    pub ctoken: String,
    pub endpoint: PageEndpoint,
    pub visitor_data: Option<String>,
}

/// Paginated result carrying items and an optional next-page cursor.
#[derive(Debug, Clone)]
pub struct PagedResult<T> {
    pub items: Vec<T>,
    pub next_cursor: Option<PageCursor>,
}
