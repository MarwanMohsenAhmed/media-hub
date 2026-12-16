//! Inspect any URL yt-dlp supports (YouTube and 1,000+ sites)
//! without downloading: metadata plus a clean, deduplicated
//! format list a normal user can choose from.

use std::collections::HashMap;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use serde::Deserialize;
use tokio::process::Command;

use crate::runner::{ProcessTreeGuard, kill_and_reap};
use crate::types::{DownloadError, DownloadOptions, ProbedFormat, ProbedMedia};

/// Probe a URL with `yt-dlp -J`. Passes the deno runtime when
/// available (YouTube increasingly requires a JS runtime), guards
/// the URL behind `--`, hides the console window on Windows, and
/// times out after 30 seconds (killing the full process tree on
/// timeout).
pub async fn probe_url(
    ytdlp_path: &Path,
    deno_path: Option<&Path>,
    url: &str,
) -> Result<ProbedMedia, DownloadError> {
    probe_url_with_options(ytdlp_path, deno_path, url, &DownloadOptions::default()).await
}

/// Probe a URL with `yt-dlp -J`, applying optional auth/network
/// settings (`cookies_file`, `cookies_from_browser`, `proxy`).
pub async fn probe_url_with_options(
    ytdlp_path: &Path,
    deno_path: Option<&Path>,
    url: &str,
    options: &DownloadOptions,
) -> Result<ProbedMedia, DownloadError> {
    let trimmed = url.trim();
    if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
        return Err(DownloadError::InvalidUrl(url.to_string()));
    }
    let mut cmd = Command::new(ytdlp_path);
    cmd.args([
        "-J",
        "--no-playlist",
        "--no-warnings",
        "--skip-download",
        "--socket-timeout",
        "15",
    ]);
    if let Some(deno) = deno_path {
        cmd.arg("--js-runtimes")
            .arg(format!("deno:{}", deno.display()));
    }
    if let Some(cookies_file) = &options.cookies_file {
        cmd.arg("--cookies").arg(cookies_file);
    } else if let Some(browser) = options
        .cookies_from_browser
        .as_deref()
        .map(str::trim)
        .filter(|b| !b.is_empty())
    {
        cmd.arg("--cookies-from-browser").arg(browser);
    }
    if let Some(proxy) = options
        .proxy
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty())
    {
        cmd.arg("--proxy").arg(proxy);
    }
    cmd.arg("--").arg(url);
    cmd.env("PYTHONUTF8", "1")
        .env("PYTHONIOENCODING", "utf-8")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    ProcessTreeGuard::configure(&mut cmd);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW

    let mut child = cmd.spawn().map_err(|error| {
        DownloadError::MissingYtDlp(format!("could not run {}: {error}", ytdlp_path.display()))
    })?;
    let mut tree = ProcessTreeGuard::attach(&child);

    let mut stdout_pipe = child.stdout.take().expect("stdout piped");
    let mut stderr_pipe = child.stderr.take().expect("stderr piped");
    let stdout_task = tokio::spawn(async move {
        let mut buf = Vec::new();
        let _ = tokio::io::AsyncReadExt::read_to_end(&mut stdout_pipe, &mut buf).await;
        buf
    });
    let stderr_task = tokio::spawn(async move {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            match tokio::io::AsyncReadExt::read(&mut stderr_pipe, &mut chunk).await {
                Ok(0) | Err(_) => break,
                Ok(read) => {
                    buf.extend_from_slice(&chunk[..read]);
                    if buf.len() > 64 * 1024 {
                        let excess = buf.len() - 64 * 1024;
                        buf.drain(..excess);
                    }
                }
            }
        }
        buf
    });

    let status = match tokio::time::timeout(Duration::from_secs(30), child.wait()).await {
        Ok(Ok(status)) => {
            tree.disarm();
            status
        }
        Ok(Err(error)) => {
            kill_and_reap(&mut child, &mut tree).await;
            let _ = stdout_task.await;
            let _ = stderr_task.await;
            return Err(DownloadError::Io(error));
        }
        Err(_) => {
            kill_and_reap(&mut child, &mut tree).await;
            let _ = stdout_task.await;
            let _ = stderr_task.await;
            return Err(DownloadError::ProcessFailed(
                "yt-dlp probe timed out after 30 seconds".to_string(),
            ));
        }
    };

    let stdout = stdout_task.await.unwrap_or_default();
    let stderr = stderr_task.await.unwrap_or_default();

    if !status.success() {
        let stderr = String::from_utf8_lossy(&stderr);
        return Err(DownloadError::ProcessFailed(extract_error_line(&stderr)));
    }
    parse_probe_json(url, &stdout)
}

