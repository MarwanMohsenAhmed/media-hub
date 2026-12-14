//! Media detection, noise/ad suppression, deduplication, and per-tab store.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, RwLock};

use anyhow::Result;
use async_channel::{Receiver, Sender};
use async_trait::async_trait;
use core_types::{DetectedMedia, DetectedMediaType};
use serde::Deserialize;
use url::Url;
use uuid::Uuid;

use crate::MediaSniffer;

const DESKTOP_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

const AD_AND_TRACKER_DOMAINS: &[&str] = &[
    "doubleclick.net",
    "googlesyndication.com",
    "google-analytics.com",
    "googletagmanager.com",
    "googleadservices.com",
    "adservice.google",
    "connect.facebook.net",
    "scorecardresearch.com",
    "quantserve.com",
    "taboola.com",
    "outbrain.com",
    "criteo.com",
    "pubmatic.com",
    "rubiconproject.com",
    "openx.net",
    "adsrvr.org",
];

const NOISE_PATH_EXTENSIONS: &[&str] = &[
    ".ts", ".m4s", ".vtt", ".srt", ".ass", ".ttml", ".jpg", ".jpeg", ".png", ".webp", ".gif",
    ".svg", ".ico", ".woff", ".woff2", ".ttf", ".css", ".js", ".json", ".xml", ".html",
];

const VOLATILE_TRACKING_PARAMS: &[&str] = &[
    "utm_source",
    "utm_medium",
    "utm_campaign",
    "utm_term",
    "utm_content",
    "fbclid",
    "gclid",
    "mc_cid",
    "mc_eid",
    "_nc_ht",
    "_nc_cat",
    "__tn__",
];

/// Payload posted from `SNIFFER_INIT_SCRIPT` via `window.ipc.postMessage`.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SnifferIpcMessage {
    MediaDetected {
        url: String,
        #[serde(default)]
        mime: Option<String>,
        #[serde(default)]
        title: String,
        #[serde(default)]
        page_url: String,
        #[serde(default)]
        cookies: String,
    },
    NavUpdate {
        url: String,
        #[serde(default)]
        title: String,
    },
}

/// Event emitted when `SnifferEngine` processes a WebView IPC message.
#[derive(Debug, Clone)]
pub enum SnifferUpdate {
    Media(DetectedMedia),
    Navigation { url: String, title: String },
}

#[derive(Default)]
struct SnifferState {
    active_tab_id: String,
    per_tab: HashMap<String, Vec<DetectedMedia>>,
    seen_per_tab: HashMap<String, HashSet<String>>,
}

/// Real per-tab media sniffer & noise-filtering engine.
#[derive(Clone)]
pub struct SnifferEngine {
    state: Arc<RwLock<SnifferState>>,
    tx: Sender<DetectedMedia>,
    rx: Receiver<DetectedMedia>,
}

impl Default for SnifferEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl SnifferEngine {
    pub fn new() -> Self {
        let (tx, rx) = async_channel::bounded(256);
        Self {
            state: Arc::new(RwLock::new(SnifferState {
                active_tab_id: "default".to_string(),
                ..Default::default()
            })),
            tx,
            rx,
        }
    }

    pub fn set_active_tab(&self, tab_id: impl Into<String>) {
        if let Ok(mut guard) = self.state.write() {
            guard.active_tab_id = tab_id.into();
        }
    }

    /// Parses and ingests a raw JSON IPC payload from a WebView tab.
    pub fn ingest_ipc_message(&self, tab_id: &str, raw_json: &str) -> Option<SnifferUpdate> {
        let msg: SnifferIpcMessage = serde_json::from_str(raw_json).ok()?;
        match msg {
            SnifferIpcMessage::NavUpdate { url, title } => {
                if is_internal_browser_url(&url) {
                    return None;
                }
                Some(SnifferUpdate::Navigation { url, title })
            }
            SnifferIpcMessage::MediaDetected {
                url,
                mime,
                title,
                page_url,
                cookies,
            } => {
                let candidate = classify_and_build_media(
                    &url,
                    mime.as_deref(),
                    &title,
                    &page_url,
                    &cookies,
                )?;
                let norm = normalize_dedup_key(&candidate.url);
                let mut guard = self.state.write().ok()?;
                let seen = guard.seen_per_tab.entry(tab_id.to_string()).or_default();
                if !seen.insert(norm) {
                    return None;
                }
                let list = guard.per_tab.entry(tab_id.to_string()).or_default();
                list.insert(0, candidate.clone());
                if list.len() > 200 {
                    list.truncate(200);
                }
                drop(guard);
                let _ = self.tx.try_send(candidate.clone());
                Some(SnifferUpdate::Media(candidate))
            }
        }
    }

