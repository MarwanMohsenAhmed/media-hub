//! Real YouTube browsing, search, channel/playlist, and stream extraction engine
//! powered by `rustypipe` (Phase 3).

use std::collections::HashMap;
use std::path::PathBuf;

use anyhow::{Context, Result, anyhow};
use async_trait::async_trait;
use core_types::{
    ChannelPage, CoreError, FeedCategory, MediaPlatform, PlaylistPage, SearchFilter,
    SearchResultItem, StreamFormat, VideoDetails, VideoItem, format_compact_count,
};
use rustypipe::client::RustyPipe;
use rustypipe::model as rp;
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

/// Live YouTube engine backed by `rustypipe` with persistent local JS-player cache
/// and graceful optional BotGuard binary detection.
pub struct RustyPipeService {
    client: RustyPipe,
    botguard_enabled: bool,
}

impl RustyPipeService {
    /// Initializes `RustyPipe::builder()` with a persistent cache directory so JS player
    /// signatures survive restarts. Enables `rustypipe-botguard` automatically if found on PATH,
    /// without ever failing startup if absent.
    pub fn new(cache_dir: PathBuf) -> Result<Self> {
        std::fs::create_dir_all(&cache_dir).with_context(|| {
            format!(
                "failed to create rustypipe cache dir {}",
                cache_dir.display()
            )
        })?;

        let botguard_path = find_executable_on_path("rustypipe-botguard");
        let botguard_enabled = botguard_path.is_some();

        let mut builder = RustyPipe::builder().storage_dir(&cache_dir);
        if let Some(bin) = botguard_path {
            builder = builder.botguard_bin(bin);
        } else {
            builder = builder.no_botguard();
        }

        let client = builder
            .build()
            .context("failed to build RustyPipe HTTP client")?;

        Ok(Self {
            client,
            botguard_enabled,
        })
    }

    /// Returns whether an external `rustypipe-botguard` binary was detected on PATH.
    pub fn botguard_enabled(&self) -> bool {
        self.botguard_enabled
    }
}

/// Scans `PATH` for an executable binary name (handles `.exe` on Windows).
fn find_executable_on_path(binary_name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(binary_name);
        if candidate.is_file() {
            return Some(candidate);
        }
        #[cfg(windows)]
        {
            let exe = dir.join(format!("{binary_name}.exe"));
            if exe.is_file() {
                return Some(exe);
            }
        }
    }
    None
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

#[async_trait]
impl YouTubeService for RustyPipeService {
    async fn fetch_feed(&self, category: FeedCategory) -> Result<Vec<VideoItem>> {
        match category {
            FeedCategory::Trending => {
                let trending = self.client.query().trending().await;
                match trending {
                    Ok(items) if !items.is_empty() => {
                        Ok(items.into_iter().map(map_video_item).collect())
                    }
                    _ => {
                        // Graceful fallback if YouTube's trending endpoint is empty/restricted in a region.
                        let filter = RpSearchFilter::new().item_type(ItemType::Video);
                        let res = self
                            .client
                            .query()
                            .search_filter::<rp::VideoItem, _>("trending popular videos", &filter)
                            .await
                            .context("failed to fetch YouTube Trending feed")?;
                        Ok(res.items.items.into_iter().map(map_video_item).collect())
                    }
                }
            }
            FeedCategory::Music => {
                let filter = RpSearchFilter::new().item_type(ItemType::Video);
                let res = self
                    .client
                    .query()
                    .search_filter::<rp::VideoItem, _>("official music video", &filter)
                    .await
                    .context("failed to fetch YouTube Music feed")?;
                Ok(res.items.items.into_iter().map(map_video_item).collect())
            }
            FeedCategory::Gaming => {
                let filter = RpSearchFilter::new().item_type(ItemType::Video);
                let res = self
                    .client
                    .query()
                    .search_filter::<rp::VideoItem, _>("gaming gameplay trailer", &filter)
                    .await
                    .context("failed to fetch YouTube Gaming feed")?;
                Ok(res.items.items.into_iter().map(map_video_item).collect())
            }
            FeedCategory::News => {
                let filter = RpSearchFilter::new().item_type(ItemType::Video);
                let res = self
                    .client
                    .query()
                    .search_filter::<rp::VideoItem, _>("world news highlights", &filter)
                    .await
                    .context("failed to fetch YouTube News feed")?;
                Ok(res.items.items.into_iter().map(map_video_item).collect())
            }
            FeedCategory::Tech => {
                let filter = RpSearchFilter::new().item_type(ItemType::Video);
                let res = self
                    .client
                    .query()
                    .search_filter::<rp::VideoItem, _>(
                        "rust programming systems tech review",
                        &filter,
                    )
                    .await
                    .context("failed to fetch YouTube Tech feed")?;
                Ok(res.items.items.into_iter().map(map_video_item).collect())
            }
        }
    }