/// Pull the clean `ERROR:` line out of yt-dlp stderr; fall back to
/// the last non-empty line.
fn extract_error_line(stderr: &str) -> String {
    for line in stderr.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("ERROR:") {
            return rest.trim().to_string();
        }
    }
    stderr
        .lines()
        .map(str::trim)
        .rfind(|line| !line.is_empty())
        .unwrap_or("yt-dlp failed without an error message")
        .to_string()
}

#[derive(Debug, Deserialize)]
struct RawMedia {
    title: Option<String>,
    uploader: Option<String>,
    channel: Option<String>,
    thumbnail: Option<String>,
    duration: Option<f64>,
    formats: Option<Vec<RawFormat>>,
    entries: Option<Vec<RawMedia>>,
}

#[derive(Debug, Deserialize)]
struct RawFormat {
    format_id: Option<String>,
    ext: Option<String>,
    height: Option<u32>,
    fps: Option<f64>,
    filesize: Option<u64>,
    filesize_approx: Option<u64>,
    vcodec: Option<String>,
    acodec: Option<String>,
    abr: Option<f64>,
    tbr: Option<f64>,
    format_note: Option<String>,
    protocol: Option<String>,
}

impl RawFormat {
    fn size(&self) -> Option<u64> {
        self.filesize.or(self.filesize_approx)
    }
    fn fps_rounded(&self) -> Option<u32> {
        self.fps.map(|fps| fps.round() as u32)
    }
    fn has_video(&self) -> bool {
        codec_present(self.vcodec.as_deref())
    }
    fn has_audio(&self) -> bool {
        codec_present(self.acodec.as_deref())
    }
    fn is_storyboard(&self) -> bool {
        self.ext.as_deref() == Some("mhtml")
            || self
                .format_note
                .as_deref()
                .is_some_and(|note| note.eq_ignore_ascii_case("storyboard"))
    }
}

fn codec_present(codec: Option<&str>) -> bool {
    matches!(codec, Some(value) if !value.is_empty() && value != "none")
}

/// Device-compatibility rank: H.264 first (hardware-decoded
/// almost everywhere), then H.265, then VP9, then AV1.
fn codec_rank(vcodec: Option<&str>) -> u8 {
    match vcodec {
        Some(value) if value.starts_with("avc1") => 4,
        Some(value) if value.starts_with("hev1") || value.starts_with("hvc1") => 3,
        Some(value) if value.starts_with("vp9") || value.starts_with("vp09") => 2,
        Some(value) if value.starts_with("av01") => 1,
        _ => 0,
    }
}

/// Which of two same-(height, ext) formats to keep: direct HTTPS
/// over HLS/m3u8 (whose approximate sizes are wildly inflated),
/// then the most device-compatible codec (H.264 before HEVC before
/// VP9 before AV1), then highest fps, then largest size. Codec
/// outranks fps and size on purpose: at the same height, a weak
/// device is better served by H.264 30fps it can hardware-decode
/// than AV1 60fps it cannot.
fn is_better(candidate: &RawFormat, current: &RawFormat) -> bool {
    let protocol_rank = |format: &RawFormat| match format.protocol.as_deref() {
        Some("https") | Some("http") => 2,
        Some(value) if value.contains("m3u8") => 0,
        _ => 1,
    };
    let candidate_protocol = protocol_rank(candidate);
    let current_protocol = protocol_rank(current);
    if candidate_protocol != current_protocol {
        return candidate_protocol > current_protocol;
    }
    let candidate_rank = codec_rank(candidate.vcodec.as_deref());
    let current_rank = codec_rank(current.vcodec.as_deref());
    if candidate_rank != current_rank {
        return candidate_rank > current_rank;
    }
    let candidate_fps = candidate.fps_rounded().unwrap_or(0);
    let current_fps = current.fps_rounded().unwrap_or(0);
    if candidate_fps != current_fps {
        return candidate_fps > current_fps;
    }
    candidate.size().unwrap_or(0) > current.size().unwrap_or(0)
}

