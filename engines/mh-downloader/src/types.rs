//! Self-contained public types for the downloader engine.
//!
//! Quality presets are written for normal users on possibly weak
//! hardware: the capped video presets prefer H.264 (`avc1`), which
//! virtually every GPU and CPU of the last 15 years decodes in
//! hardware, then H.265 (`hev1`/`hvc1`) when a source offers it,
//! and only then any codec up to the same height. Filtering by
//! container alone (`ext=mp4`) is not a compatibility guarantee:
//! YouTube serves AV1 inside MP4, which weak devices struggle to
//! decode. `BestMp4` is the explicit maximum-quality choice and
//! may therefore pick AV1.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Errors from the downloader engine.
#[derive(Debug, Error)]
pub enum DownloadError {
    #[error("yt-dlp binary is missing: {0}")]
    MissingYtDlp(String),
    #[error("invalid URL: {0}")]
    InvalidUrl(String),
    #[error("download process failed: {0}")]
    ProcessFailed(String),
    #[error("could not parse tool output: {0}")]
    ParseFailed(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("file error: {0}")]
    Io(#[from] std::io::Error),
    #[error("not enough disk space: {available_bytes} bytes free, {required_bytes} needed")]
    InsufficientDiskSpace {
        available_bytes: u64,
        required_bytes: u64,
    },
    #[error("download stalled: no activity for {timeout_secs} seconds")]
    Stalled { timeout_secs: u64 },
}

/// Engine configuration. Tool paths are supplied by the caller
/// (typically from the tools engine at app composition time) and
/// can be updated at runtime.
#[derive(Debug, Clone)]
pub struct DownloaderConfig {
    pub ytdlp_path: Option<PathBuf>,
    pub ffmpeg_path: Option<PathBuf>,
    pub deno_path: Option<PathBuf>,
    pub default_output_dir: PathBuf,
    pub max_concurrent: usize,
    pub concurrent_fragments: u8,
}

impl Default for DownloaderConfig {
    fn default() -> Self {
        Self {
            ytdlp_path: None,
            ffmpeg_path: None,
            deno_path: None,
            default_output_dir: default_output_dir(),
            max_concurrent: 3,
            concurrent_fragments: 4,
        }
    }
}

/// `Downloads/MediaHub` under the user's home directory, with a
/// temp-dir fallback when no home is known.
fn default_output_dir() -> PathBuf {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from);
    match home {
        Some(home) => home.join("Downloads").join("MediaHub"),
        None => std::env::temp_dir().join("MediaHub"),
    }
}

/// Normal-user quality choices. The capped presets are
/// compatibility-first (H.264 before H.265 before anything else);
/// `BestMp4` is maximum quality regardless of codec.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum QualityPreset {
    BestMp4,
    #[default]
    Video1080p,
    Video720p,
    Video480p,
    AudioMp3,
    AudioM4a,
    AudioOpus,
    AudioFlac,
    AudioWav,
    CustomFormat(String),
}

