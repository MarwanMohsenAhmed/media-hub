//! Real YouTube browsing, search, channel/playlist, and stream extraction engine
//! powered by `rustypipe` (Phase 3).

pub mod engine_manager;
pub mod fallback;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub use engine_manager::{
    EngineStatus, check_latest_youtube_tool_versions, detect_js_runtime, inspect_engine_status,
    install_or_update_botguard_with_progress, install_or_update_deno_with_progress,
    install_or_update_ytdlp, install_or_update_ytdlp_with_progress, versions_match,
};

use tokio::sync::RwLock;

use anyhow::{Context, Result, anyhow};
use async_channel::Sender;
use async_trait::async_trait;
use core_types::{
    ChannelPage, CoreError, FeedCategory, ManagedToolId, MediaPlatform, PageCursor, PageEndpoint,
    PagedResult, PlaylistPage, SearchFilter, SearchResultItem, StreamFormat, ToolProgressEvent,
    VideoDetails, VideoItem, format_compact_count,
};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use rustypipe::client::{ClientType, RustyPipe};
use rustypipe::model as rp;
use rustypipe::model::paginator::ContinuationEndpoint as RpContinuationEndpoint;
use rustypipe::model::richtext::ToPlaintext;
use rustypipe::param::search_filter::{ItemType, SearchFilter as RpSearchFilter};
use url::Url;

/// Async contract for fetching YouTube feeds, search results, metadata, channels, playlists, and stream formats.
#[async_trait]
pub trait YouTubeService: Send + Sync {
    async fn fetch_feed(&self, category: FeedCategory) -> Result<Vec<VideoItem>>;
    async fn search(&self, query: &str, filter: SearchFilter) -> Result<Vec<SearchResultItem>>;
    async fn get_video_details(&self, video_id: &str) -> Result<VideoDetails>;
    async fn get_channel(&self, channel_id: &str) -> Result<ChannelPage>;
    async fn get_playlist(&self, playlist_id: &str) -> Result<PlaylistPage>;
}

/// Phase 1/2 stub kept for isolated tests where network is disabled.
#[derive(Debug, Default)]
pub struct StubYouTubeService;

#[async_trait]
impl YouTubeService for StubYouTubeService {
    async fn fetch_feed(&self, _category: FeedCategory) -> Result<Vec<VideoItem>> {
        Err(CoreError::NotImplemented("StubYouTubeService::fetch_feed").into())
    }

    async fn search(&self, _query: &str, _filter: SearchFilter) -> Result<Vec<SearchResultItem>> {
        Err(CoreError::NotImplemented("StubYouTubeService::search").into())
    }

    async fn get_video_details(&self, _video_id: &str) -> Result<VideoDetails> {
        Err(CoreError::NotImplemented("StubYouTubeService::get_video_details").into())
    }

    async fn get_channel(&self, _channel_id: &str) -> Result<ChannelPage> {
        Err(CoreError::NotImplemented("StubYouTubeService::get_channel").into())
    }

    async fn get_playlist(&self, _playlist_id: &str) -> Result<PlaylistPage> {
        Err(CoreError::NotImplemented("StubYouTubeService::get_playlist").into())
    }
}

/// Safe fallback visitor data ID used if `www.youtube.com` cannot be reached.
/// Prevents an upstream `.unwrap()` panic in `rustypipe 0.11.4`'s `VisitorDataCache`
/// when `https://music.youtube.com/` is blocked or unreachable.
const FALLBACK_VISITOR_DATA: &str = "CgthZVRCd1dkbTlRWSj3v_miBg==";

/// Live YouTube engine backed by `rustypipe` with persistent local JS-player cache,
/// safe `www.youtube.com` visitor-data resolution, and graceful optional BotGuard detection.
/// Ordered YouTube player clients tried during stream extraction.
/// Clients that do not require BotGuard/PO tokens (`Tv`, `Android`, `Ios`) are tried first.
pub const PLAYER_CLIENT_FALLBACK_ORDER: [ClientType; 5] = [
    ClientType::Tv,
    ClientType::Android,
    ClientType::Ios,
    ClientType::Desktop,
    ClientType::Mobile,
];

#[derive(Clone)]
struct ProbeClients {
    any: reqwest::Client,
    v4: reqwest::Client,
    v6: reqwest::Client,
}

impl ProbeClients {
    fn new() -> Self {
        let any = reqwest::Client::builder()
            .timeout(Duration::from_secs(6))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        let v4 = reqwest::Client::builder()
            .timeout(Duration::from_secs(6))
            .local_address(IpAddr::V4(Ipv4Addr::UNSPECIFIED))
            .build()
            .unwrap_or_else(|_| any.clone());
        let v6 = reqwest::Client::builder()
            .timeout(Duration::from_secs(6))
            .local_address(IpAddr::V6(Ipv6Addr::UNSPECIFIED))
            .build()
            .unwrap_or_else(|_| any.clone());
        Self { any, v4, v6 }
    }

    fn for_url(&self, url: &str) -> &reqwest::Client {
        if let Some(ip_val) = extract_raw_query_param(url, "ip") {
            if ip_val.parse::<Ipv4Addr>().is_ok() {
                return &self.v4;
            }
            if ip_val.parse::<Ipv6Addr>().is_ok() {
                return &self.v6;
            }
        }
        &self.any
    }
}

pub struct RustyPipeService {
    cache_dir: PathBuf,
    client: Arc<RwLock<RustyPipe>>,
    http: reqwest::Client,
    probe_clients: ProbeClients,
    visitor_data: Arc<RwLock<Option<String>>>,
    details_cache: Arc<RwLock<HashMap<String, (Instant, VideoDetails)>>>,
    botguard_enabled: AtomicBool,
    enable_ytdlp_fallback: Arc<AtomicBool>,
}

impl RustyPipeService {
    fn build_rustypipe_client(cache_dir: &PathBuf) -> Result<(RustyPipe, bool)> {
        std::fs::create_dir_all(cache_dir).with_context(|| {
            format!(
                "failed to create rustypipe cache dir {}",
                cache_dir.display()
            )
        })?;

        let botguard_path = engine_manager::detect_botguard_path();
        let botguard_enabled = botguard_path.is_some();

        let mut builder = RustyPipe::builder()
            .storage_dir(cache_dir)
            .visitor_data(FALLBACK_VISITOR_DATA);
        if let Some(bin) = botguard_path {
            builder = builder.botguard_bin(bin);
        } else {
            builder = builder.no_botguard();
        }

        let client = builder
            .build()
            .context("failed to build RustyPipe HTTP client")?;
        Ok((client, botguard_enabled))
    }