/// Decimal size for labels, matching how sites advertise sizes:
/// `42.5 MB`, `3.8 MB`, `512 KB`.
fn label_size(bytes: u64) -> String {
    if bytes >= 1_000_000 {
        format!("{:.1} MB", bytes as f64 / 1_000_000.0)
    } else {
        format!("{} KB", bytes / 1_000)
    }
}

/// Friendly codec tag so users never face raw codec strings:
/// H.264 plays everywhere, VP9 is smaller, AV1 is smallest but
/// needs a newer device to decode smoothly.
fn codec_tag(vcodec: Option<&str>) -> Option<&'static str> {
    let codec = vcodec?.to_lowercase();
    if codec.starts_with("avc1") || codec.starts_with("h264") {
        Some("Compatible")
    } else if codec.starts_with("vp9") || codec.starts_with("vp09") {
        Some("Smaller file")
    } else if codec.starts_with("av01") || codec.starts_with("av1") {
        Some("Smallest file")
    } else if codec.starts_with("hev1") || codec.starts_with("hvc1") {
        Some("HEVC")
    } else {
        None
    }
}

fn video_label(format: &RawFormat, height: u32, ext: &str) -> String {
    let mut label = format!("{height}p");
    if let Some(fps) = format.fps_rounded().filter(|fps| *fps > 30) {
        label.push_str(&format!("{fps}fps"));
    }
    label.push_str(&format!(" · {}", ext.to_uppercase()));
    if let Some(tag) = codec_tag(format.vcodec.as_deref()) {
        label.push_str(&format!(" · {tag}"));
    }
    if let Some(size) = format.size() {
        label.push_str(&format!(" · {}", label_size(size)));
    }
    label
}

fn audio_label(format: &RawFormat, ext: &str) -> String {
    let mut label = "Audio".to_string();
    if let Some(bitrate) = format.abr.or(format.tbr) {
        label.push_str(&format!(" {}kbps", bitrate.round() as u32));
    }
    label.push_str(&format!(" · {}", ext.to_uppercase()));
    if let Some(size) = format.size() {
        label.push_str(&format!(" · {}", label_size(size)));
    }
    label
}

