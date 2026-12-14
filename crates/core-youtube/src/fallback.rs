//! Tier 2 `yt-dlp -J` JSON stream URL extractor (used strictly for format extraction & 403 recovery).
//!
//! All browsing (Home feed, Search, Channels, Playlists, and video metadata) stays on `RustyPipe`.
//! All actual downloading and FFmpeg muxing stay in our Rust `core-downloader`.

use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use core_types::{DetectedMediaType, MediaPlatform, StreamFormat, VideoDetails, VideoItem};
use serde::Deserialize;
use tokio::process::Command;

use crate::engine_manager::{configure_hidden_command, detect_js_runtime};

#[derive(Debug, Deserialize)]
struct YtDlpJsonRoot {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    uploader: Option<String>,
    #[serde(default)]
    channel: Option<String>,
    #[serde(default)]
    channel_id: Option<String>,
    #[serde(default)]
    thumbnail: Option<String>,
    #[serde(default)]
    duration: Option<f64>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    extractor_key: Option<String>,
    #[serde(default)]
    webpage_url: Option<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    ext: Option<String>,
    #[serde(default)]
    protocol: Option<String>,
    #[serde(default)]
    formats: Vec<YtDlpFormat>,
    #[serde(default)]
    http_headers: HashMap<String, String>,
    #[serde(default)]
    cookies: Option<String>,
}

#[derive(Debug, Deserialize)]
struct YtDlpFormat {
    #[serde(default)]
    format_id: String,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    ext: Option<String>,
    #[serde(default)]
    vcodec: Option<String>,
    #[serde(default)]
    acodec: Option<String>,
    #[serde(default)]
    width: Option<u32>,
    #[serde(default)]
    height: Option<u32>,
    #[serde(default)]
    fps: Option<f64>,
    #[serde(default)]
    tbr: Option<f64>,
    #[serde(default)]
    vbr: Option<f64>,
    #[serde(default)]
    abr: Option<f64>,
    #[serde(default)]
    filesize: Option<u64>,
    #[serde(default)]
    filesize_approx: Option<u64>,
    #[serde(default)]
    protocol: Option<String>,
    #[serde(default)]
    format_note: Option<String>,
    #[serde(default)]
    language_preference: Option<i32>,
    #[serde(default)]
    has_drm: Option<bool>,
    #[serde(default)]
    http_headers: Option<HashMap<String, String>>,
    #[serde(default)]
    cookies: Option<String>,
}

impl YtDlpFormat {
    fn is_drm(&self) -> bool {
        self.has_drm.unwrap_or(false)
    }

    fn effective_size(&self) -> Option<u64> {
        self.filesize
            .filter(|&s| s > 0)
            .or_else(|| self.filesize_approx.filter(|&s| s > 0))
    }

    fn has_video(&self) -> bool {
        match self.vcodec.as_deref() {
            Some(v) => !v.is_empty() && !v.eq_ignore_ascii_case("none"),
            None => self.height.unwrap_or(0) > 0,
        }
    }

    fn has_audio(&self) -> bool {
        match self.acodec.as_deref() {
            Some(a) => !a.is_empty() && !a.eq_ignore_ascii_case("none"),
            None => false,
        }
    }

    fn is_direct_http(&self) -> bool {
        let Some(url) = self.url.as_deref() else {
            return false;
        };
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return false;
        }
        if let Some(proto) = self.protocol.as_deref() {
            let p = proto.to_ascii_lowercase();
            if p.contains("mhtml") || p.contains("storyboard") {
                return false;
            }
        }
        true
    }

    fn is_m3u8(&self) -> bool {
        let proto_m3u8 = self
            .protocol
            .as_deref()
            .map(|p| p.to_ascii_lowercase().contains("m3u8"))
            .unwrap_or(false);
        let url_m3u8 = self
            .url
            .as_deref()
            .map(|u| u.to_ascii_lowercase().contains(".m3u8"))
            .unwrap_or(false);
        proto_m3u8 || url_m3u8
    }

    fn resolved_headers(
        &self,
        fallback_headers: &HashMap<String, String>,
        fallback_cookies: Option<&str>,
    ) -> Vec<(String, String)> {
        let map = self.http_headers.as_ref().unwrap_or(fallback_headers);
        let mut pairs: Vec<(String, String)> = map
            .iter()
            .filter(|(k, v)| !k.trim().is_empty() && !v.trim().is_empty())
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let has_cookie = pairs
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("cookie"));
        if !has_cookie {
            if let Some(raw_cookies) = self.cookies.as_deref().or(fallback_cookies) {
                if let Some(cookie_hdr) = parse_ytdlp_cookie_header(raw_cookies) {
                    pairs.push(("Cookie".to_string(), cookie_hdr));
                }
            }
        }
        pairs.sort_by(|a, b| a.0.cmp(&b.0));
        pairs
    }
}