    /// Initializes `RustyPipe::builder()` with a persistent cache directory so JS player
    /// signatures survive restarts. Enables `rustypipe-botguard` automatically if found on PATH,
    /// without ever failing startup if absent.
    pub fn new(cache_dir: PathBuf) -> Result<Self> {
        let (client, botguard_enabled) = Self::build_rustypipe_client(&cache_dir)?;

        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(8))
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());

        Ok(Self {
            cache_dir,
            client: Arc::new(RwLock::new(client)),
            http,
            probe_clients: ProbeClients::new(),
            visitor_data: Arc::new(RwLock::new(None)),
            details_cache: Arc::new(RwLock::new(HashMap::new())),
            botguard_enabled: AtomicBool::new(botguard_enabled),
            enable_ytdlp_fallback: Arc::new(AtomicBool::new(true)),
        })
    }

    /// Rebuilds the internal `RustyPipe` client so newly installed `rustypipe-botguard` takes effect live.
    pub async fn reload_client(&self) -> Result<()> {
        let (next_client, bg_enabled) = Self::build_rustypipe_client(&self.cache_dir)?;
        *self.client.write().await = next_client;
        self.botguard_enabled.store(bg_enabled, Ordering::Relaxed);
        Ok(())
    }

    /// Returns whether an external `rustypipe-botguard` binary was detected on PATH or managed bin dir.
    pub fn botguard_enabled(&self) -> bool {
        self.botguard_enabled.load(Ordering::Relaxed)
    }

    /// Toggles automatic Tier 2 `yt-dlp` fallback for stream URL extraction at runtime.
    pub fn set_ytdlp_fallback_enabled(&self, enabled: bool) {
        self.enable_ytdlp_fallback.store(enabled, Ordering::Relaxed);
    }

    /// Returns whether automatic Tier 2 `yt-dlp` fallback is currently enabled.
    pub fn ytdlp_fallback_enabled(&self) -> bool {
        self.enable_ytdlp_fallback.load(Ordering::Relaxed)
    }

    /// Inspects current `yt-dlp`, `deno`, and `rustypipe-botguard` status & versions.
    pub async fn engine_status(&self) -> EngineStatus {
        engine_manager::inspect_engine_status().await
    }

    /// Installs or self-updates the managed `yt-dlp` binary inside `<app_data_dir>/bin/`.
    pub async fn install_or_update_ytdlp(&self) -> Result<EngineStatus> {
        engine_manager::install_or_update_ytdlp().await
    }

    /// Installs or updates a managed YouTube extraction tool (`yt-dlp`, `Deno`, or `BotGuard`)
    /// with live progress reporting, reloading `RustyPipe` automatically if `BotGuard` changed.
    pub async fn install_or_update_tool(
        &self,
        tool: ManagedToolId,
        progress_tx: Option<Sender<ToolProgressEvent>>,
    ) -> Result<EngineStatus> {
        match tool {
            ManagedToolId::YtDlp => {
                engine_manager::install_or_update_ytdlp_with_progress(progress_tx).await
            }
            ManagedToolId::Deno => {
                engine_manager::install_or_update_deno_with_progress(progress_tx).await
            }
            ManagedToolId::BotGuard => {
                let status =
                    engine_manager::install_or_update_botguard_with_progress(progress_tx).await?;
                let _ = self.reload_client().await;
                Ok(status)
            }
            ManagedToolId::Ffmpeg => Err(anyhow!("FFmpeg is managed by core-downloader")),
        }
    }

    /// Forces Tier 2 (`yt-dlp -J`) stream extraction first when recovering from HTTP 403 or Retry,
    /// falling back to Tier 1 (`RustyPipe`) only if Tier 2 is disabled or unavailable.
    pub async fn extract_stream_formats_for_recovery(
        &self,
        video_id_or_url: &str,
    ) -> Result<Vec<StreamFormat>> {
        let video_id = extract_video_id(video_id_or_url)
            .unwrap_or_else(|| video_id_or_url.trim().to_string());
        // Always invalidate & bypass the short-TTL format cache on 403/Retry recovery.
        self.details_cache.write().await.remove(&video_id);
        let watch_url = format!("https://www.youtube.com/watch?v={video_id}");

        if self.ytdlp_fallback_enabled() {
            if let Some(ytdlp_bin) = engine_manager::ensure_ytdlp_ready_if_enabled(true).await {
                match fallback::extract_formats_with_ytdlp(&ytdlp_bin, &watch_url).await {
                    Ok(formats) if !formats.is_empty() => {
                        eprintln!(
                            "[core-youtube] 403/Retry recovery: Tier 2 yt-dlp extracted {} formats for {video_id}",
                            formats.len()
                        );
                        return Ok(formats);
                    }
                    Ok(_) => {
                        eprintln!(
                            "[core-youtube] 403/Retry recovery: Tier 2 yt-dlp returned 0 formats for {video_id}"
                        );
                    }
                    Err(err) => {
                        eprintln!(
                            "[core-youtube] 403/Retry recovery: Tier 2 yt-dlp failed for {video_id}: {err}"
                        );
                    }
                }
            }
        }

        // Fallback to standard get_video_details if Tier 2 is disabled or unavailable.
        let details = self.get_video_details(&video_id).await?;
        Ok(details.formats)
    }

    /// Extracts metadata & stream formats for any 1,000+ supported site via managed `yt-dlp -J`.
    pub async fn extract_universal_url(&self, url: &str) -> Result<VideoDetails> {
        let Some(ytdlp_bin) = engine_manager::ensure_ytdlp_ready_if_enabled(true).await else {
            return Err(anyhow!(
                "yt-dlp engine is disabled or unavailable; enable it in Settings to extract universal URLs"
            ));
        };
        fallback::extract_universal_url(&ytdlp_bin, url).await
    }

    /// Lazily resolves a real YouTube `visitorData` token from `https://www.youtube.com/`
    /// (bypassing `rustypipe 0.11.4`'s panicking `music.youtube.com` visitor-data fetcher)
    /// and caches it in memory. Always returns a usable token without panicking.
    async fn resolve_visitor_data(&self) -> String {
        if let Some(cached) = self.visitor_data.read().await.clone() {
            return cached;
        }

        eprintln!("[core-youtube] Resolving YouTube visitorData...");
        let fetched = match fetch_youtube_visitor_data(&self.http).await {
            Some(vd) => {
                eprintln!("[core-youtube] Resolved fresh YouTube visitorData");
                vd
            }
            None => {
                eprintln!("[core-youtube] visitorData fetch failed; using fallback token");
                FALLBACK_VISITOR_DATA.to_string()
            }
        };

        let mut guard = self.visitor_data.write().await;
        *guard = Some(fetched.clone());
        fetched
    }

    /// Returns a `RustyPipeQuery` pre-populated with a safe visitor-data ID.
    async fn safe_query(&self) -> rustypipe::client::RustyPipeQuery {
        let vd = self.resolve_visitor_data().await;
        self.client.read().await.query().visitor_data(vd)
    }
}

/// Fetches a fresh `visitorData` ID from `https://www.youtube.com/` without ever panicking.
async fn fetch_youtube_visitor_data(http: &reqwest::Client) -> Option<String> {
    let resp = match http
        .get("https://www.youtube.com/")
        .header("Cookie", "SOCS=CAISEwgDEgk0ODE3Nzk3MjQaAmVuIAEaBgiA_LyaBg")
        .send()
        .await
    {
        Ok(r) => r,
        Err(err) => {
            eprintln!("[core-youtube] visitorData GET youtube.com failed: {err}");
            return None;
        }
    };

    // 1. Check Set-Cookie `__Secure-YEC=` header first (fast, zero HTML parsing).
    for val in resp.headers().get_all(reqwest::header::SET_COOKIE) {
        if let Ok(cookie) = val.to_str() {
            if let Some(after) = cookie.strip_prefix("__Secure-YEC=") {
                if let Some((token, _)) = after.split_once(';') {
                    let decoded = token.replace("%3D", "=").replace("%3d", "=");
                    if !decoded.is_empty() {
                        eprintln!("[core-youtube] visitorData extracted from __Secure-YEC cookie");
                        return Some(decoded);
                    }
                }
            }
        }
    }

    // 2. Fallback: extract `"VISITOR_DATA":"..."` or `"visitorData":"..."` from HTML body.
    if resp.status().is_success() {
        let html = resp.text().await.ok()?;
        for needle in [r#""VISITOR_DATA":""#, r#""visitorData":""#] {
            if let Some(start) = html.find(needle) {
                let rest = &html[start + needle.len()..];
                if let Some(end) = rest.find('"') {
                    let token = rest[..end].replace("%3D", "=").replace("%3d", "=");
                    if !token.is_empty() && token.len() < 128 {
                        eprintln!("[core-youtube] visitorData extracted from HTML ({needle})");
                        return Some(token);
                    }
                }
            }
        }
    } else {
        eprintln!(
            "[core-youtube] visitorData GET youtube.com returned HTTP {}",
            resp.status()
        );
    }

    None
}

/// Executes an async RustyPipe operation on a child Tokio task so any upstream panic
/// inside `rustypipe` is caught cleanly and converted into an `anyhow::Error` instead
/// of crashing or hanging the caller.
async fn run_panic_safe<T, F>(fut: F) -> Result<T>
where
    T: Send + 'static,
    F: std::future::Future<Output = Result<T>> + Send + 'static,
{
    match tokio::spawn(fut).await {
        Ok(res) => res,
        Err(join_err) => Err(anyhow!("YouTube engine task panicked: {join_err}")),
    }
}


/// Extracts a YouTube video ID from a watch URL, `youtu.be`, `/shorts/`, `/embed/`, `/live/`,
/// or validates a bare 11-character video ID.
pub fn extract_video_id(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if is_valid_video_id(trimmed) {
        return Some(trimmed.to_string());
    }

    let url = Url::parse(trimmed).ok()?;
    let host = url.host_str()?.to_ascii_lowercase();

    if host == "youtu.be" || host == "www.youtu.be" {
        let seg = url.path_segments()?.next()?;
        return is_valid_video_id(seg).then(|| seg.to_string());
    }

    let is_yt = host == "youtube.com"
        || host == "www.youtube.com"
        || host == "m.youtube.com"
        || host == "music.youtube.com"
        || host == "youtube-nocookie.com"
        || host == "www.youtube-nocookie.com";
    if !is_yt {
        return None;
    }

    if let Some((_, v)) = url.query_pairs().find(|(k, _)| k == "v") {
        let v_str = v.trim();
        if is_valid_video_id(v_str) {
            return Some(v_str.to_string());
        }
    }

    let segments: Vec<&str> = url.path_segments()?.filter(|s| !s.is_empty()).collect();
    if segments.len() >= 2 && matches!(segments[0], "shorts" | "embed" | "live" | "v") {
        let candidate = segments[1];
        if is_valid_video_id(candidate) {
            return Some(candidate.to_string());
        }
    }

    None
}