impl QualityPreset {
    /// Presets shown in the quick picker, best default first.
    pub const QUICK_PRESETS: &'static [QualityPreset] = &[
        QualityPreset::Video1080p,
        QualityPreset::BestMp4,
        QualityPreset::Video720p,
        QualityPreset::AudioMp3,
        QualityPreset::AudioM4a,
    ];

    /// Stable storage key. `Video1080p` uses `best_1080p` to match
    /// the settings default already persisted by the storage
    /// engine.
    pub fn key(&self) -> String {
        match self {
            QualityPreset::BestMp4 => "best_mp4".to_string(),
            QualityPreset::Video1080p => "best_1080p".to_string(),
            QualityPreset::Video720p => "video_720p".to_string(),
            QualityPreset::Video480p => "video_480p".to_string(),
            QualityPreset::AudioMp3 => "audio_mp3".to_string(),
            QualityPreset::AudioM4a => "audio_m4a".to_string(),
            QualityPreset::AudioOpus => "audio_opus".to_string(),
            QualityPreset::AudioFlac => "audio_flac".to_string(),
            QualityPreset::AudioWav => "audio_wav".to_string(),
            QualityPreset::CustomFormat(id) => format!("custom:{id}"),
        }
    }

    /// Inverse of [`QualityPreset::key`]. Unknown keys fall back to
    /// the safe default preset instead of failing.
    pub fn from_key(key: &str) -> Self {
        match key {
            "best_mp4" => QualityPreset::BestMp4,
            "best_1080p" | "video_1080p" => QualityPreset::Video1080p,
            "video_720p" => QualityPreset::Video720p,
            "video_480p" => QualityPreset::Video480p,
            "audio_mp3" => QualityPreset::AudioMp3,
            "audio_m4a" => QualityPreset::AudioM4a,
            "audio_opus" => QualityPreset::AudioOpus,
            "audio_flac" => QualityPreset::AudioFlac,
            "audio_wav" => QualityPreset::AudioWav,
            other => match other.strip_prefix("custom:") {
                Some(id) if !id.is_empty() => QualityPreset::CustomFormat(id.to_string()),
                _ => QualityPreset::Video1080p,
            },
        }
    }

    /// Plain-language label for normal users.
    pub fn label(&self) -> String {
        match self {
            QualityPreset::BestMp4 => "Best Quality (MP4)".to_string(),
            QualityPreset::Video1080p => "1080p HD (MP4)".to_string(),
            QualityPreset::Video720p => "720p (MP4)".to_string(),
            QualityPreset::Video480p => "480p (MP4)".to_string(),
            QualityPreset::AudioMp3 => "Audio Only (MP3)".to_string(),
            QualityPreset::AudioM4a => "Audio Only (M4A)".to_string(),
            QualityPreset::AudioOpus => "Audio Only (Opus)".to_string(),
            QualityPreset::AudioFlac => "Audio Only (FLAC)".to_string(),
            QualityPreset::AudioWav => "Audio Only (WAV)".to_string(),
            QualityPreset::CustomFormat(id) => format!("Custom format {id}"),
        }
    }

    pub fn is_audio_only(&self) -> bool {
        matches!(
            self,
            QualityPreset::AudioMp3
                | QualityPreset::AudioM4a
                | QualityPreset::AudioOpus
                | QualityPreset::AudioFlac
                | QualityPreset::AudioWav
        )
    }

    /// Clean `yt-dlp -f` selector with safe fallbacks.
    ///
    /// Capped presets prefer H.264, then H.265, then any codec up
    /// to the height cap, each paired with M4A audio first. Audio
    /// presets select the best audio stream; MP3 conversion is a
    /// post-processing step at download time.
    pub fn ytdlp_format_selector(&self) -> String {
        match self {
            QualityPreset::BestMp4 => "bv*[ext=mp4]+ba[ext=m4a]/bv*+ba/b[ext=mp4]/b".to_string(),
            QualityPreset::Video1080p => capped_selector(1080),
            QualityPreset::Video720p => capped_selector(720),
            QualityPreset::Video480p => capped_selector(480),
            QualityPreset::AudioMp3 | QualityPreset::AudioM4a => "ba[ext=m4a]/ba/b".to_string(),
            QualityPreset::AudioOpus | QualityPreset::AudioFlac | QualityPreset::AudioWav => {
                "ba/b".to_string()
            }
            QualityPreset::CustomFormat(id) => {
                if id.contains('+') || id.contains('/') {
                    id.clone()
                } else {
                    format!("{id}[acodec=none]+ba[ext=m4a]/{id}[acodec=none]+ba/{id}")
                }
            }
        }
    }
}

/// Compatibility-first selector for a height cap: H.264, then
/// H.265, then anything up to the cap, then the best overall as a
/// last resort so a download never fails for codec reasons.
fn capped_selector(height: u32) -> String {
    format!(
        "bv*[height<={height}][vcodec^=avc1]+ba[ext=m4a]/\
         bv*[height<={height}][vcodec^=avc1]+ba/\
         bv*[height<={height}][vcodec^=hev1]+ba[ext=m4a]/\
         bv*[height<={height}][vcodec^=hvc1]+ba[ext=m4a]/\
         bv*[height<={height}]+ba/\
         b[height<={height}]/b"
    )
}

/// SponsorBlock action during post-processing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SponsorBlockMode {
    Mark,
    Remove,
}

/// Optional advanced download settings. All fields default to off/unset
/// so existing callers and persisted jobs remain backwards-compatible.
///
/// Security note: cookie file contents must never be read or logged.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DownloadOptions {
    pub cookies_file: Option<PathBuf>,
    pub cookies_from_browser: Option<String>,
    pub clip_section: Option<String>,
    pub embed_subs: bool,
    pub sub_langs: Option<String>,
    pub embed_metadata: bool,
    pub embed_thumbnail: bool,
    pub embed_chapters: bool,
    pub sponsorblock: Option<SponsorBlockMode>,
    pub limit_rate: Option<String>,
    pub proxy: Option<String>,
    pub audio_lang: Option<String>,
    pub archive_file: Option<PathBuf>,
}

/// One download the user asked for.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DownloadRequest {
    pub url: String,
    pub title: String,
    pub channel_name: String,
    pub thumbnail_url: String,
    pub preset: QualityPreset,
    pub output_dir: Option<PathBuf>,
    #[serde(default)]
    pub options: DownloadOptions,
}