    pub fn list_for_tab(&self, tab_id: &str) -> Vec<DetectedMedia> {
        self.state
            .read()
            .ok()
            .and_then(|g| g.per_tab.get(tab_id).cloned())
            .unwrap_or_default()
    }

    pub fn clear_tab(&self, tab_id: &str) {
        if let Ok(mut guard) = self.state.write() {
            guard.per_tab.remove(tab_id);
            guard.seen_per_tab.remove(tab_id);
        }
    }

    pub fn remove_tab(&self, tab_id: &str) {
        self.clear_tab(tab_id);
    }
}

#[async_trait]
impl MediaSniffer for SnifferEngine {
    async fn start_session(&self, target_url: &str) -> Result<()> {
        let mut guard = self
            .state
            .write()
            .map_err(|_| anyhow::anyhow!("sniffer lock poisoned"))?;
        guard.active_tab_id = target_url.to_string();
        Ok(())
    }

    async fn stop_session(&self) -> Result<()> {
        Ok(())
    }

    async fn list_detected(&self) -> Result<Vec<DetectedMedia>> {
        let guard = self
            .state
            .read()
            .map_err(|_| anyhow::anyhow!("sniffer lock poisoned"))?;
        Ok(guard
            .per_tab
            .get(&guard.active_tab_id)
            .cloned()
            .unwrap_or_default())
    }

    fn subscribe_detected(&self) -> Receiver<DetectedMedia> {
        self.rx.clone()
    }
}

/// Returns true for internal browser error/system URLs that must not overwrite the tab URL.
pub fn is_internal_browser_url(raw_url: &str) -> bool {
    let lower = raw_url.trim().to_ascii_lowercase();
    lower.starts_with("chrome-error://")
        || lower.starts_with("edge-error://")
        || lower.starts_with("edge://")
        || lower.starts_with("chrome://")
        || lower.starts_with("about:neterror")
        || lower.starts_with("data:")
        || lower.starts_with("javascript:")
        || lower.starts_with("blob:")
}

/// Validates, filters noise/ads/segments, classifies, and enriches a candidate stream URL.
pub fn classify_and_build_media(
    raw_url: &str,
    mime: Option<&str>,
    page_title: &str,
    page_url: &str,
    cookies: &str,
) -> Option<DetectedMedia> {
    let trimmed = raw_url.trim();
    let parsed = Url::parse(trimmed).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }

    let host = parsed.host_str()?.to_ascii_lowercase();
    if is_ad_or_tracker(&host, parsed.path()) {
        return None;
    }

    let path_lower = parsed.path().to_ascii_lowercase();
    if NOISE_PATH_EXTENSIONS
        .iter()
        .any(|ext| path_lower.ends_with(ext))
    {
        return None;
    }

    let media_type = classify_media_type(&parsed, mime)?;
    let quality_hint = infer_quality_hint(trimmed, media_type);
    let title_hint = build_title_hint(page_title, &parsed, &host);

    let mut headers = vec![("User-Agent".to_string(), DESKTOP_USER_AGENT.to_string())];
    let referer = page_url.trim();
    if referer.starts_with("http://") || referer.starts_with("https://") {
        headers.push(("Referer".to_string(), referer.to_string()));
    }

    let clean_cookies = cookies.trim();
    let cookies_opt = if clean_cookies.is_empty() {
        None
    } else {
        Some(clean_cookies.to_string())
    };

    Some(DetectedMedia {
        id: Uuid::new_v4(),
        url: trimmed.to_string(),
        title_hint,
        media_type,
        quality_hint,
        size_bytes: None,
        headers,
        cookies: cookies_opt,
    })
}

fn is_ad_or_tracker(host: &str, path: &str) -> bool {
    if AD_AND_TRACKER_DOMAINS
        .iter()
        .any(|d| host == *d || host.ends_with(&format!(".{d}")))
    {
        return true;
    }
    let lower_path = path.to_ascii_lowercase();
    (host.contains("facebook.com") && lower_path.starts_with("/tr"))
        || lower_path.contains("/pixel")
        || lower_path.contains("/beacon")
        || lower_path.contains("/analytics")
}