fn parse_ytdlp_cookie_header(raw: &str) -> Option<String> {
    let mut kv_pairs = Vec::new();
    for part in raw.split(';') {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some((k, _)) = trimmed.split_once('=') else {
            continue;
        };
        let key_lower = k.trim().to_ascii_lowercase();
        if matches!(
            key_lower.as_str(),
            "domain" | "path" | "expires" | "max-age" | "samesite" | "priority"
        ) {
            continue;
        }
        kv_pairs.push(trimmed.to_string());
    }
    if kv_pairs.is_empty() {
        None
    } else {
        Some(kv_pairs.join("; "))
    }
}

/// Runs `yt-dlp -J --no-playlist --no-warnings --skip-download <video_url>` (30s timeout)
/// and parses the JSON `formats` into deduplicated `Vec<StreamFormat>`.
pub async fn extract_formats_with_ytdlp(
    ytdlp_bin: &Path,
    video_url: &str,
) -> Result<Vec<StreamFormat>> {
    let mut cmd = Command::new(ytdlp_bin);
    cmd.args(["-J", "--no-playlist", "--no-warnings", "--skip-download"]);
    if let Some((rt_name, rt_path)) = detect_js_runtime() {
        cmd.arg("--js-runtimes")
            .arg(format!("{rt_name}:{}", rt_path.display()));
    }
    cmd.arg(video_url);
    configure_hidden_command(&mut cmd);

    let output = tokio::time::timeout(Duration::from_secs(30), cmd.output())
        .await
        .map_err(|_| anyhow!("yt-dlp stream extraction timed out after 30s"))?
        .with_context(|| format!("failed to spawn yt-dlp at {}", ytdlp_bin.display()))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let snippet = stderr.lines().take(3).collect::<Vec<_>>().join(" | ");
        return Err(anyhow!(
            "yt-dlp exited with {}: {}",
            output.status,
            snippet.trim()
        ));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_ytdlp_json_formats(&stdout)
}

/// Runs `yt-dlp -J --no-playlist --no-warnings --skip-download <url>` for any 1,000+ supported sites
/// and returns full `VideoDetails` + deduplicated `StreamFormat`s.
pub async fn extract_universal_url(ytdlp_bin: &Path, url: &str) -> Result<VideoDetails> {
    let mut cmd = Command::new(ytdlp_bin);
    cmd.args(["-J", "--no-playlist", "--no-warnings", "--skip-download"]);
    if let Some((rt_name, rt_path)) = detect_js_runtime() {
        cmd.arg("--js-runtimes")
            .arg(format!("{rt_name}:{}", rt_path.display()));
    }
    cmd.arg(url);
    configure_hidden_command(&mut cmd);

    let output = tokio::time::timeout(Duration::from_secs(35), cmd.output())
        .await
        .map_err(|_| anyhow!("yt-dlp universal extraction timed out after 35s"))?
        .with_context(|| format!("failed to spawn yt-dlp at {}", ytdlp_bin.display()))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let snippet = stderr.lines().take(3).collect::<Vec<_>>().join(" | ");
        return Err(anyhow!(
            "yt-dlp exited with {}: {}",
            output.status,
            snippet.trim()
        ));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_ytdlp_universal_details(&stdout, url)
}