/// Lifecycle state of a download job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum JobStatus {
    Queued,
    Downloading,
    Merging,
    Paused,
    Completed,
    Failed,
    Cancelled,
}

impl JobStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            JobStatus::Queued => "queued",
            JobStatus::Downloading => "downloading",
            JobStatus::Merging => "merging",
            JobStatus::Paused => "paused",
            JobStatus::Completed => "completed",
            JobStatus::Failed => "failed",
            JobStatus::Cancelled => "cancelled",
        }
    }

    /// Parse a stored status; unknown values become `Failed`
    /// rather than failing the whole load.
    pub fn from_str_lossy(value: &str) -> Self {
        match value {
            "queued" => JobStatus::Queued,
            "downloading" => JobStatus::Downloading,
            "merging" => JobStatus::Merging,
            "paused" => JobStatus::Paused,
            "completed" => JobStatus::Completed,
            "cancelled" => JobStatus::Cancelled,
            _ => JobStatus::Failed,
        }
    }
}

/// A download job and its live progress. `progress` is `0.0..=1.0`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadJob {
    pub id: String,
    pub url: String,
    pub title: String,
    pub channel_name: String,
    pub thumbnail_url: String,
    pub preset: QualityPreset,
    pub output_dir: PathBuf,
    pub status: JobStatus,
    pub progress: f32,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub speed_bps: u64,
    pub eta_secs: Option<u64>,
    pub output_path: Option<PathBuf>,
    pub error: Option<String>,
    #[serde(default)]
    pub options: DownloadOptions,
}

impl DownloadJob {
    /// New queued job for a request, with a fresh UUID id.
    pub fn queued(request: &DownloadRequest, output_dir: PathBuf) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            url: request.url.clone(),
            title: request.title.clone(),
            channel_name: request.channel_name.clone(),
            thumbnail_url: request.thumbnail_url.clone(),
            preset: request.preset.clone(),
            output_dir,
            status: JobStatus::Queued,
            progress: 0.0,
            downloaded_bytes: 0,
            total_bytes: None,
            speed_bps: 0,
            eta_secs: None,
            output_path: None,
            error: None,
            options: request.options.clone(),
        }
    }

    /// Serialize for persistence or transport.
    pub fn to_json(&self) -> Result<String, DownloadError> {
        serde_json::to_string(self).map_err(|error| DownloadError::ParseFailed(error.to_string()))
    }

    /// Parse a job previously written by [`DownloadJob::to_json`].
    pub fn from_json(json: &str) -> Result<Self, DownloadError> {
        serde_json::from_str(json).map_err(|error| DownloadError::ParseFailed(error.to_string()))
    }
}

/// Progress update emitted while jobs run.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadEvent {
    pub job: DownloadJob,
}

/// One format offered by a probed media item. `vcodec`/`acodec`
/// carry the raw yt-dlp codec strings (e.g. `avc1.640028`,
/// `av01.0.08M.08`) so callers can judge device compatibility.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProbedFormat {
    pub format_id: String,
    pub label: String,
    pub ext: String,
    pub height: Option<u32>,
    pub fps: Option<u32>,
    pub filesize_bytes: Option<u64>,
    pub is_audio_only: bool,
    pub vcodec: Option<String>,
    pub acodec: Option<String>,
}

impl ProbedFormat {
    /// Convert this probed format into a [`QualityPreset::CustomFormat`].
    /// Video-only streams automatically pair with best audio so callers
    /// never download silent video by accident.
    pub fn to_preset(&self) -> QualityPreset {
        let has_audio = self
            .acodec
            .as_deref()
            .is_some_and(|codec| !codec.is_empty() && codec != "none");
        if !self.is_audio_only && !has_audio {
            QualityPreset::CustomFormat(format!(
                "{id}+ba[ext=m4a]/{id}+ba/{id}",
                id = self.format_id
            ))
        } else {
            QualityPreset::CustomFormat(self.format_id.clone())
        }
    }
}

/// Metadata and formats discovered for one URL before downloading.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProbedMedia {
    pub url: String,
    pub title: String,
    pub uploader: String,
    pub thumbnail_url: String,
    pub duration_secs: u64,
    pub formats: Vec<ProbedFormat>,
}