fn classify_media_type(url: &Url, mime: Option<&str>) -> Option<DetectedMediaType> {
    let path = url.path().to_ascii_lowercase();
    let full = url.as_str().to_ascii_lowercase();
    let mime_l = mime.unwrap_or("").to_ascii_lowercase();

    if path.ends_with(".m3u8")
        || full.contains(".m3u8?")
        || mime_l.contains("mpegurl")
    {
        return Some(DetectedMediaType::Hls);
    }

    if path.ends_with(".mpd")
        || full.contains(".mpd?")
        || mime_l.contains("dash+xml")
    {
        return Some(DetectedMediaType::Dash);
    }

    if path.ends_with(".m4a")
        || path.ends_with(".mp3")
        || path.ends_with(".aac")
        || path.ends_with(".ogg")
        || path.ends_with(".opus")
        || mime_l.starts_with("audio/")
        || full.contains("mime=audio")
    {
        return Some(DetectedMediaType::Audio);
    }

    if path.ends_with(".mp4")
        || path.ends_with(".webm")
        || path.ends_with(".mkv")
        || path.ends_with(".mov")
        || full.contains(".mp4?")
        || mime_l.starts_with("video/")
        || full.contains("mime=video")
    {
        return Some(DetectedMediaType::Mp4);
    }

    None
}

fn infer_quality_hint(url: &str, media_type: DetectedMediaType) -> Option<String> {
    let lower = url.to_ascii_lowercase();
    for (pat, label) in [
        ("2160p", "4K (2160p)"),
        ("4k", "4K (2160p)"),
        ("1440p", "1440p"),
        ("1080p", "1080p"),
        ("720p", "720p"),
        ("480p", "480p"),
        ("360p", "360p"),
        ("240p", "240p"),
        ("master", "Master Playlist"),
    ] {
        if lower.contains(pat) {
            return Some(label.to_string());
        }
    }
    match media_type {
        DetectedMediaType::Audio => Some("Audio".to_string()),
        DetectedMediaType::Hls => Some("HLS Stream".to_string()),
        DetectedMediaType::Dash => Some("DASH Stream".to_string()),
        DetectedMediaType::Mp4 => None,
    }
}

fn build_title_hint(page_title: &str, url: &Url, host: &str) -> String {
    let clean_title = page_title.trim();
    if !clean_title.is_empty() {
        return clean_title.to_string();
    }
    if let Some(seg) = url
        .path_segments()
        .and_then(|mut s| s.rfind(|p| !p.is_empty()))
    {
        return seg.to_string();
    }
    format!("Stream from {host}")
}