/// Parse `yt-dlp -J` output into clean media info. Pure and
/// offline-testable: no process, no network.
pub(crate) fn parse_probe_json(url: &str, json_bytes: &[u8]) -> Result<ProbedMedia, DownloadError> {
    let mut raw: RawMedia = serde_json::from_slice(json_bytes)
        .map_err(|error| DownloadError::ParseFailed(format!("invalid yt-dlp JSON: {error}")))?;
    // Defensive: a playlist-shaped result probes its first entry.
    if raw.formats.is_none()
        && let Some(first) = raw
            .entries
            .take()
            .and_then(|mut entries| (!entries.is_empty()).then(|| entries.remove(0)))
    {
        raw = first;
    }
    let raw_formats = raw.formats.unwrap_or_default();

    // Video formats: deduplicate by (height, ext), ignore tiny
    // heights and storyboards, sort descending by height.
    let mut best_by_key: HashMap<(u32, String), RawFormat> = HashMap::new();
    let mut audio_formats: Vec<RawFormat> = Vec::new();
    for format in raw_formats {
        if format.is_storyboard() {
            continue;
        }
        if format.has_video() {
            let Some(height) = format.height.filter(|height| *height >= 144) else {
                continue;
            };
            let ext = format
                .ext
                .clone()
                .unwrap_or_else(|| "mp4".to_string())
                .to_lowercase();
            match best_by_key.get(&(height, ext.clone())) {
                Some(current) if !is_better(&format, current) => {}
                _ => {
                    best_by_key.insert((height, ext), format);
                }
            }
        } else if format.has_audio() {
            audio_formats.push(format);
        }
    }

    let mut video_formats: Vec<((u32, String), RawFormat)> = best_by_key.into_iter().collect();
    video_formats.sort_by(|a, b| {
        b.0.0
            .cmp(&a.0.0)
            .then_with(|| {
                b.1.fps_rounded()
                    .unwrap_or(0)
                    .cmp(&a.1.fps_rounded().unwrap_or(0))
            })
            .then_with(|| a.0.1.cmp(&b.0.1))
    });

    let mut formats: Vec<ProbedFormat> = video_formats
        .into_iter()
        .map(|((height, ext), format)| ProbedFormat {
            label: video_label(&format, height, &ext),
            format_id: format.format_id.clone().unwrap_or_default(),
            ext,
            height: Some(height),
            fps: format.fps_rounded(),
            filesize_bytes: format.size(),
            is_audio_only: false,
            vcodec: format.vcodec.clone(),
            acodec: format.acodec.clone(),
        })
        .collect();

    // Top 2 audio-only formats by bitrate, then size.
    audio_formats.sort_by(|a, b| {
        let bitrate = |f: &RawFormat| f.abr.or(f.tbr).unwrap_or(0.0);
        bitrate(b)
            .partial_cmp(&bitrate(a))
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| {
                let drc =
                    |f: &RawFormat| f.format_id.as_deref().is_some_and(|id| id.contains("-drc"));
                drc(a).cmp(&drc(b))
            })
            .then_with(|| b.size().unwrap_or(0).cmp(&a.size().unwrap_or(0)))
    });
    let mut seen_audio_exts: std::collections::HashSet<String> = std::collections::HashSet::new();
    for format in audio_formats
        .into_iter()
        .filter(|format| {
            seen_audio_exts.insert(
                format
                    .ext
                    .clone()
                    .unwrap_or_else(|| "m4a".to_string())
                    .to_lowercase(),
            )
        })
        .take(2)
    {
        let ext = format
            .ext
            .clone()
            .unwrap_or_else(|| "m4a".to_string())
            .to_lowercase();
        formats.push(ProbedFormat {
            label: audio_label(&format, &ext),
            format_id: format.format_id.clone().unwrap_or_default(),
            ext,
            height: None,
            fps: None,
            filesize_bytes: format.size(),
            is_audio_only: true,
            vcodec: format.vcodec.clone(),
            acodec: format.acodec.clone(),
        });
    }

    Ok(ProbedMedia {
        url: url.to_string(),
        title: raw.title.unwrap_or_else(|| "Untitled".to_string()),
        uploader: raw
            .uploader
            .or(raw.channel)
            .unwrap_or_else(|| "Unknown".to_string()),
        thumbnail_url: raw.thumbnail.unwrap_or_default(),
        duration_secs: raw.duration.map(|d| d.max(0.0) as u64).unwrap_or(0),
        formats,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
        "title": "Sample Video",
        "uploader": "Sample Channel",
        "thumbnail": "https://example.com/thumb.jpg",
        "duration": 212.0,
        "formats": [
            {"format_id":"sb0","ext":"mhtml","height":90,"vcodec":"none","acodec":"none","format_note":"storyboard"},
            {"format_id":"160","ext":"mp4","height":144,"fps":30,"filesize":1000000,"vcodec":"avc1.4d400c","acodec":"none"},
            {"format_id":"tiny","ext":"mp4","height":72,"fps":30,"filesize":500000,"vcodec":"avc1","acodec":"none"},
            {"format_id":"136","ext":"mp4","height":720,"fps":30,"filesize":20000000,"vcodec":"avc1.64001f","acodec":"none"},
            {"format_id":"247","ext":"webm","height":720,"fps":30,"filesize":18000000,"vcodec":"vp9","acodec":"none"},
            {"format_id":"137","ext":"mp4","height":1080,"fps":30,"filesize":40000000,"vcodec":"avc1.640028","acodec":"none"},
            {"format_id":"399","ext":"mp4","height":1080,"fps":30,"filesize":42500000,"vcodec":"av01.0.08M.08","acodec":"none"},
            {"format_id":"248","ext":"webm","height":1080,"fps":60,"filesize":50000000,"vcodec":"vp9","acodec":"none"},
            {"format_id":"270","ext":"mp4","height":1080,"fps":30,"filesize_approx":17000000000,"vcodec":"avc1.640028","acodec":"none","protocol":"m3u8_native"},
            {"format_id":"140-drc","ext":"m4a","abr":128.0,"filesize":3800000,"vcodec":"none","acodec":"mp4a.40.2"},
            {"format_id":"140","ext":"m4a","abr":128.0,"filesize":3800000,"vcodec":"none","acodec":"mp4a.40.2"},
            {"format_id":"251","ext":"webm","abr":160.0,"filesize":4200000,"vcodec":"none","acodec":"opus"},
            {"format_id":"249","ext":"webm","abr":50.0,"filesize":1300000,"vcodec":"none","acodec":"opus"}
        ]
    }"#;

    #[test]
    fn parses_dedups_and_labels_formats() {
        let media =
            parse_probe_json("https://example.com/v", SAMPLE.as_bytes()).expect("sample parses");
        assert_eq!(media.title, "Sample Video");
        assert_eq!(media.uploader, "Sample Channel");
        assert_eq!(media.duration_secs, 212);
        let ids: Vec<&str> = media
            .formats
            .iter()
            .map(|format| format.format_id.as_str())
            .collect();
        // 1080 webm60, 1080 mp4 (H.264 kept over similar-size AV1),
        // 720 mp4, 720 webm, 144 mp4, then top-2 audio by bitrate.
        assert_eq!(ids, ["248", "137", "136", "247", "160", "251", "140"]);
        assert_eq!(media.formats[0].label, "1080p60fps · WEBM · Smaller file · 50.0 MB");
        assert_eq!(media.formats[1].label, "1080p · MP4 · Compatible · 40.0 MB");
        assert_eq!(media.formats[1].vcodec.as_deref(), Some("avc1.640028"));
        let audio = media.formats.last().expect("audio present");
        assert!(audio.is_audio_only);
        assert_eq!(audio.label, "Audio 128kbps · M4A · 3.8 MB");
    }

    #[test]
    fn rejects_invalid_json() {
        let error =
            parse_probe_json("https://example.com", b"not json").expect_err("invalid JSON fails");
        assert!(matches!(error, DownloadError::ParseFailed(_)));
    }

    #[test]
    fn extracts_clean_error_line() {
        let stderr = "WARNING: something\nERROR: Video unavailable\nmore";
        assert_eq!(extract_error_line(stderr), "Video unavailable");
        assert_eq!(extract_error_line("plain failure"), "plain failure");
    }

    #[test]
    fn dedup_prefers_h264_30fps_over_av1_60fps() {
        let json = r#"{
            "title": "Codec vs FPS",
            "uploader": "Ch",
            "duration": 60.0,
            "formats": [
                {"format_id":"399","ext":"mp4","height":1080,"fps":60,"filesize":50000000,"vcodec":"av01.0.09M.08","acodec":"none","protocol":"https"},
                {"format_id":"137","ext":"mp4","height":1080,"fps":30,"filesize":40000000,"vcodec":"avc1.640028","acodec":"none","protocol":"https"}
            ]
        }"#;
        let media = parse_probe_json("https://example.com/v", json.as_bytes()).expect("parses");
        assert_eq!(media.formats.len(), 1);
        assert_eq!(media.formats[0].format_id, "137");
    }

    #[tokio::test]
    async fn probe_url_rejects_non_http_schemes() {
        let err = probe_url(Path::new("/nonexistent/yt-dlp"), None, "file:///etc/passwd")
            .await
            .expect_err("file:// must be rejected");
        assert!(matches!(err, DownloadError::InvalidUrl(_)));
    }
}