/// Pure offline parser converting universal `yt-dlp -J` JSON into `VideoDetails`.
pub fn parse_ytdlp_universal_details(json_str: &str, source_url: &str) -> Result<VideoDetails> {
    let root: YtDlpJsonRoot = serde_json::from_str(json_str)
        .context("failed to parse universal yt-dlp -J JSON output")?;
    let mut formats = parse_ytdlp_json_formats(json_str).unwrap_or_default();

    if formats.is_empty() {
        if let Some(direct_url) = root.url.as_deref().filter(|u| u.starts_with("http")) {
            let is_hls = root
                .protocol
                .as_deref()
                .map(|p| p.to_ascii_lowercase().contains("m3u8"))
                .unwrap_or(false)
                || direct_url.to_ascii_lowercase().contains(".m3u8");
            let mut headers: Vec<(String, String)> = root
                .http_headers
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            if !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("cookie")) {
                if let Some(raw_cookies) = root.cookies.as_deref() {
                    if let Some(cookie_hdr) = parse_ytdlp_cookie_header(raw_cookies) {
                        headers.push(("Cookie".to_string(), cookie_hdr));
                    }
                }
            }
            headers.sort_by(|a, b| a.0.cmp(&b.0));
            formats.push(StreamFormat {
                format_id: "direct".to_string(),
                label: if is_hls {
                    "HLS Stream".to_string()
                } else {
                    "Best Quality".to_string()
                },
                container: root.ext.clone().unwrap_or_else(|| "mp4".to_string()),
                is_audio_only: false,
                needs_muxing: false,
                filesize_bytes: None,
                video_url: Some(direct_url.to_string()),
                audio_url: None,
                headers,
                media_type: Some(if is_hls {
                    DetectedMediaType::Hls
                } else {
                    DetectedMediaType::Mp4
                }),
                bitrate_kbps: None,
                fps: None,
                codec: None,
                mime_type: if is_hls {
                    "application/vnd.apple.mpegurl".to_string()
                } else {
                    "video/mp4".to_string()
                },
                width: None,
                height: None,
            });
        }
    }

    let platform = infer_platform(source_url, root.extractor_key.as_deref());
    let channel_name = root
        .uploader
        .or(root.channel)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| platform.label().to_string());

    let item = VideoItem {
        id: root
            .id
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "universal".to_string()),
        title: root
            .title
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "Extracted Web Video".to_string()),
        channel_name,
        channel_id: root.channel_id.unwrap_or_default(),
        thumbnail_url: root.thumbnail.unwrap_or_default(),
        duration_secs: root.duration.unwrap_or(0.0).max(0.0) as u64,
        views_text: platform.label().to_string(),
        published_text: "Universal Extractor".to_string(),
        source_url: root
            .webpage_url
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| source_url.to_string()),
        platform,
    };

    Ok(VideoDetails {
        item,
        description: root.description.unwrap_or_default(),
        likes_text: None,
        subscriber_count_text: None,
        formats,
        related: Vec::new(),
    })
}

fn infer_platform(url: &str, extractor_key: Option<&str>) -> MediaPlatform {
    let combined = format!(
        "{} {}",
        url.to_ascii_lowercase(),
        extractor_key.unwrap_or("").to_ascii_lowercase()
    );
    if combined.contains("youtube") || combined.contains("youtu.be") {
        MediaPlatform::YouTube
    } else if combined.contains("tiktok") {
        MediaPlatform::TikTok
    } else if combined.contains("instagram") {
        MediaPlatform::Instagram
    } else if combined.contains("twitter") || combined.contains("x.com") {
        MediaPlatform::X
    } else if combined.contains("facebook") || combined.contains("fb.watch") {
        MediaPlatform::Facebook
    } else if combined.contains("reddit") {
        MediaPlatform::Reddit
    } else if combined.contains("twitch") {
        MediaPlatform::Twitch
    } else {
        MediaPlatform::Generic
    }
}