fn normalize_dedup_key(raw_url: &str) -> String {
    let Ok(mut parsed) = Url::parse(raw_url) else {
        return raw_url.to_string();
    };
    let kept: Vec<(String, String)> = parsed
        .query_pairs()
        .filter(|(k, _)| !VOLATILE_TRACKING_PARAMS.contains(&k.as_ref()))
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    if kept.is_empty() {
        parsed.set_query(None);
    } else {
        let mut pairs = parsed.query_pairs_mut();
        pairs.clear();
        for (k, v) in kept {
            pairs.append_pair(&k, &v);
        }
    }
    parsed.set_fragment(None);
    parsed.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_hls_dash_mp4_and_content_type_with_referer() {
        let engine = SnifferEngine::new();

        let hls_msg = r#"{
            "kind": "media_detected",
            "url": "https://cdn.example.com/hls/1080p/master.m3u8?token=abc",
            "mime": "application/vnd.apple.mpegurl",
            "title": "Sample Stream",
            "page_url": "https://example.com/watch/1",
            "cookies": "sid=xyz"
        }"#;
        let Some(SnifferUpdate::Media(m1)) = engine.ingest_ipc_message("tab-1", hls_msg) else {
            panic!("expected HLS detection");
        };
        assert_eq!(m1.media_type, DetectedMediaType::Hls);
        assert_eq!(m1.quality_hint.as_deref(), Some("1080p"));
        assert!(m1
            .headers
            .iter()
            .any(|(k, v)| k == "Referer" && v == "https://example.com/watch/1"));
        assert_eq!(m1.cookies.as_deref(), Some("sid=xyz"));

        let dash_msg = r#"{
            "kind": "media_detected",
            "url": "https://cdn.example.com/dash/4k_stream.mpd",
            "mime": null,
            "title": "4K Stream",
            "page_url": "https://example.com/v/2",
            "cookies": ""
        }"#;
        let Some(SnifferUpdate::Media(m2)) = engine.ingest_ipc_message("tab-1", dash_msg) else {
            panic!("expected DASH detection");
        };
        assert_eq!(m2.media_type, DetectedMediaType::Dash);
        assert_eq!(m2.quality_hint.as_deref(), Some("4K (2160p)"));
        assert_eq!(m2.cookies, None);

        let ct_mp4_msg = r#"{
            "kind": "media_detected",
            "url": "https://video.example.com/playback?id=99&720p=1",
            "mime": "video/mp4",
            "title": "Social Clip",
            "page_url": "https://tiktok.com/@user/video/99",
            "cookies": ""
        }"#;
        let Some(SnifferUpdate::Media(m3)) = engine.ingest_ipc_message("tab-1", ct_mp4_msg) else {
            panic!("expected MP4 detection via Content-Type");
        };
        assert_eq!(m3.media_type, DetectedMediaType::Mp4);
        assert_eq!(m3.quality_hint.as_deref(), Some("720p"));
    }

    #[test]
    fn filters_out_blob_data_segments_and_trackers() {
        let engine = SnifferEngine::new();
        let noisy_urls = [
            "blob:https://www.youtube.com/1234-5678",
            "data:video/mp4;base64,AAAA",
            "https://cdn.example.com/seg-001.ts",
            "https://cdn.example.com/chunk-12.m4s?token=1",
            "https://stats.doubleclick.net/video.mp4",
            "https://www.google-analytics.com/collect.mp4",
            "https://www.facebook.com/tr?id=123&ev=PageView",
            "https://cdn.example.com/subtitles.vtt",
            "https://cdn.example.com/thumb.webp",
        ];

        for u in noisy_urls {
            let payload = serde_json::json!({
                "kind": "media_detected",
                "url": u,
                "mime": "video/mp4",
                "title": "Noise",
                "page_url": "https://example.com",
                "cookies": ""
            })
            .to_string();
            assert!(
                engine.ingest_ipc_message("tab-1", &payload).is_none(),
                "noise URL should be filtered: {u}"
            );
        }
        assert!(engine.list_for_tab("tab-1").is_empty());
    }

    #[test]
    fn deduplicates_per_tab_while_isolating_separate_tabs() {
        let engine = SnifferEngine::new();
        let msg_a = r#"{
            "kind": "media_detected",
            "url": "https://cdn.example.com/clip.mp4?token=1&utm_source=web",
            "mime": "video/mp4",
            "title": "Clip",
            "page_url": "https://example.com",
            "cookies": ""
        }"#;
        let msg_b = r#"{
            "kind": "media_detected",
            "url": "https://cdn.example.com/clip.mp4?token=1&fbclid=xyz",
            "mime": "video/mp4",
            "title": "Clip",
            "page_url": "https://example.com",
            "cookies": ""
        }"#;

        assert!(engine.ingest_ipc_message("tab-1", msg_a).is_some());
        assert!(engine.ingest_ipc_message("tab-1", msg_b).is_none());
        assert_eq!(engine.list_for_tab("tab-1").len(), 1);

        // Separate tab still detects the URL independently.
        assert!(engine.ingest_ipc_message("tab-2", msg_b).is_some());
        assert_eq!(engine.list_for_tab("tab-2").len(), 1);

        engine.clear_tab("tab-1");
        assert!(engine.list_for_tab("tab-1").is_empty());
        assert_eq!(engine.list_for_tab("tab-2").len(), 1);
    }

    #[test]
    fn ignores_internal_error_nav_updates() {
        let engine = SnifferEngine::new();
        for bad in [
            "chrome-error://chromewebdata/",
            "edge-error://chromewebdata/",
            "edge://settings",
            "about:neterror?e=dnsNotFound",
        ] {
            let msg = serde_json::json!({
                "kind": "nav_update",
                "url": bad,
                "title": "Error"
            })
            .to_string();
            assert!(
                engine.ingest_ipc_message("tab-1", &msg).is_none(),
                "internal URL should be ignored: {bad}"
            );
        }

        let valid = r#"{"kind":"nav_update","url":"https://www.tiktok.com/@user","title":"TikTok"}"#;
        let Some(SnifferUpdate::Navigation { url, title }) = engine.ingest_ipc_message("tab-1", valid)
        else {
            panic!("expected valid nav_update");
        };
        assert_eq!(url, "https://www.tiktok.com/@user");
        assert_eq!(title, "TikTok");
    }
}