    async fn search(&self, query: &str, filter: SearchFilter) -> Result<Vec<SearchResultItem>> {
        let q = query.trim();
        if q.is_empty() {
            return Ok(Vec::new());
        }

        match filter {
            SearchFilter::All => {
                let res = self
                    .client
                    .query()
                    .search::<rp::YouTubeItem, _>(q)
                    .await
                    .with_context(|| format!("YouTube search failed for '{q}'"))?;
                Ok(res
                    .items
                    .items
                    .into_iter()
                    .map(|item| match item {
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
                    })
                    .collect())
            }
            SearchFilter::Videos => {
                let rp_filter = RpSearchFilter::new().item_type(ItemType::Video);
                let res = self
                    .client
                    .query()
                    .search_filter::<rp::VideoItem, _>(q, &rp_filter)
                    .await
                    .with_context(|| format!("YouTube video search failed for '{q}'"))?;
                Ok(res
                    .items
                    .items
                    .into_iter()
                    .map(|v| SearchResultItem::Video(map_video_item(v)))
                    .collect())
            }
            SearchFilter::Channels => {
                let rp_filter = RpSearchFilter::new().item_type(ItemType::Channel);
                let res = self
                    .client
                    .query()
                    .search_filter::<rp::ChannelItem, _>(q, &rp_filter)
                    .await
                    .with_context(|| format!("YouTube channel search failed for '{q}'"))?;
                Ok(res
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
                    .collect())
            }
            SearchFilter::Playlists => {
                let rp_filter = RpSearchFilter::new().item_type(ItemType::Playlist);
                let res = self
                    .client
                    .query()
                    .search_filter::<rp::PlaylistItem, _>(q, &rp_filter)
                    .await
                    .with_context(|| format!("YouTube playlist search failed for '{q}'"))?;
                Ok(res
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
                    .collect())
            }
        }
    }

    async fn get_video_details(&self, video_id_or_url: &str) -> Result<VideoDetails> {
        let video_id = extract_video_id(video_id_or_url)
            .unwrap_or_else(|| video_id_or_url.trim().to_string());

        let q_details = self.client.query();
        let q_player = self.client.query();
        let (details_res, player_res) = tokio::join!(
            q_details.video_details(&video_id),
            q_player.player(&video_id),
        );

        let formats = match &player_res {
            Ok(player) => {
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
                build_stream_formats(&progressive, &adaptive, &audio)
            }
            Err(err) => {
                eprintln!("[core-youtube] player() warning for {video_id}: {err}");
                Vec::new()
            }
        };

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
                    .unwrap_or_else(|| format!("https://i.ytimg.com/vi/{video_id}/hqdefault.jpg"));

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
    }

    async fn get_channel(&self, channel_id: &str) -> Result<ChannelPage> {
        let ch = self
            .client
            .query()
            .channel_videos(channel_id)
            .await
            .with_context(|| format!("failed to load channel '{channel_id}'"))?;

        let banner_url = {
            let url = best_thumbnail_url(&ch.banner);
            (!url.is_empty()).then_some(url)
        };

        Ok(ChannelPage {
            channel_id: ch.id,
            name: ch.name,
            avatar_url: best_thumbnail_url(&ch.avatar),
            banner_url,
            subscriber_count: ch
                .subscriber_count
                .map(|n| format!("{} subscribers", format_compact_count(n))),
            description: ch.description,
            videos: ch.content.items.into_iter().map(map_video_item).collect(),
        })
    }

    async fn get_playlist(&self, playlist_id_or_url: &str) -> Result<PlaylistPage> {
        let playlist_id = extract_playlist_id(playlist_id_or_url)
            .unwrap_or_else(|| playlist_id_or_url.trim().to_string());

        let pl = self
            .client
            .query()
            .playlist(&playlist_id)
            .await
            .with_context(|| format!("failed to load playlist '{playlist_id}'"))?;

        Ok(PlaylistPage {
            playlist_id: pl.id,
            title: pl.name,
            channel_name: pl
                .channel
                .map(|c| c.name)
                .unwrap_or_else(|| "YouTube Playlist".to_string()),
            video_count: Some(pl.video_count),
            videos: pl.videos.items.into_iter().map(map_video_item).collect(),
        })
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
}