/// Extracts a YouTube playlist ID (`list=...`) from a URL or bare playlist ID.
pub fn extract_playlist_id(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if is_valid_playlist_id(trimmed) {
        return Some(trimmed.to_string());
    }

    let url = Url::parse(trimmed).ok()?;
    let host = url.host_str()?.to_ascii_lowercase();
    let is_yt = host == "youtube.com"
        || host == "www.youtube.com"
        || host == "m.youtube.com"
        || host == "music.youtube.com"
        || host == "youtu.be"
        || host == "www.youtu.be";
    if !is_yt {
        return None;
    }

    url.query_pairs()
        .find(|(k, _)| k == "list")
        .map(|(_, v)| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn is_valid_video_id(s: &str) -> bool {
    s.len() == 11
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn is_valid_playlist_id(s: &str) -> bool {
    let prefixes = ["PL", "UU", "LL", "FL", "OLAK5uy_", "RD"];
    s.len() >= 12
        && prefixes.iter().any(|p| s.starts_with(p))
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn best_thumbnail_url(thumbs: &[rp::Thumbnail]) -> String {
    thumbs
        .iter()
        .max_by_key(|t| t.width)
        .map(|t| t.url.clone())
        .unwrap_or_default()
}

fn map_video_item(v: rp::VideoItem) -> VideoItem {
    let (channel_name, channel_id) = match v.channel {
        Some(ch) => (ch.name, ch.id),
        None => ("YouTube".to_string(), String::new()),
    };

    let views_text = match v.view_count {
        Some(n) => format!("{} views", format_compact_count(n)),
        None => "Live / N/A".to_string(),
    };

    let published_text = v
        .publish_date_txt
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "Recent".to_string());

    let id = v.id;
    let source_url = format!("https://www.youtube.com/watch?v={id}");
    let thumbnail_url = {
        let best = best_thumbnail_url(&v.thumbnail);
        if best.is_empty() {
            format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg")
        } else {
            best
        }
    };

    VideoItem {
        id,
        title: v.name,
        channel_name,
        channel_id,
        thumbnail_url,
        duration_secs: v.duration.unwrap_or(0) as u64,
        views_text,
        published_text,
        source_url,
        platform: MediaPlatform::YouTube,
    }
}

/// Lightweight raw stream descriptor used for offline-testable format deduplication & sorting.
#[derive(Debug, Clone)]
pub struct RawVideoStream {
    pub itag: u32,
    pub url: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bitrate_bps: u32,
    pub size_bytes: Option<u64>,
    pub container: String,
    pub mime_type: String,
    pub codec: String,
    pub is_adaptive: bool,
    pub is_drm: bool,
}

#[derive(Debug, Clone)]
pub struct RawAudioStream {
    pub itag: u32,
    pub url: String,
    pub bitrate_bps: u32,
    pub size_bytes: Option<u64>,
    pub container: String,
    pub mime_type: String,
    pub codec: String,
}

/// Deduplicates, pairs adaptive video with best audio, and sorts `StreamFormat`s:
/// video formats descending by `(height, fps, bitrate)`, followed by audio-only descending by bitrate.
pub fn build_stream_formats(
    progressive_video: &[RawVideoStream],
    adaptive_video: &[RawVideoStream],
    audio_streams: &[RawAudioStream],
) -> Vec<StreamFormat> {
    // Pick best M4A/AAC audio (ideal for MP4 muxing) and best Opus/WebM audio (ideal for MKV/WebM).
    let best_m4a = audio_streams
        .iter()
        .filter(|a| a.container.eq_ignore_ascii_case("M4A"))
        .max_by_key(|a| a.bitrate_bps);
    let best_opus = audio_streams
        .iter()
        .filter(|a| {
            a.container.eq_ignore_ascii_case("OPUS") || a.container.eq_ignore_ascii_case("WEBM")
        })
        .max_by_key(|a| a.bitrate_bps);
    let best_any_audio = audio_streams.iter().max_by_key(|a| a.bitrate_bps);

    // Deduplicate video streams by (height, fps_bucket, is_adaptive_fallback).
    // Key: (height, fps_bucket) -> best candidate StreamFormat.
    let mut video_by_tier: HashMap<(u32, u32), StreamFormat> = HashMap::new();

    // 1. Process adaptive video-only streams (paired with best audio, needs_muxing = true).
    for vs in adaptive_video.iter().filter(|v| !v.is_drm && v.height > 0) {
        let fps_bucket = if vs.fps >= 50 { 60 } else { 30 };
        let matched_audio = if vs.container.eq_ignore_ascii_case("MP4") {
            best_m4a.or(best_any_audio)
        } else {
            best_opus.or(best_any_audio)
        };

        let Some(audio) = matched_audio else {
            continue;
        };

        let container = if vs.container.eq_ignore_ascii_case("MP4")
            && audio.container.eq_ignore_ascii_case("M4A")
        {
            "MP4".to_string()
        } else {
            "MKV".to_string()
        };

        let label = format_resolution_label(vs.height, vs.fps);
        let total_size = match (vs.size_bytes, audio.size_bytes) {
            (Some(v), Some(a)) => Some(v.saturating_add(a)),
            (Some(v), None) => Some(v),
            _ => None,
        };
        let bitrate_kbps = Some((vs.bitrate_bps.saturating_add(audio.bitrate_bps)) / 1000);

        let candidate = StreamFormat {
            format_id: format!("{}+{}", vs.itag, audio.itag),
            label,
            container,
            is_audio_only: false,
            needs_muxing: true,
            filesize_bytes: total_size,
            bitrate_kbps,
            video_url: Some(vs.url.clone()),
            audio_url: Some(audio.url.clone()),
            mime_type: vs.mime_type.clone(),
            width: Some(vs.width),
            height: Some(vs.height),
            fps: Some(vs.fps),
            codec: Some(vs.codec.clone()),
            headers: Vec::new(),
            media_type: None,
        };

        let key = (vs.height, fps_bucket);
        let replace = match video_by_tier.get(&key) {
            None => true,
            Some(existing) => is_better_video_candidate(&candidate, existing),
        };
        if replace {
            video_by_tier.insert(key, candidate);
        }
    }

    // 2. Process progressive video streams (needs_muxing = false).
    // Only insert if that tier isn't already represented by a higher-quality adaptive stream,
    // OR prefer progressive when height <= 360p for zero-mux convenience.
    for vs in progressive_video.iter().filter(|v| !v.is_drm && v.height > 0) {
        let fps_bucket = if vs.fps >= 50 { 60 } else { 30 };
        let key = (vs.height, fps_bucket);
        let candidate = StreamFormat {
            format_id: vs.itag.to_string(),
            label: format_resolution_label(vs.height, vs.fps),
            container: vs.container.to_ascii_uppercase(),
            is_audio_only: false,
            needs_muxing: false,
            filesize_bytes: vs.size_bytes,
            bitrate_kbps: Some(vs.bitrate_bps / 1000),
            video_url: Some(vs.url.clone()),
            audio_url: None,
            mime_type: vs.mime_type.clone(),
            width: Some(vs.width),
            height: Some(vs.height),
            fps: Some(vs.fps),
            codec: Some(vs.codec.clone()),
            headers: Vec::new(),
            media_type: None,
        };

        if !video_by_tier.contains_key(&key) || vs.height <= 360 {
            video_by_tier.insert(key, candidate);
        }
    }

    let mut video_formats: Vec<StreamFormat> = video_by_tier.into_values().collect();
    video_formats.sort_by(|a, b| {
        b.height
            .unwrap_or(0)
            .cmp(&a.height.unwrap_or(0))
            .then_with(|| b.fps.unwrap_or(0).cmp(&a.fps.unwrap_or(0)))
            .then_with(|| b.bitrate_kbps.unwrap_or(0).cmp(&a.bitrate_kbps.unwrap_or(0)))
    });

    // 3. Deduplicate audio-only streams by (container, bitrate_bucket).
    let mut audio_by_key: HashMap<(String, u32), StreamFormat> = HashMap::new();
    for a in audio_streams {
        let kbps = (a.bitrate_bps / 1000).max(1);
        let bucket = (kbps / 32) * 32;
        let container = if a.container.eq_ignore_ascii_case("WEBM") {
            "OPUS".to_string()
        } else {
            a.container.to_ascii_uppercase()
        };
        let label = format!("{container} {kbps}kbps");
        let candidate = StreamFormat {
            format_id: a.itag.to_string(),
            label,
            container: container.clone(),
            is_audio_only: true,
            needs_muxing: false,
            filesize_bytes: a.size_bytes,
            bitrate_kbps: Some(kbps),
            video_url: None,
            audio_url: Some(a.url.clone()),
            mime_type: a.mime_type.clone(),
            width: None,
            height: None,
            fps: None,
            codec: Some(a.codec.clone()),
            headers: Vec::new(),
            media_type: None,
        };

        let key = (container, bucket);
        let replace = match audio_by_key.get(&key) {
            None => true,
            Some(existing) => candidate.bitrate_kbps > existing.bitrate_kbps,
        };
        if replace {
            audio_by_key.insert(key, candidate);
        }
    }

    let mut audio_formats: Vec<StreamFormat> = audio_by_key.into_values().collect();
    audio_formats.sort_by(|a, b| b.bitrate_kbps.unwrap_or(0).cmp(&a.bitrate_kbps.unwrap_or(0)));

    video_formats.extend(audio_formats);
    video_formats
}

fn is_better_video_candidate(cand: &StreamFormat, existing: &StreamFormat) -> bool {
    let cand_mp4 = cand.container.eq_ignore_ascii_case("MP4");
    let exist_mp4 = existing.container.eq_ignore_ascii_case("MP4");
    if cand_mp4 != exist_mp4 {
        return cand_mp4;
    }
    cand.bitrate_kbps.unwrap_or(0) > existing.bitrate_kbps.unwrap_or(0)
}

fn format_resolution_label(height: u32, fps: u32) -> String {
    let prefix = match height {
        h if h >= 2160 => "4K ",
        h if h >= 1440 => "2K ",
        _ => "",
    };
    if fps >= 50 {
        format!("{prefix}{height}p{fps}")
    } else {
        format!("{prefix}{height}p")
    }
}

fn convert_rp_video_stream(vs: &rp::VideoStream, is_adaptive: bool) -> RawVideoStream {
    let container = format!("{:?}", vs.format).to_ascii_uppercase();
    RawVideoStream {
        itag: vs.itag,
        url: vs.url.clone(),
        width: vs.width,
        height: vs.height,
        fps: vs.fps as u32,
        bitrate_bps: if vs.average_bitrate > 0 {
            vs.average_bitrate
        } else {
            vs.bitrate
        },
        size_bytes: vs.size,
        container,
        mime_type: vs.mime.clone(),
        codec: format!("{:?}", vs.codec),
        is_adaptive,
        is_drm: vs.drm_track_type.is_some(),
    }
}

fn convert_rp_audio_stream(a: &rp::AudioStream) -> RawAudioStream {
    let container = match a.format {
        rp::AudioFormat::M4a => "M4A".to_string(),
        rp::AudioFormat::Webm => "OPUS".to_string(),
        _ => format!("{:?}", a.format).to_ascii_uppercase(),
    };
    RawAudioStream {
        itag: a.itag,
        url: a.url.clone(),
        bitrate_bps: if a.average_bitrate > 0 {
            a.average_bitrate
        } else {
            a.bitrate
        },
        size_bytes: (a.size > 0).then_some(a.size),
        container,
        mime_type: a.mime.clone(),
        codec: format!("{:?}", a.codec),
    }
}

fn extract_raw_query_param(url: &str, key: &str) -> Option<String> {
    let query = url.split_once('?')?.1.split('#').next()?;
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == key && !v.is_empty() {
                return Some(v.replace("%3A", ":").replace("%3a", ":"));
            }
        }
    }
    None
}

/// Performs a lightweight `GET` `Range: bytes=0-0` probe on a single extracted stream URL
/// using the exact matching `User-Agent` (with no mismatched `Referer` or `Origin`).
async fn probe_stream_url_range(
    probe_clients: &ProbeClients,
    url: &str,
    user_agent: &str,
) -> std::result::Result<u16, String> {
    let client = probe_clients.for_url(url);
    let resp = client
        .get(url)
        .header(reqwest::header::USER_AGENT, user_agent)
        .header(reqwest::header::RANGE, "bytes=0-0")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    Ok(resp.status().as_u16())
}

/// Fetches a `VideoPlayer` by trying `PLAYER_CLIENT_FALLBACK_ORDER` (`Tv`, `Android`, `Ios`,
/// `Desktop`, `Mobile`) and probing one extracted stream URL via `GET Range: bytes=0-0` with
/// the client's exact matching `User-Agent`. Automatically advances to the next client if a
/// stream URL is rejected with `HTTP 403`/`410`.
/// Pure tiered escalation policy: determines whether stream extraction should escalate
/// to Tier 2 (`yt-dlp -J`) instead of trusting Tier 1 (`RustyPipe`) alone.
///
/// Escalates when `enable_ytdlp_fallback` is true AND any of:
/// - Tier 1 failed completely (`tier1_client.is_none()`, e.g. deobfuscation error),
/// - Tier 1 stream probe failed (`!tier1_probe_ok`), OR
/// - Only `ClientType::Ios` succeeded without BotGuard (known to 403/throttle parallel chunks).
pub fn should_escalate_to_tier2(
    tier1_client: Option<ClientType>,
    tier1_probe_ok: bool,
    _botguard_enabled: bool,
    enable_ytdlp_fallback: bool,
) -> bool {
    if !enable_ytdlp_fallback {
        return false;
    }
    match tier1_client {
        None => true,
        Some(_) if !tier1_probe_ok => true,
        // `ClientType::Ios` streams are frequently throttled/403'd on Range downloads
        // even when BotGuard is present; always escalate to Tier 2 yt-dlp when available.
        Some(ClientType::Ios) => true,
        _ => false,
    }
}

async fn fetch_verified_player(
    query: &rustypipe::client::RustyPipeQuery,
    probe_clients: &ProbeClients,
    video_id: &str,
) -> Result<(rp::VideoPlayer, Vec<(String, String)>, ClientType, bool)> {
    let mut fallback: Option<(rp::VideoPlayer, Vec<(String, String)>, ClientType)> = None;
    let mut last_err: Option<anyhow::Error> = None;

    for &ctype in &PLAYER_CLIENT_FALLBACK_ORDER {
        let player = match query.player_from_client(video_id, ctype).await {
            Ok(p) => p,
            Err(err) => {
                eprintln!("[core-youtube] player_from_client({ctype:?}) failed for {video_id}: {err}");
                last_err = Some(anyhow!("player_from_client({ctype:?}): {err}"));
                continue;
            }
        };

        let sample_url = player
            .video_only_streams
            .iter()
            .find(|v| v.drm_track_type.is_none())
            .map(|v| v.url.as_str())
            .or_else(|| {
                player
                    .video_streams
                    .iter()
                    .find(|v| v.drm_track_type.is_none())
                    .map(|v| v.url.as_str())
            })
            .or_else(|| player.audio_streams.first().map(|a| a.url.as_str()));

        let ua = query.user_agent(ctype).into_owned();
        let headers = vec![("User-Agent".to_string(), ua.clone())];

        let Some(url) = sample_url else {
            eprintln!("[core-youtube] client {ctype:?} returned 0 non-DRM streams for {video_id}");
            continue;
        };

        let c_param = extract_raw_query_param(url, "c");
        match probe_stream_url_range(probe_clients, url, &ua).await {
            Ok(status) if status == 200 || status == 206 => {
                eprintln!(
                    "[core-youtube] verified client {ctype:?} for {video_id} (HTTP {status}, c={c_param:?})"
                );
                return Ok((player, headers, ctype, true));
            }
            Ok(status) => {
                eprintln!(
                    "[core-youtube] client {ctype:?} stream probe returned HTTP {status} for {video_id} (c={c_param:?}), trying next client..."
                );
                if fallback.is_none() {
                    fallback = Some((player, headers, ctype));
                }
            }
            Err(err) => {
                eprintln!(
                    "[core-youtube] client {ctype:?} stream probe error for {video_id}: {err}"
                );
                if fallback.is_none() {
                    fallback = Some((player, headers, ctype));
                }
            }
        }
    }

    if let Some(candidate) = fallback {
        eprintln!(
            "[core-youtube] all client probes failed for {video_id}; returning best fallback client {:?}",
            candidate.2
        );
        return Ok((candidate.0, candidate.1, candidate.2, false));
    }

    Err(last_err.unwrap_or_else(|| anyhow!("no YouTube player client returned streams for {video_id}")))
}

const FEED_TARGET_ITEMS: usize = 48;
const SEARCH_TARGET_ITEMS: usize = 48;
const CHANNEL_TARGET_ITEMS: usize = 60;
const PLAYLIST_TARGET_ITEMS: usize = 100;

fn to_page_endpoint(ep: RpContinuationEndpoint) -> PageEndpoint {
    match ep {
        RpContinuationEndpoint::Browse => PageEndpoint::Browse,
        RpContinuationEndpoint::Search => PageEndpoint::Search,
        RpContinuationEndpoint::Next => PageEndpoint::Next,
        RpContinuationEndpoint::MusicBrowse => PageEndpoint::MusicBrowse,
        RpContinuationEndpoint::MusicSearch => PageEndpoint::MusicSearch,
        RpContinuationEndpoint::MusicNext => PageEndpoint::MusicNext,
        _ => PageEndpoint::Browse,
    }
}

fn from_page_endpoint(ep: PageEndpoint) -> RpContinuationEndpoint {
    match ep {
        PageEndpoint::Browse => RpContinuationEndpoint::Browse,
        PageEndpoint::Search => RpContinuationEndpoint::Search,
        PageEndpoint::Next => RpContinuationEndpoint::Next,
        PageEndpoint::MusicBrowse => RpContinuationEndpoint::MusicBrowse,
        PageEndpoint::MusicSearch => RpContinuationEndpoint::MusicSearch,
        PageEndpoint::MusicNext => RpContinuationEndpoint::MusicNext,
    }
}

fn to_page_cursor<T>(paginator: &rp::paginator::Paginator<T>) -> Option<PageCursor> {
    paginator.ctoken.as_ref().map(|ctoken| PageCursor {
        ctoken: ctoken.clone(),
        endpoint: to_page_endpoint(paginator.endpoint),
        visitor_data: paginator.visitor_data.clone(),
    })
}

fn map_youtube_search_item(item: rp::YouTubeItem) -> SearchResultItem {
    match item {
        rp::YouTubeItem::Video(v) => SearchResultItem::Video(map_video_item(v)),
        rp::YouTubeItem::Channel(c) => SearchResultItem::Channel {
            channel_id: c.id,
            name: c.name,
            avatar_url: best_thumbnail_url(&c.avatar),
            subscriber_count: c
                .subscriber_count
                .map(|n| format!("{} subscribers", format_compact_count(n))),
            description: c.short_description,
        },
        rp::YouTubeItem::Playlist(p) => SearchResultItem::Playlist {
            playlist_id: p.id,
            title: p.name,
            channel_name: p
                .channel
                .map(|c| c.name)
                .unwrap_or_else(|| "YouTube".to_string()),
            thumbnail_url: best_thumbnail_url(&p.thumbnail),
            video_count: p.video_count,
        },
    }
}

impl RustyPipeService {
    /// Fetches a Home feed category with a continuation cursor for loading more videos.
    pub async fn fetch_feed_paged(&self, category: FeedCategory) -> Result<PagedResult<VideoItem>> {
        let started = Instant::now();
        eprintln!("[core-youtube] fetch_feed({category:?}) starting...");
        let query = self.safe_query().await;
        let out: Result<PagedResult<VideoItem>> = run_panic_safe(async move {
            match category {
                FeedCategory::Trending => {
                    let mut items: Vec<VideoItem> = match query.trending().await {
                        Ok(trending) => trending.into_iter().map(map_video_item).collect(),
                        Err(err) => {
                            eprintln!(
                                "[core-youtube] Trending tab failed ({err}), using search fallback"
                            );
                            Vec::new()
                        }
                    };

                    let mut next_cursor = None;
                    if items.len() < FEED_TARGET_ITEMS {
                        let initial_len = items.len();
                        let filter = RpSearchFilter::new().item_type(ItemType::Video);
                        match query
                            .search_filter::<rp::VideoItem, _>("trending popular videos", &filter)
                            .await
                        {
                            Ok(mut res) => {
                                let _ = res.items.extend_limit(&query, FEED_TARGET_ITEMS).await;
                                next_cursor = to_page_cursor(&res.items);
                                let mut seen: HashSet<String> =
                                    items.iter().map(|v| v.id.clone()).collect();
                                for v in res.items.items.into_iter().map(map_video_item) {
                                    if seen.insert(v.id.clone()) {
                                        items.push(v);
                                        if items.len() >= FEED_TARGET_ITEMS {
                                            break;
                                        }
                                    }
                                }
                                eprintln!(
                                    "[core-youtube] Trending fetched {initial_len} tab + supplemented to {} videos (has_more={})",
                                    items.len(),
                                    next_cursor.is_some()
                                );
                            }
                            Err(err) if items.is_empty() => {
                                return Err(err).context("failed to fetch YouTube Trending feed");
                            }
                            Err(err) => {
                                eprintln!(
                                    "[core-youtube] Trending supplement search failed ({err}), keeping {initial_len} videos"
                                );
                            }
                        }
                    }

                    Ok(PagedResult { items, next_cursor })
                }
                _ => {
                    let search_q = match category {
                        FeedCategory::Music => "official music video",
                        FeedCategory::Gaming => "gaming gameplay trailer",
                        FeedCategory::News => "world news highlights",
                        FeedCategory::Tech => "rust programming systems tech review",
                        FeedCategory::Trending => unreachable!(),
                    };
                    let filter = RpSearchFilter::new().item_type(ItemType::Video);
                    let mut res = query
                        .search_filter::<rp::VideoItem, _>(search_q, &filter)
                        .await
                        .with_context(|| format!("failed to fetch YouTube {category:?} feed"))?;
                    let page1 = res.items.items.len();
                    let _ = res.items.extend_limit(&query, FEED_TARGET_ITEMS).await;
                    let next_cursor = to_page_cursor(&res.items);
                    eprintln!(
                        "[core-youtube] {category:?} feed extended {page1} -> {} videos (has_more={})",
                        res.items.items.len(),
                        next_cursor.is_some()
                    );
                    Ok(PagedResult {
                        items: res.items.items.into_iter().map(map_video_item).collect(),
                        next_cursor,
                    })
                }
            }
        })
        .await;

        match &out {
            Ok(p) => eprintln!(
                "[core-youtube] fetch_feed({category:?}) ready: {} videos (has_more={}) in {}ms",
                p.items.len(),
                p.next_cursor.is_some(),
                started.elapsed().as_millis()
            ),
            Err(err) => eprintln!(
                "[core-youtube] fetch_feed({category:?}) failed in {}ms: {err}",
                started.elapsed().as_millis()
            ),
        }
        out
    }

    /// Fetches the next page of `VideoItem`s for Home, Channel, or Playlist grids.
    pub async fn continue_videos(&self, cursor: PageCursor) -> Result<PagedResult<VideoItem>> {
        let started = Instant::now();
        let query = self.safe_query().await;
        let out: Result<PagedResult<VideoItem>> = run_panic_safe(async move {
            let paginator = query
                .continuation::<rp::VideoItem, _>(
                    &cursor.ctoken,
                    from_page_endpoint(cursor.endpoint),
                    cursor.visitor_data.as_deref(),
                )
                .await
                .context("failed to load next YouTube video page")?;
            let next_cursor = to_page_cursor(&paginator);
            let items: Vec<VideoItem> = paginator.items.into_iter().map(map_video_item).collect();
            Ok(PagedResult { items, next_cursor })
        })
        .await;

        match &out {
            Ok(p) => eprintln!(
                "[core-youtube] continue_videos ready: +{} videos (has_more={}) in {}ms",
                p.items.len(),
                p.next_cursor.is_some(),
                started.elapsed().as_millis()
            ),
            Err(err) => eprintln!(
                "[core-youtube] continue_videos failed in {}ms: {err}",
                started.elapsed().as_millis()
            ),
        }
        out
    }

    /// Searches YouTube and returns results plus a continuation cursor.
    pub async fn search_paged(
        &self,
        query_str: &str,
        filter: SearchFilter,
    ) -> Result<PagedResult<SearchResultItem>> {
        let q = query_str.trim().to_string();
        if q.is_empty() {
            return Ok(PagedResult {
                items: Vec::new(),
                next_cursor: None,
            });
        }
        let started = Instant::now();
        let q_log = q.clone();
        eprintln!("[core-youtube] search(query={q_log:?}, filter={filter:?}) starting...");
        let query = self.safe_query().await;
        let out: Result<PagedResult<SearchResultItem>> = run_panic_safe(async move {
            match filter {
                SearchFilter::All => {
                    let mut res = query
                        .search::<rp::YouTubeItem, _>(&q)
                        .await
                        .with_context(|| format!("YouTube search failed for '{q}'"))?;
                    let _ = res.items.extend_limit(&query, SEARCH_TARGET_ITEMS).await;
                    let next_cursor = to_page_cursor(&res.items);
                    Ok(PagedResult {
                        items: res
                            .items
                            .items
                            .into_iter()
                            .map(map_youtube_search_item)
                            .collect(),
                        next_cursor,
                    })
                }
                SearchFilter::Videos => {
                    let rp_filter = RpSearchFilter::new().item_type(ItemType::Video);
                    let mut res = query
                        .search_filter::<rp::VideoItem, _>(&q, &rp_filter)
                        .await
                        .with_context(|| format!("YouTube video search failed for '{q}'"))?;
                    let _ = res.items.extend_limit(&query, SEARCH_TARGET_ITEMS).await;
                    let next_cursor = to_page_cursor(&res.items);
                    Ok(PagedResult {
                        items: res
                            .items
                            .items
                            .into_iter()
                            .map(|v| SearchResultItem::Video(map_video_item(v)))
                            .collect(),
                        next_cursor,
                    })
                }
                SearchFilter::Channels => {
                    let rp_filter = RpSearchFilter::new().item_type(ItemType::Channel);
                    let mut res = query
                        .search_filter::<rp::ChannelItem, _>(&q, &rp_filter)
                        .await
                        .with_context(|| format!("YouTube channel search failed for '{q}'"))?;
                    let _ = res.items.extend_limit(&query, SEARCH_TARGET_ITEMS).await;
                    let next_cursor = to_page_cursor(&res.items);
                    Ok(PagedResult {
                        items: res
                            .items
                            .items
                            .into_iter()
                            .map(|c| SearchResultItem::Channel {
                                channel_id: c.id,
                                name: c.name,
                                avatar_url: best_thumbnail_url(&c.avatar),
                                subscriber_count: c
                                    .subscriber_count
                                    .map(|n| format!("{} subscribers", format_compact_count(n))),
                                description: c.short_description,
                            })
                            .collect(),
                        next_cursor,
                    })
                }
                SearchFilter::Playlists => {
                    let rp_filter = RpSearchFilter::new().item_type(ItemType::Playlist);
                    let mut res = query
                        .search_filter::<rp::PlaylistItem, _>(&q, &rp_filter)
                        .await
                        .with_context(|| format!("YouTube playlist search failed for '{q}'"))?;
                    let _ = res.items.extend_limit(&query, SEARCH_TARGET_ITEMS).await;
                    let next_cursor = to_page_cursor(&res.items);
                    Ok(PagedResult {
                        items: res
                            .items
                            .items
                            .into_iter()
                            .map(|p| SearchResultItem::Playlist {
                                playlist_id: p.id,
                                title: p.name,
                                channel_name: p
                                    .channel
                                    .map(|c| c.name)
                                    .unwrap_or_else(|| "YouTube".to_string()),
                                thumbnail_url: best_thumbnail_url(&p.thumbnail),
                                video_count: p.video_count,
                            })
                            .collect(),
                        next_cursor,
                    })
                }
            }
        })
        .await;

        match &out {
            Ok(p) => eprintln!(
                "[core-youtube] search({q_log:?}) ready: {} results (has_more={}) in {}ms",
                p.items.len(),
                p.next_cursor.is_some(),
                started.elapsed().as_millis()
            ),
            Err(err) => eprintln!(
                "[core-youtube] search({q_log:?}) failed in {}ms: {err}",
                started.elapsed().as_millis()
            ),
        }
        out
    }

    /// Fetches the next page of search results for a given filter.
    pub async fn continue_search(
        &self,
        cursor: PageCursor,
        filter: SearchFilter,
    ) -> Result<PagedResult<SearchResultItem>> {
        let started = Instant::now();
        let query = self.safe_query().await;
        let out: Result<PagedResult<SearchResultItem>> = run_panic_safe(async move {
            let ep = from_page_endpoint(cursor.endpoint);
            let vd = cursor.visitor_data.as_deref();
            match filter {
                SearchFilter::All => {
                    let paginator = query
                        .continuation::<rp::YouTubeItem, _>(&cursor.ctoken, ep, vd)
                        .await
                        .context("failed loading next search page")?;
                    let next_cursor = to_page_cursor(&paginator);
                    Ok(PagedResult {
                        items: paginator
                            .items
                            .into_iter()
                            .map(map_youtube_search_item)
                            .collect(),
                        next_cursor,
                    })
                }
                SearchFilter::Videos => {
                    let paginator = query
                        .continuation::<rp::VideoItem, _>(&cursor.ctoken, ep, vd)
                        .await
                        .context("failed loading next video search page")?;
                    let next_cursor = to_page_cursor(&paginator);
                    Ok(PagedResult {
                        items: paginator
                            .items
                            .into_iter()
                            .map(|v| SearchResultItem::Video(map_video_item(v)))
                            .collect(),
                        next_cursor,
                    })
                }
                SearchFilter::Channels => {
                    let paginator = query
                        .continuation::<rp::ChannelItem, _>(&cursor.ctoken, ep, vd)
                        .await
                        .context("failed loading next channel search page")?;
                    let next_cursor = to_page_cursor(&paginator);
                    Ok(PagedResult {
                        items: paginator
                            .items
                            .into_iter()
                            .map(|c| SearchResultItem::Channel {
                                channel_id: c.id,
                                name: c.name,
                                avatar_url: best_thumbnail_url(&c.avatar),
                                subscriber_count: c
                                    .subscriber_count
                                    .map(|n| format!("{} subscribers", format_compact_count(n))),
                                description: c.short_description,
                            })
                            .collect(),
                        next_cursor,
                    })
                }
                SearchFilter::Playlists => {
                    let paginator = query
                        .continuation::<rp::PlaylistItem, _>(&cursor.ctoken, ep, vd)
                        .await
                        .context("failed loading next playlist search page")?;
                    let next_cursor = to_page_cursor(&paginator);
                    Ok(PagedResult {
                        items: paginator
                            .items
                            .into_iter()
                            .map(|p| SearchResultItem::Playlist {
                                playlist_id: p.id,
                                title: p.name,
                                channel_name: p
                                    .channel
                                    .map(|c| c.name)
                                    .unwrap_or_else(|| "YouTube".to_string()),
                                thumbnail_url: best_thumbnail_url(&p.thumbnail),
                                video_count: p.video_count,
                            })
                            .collect(),
                        next_cursor,
                    })
                }
            }
        })
        .await;

        match &out {
            Ok(p) => eprintln!(
                "[core-youtube] continue_search ready: +{} results (has_more={}) in {}ms",
                p.items.len(),
                p.next_cursor.is_some(),
                started.elapsed().as_millis()
            ),
            Err(err) => eprintln!(
                "[core-youtube] continue_search failed in {}ms: {err}",
                started.elapsed().as_millis()
            ),
        }
        out
    }

    /// Loads a channel's initial uploads plus a continuation cursor for more.
    pub async fn get_channel_paged(
        &self,
        channel_id: &str,
    ) -> Result<(ChannelPage, Option<PageCursor>)> {
        let cid = channel_id.to_string();
        let cid_log = cid.clone();
        let started = Instant::now();
        eprintln!("[core-youtube] get_channel({cid_log}) starting...");
        let query = self.safe_query().await;
        let out: Result<(ChannelPage, Option<PageCursor>)> = run_panic_safe(async move {
            let mut ch = query
                .channel_videos(&cid)
                .await
                .with_context(|| format!("failed to load channel '{cid}'"))?;
            let _ = ch.content.extend_limit(&query, CHANNEL_TARGET_ITEMS).await;
            let next_cursor = to_page_cursor(&ch.content);

            let banner_url = {
                let url = best_thumbnail_url(&ch.banner);
                (!url.is_empty()).then_some(url)
            };

            Ok((
                ChannelPage {
                    channel_id: ch.id,
                    name: ch.name,
                    avatar_url: best_thumbnail_url(&ch.avatar),
                    banner_url,
                    subscriber_count: ch
                        .subscriber_count
                        .map(|n| format!("{} subscribers", format_compact_count(n))),
                    description: ch.description,
                    videos: ch.content.items.into_iter().map(map_video_item).collect(),
                },
                next_cursor,
            ))
        })
        .await;

        match &out {
            Ok((ch, cursor)) => eprintln!(
                "[core-youtube] get_channel({cid_log}) ready: {} videos (has_more={}) in {}ms",
                ch.videos.len(),
                cursor.is_some(),
                started.elapsed().as_millis()
            ),
            Err(err) => eprintln!(
                "[core-youtube] get_channel({cid_log}) failed in {}ms: {err}",
                started.elapsed().as_millis()
            ),
        }
        out
    }

    /// Loads a playlist's initial tracks plus a continuation cursor for more.
    pub async fn get_playlist_paged(
        &self,
        playlist_id_or_url: &str,
    ) -> Result<(PlaylistPage, Option<PageCursor>)> {
        let playlist_id = extract_playlist_id(playlist_id_or_url)
            .unwrap_or_else(|| playlist_id_or_url.trim().to_string());
        let pid_log = playlist_id.clone();
        let started = Instant::now();
        eprintln!("[core-youtube] get_playlist({pid_log}) starting...");
        let query = self.safe_query().await;
        let out: Result<(PlaylistPage, Option<PageCursor>)> = run_panic_safe(async move {
            let mut pl = query
                .playlist(&playlist_id)
                .await
                .with_context(|| format!("failed to load playlist '{playlist_id}'"))?;
            let _ = pl.videos.extend_limit(&query, PLAYLIST_TARGET_ITEMS).await;
            let next_cursor = to_page_cursor(&pl.videos);

            Ok((
                PlaylistPage {
                    playlist_id: pl.id,
                    title: pl.name,
                    channel_name: pl
                        .channel
                        .map(|c| c.name)
                        .unwrap_or_else(|| "YouTube Playlist".to_string()),
                    video_count: Some(pl.video_count),
                    videos: pl.videos.items.into_iter().map(map_video_item).collect(),
                },
                next_cursor,
            ))
        })
        .await;

        match &out {
            Ok((pl, cursor)) => eprintln!(
                "[core-youtube] get_playlist({pid_log}) ready: {} videos (has_more={}) in {}ms",
                pl.videos.len(),
                cursor.is_some(),
                started.elapsed().as_millis()
            ),
            Err(err) => eprintln!(
                "[core-youtube] get_playlist({pid_log}) failed in {}ms: {err}",
                started.elapsed().as_millis()
            ),
        }
        out
    }
}

#[async_trait]
impl YouTubeService for RustyPipeService {
    async fn fetch_feed(&self, category: FeedCategory) -> Result<Vec<VideoItem>> {
        self.fetch_feed_paged(category).await.map(|p| p.items)
    }

    async fn search(&self, query_str: &str, filter: SearchFilter) -> Result<Vec<SearchResultItem>> {
        self.search_paged(query_str, filter).await.map(|p| p.items)
    }

    async fn get_video_details(&self, video_id_or_url: &str) -> Result<VideoDetails> {
        let video_id = extract_video_id(video_id_or_url)
            .unwrap_or_else(|| video_id_or_url.trim().to_string());
        const DETAILS_CACHE_TTL: Duration = Duration::from_secs(300);
        if let Some((cached_at, cached)) = self.details_cache.read().await.get(&video_id) {
            if cached_at.elapsed() < DETAILS_CACHE_TTL {
                eprintln!(
                    "[core-youtube] get_video_details({video_id}) cache hit ({} formats, age={}s)",
                    cached.formats.len(),
                    cached_at.elapsed().as_secs()
                );
                return Ok(cached.clone());
            }
        }
        let started = Instant::now();
        let vid_log = video_id.clone();
        eprintln!("[core-youtube] get_video_details({vid_log}) starting...");
        let q_details = self.safe_query().await;
        let q_player = self.safe_query().await;
        let probe_clients = self.probe_clients.clone();
        let ytdlp_enabled = self.ytdlp_fallback_enabled();
        let botguard_enabled = self.botguard_enabled();

        let out: Result<VideoDetails> = run_panic_safe(async move {
            let (details_res, player_res) = tokio::join!(
                q_details.video_details(&video_id),
                fetch_verified_player(&q_player, &probe_clients, &video_id),
            );

            let (mut formats, player_opt, tier1_client, tier1_probe_ok) = match player_res {
                Ok((player, verified_headers, ctype, probe_ok)) => {
                    let progressive: Vec<RawVideoStream> = player
                        .video_streams
                        .iter()
                        .map(|v| convert_rp_video_stream(v, false))
                        .collect();
                    let adaptive: Vec<RawVideoStream> = player
                        .video_only_streams
                        .iter()
                        .map(|v| convert_rp_video_stream(v, true))
                        .collect();
                    let audio: Vec<RawAudioStream> = player
                        .audio_streams
                        .iter()
                        .map(convert_rp_audio_stream)
                        .collect();
                    let mut built = build_stream_formats(&progressive, &adaptive, &audio);
                    for fmt in &mut built {
                        fmt.headers = verified_headers.clone();
                    }
                    (built, Ok(player), Some(ctype), probe_ok)
                }
                Err(err) => {
                    eprintln!("[core-youtube] Tier 1 RustyPipe player failed for {video_id}: {err}");
                    (Vec::new(), Err(err), None, false)
                }
            };

            if should_escalate_to_tier2(
                tier1_client,
                tier1_probe_ok,
                botguard_enabled,
                ytdlp_enabled,
            ) {
                eprintln!(
                    "[core-youtube] Escalating {video_id} to Tier 2 yt-dlp (tier1_client={tier1_client:?}, probe_ok={tier1_probe_ok}, botguard={botguard_enabled})"
                );
                if let Some(ytdlp_bin) =
                    engine_manager::ensure_ytdlp_ready_if_enabled(ytdlp_enabled).await
                {
                    let watch_url = format!("https://www.youtube.com/watch?v={video_id}");
                    match fallback::extract_formats_with_ytdlp(&ytdlp_bin, &watch_url).await {
                        Ok(tier2_formats) if !tier2_formats.is_empty() => {
                            eprintln!(
                                "[core-youtube] Tier 2 yt-dlp extracted {} formats for {video_id}",
                                tier2_formats.len()
                            );
                            formats = tier2_formats;
                        }
                        Ok(_) => {
                            eprintln!(
                                "[core-youtube] Tier 2 yt-dlp returned 0 formats for {video_id}; keeping Tier 1 formats"
                            );
                        }
                        Err(err) => {
                            eprintln!(
                                "[core-youtube] Tier 2 yt-dlp extraction error for {video_id}: {err}; keeping Tier 1 formats"
                            );
                        }
                    }
                }
            }
            let player_res = player_opt;

            match (details_res, player_res) {
                (Ok(details), player_opt) => {
                    let duration_secs = player_opt
                        .as_ref()
                        .map(|p| p.details.duration as u64)
                        .unwrap_or(0);
                    let thumb = player_opt
                        .as_ref()
                        .ok()
                        .map(|p| best_thumbnail_url(&p.details.thumbnail))
                        .filter(|u| !u.is_empty())
                        .unwrap_or_else(|| {
                            format!("https://i.ytimg.com/vi/{video_id}/hqdefault.jpg")
                        });

                    let item = VideoItem {
                        id: details.id.clone(),
                        title: details.name,
                        channel_name: details.channel.name,
                        channel_id: details.channel.id,
                        thumbnail_url: thumb,
                        duration_secs,
                        views_text: format!("{} views", format_compact_count(details.view_count)),
                        published_text: details
                            .publish_date_txt
                            .unwrap_or_else(|| "Published".to_string()),
                        source_url: format!("https://www.youtube.com/watch?v={}", details.id),
                        platform: MediaPlatform::YouTube,
                    };

                    let related = details
                        .recommended
                        .items
                        .into_iter()
                        .map(map_video_item)
                        .collect();

                    Ok(VideoDetails {
                        item,
                        description: details.description.to_plaintext(),
                        likes_text: details
                            .like_count
                            .map(|n| format!("{} likes", format_compact_count(n as u64))),
                        subscriber_count_text: details
                            .channel
                            .subscriber_count
                            .map(|n| format!("{} subscribers", format_compact_count(n))),
                        formats,
                        related,
                    })
                }
                (Err(_details_err), Ok(player)) => {
                    let thumb = {
                        let best = best_thumbnail_url(&player.details.thumbnail);
                        if best.is_empty() {
                            format!("https://i.ytimg.com/vi/{video_id}/hqdefault.jpg")
                        } else {
                            best
                        }
                    };
                    let views_text = player
                        .details
                        .view_count
                        .map(|n| format!("{} views", format_compact_count(n)))
                        .unwrap_or_else(|| "YouTube".to_string());
                    let item = VideoItem {
                        id: player.details.id.clone(),
                        title: player
                            .details
                            .name
                            .unwrap_or_else(|| format!("YouTube Video ({video_id})")),
                        channel_name: player
                            .details
                            .channel_name
                            .unwrap_or_else(|| "YouTube".to_string()),
                        channel_id: player.details.channel_id,
                        thumbnail_url: thumb,
                        duration_secs: player.details.duration as u64,
                        views_text,
                        published_text: "YouTube".to_string(),
                        source_url: format!("https://www.youtube.com/watch?v={}", player.details.id),
                        platform: MediaPlatform::YouTube,
                    };
                    Ok(VideoDetails {
                        item,
                        description: player.details.description.unwrap_or_default(),
                        likes_text: None,
                        subscriber_count_text: None,
                        formats,
                        related: Vec::new(),
                    })
                }
                (Err(details_err), Err(player_err)) => Err(anyhow!(
                    "failed to fetch video {video_id}: details error ({details_err}); player error ({player_err})"
                )),
            }
        })
        .await;

        match &out {
            Ok(d) => {
                eprintln!(
                    "[core-youtube] get_video_details({vid_log}) ready: {} formats in {}ms",
                    d.formats.len(),
                    started.elapsed().as_millis()
                );
                let mut cache = self.details_cache.write().await;
                if cache.len() >= 64 {
                    cache.retain(|_, (ts, _)| ts.elapsed() < Duration::from_secs(300));
                    if cache.len() >= 64 {
                        cache.clear();
                    }
                }
                cache.insert(vid_log, (Instant::now(), d.clone()));
            }
            Err(err) => eprintln!(
                "[core-youtube] get_video_details({vid_log}) failed in {}ms: {err}",
                started.elapsed().as_millis()
            ),
        }
        out
    }

    async fn get_channel(&self, channel_id: &str) -> Result<ChannelPage> {
        self.get_channel_paged(channel_id).await.map(|(ch, _)| ch)
    }

    async fn get_playlist(&self, playlist_id_or_url: &str) -> Result<PlaylistPage> {
        self.get_playlist_paged(playlist_id_or_url)
            .await
            .map(|(pl, _)| pl)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_video_ids_from_all_youtube_url_shapes() {
        assert_eq!(
            extract_video_id("https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=42s").as_deref(),
            Some("dQw4w9WgXcQ")
        );
        assert_eq!(
            extract_video_id("https://youtu.be/dQw4w9WgXcQ?si=abc").as_deref(),
            Some("dQw4w9WgXcQ")
        );
        assert_eq!(
            extract_video_id("https://www.youtube.com/shorts/abcdefghijk").as_deref(),
            Some("abcdefghijk")
        );
        assert_eq!(
            extract_video_id("https://www.youtube.com/embed/1234567890_").as_deref(),
            Some("1234567890_")
        );
        assert_eq!(
            extract_video_id("https://music.youtube.com/watch?v=aB3_dE6-gH9").as_deref(),
            Some("aB3_dE6-gH9")
        );
        assert_eq!(extract_video_id("dQw4w9WgXcQ").as_deref(), Some("dQw4w9WgXcQ"));
        assert_eq!(extract_video_id("https://example.com/watch?v=dQw4w9WgXcQ"), None);
        assert_eq!(extract_video_id("not-a-valid-id"), None);
    }

    #[test]
    fn extracts_playlist_ids_from_urls_and_bare_ids() {
        assert_eq!(
            extract_playlist_id("https://www.youtube.com/playlist?list=PL5dDx681T4bR7ZF1IuWzOv1omlRbE7PiJ")
                .as_deref(),
            Some("PL5dDx681T4bR7ZF1IuWzOv1omlRbE7PiJ")
        );
        assert_eq!(
            extract_playlist_id("https://www.youtube.com/watch?v=dQw4w9WgXcQ&list=PL1234567890ab")
                .as_deref(),
            Some("PL1234567890ab")
        );
        assert_eq!(
            extract_playlist_id("PL5dDx681T4bR7ZF1IuWzOv1omlRbE7PiJ").as_deref(),
            Some("PL5dDx681T4bR7ZF1IuWzOv1omlRbE7PiJ")
        );
        assert_eq!(extract_playlist_id("https://www.youtube.com/watch?v=dQw4w9WgXcQ"), None);
    }

    #[test]
    fn deduplicates_pairs_adaptive_streams_and_sorts_descending() {
        let progressive = vec![RawVideoStream {
            itag: 18,
            url: "https://cdn/prog_360.mp4".into(),
            width: 640,
            height: 360,
            fps: 30,
            bitrate_bps: 700_000,
            size_bytes: Some(10_000_000),
            container: "MP4".into(),
            mime_type: "video/mp4".into(),
            codec: "Avc1".into(),
            is_adaptive: false,
            is_drm: false,
        }];

        let adaptive = vec![
            RawVideoStream {
                itag: 315,
                url: "https://cdn/2160p60.webm".into(),
                width: 3840,
                height: 2160,
                fps: 60,
                bitrate_bps: 20_000_000,
                size_bytes: Some(400_000_000),
                container: "WEBM".into(),
                mime_type: "video/webm".into(),
                codec: "Vp9".into(),
                is_adaptive: true,
                is_drm: false,
            },
            // Duplicate 1080p60: WebM vs MP4 — MP4 should win for compatibility.
            RawVideoStream {
                itag: 303,
                url: "https://cdn/1080p60.webm".into(),
                width: 1920,
                height: 1080,
                fps: 60,
                bitrate_bps: 5_000_000,
                size_bytes: Some(120_000_000),
                container: "WEBM".into(),
                mime_type: "video/webm".into(),
                codec: "Vp9".into(),
                is_adaptive: true,
                is_drm: false,
            },
            RawVideoStream {
                itag: 299,
                url: "https://cdn/1080p60.mp4".into(),
                width: 1920,
                height: 1080,
                fps: 60,
                bitrate_bps: 4_500_000,
                size_bytes: Some(110_000_000),
                container: "MP4".into(),
                mime_type: "video/mp4".into(),
                codec: "Avc1".into(),
                is_adaptive: true,
                is_drm: false,
            },
            // DRM stream must be excluded.
            RawVideoStream {
                itag: 999,
                url: "https://cdn/drm.mp4".into(),
                width: 3840,
                height: 2160,
                fps: 60,
                bitrate_bps: 99_000_000,
                size_bytes: Some(900_000_000),
                container: "MP4".into(),
                mime_type: "video/mp4".into(),
                codec: "Av01".into(),
                is_adaptive: true,
                is_drm: true,
            },
        ];

        let audio = vec![
            RawAudioStream {
                itag: 140,
                url: "https://cdn/audio_140.m4a".into(),
                bitrate_bps: 128_000,
                size_bytes: Some(4_000_000),
                container: "M4A".into(),
                mime_type: "audio/mp4".into(),
                codec: "Mp4a".into(),
            },
            RawAudioStream {
                itag: 251,
                url: "https://cdn/audio_251.webm".into(),
                bitrate_bps: 160_000,
                size_bytes: Some(5_000_000),
                container: "WEBM".into(),
                mime_type: "audio/webm".into(),
                codec: "Opus".into(),
            },
        ];

        let formats = build_stream_formats(&progressive, &adaptive, &audio);

        let video_only: Vec<&StreamFormat> = formats.iter().filter(|f| !f.is_audio_only).collect();
        let audio_only: Vec<&StreamFormat> = formats.iter().filter(|f| f.is_audio_only).collect();

        assert_eq!(video_only.len(), 3);
        // Descending order: 4K 2160p60 -> 1080p60 -> 360p
        assert_eq!(video_only[0].label, "4K 2160p60");
        assert_eq!(video_only[0].container, "MKV");
        assert!(video_only[0].needs_muxing);
        assert_eq!(video_only[0].format_id, "315+251");

        assert_eq!(video_only[1].label, "1080p60");
        assert_eq!(video_only[1].container, "MP4");
        assert!(video_only[1].needs_muxing);
        assert_eq!(video_only[1].format_id, "299+140");
        assert_eq!(video_only[1].filesize_bytes, Some(114_000_000));

        assert_eq!(video_only[2].label, "360p");
        assert!(!video_only[2].needs_muxing);
        assert_eq!(video_only[2].format_id, "18");

        assert_eq!(audio_only.len(), 2);
        assert_eq!(audio_only[0].container, "OPUS");
        assert_eq!(audio_only[1].container, "M4A");
    }

    #[tokio::test]
    #[ignore = "Live network integration test against YouTube via RustyPipe"]
    async fn live_youtube_feed_search_and_formats() {
        let cache = std::env::temp_dir().join("mediahub_live_rp_test");
        let service = RustyPipeService::new(cache).expect("init RustyPipeService");
        println!("BotGuard binary detected: {}", service.botguard_enabled());

        let feed = service
            .fetch_feed(FeedCategory::Tech)
            .await
            .expect("fetch Tech feed");
        println!("Tech feed returned {} videos", feed.len());
        assert!(!feed.is_empty());

        let search_hits = service
            .search("rust programming", SearchFilter::Videos)
            .await
            .expect("search Videos");
        println!("Search returned {} items", search_hits.len());
        assert!(!search_hits.is_empty());

        let first_id = &feed[0].id;
        let details = service
            .get_video_details(first_id)
            .await
            .expect("get_video_details");
        println!(
            "Video '{}' ({}) -> {} formats, {} related",
            details.item.title,
            details.item.id,
            details.formats.len(),
            details.related.len()
        );
        for f in details.formats.iter().take(6) {
            println!(
                "  - {} | {} | mux={} | audio_only={} | size={}",
                f.label,
                f.container,
                f.needs_muxing,
                f.is_audio_only,
                f.formatted_size()
            );
        }
    }

    #[test]
    fn parses_ytdlp_json_fixture_into_deduplicated_formats_with_headers() {
        let fixture = r#"{
            "id": "dQw4w9WgXcQ",
            "title": "Fixture Video",
            "http_headers": {
                "User-Agent": "Mozilla/5.0 (Windows NT 10.0; Win64; x64) YtDlpTest/1.0",
                "Accept-Language": "en-US,en;q=0.5"
            },
            "formats": [
                {
                    "format_id": "sb0",
                    "url": "https://i.ytimg.com/sb/story.mhtml",
                    "ext": "mhtml",
                    "vcodec": "none",
                    "acodec": "none",
                    "protocol": "mhtml"
                },
                {
                    "format_id": "140",
                    "url": "https://rr1.googlevideo.com/videoplayback?itag=140",
                    "ext": "m4a",
                    "vcodec": "none",
                    "acodec": "mp4a.40.2",
                    "abr": 129.5,
                    "filesize": 4000000,
                    "protocol": "https"
                },
                {
                    "format_id": "251",
                    "url": "https://rr1.googlevideo.com/videoplayback?itag=251",
                    "ext": "webm",
                    "vcodec": "none",
                    "acodec": "opus",
                    "abr": 160.2,
                    "filesize_approx": 5000000,
                    "protocol": "https"
                },
                {
                    "format_id": "18",
                    "url": "https://rr1.googlevideo.com/videoplayback?itag=18",
                    "ext": "mp4",
                    "vcodec": "avc1.42001E",
                    "acodec": "mp4a.40.2",
                    "width": 640,
                    "height": 360,
                    "fps": 30,
                    "tbr": 650.0,
                    "filesize": 12000000,
                    "protocol": "https"
                },
                {
                    "format_id": "299",
                    "url": "https://rr1.googlevideo.com/videoplayback?itag=299",
                    "ext": "mp4",
                    "vcodec": "avc1.64002a",
                    "acodec": "none",
                    "width": 1920,
                    "height": 1080,
                    "fps": 60,
                    "vbr": 4200.0,
                    "filesize": 110000000,
                    "protocol": "https",
                    "http_headers": {
                        "User-Agent": "Mozilla/5.0 CustomFormatUA/2.0",
                        "Accept": "*/*"
                    }
                },
                {
                    "format_id": "303",
                    "url": "https://rr1.googlevideo.com/videoplayback?itag=303",
                    "ext": "webm",
                    "vcodec": "vp9",
                    "acodec": "none",
                    "width": 1920,
                    "height": 1080,
                    "fps": 60,
                    "vbr": 4800.0,
                    "filesize": 120000000,
                    "protocol": "https"
                },
                {
                    "format_id": "315",
                    "url": "https://rr1.googlevideo.com/videoplayback?itag=315",
                    "ext": "webm",
                    "vcodec": "vp9",
                    "acodec": "none",
                    "width": 3840,
                    "height": 2160,
                    "fps": 60,
                    "vbr": 18000.0,
                    "filesize_approx": 400000000,
                    "protocol": "https"
                }
            ]
        }"#;

        let formats = fallback::parse_ytdlp_json_formats(fixture).expect("parse yt-dlp JSON");
        let videos: Vec<&StreamFormat> = formats.iter().filter(|f| !f.is_audio_only).collect();
        let audios: Vec<&StreamFormat> = formats.iter().filter(|f| f.is_audio_only).collect();

        // Descending: 4K 2160p60 -> 1080p60 (MP4 preferred over WebM) -> 360p (progressive)
        assert_eq!(videos.len(), 3);
        assert_eq!(videos[0].label, "4K 2160p60");
        assert_eq!(videos[0].container, "MKV");
        assert!(videos[0].needs_muxing);
        assert_eq!(videos[0].format_id, "315+251");
        assert_eq!(videos[0].filesize_bytes, Some(405_000_000));

        assert_eq!(videos[1].label, "1080p60");
        assert_eq!(videos[1].container, "MP4");
        assert!(videos[1].needs_muxing);
        assert_eq!(videos[1].format_id, "299+140");
        assert_eq!(videos[1].filesize_bytes, Some(114_000_000));
        assert!(
            videos[1]
                .headers
                .iter()
                .any(|(k, v)| k == "User-Agent" && v == "Mozilla/5.0 CustomFormatUA/2.0")
        );

        assert_eq!(videos[2].label, "360p");
        assert!(!videos[2].needs_muxing);
        assert_eq!(videos[2].format_id, "18");

        // Audio formats: OPUS + M4A + MP3 320kbps transcode option
        assert!(audios.iter().any(|a| a.container == "OPUS"));
        assert!(audios.iter().any(|a| a.container == "M4A"));
        assert!(audios.iter().any(|a| a.container == "MP3" && a.label == "MP3 320kbps"));
    }

    #[test]
    fn tiered_escalation_prefers_tier2_on_deobf_failure_or_ios_only_without_botguard() {
        // Tier 1 completely failed (e.g. deobfuscation error) -> escalate when enabled.
        assert!(should_escalate_to_tier2(None, false, false, true));
        // Tier 1 probe failed -> escalate when enabled.
        assert!(should_escalate_to_tier2(Some(ClientType::Tv), false, false, true));
        // Only iOS succeeded (with or without BotGuard) -> escalate to avoid 403/throttling.
        assert!(should_escalate_to_tier2(Some(ClientType::Ios), true, false, true));
        assert!(should_escalate_to_tier2(Some(ClientType::Ios), true, true, true));
        // Non-iOS client succeeded and passed probe -> stay on Tier 1.
        assert!(!should_escalate_to_tier2(Some(ClientType::Tv), true, false, true));
        assert!(!should_escalate_to_tier2(Some(ClientType::Android), true, false, true));
        // If user disabled yt-dlp fallback -> never escalate.
        assert!(!should_escalate_to_tier2(None, false, false, false));
        assert!(!should_escalate_to_tier2(Some(ClientType::Ios), true, false, false));
    }
}