/// Human-readable byte size, binary units, one decimal.
pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// Human-readable transfer speed, e.g. `3.2 MiB/s`.
pub fn format_speed(bps: u64) -> String {
    format!("{}/s", format_bytes(bps))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_keys_round_trip() {
        let presets = [
            QualityPreset::BestMp4,
            QualityPreset::Video1080p,
            QualityPreset::Video720p,
            QualityPreset::Video480p,
            QualityPreset::AudioMp3,
            QualityPreset::AudioM4a,
            QualityPreset::AudioOpus,
            QualityPreset::AudioFlac,
            QualityPreset::AudioWav,
            QualityPreset::CustomFormat("137+140".to_string()),
        ];
        for preset in presets {
            assert_eq!(QualityPreset::from_key(&preset.key()), preset);
        }
        assert_eq!(QualityPreset::Video1080p.key(), "best_1080p");
        assert_eq!(
            QualityPreset::from_key("nonsense"),
            QualityPreset::Video1080p
        );
        assert_eq!(
            QualityPreset::from_key("custom:"),
            QualityPreset::Video1080p
        );
    }

    #[test]
    fn capped_presets_prefer_compatible_codecs() {
        let selector = QualityPreset::Video1080p.ytdlp_format_selector();
        let h264 = selector.find("avc1").expect("h264 alternative");
        let h265 = selector.find("hev1").expect("h265 alternative");
        assert!(h264 < h265, "H.264 must be preferred: {selector}");
        assert!(selector.contains("height<=1080"));
        assert!(selector.ends_with("/b"), "safe fallback: {selector}");
        assert!(QualityPreset::AudioMp3.is_audio_only());
        assert!(!QualityPreset::Video720p.is_audio_only());
        assert_eq!(
            QualityPreset::CustomFormat("137+140".into()).ytdlp_format_selector(),
            "137+140"
        );
        assert_eq!(
            QualityPreset::CustomFormat("137".into()).ytdlp_format_selector(),
            "137[acodec=none]+ba[ext=m4a]/137[acodec=none]+ba/137"
        );
        let video_only = ProbedFormat {
            format_id: "137".into(),
            label: "1080p".into(),
            ext: "mp4".into(),
            height: Some(1080),
            fps: Some(30),
            filesize_bytes: Some(40_000_000),
            is_audio_only: false,
            vcodec: Some("avc1.640028".into()),
            acodec: Some("none".into()),
        };
        assert_eq!(
            video_only.to_preset().ytdlp_format_selector(),
            "137+ba[ext=m4a]/137+ba/137"
        );
        let audio_only = ProbedFormat {
            format_id: "140".into(),
            label: "Audio 128kbps".into(),
            ext: "m4a".into(),
            height: None,
            fps: None,
            filesize_bytes: Some(3_800_000),
            is_audio_only: true,
            vcodec: Some("none".into()),
            acodec: Some("mp4a.40.2".into()),
        };
        assert_eq!(audio_only.to_preset(), QualityPreset::CustomFormat("140".into()));
    }

    #[test]
    fn job_status_round_trip_and_lossy_parse() {
        for status in [
            JobStatus::Queued,
            JobStatus::Downloading,
            JobStatus::Merging,
            JobStatus::Paused,
            JobStatus::Completed,
            JobStatus::Failed,
            JobStatus::Cancelled,
        ] {
            assert_eq!(JobStatus::from_str_lossy(status.as_str()), status);
        }
        assert_eq!(JobStatus::from_str_lossy("weird"), JobStatus::Failed);
    }

    #[test]
    fn formatters_and_defaults() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1536), "1.5 KiB");
        assert_eq!(format_bytes(3 * 1024 * 1024), "3.0 MiB");
        assert_eq!(format_speed(3 * 1024 * 1024), "3.0 MiB/s");
        let config = DownloaderConfig::default();
        assert_eq!(config.max_concurrent, 3);
        assert_eq!(config.concurrent_fragments, 4);
        assert!(config.ytdlp_path.is_none());
    }

    #[test]
    fn download_job_from_json_defaults_missing_options() {
        let legacy_json = r#"{
            "id": "job-1",
            "url": "https://example.com/v",
            "title": "Legacy",
            "channel_name": "Ch",
            "thumbnail_url": "",
            "preset": "Video1080p",
            "output_dir": "/tmp",
            "status": "Paused",
            "progress": 0.5,
            "downloaded_bytes": 500,
            "total_bytes": 1000,
            "speed_bps": 0,
            "eta_secs": null,
            "output_path": null,
            "error": null
        }"#;
        let job = DownloadJob::from_json(legacy_json).expect("legacy JSON parses");
        assert_eq!(job.options, DownloadOptions::default());
        assert!(QualityPreset::AudioOpus.is_audio_only());
        assert!(QualityPreset::AudioFlac.is_audio_only());
        assert!(QualityPreset::AudioWav.is_audio_only());
    }
}