/// Pure offline parser converting `yt-dlp -J` JSON output into deduplicated descending `Vec<StreamFormat>`.
pub fn parse_ytdlp_json_formats(json_str: &str) -> Result<Vec<StreamFormat>> {
    let root: YtDlpJsonRoot =
        serde_json::from_str(json_str).context("failed to parse yt-dlp -J JSON output")?;

    let mut adaptive_video: Vec<&YtDlpFormat> = Vec::new();
    let mut progressive_video: Vec<&YtDlpFormat> = Vec::new();
    let mut audio_only: Vec<&YtDlpFormat> = Vec::new();

    for fmt in &root.formats {
        if fmt.is_drm() || !fmt.is_direct_http() {
            continue;
        }

        let has_v = fmt.has_video();
        let has_a = fmt.has_audio();

        if has_v && !has_a && fmt.height.unwrap_or(0) > 0 {
            adaptive_video.push(fmt);
        } else if has_v && has_a && fmt.height.unwrap_or(0) > 0 {
            progressive_video.push(fmt);
        } else if !has_v && has_a {
            audio_only.push(fmt);
        }
    }

    // Pick best M4A audio, best OPUS/WebM audio, and best overall audio.
    // Prioritize original/default audio tracks over dubbed-auto tracks, breaking ties by bitrate.
    let audio_bitrate = |a: &&YtDlpFormat| -> u32 {
        a.abr
            .or(a.tbr)
            .map(|k| k.round().max(1.0) as u32)
            .unwrap_or(128)
    };
    let audio_preference_score = |a: &&YtDlpFormat| -> (i32, i32, u32) {
        let note = a.format_note.as_deref().unwrap_or("").to_ascii_lowercase();
        let lang_pref = a.language_preference.unwrap_or(0);
        let original_tier = if note.contains("dubbed") || lang_pref < 0 {
            -1
        } else if note.contains("original") || note.contains("default") {
            2
        } else if lang_pref > 0 {
            1
        } else {
            0
        };
        let non_hls = i32::from(!a.is_m3u8());
        (original_tier * 2 + non_hls, lang_pref, audio_bitrate(a))
    };

    let best_m4a = audio_only
        .iter()
        .filter(|a| {
            a.ext
                .as_deref()
                .map(|e| e.eq_ignore_ascii_case("m4a"))
                .unwrap_or(false)
                || a.acodec
                    .as_deref()
                    .map(|c| c.to_ascii_lowercase().starts_with("mp4a"))
                    .unwrap_or(false)
        })
        .max_by_key(|a| audio_preference_score(a))
        .copied();

    let best_opus = audio_only
        .iter()
        .filter(|a| {
            a.ext
                .as_deref()
                .map(|e| e.eq_ignore_ascii_case("webm"))
                .unwrap_or(false)
                || a.acodec
                    .as_deref()
                    .map(|c| c.to_ascii_lowercase().contains("opus"))
                    .unwrap_or(false)
        })
        .max_by_key(|a| audio_preference_score(a))
        .copied();

    let best_any_audio = audio_only
        .iter()
        .max_by_key(|a| audio_preference_score(a))
        .copied();

    // 1. Adaptive video-only streams paired with best compatible audio.
    let mut video_by_tier: HashMap<(u32, u32), StreamFormat> = HashMap::new();

    for vs in &adaptive_video {
        let height = vs.height.unwrap_or(0);
        if height == 0 {
            continue;
        }
        let fps = vs.fps.unwrap_or(30.0).round() as u32;
        let fps_bucket = if fps >= 50 { 60 } else { 30 };
        let is_mp4_video = vs
            .ext
            .as_deref()
            .map(|e| e.eq_ignore_ascii_case("mp4"))
            .unwrap_or(false);

        let matched_audio = if is_mp4_video {
            best_m4a.or(best_any_audio)
        } else {
            best_opus.or(best_any_audio)
        };
        let Some(audio) = matched_audio else {
            continue;
        };

        let is_m4a_audio = audio
            .ext
            .as_deref()
            .map(|e| e.eq_ignore_ascii_case("m4a"))
            .unwrap_or(false);

        let container = if is_mp4_video && is_m4a_audio {
            "MP4".to_string()
        } else {
            "MKV".to_string()
        };

        let v_kbps = vs.vbr.or(vs.tbr).unwrap_or(0.0).round() as u32;
        let a_kbps = audio.abr.or(audio.tbr).unwrap_or(0.0).round() as u32;
        let total_size = match (vs.effective_size(), audio.effective_size()) {
            (Some(v), Some(a)) => Some(v.saturating_add(a)),
            (Some(v), None) => Some(v),
            _ => None,
        };

        let candidate = StreamFormat {
            format_id: format!("{}+{}", vs.format_id, audio.format_id),
            label: format_resolution_label(height, fps),
            container,
            is_audio_only: false,
            needs_muxing: true,
            filesize_bytes: total_size,
            bitrate_kbps: Some(v_kbps.saturating_add(a_kbps)),
            video_url: vs.url.clone(),
            audio_url: audio.url.clone(),
            mime_type: if is_mp4_video {
                "video/mp4".to_string()
            } else {
                "video/webm".to_string()
            },
            width: vs.width,
            height: Some(height),
            fps: Some(fps),
            codec: vs.vcodec.clone(),
            headers: vs.resolved_headers(&root.http_headers, root.cookies.as_deref()),
            media_type: if vs.is_m3u8() || audio.is_m3u8() {
                Some(DetectedMediaType::Hls)
            } else {
                None
            },
        };

        let key = (height, fps_bucket);
        let replace = match video_by_tier.get(&key) {
            None => true,
            Some(existing) => is_better_video_candidate(&candidate, existing),
        };
        if replace {
            video_by_tier.insert(key, candidate);
        }
    }

    // 2. Progressive video streams (needs_muxing = false).
    for vs in &progressive_video {
        let height = vs.height.unwrap_or(0);
        if height == 0 {
            continue;
        }
        let fps = vs.fps.unwrap_or(30.0).round() as u32;
        let fps_bucket = if fps >= 50 { 60 } else { 30 };
        let container = vs
            .ext
            .as_deref()
            .unwrap_or("mp4")
            .to_ascii_uppercase();
        let kbps = vs.tbr.or(vs.vbr).unwrap_or(0.0).round() as u32;

        let candidate = StreamFormat {
            format_id: vs.format_id.clone(),
            label: format_resolution_label(height, fps),
            container: container.clone(),
            is_audio_only: false,
            needs_muxing: false,
            filesize_bytes: vs.effective_size(),
            bitrate_kbps: Some(kbps),
            video_url: vs.url.clone(),
            audio_url: None,
            mime_type: format!("video/{}", container.to_ascii_lowercase()),
            width: vs.width,
            height: Some(height),
            fps: Some(fps),
            codec: vs.vcodec.clone(),
            headers: vs.resolved_headers(&root.http_headers, root.cookies.as_deref()),
            media_type: if vs.is_m3u8() {
                Some(DetectedMediaType::Hls)
            } else {
                None
            },
        };

        let key = (height, fps_bucket);
        let replace = match video_by_tier.get(&key) {
            None => true,
            Some(existing) => {
                let exist_hls = matches!(existing.media_type, Some(DetectedMediaType::Hls));
                let cand_hls = matches!(candidate.media_type, Some(DetectedMediaType::Hls));
                let exist_v16 = existing
                    .video_url
                    .as_deref()
                    .map(|u| u.contains("v16-webapp-prime.tiktok.com"))
                    .unwrap_or(false);
                let cand_v16 = candidate
                    .video_url
                    .as_deref()
                    .map(|u| u.contains("v16-webapp-prime.tiktok.com"))
                    .unwrap_or(false);
                (exist_hls && !cand_hls)
                    || (exist_v16 && !cand_v16 && cand_hls == exist_hls)
                    || (height <= 360 && cand_hls == exist_hls && !(cand_v16 && !exist_v16))
            }
        };
        if replace {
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

    // 3. Deduplicated audio-only formats (M4A, OPUS) + MP3 320kbps FFmpeg transcode option.
    let mut audio_by_key: HashMap<(String, u32), ((i32, i32, u32), StreamFormat)> = HashMap::new();
    for a in &audio_only {
        let kbps = audio_bitrate(a);
        let score = audio_preference_score(a);
        let bucket = (kbps / 32) * 32;
        let ext_lower = a.ext.as_deref().unwrap_or("m4a").to_ascii_lowercase();
        let container = if ext_lower == "webm"
            || a.acodec
                .as_deref()
                .map(|c| c.to_ascii_lowercase().contains("opus"))
                .unwrap_or(false)
        {
            "OPUS".to_string()
        } else {
            ext_lower.to_ascii_uppercase()
        };

        let candidate = StreamFormat {
            format_id: a.format_id.clone(),
            label: format!("{container} {kbps}kbps"),
            container: container.clone(),
            is_audio_only: true,
            needs_muxing: false,
            filesize_bytes: a.effective_size(),
            bitrate_kbps: Some(kbps),
            video_url: None,
            audio_url: a.url.clone(),
            mime_type: format!("audio/{ext_lower}"),
            width: None,
            height: None,
            fps: None,
            codec: a.acodec.clone(),
            headers: a.resolved_headers(&root.http_headers, root.cookies.as_deref()),
            media_type: if a.is_m3u8() {
                Some(DetectedMediaType::Hls)
            } else {
                None
            },
        };

        let key = (container, bucket);
        let replace = match audio_by_key.get(&key) {
            None => true,
            Some((existing_score, _)) => score > *existing_score,
        };
        if replace {
            audio_by_key.insert(key, (score, candidate));
        }
    }

    let mut scored_audio: Vec<((i32, i32, u32), StreamFormat)> = audio_by_key.into_values().collect();
    scored_audio.sort_by(|a, b| b.0.cmp(&a.0));
    let mut audio_formats: Vec<StreamFormat> = scored_audio.into_iter().map(|(_, f)| f).collect();

    // Append MP3 320kbps FFmpeg transcode option backed by the best available audio stream.
    if let Some(best_audio) = best_any_audio {
        audio_formats.push(StreamFormat {
            format_id: format!("{}-mp3", best_audio.format_id),
            label: "MP3 320kbps".to_string(),
            container: "MP3".to_string(),
            is_audio_only: true,
            needs_muxing: false,
            filesize_bytes: best_audio.effective_size(),
            bitrate_kbps: Some(320),
            video_url: None,
            audio_url: best_audio.url.clone(),
            mime_type: "audio/mpeg".to_string(),
            width: None,
            height: None,
            fps: None,
            codec: Some("mp3 (FFmpeg)".to_string()),
            headers: best_audio.resolved_headers(&root.http_headers, root.cookies.as_deref()),
            media_type: if best_audio.is_m3u8() {
                Some(DetectedMediaType::Hls)
            } else {
                None
            },
        });
    }

    video_formats.extend(audio_formats);
    Ok(video_formats)
}

fn is_better_video_candidate(cand: &StreamFormat, existing: &StreamFormat) -> bool {
    let cand_hls = matches!(cand.media_type, Some(DetectedMediaType::Hls));
    let exist_hls = matches!(existing.media_type, Some(DetectedMediaType::Hls));
    if cand_hls != exist_hls {
        return !cand_hls;
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn original_audio_beats_higher_bitrate_dubbed_auto() {
        let json = r#"{
            "formats": [
                {
                    "format_id": "137",
                    "url": "https://rr1.googlevideo.com/videoplayback?itag=137",
                    "ext": "mp4",
                    "vcodec": "avc1.640028",
                    "acodec": "none",
                    "width": 1920,
                    "height": 1080,
                    "fps": 30.0,
                    "vbr": 2500.0,
                    "protocol": "https"
                },
                {
                    "format_id": "251-11",
                    "url": "https://rr1.googlevideo.com/videoplayback?itag=251&lang=uk",
                    "ext": "webm",
                    "vcodec": "none",
                    "acodec": "opus",
                    "abr": 148.0,
                    "format_note": "medium, dubbed-auto",
                    "language_preference": -10,
                    "protocol": "https"
                },
                {
                    "format_id": "251-12",
                    "url": "https://rr1.googlevideo.com/videoplayback?itag=251&lang=en",
                    "ext": "webm",
                    "vcodec": "none",
                    "acodec": "opus",
                    "abr": 105.0,
                    "format_note": "medium, original (default)",
                    "language_preference": 10,
                    "protocol": "https"
                }
            ]
        }"#;

        let formats = parse_ytdlp_json_formats(json).expect("json should parse");
        let video_1080 = formats
            .iter()
            .find(|f| f.height == Some(1080))
            .expect("1080p format expected");
        assert_eq!(video_1080.format_id, "137+251-12");
        assert!(
            video_1080
                .audio_url
                .as_deref()
                .unwrap_or("")
                .contains("lang=en")
        );

        let mp3 = formats
            .iter()
            .find(|f| f.container == "MP3")
            .expect("MP3 transcode expected");
        assert_eq!(mp3.format_id, "251-12-mp3");

        let first_audio = formats
            .iter()
            .find(|f| f.is_audio_only)
            .expect("audio-only format expected");
        assert_eq!(first_audio.format_id, "251-12");
    }

    #[test]
    fn https_1080p_preferred_over_m3u8_1080p_and_m3u8_fallback_tagged_hls() {
        let json_both = r#"{
            "formats": [
                {
                    "format_id": "270",
                    "url": "https://manifest.googlevideo.com/api/manifest/hls_playlist/itag/270/file.m3u8",
                    "ext": "mp4",
                    "vcodec": "avc1.640028",
                    "acodec": "none",
                    "width": 1920,
                    "height": 1080,
                    "fps": 30.0,
                    "vbr": 4000.0,
                    "protocol": "m3u8_native"
                },
                {
                    "format_id": "137",
                    "url": "https://rr1.googlevideo.com/videoplayback?itag=137",
                    "ext": "mp4",
                    "vcodec": "avc1.640028",
                    "acodec": "none",
                    "width": 1920,
                    "height": 1080,
                    "fps": 30.0,
                    "vbr": 2500.0,
                    "protocol": "https"
                },
                {
                    "format_id": "140",
                    "url": "https://rr1.googlevideo.com/videoplayback?itag=140",
                    "ext": "m4a",
                    "vcodec": "none",
                    "acodec": "mp4a.40.2",
                    "abr": 128.0,
                    "format_note": "medium, original (default)",
                    "protocol": "https"
                }
            ]
        }"#;

        let formats = parse_ytdlp_json_formats(json_both).expect("json should parse");
        let video_1080 = formats
            .iter()
            .find(|f| f.height == Some(1080))
            .expect("1080p format expected");
        assert_eq!(video_1080.format_id, "137+140");
        assert_eq!(video_1080.media_type, None);

        let json_hls_only = r#"{
            "formats": [
                {
                    "format_id": "270",
                    "url": "https://manifest.googlevideo.com/api/manifest/hls_playlist/itag/270/file.m3u8",
                    "ext": "mp4",
                    "vcodec": "avc1.640028",
                    "acodec": "none",
                    "width": 1920,
                    "height": 1080,
                    "fps": 30.0,
                    "vbr": 4000.0,
                    "protocol": "m3u8_native"
                },
                {
                    "format_id": "140",
                    "url": "https://rr1.googlevideo.com/videoplayback?itag=140",
                    "ext": "m4a",
                    "vcodec": "none",
                    "acodec": "mp4a.40.2",
                    "abr": 128.0,
                    "protocol": "https"
                }
            ]
        }"#;

        let hls_formats = parse_ytdlp_json_formats(json_hls_only).expect("json should parse");
        let hls_1080 = hls_formats
            .iter()
            .find(|f| f.height == Some(1080))
            .expect("1080p HLS format expected");
        assert_eq!(hls_1080.format_id, "270+140");
        assert_eq!(hls_1080.media_type, Some(DetectedMediaType::Hls));
    }

    #[test]
    fn parses_universal_tiktok_json_details() {
        let json = r#"{
            "id": "7123456789",
            "title": "Cool TikTok Clip",
            "uploader": "@creator",
            "thumbnail": "https://cdn.tiktok.com/thumb.jpg",
            "duration": 24.5,
            "extractor_key": "TikTok",
            "webpage_url": "https://www.tiktok.com/@creator/video/7123456789",
            "formats": [
                {
                    "format_id": "h264_1080p",
                    "url": "https://v16.tiktokcdn.com/video.mp4",
                    "ext": "mp4",
                    "vcodec": "h264",
                    "acodec": "aac",
                    "width": 1080,
                    "height": 1920,
                    "protocol": "https"
                }
            ]
        }"#;
        let details = parse_ytdlp_universal_details(
            json,
            "https://www.tiktok.com/@creator/video/7123456789",
        )
        .expect("universal json should parse");
        assert_eq!(details.item.platform, MediaPlatform::TikTok);
        assert_eq!(details.item.title, "Cool TikTok Clip");
        assert_eq!(details.item.channel_name, "@creator");
        assert_eq!(details.item.duration_secs, 24);
        assert_eq!(details.formats.len(), 1);
        assert_eq!(details.formats[0].format_id, "h264_1080p");
    }
}
