//! Windows-safe native FFmpeg + Rodio video & audio playback engine (Phase 5).
//!
//! Avoids C-linked `libmpv` / GStreamer MSVC DLL issues by decoding via `ffmpeg-sidecar`
//! subprocesses (`CREATE_NO_WINDOW` on Windows) and playing 48kHz stereo PCM via `rodio`.

pub mod engine;

use std::time::Duration;

pub use engine::PlayerEngine;

pub const AUDIO_SAMPLE_RATE: u32 = 48_000;
pub const AUDIO_CHANNELS: u16 = 2;
pub const VIDEO_FPS: u32 = 30;

/// Supported media playback inputs.
#[derive(Debug, Clone, PartialEq)]
pub enum MediaSource {
    YouTubeAdaptive {
        video_url: String,
        audio_url: String,
        headers: Vec<(String, String)>,
        duration_secs: Option<f64>,
        max_width: Option<u32>,
    },
    SingleStream {
        url: String,
        headers: Vec<(String, String)>,
        is_audio_only: bool,
        duration_secs: Option<f64>,
        max_width: Option<u32>,
    },
}

impl MediaSource {
    pub fn duration_secs(&self) -> Option<f64> {
        match self {
            MediaSource::YouTubeAdaptive { duration_secs, .. }
            | MediaSource::SingleStream { duration_secs, .. } => *duration_secs,
        }
    }

    pub fn is_audio_only(&self) -> bool {
        match self {
            MediaSource::YouTubeAdaptive { .. } => false,
            MediaSource::SingleStream { is_audio_only, .. } => *is_audio_only,
        }
    }

    pub fn max_width(&self) -> u32 {
        let raw = match self {
            MediaSource::YouTubeAdaptive { max_width, .. }
            | MediaSource::SingleStream { max_width, .. } => *max_width,
        };
        raw.unwrap_or(1280).clamp(320, 1920)
    }
}

/// Commands accepted by `PlayerEngine`.
#[derive(Debug, Clone)]
pub enum PlayerCommand {
    Load(MediaSource, f64),
    Play,
    Pause,
    TogglePlayPause,
    Seek(f64),
    SetVolume(f32),
    ToggleMute,
    SetSpeed(f32),
    Stop,
}

/// Events emitted by `PlayerEngine` to the UI.
#[derive(Debug, Clone, PartialEq)]
pub enum PlayerEvent {
    Buffering,
    Playing,
    Paused,
    Position {
        current_secs: f64,
        duration_secs: Option<f64>,
    },
    Ended,
    Error(String),
}

/// High-level player state tracked in `PlayerStore`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum PlaybackState {
    #[default]
    Idle,
    Buffering,
    Playing,
    Paused,
    Ended,
    Error(String),
}

/// Single decoded RGBA video frame paced to the master audio clock.
#[derive(Debug, Clone)]
pub struct DecodedFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub pts_secs: f64,
}

/// Returns true if `input` is an HTTP or HTTPS URL (as opposed to a local file path).
pub fn is_remote_http(input: &str) -> bool {
    let lower = input.trim().to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

/// Clamps seek timestamp safely to `0.0..=duration` (when duration is known).
pub fn clamp_seek_secs(target_secs: f64, duration_secs: Option<f64>) -> f64 {
    if !target_secs.is_finite() {
        return 0.0;
    }
    let non_neg = target_secs.max(0.0);
    match duration_secs {
        Some(d) if d.is_finite() && d > 0.0 => non_neg.min(d),
        _ => non_neg,
    }
}

/// Computes the master playback clock in seconds from start offset, audio samples played, and speed.
pub fn compute_master_clock_secs(
    start_offset_secs: f64,
    played_audio_secs: f64,
    speed: f32,
) -> f64 {
    let sp = if speed.is_finite() {
        speed.clamp(0.25, 4.0) as f64
    } else {
        1.0
    };
    (start_offset_secs.max(0.0) + played_audio_secs.max(0.0) * sp).max(0.0)
}

fn append_http_input_flags(args: &mut Vec<String>, url: &str, headers: &[(String, String)]) {
    if !is_remote_http(url) {
        return;
    }
    args.extend([
        "-reconnect".to_string(),
        "1".to_string(),
        "-reconnect_streamed".to_string(),
        "1".to_string(),
        "-reconnect_delay_max".to_string(),
        "5".to_string(),
    ]);

    let mut extra_headers = Vec::new();
    let mut user_agent: Option<String> = None;
    for (k, v) in headers {
        if k.trim().is_empty() || v.trim().is_empty() {
            continue;
        }
        if k.eq_ignore_ascii_case("user-agent") {
            user_agent = Some(v.clone());
        } else {
            extra_headers.push(format!("{}: {}", k.trim(), v.trim()));
        }
    }

    if let Some(ua) = user_agent {
        args.push("-user_agent".to_string());
        args.push(ua);
    }
    if !extra_headers.is_empty() {
        args.push("-headers".to_string());
        args.push(format!("{}\r\n", extra_headers.join("\r\n")));
    }
}

/// Builds FFmpeg CLI arguments for decoding audio to 48kHz stereo f32le PCM on `pipe:1`.
pub fn build_audio_ffmpeg_args(
    url: &str,
    headers: &[(String, String)],
    start_secs: f64,
) -> Vec<String> {
    let mut args = vec!["-hide_banner".to_string(), "-loglevel".to_string(), "error".to_string()];
    append_http_input_flags(&mut args, url, headers);
    let clamped = clamp_seek_secs(start_secs, None);
    if clamped > 0.01 {
        args.push("-ss".to_string());
        args.push(format!("{clamped:.3}"));
    }
    args.extend([
        "-i".to_string(),
        url.to_string(),
        "-vn".to_string(),
        "-f".to_string(),
        "f32le".to_string(),
        "-ar".to_string(),
        AUDIO_SAMPLE_RATE.to_string(),
        "-ac".to_string(),
        AUDIO_CHANNELS.to_string(),
        "pipe:1".to_string(),
    ]);
    args
}

/// Builds FFmpeg CLI arguments for decoding video to even-dimension 30fps RGBA frames on `pipe:1`.
pub fn build_video_ffmpeg_args(
    url: &str,
    headers: &[(String, String)],
    start_secs: f64,
    max_width: u32,
) -> Vec<String> {
    let mut args = vec!["-hide_banner".to_string(), "-loglevel".to_string(), "info".to_string()];
    append_http_input_flags(&mut args, url, headers);
    let clamped = clamp_seek_secs(start_secs, None);
    if clamped > 0.01 {
        args.push("-ss".to_string());
        args.push(format!("{clamped:.3}"));
    }
    let mw = max_width.clamp(320, 1920);
    let vf = format!("scale='min({mw},iw)':-2,fps={VIDEO_FPS}");
    args.extend([
        "-i".to_string(),
        url.to_string(),
        "-an".to_string(),
        "-vf".to_string(),
        vf,
        "-f".to_string(),
        "rawvideo".to_string(),
        "-pix_fmt".to_string(),
        "rgba".to_string(),
        "pipe:1".to_string(),
    ]);
    args
}

/// Extracts `WxH` dimensions from FFmpeg's `Output #0` rawvideo stream description line.
pub fn parse_ffmpeg_output_dimensions(line: &str) -> Option<(u32, u32)> {
    // Example: "  Stream #0:0: Video: rawvideo (RGBA / 0x41424752), rgba(tv, ...), 1280x720 [SAR 1:1 DAR 16:9], q=2-31, 30 fps"
    if !line.contains("Video:") && !line.contains("rawvideo") {
        return None;
    }
    for token in line.split(|c: char| c.is_whitespace() || c == ',') {
        let t = token.trim();
        if let Some((w_str, h_str)) = t.split_once('x') {
            if !w_str.is_empty()
                && !h_str.is_empty()
                && w_str.chars().all(|c| c.is_ascii_digit())
                && h_str.chars().all(|c| c.is_ascii_digit())
            {
                if let (Ok(w), Ok(h)) = (w_str.parse::<u32>(), h_str.parse::<u32>()) {
                    if w >= 16 && h >= 16 {
                        return Some((w, h));
                    }
                }
            }
        }
    }
    None
}

/// Returns the position throttle interval (~4 updates/sec).
pub const fn position_event_interval() -> Duration {
    Duration::from_millis(250)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ffmpeg_args_place_ss_before_input_and_format_http_headers() {
        let headers = vec![
            ("User-Agent".to_string(), "CustomAgent/1.0".to_string()),
            ("Referer".to_string(), "https://www.youtube.com/".to_string()),
            ("Origin".to_string(), "https://www.youtube.com".to_string()),
        ];

        let args = build_video_ffmpeg_args("https://rr1.googlevideo.com/videoplayback", &headers, 42.5, 1920);
        let ss_pos = args.iter().position(|a| a == "-ss").expect("-ss present");
        let i_pos = args.iter().position(|a| a == "-i").expect("-i present");
        assert!(ss_pos < i_pos, "-ss must come before -i for fast seek");

        assert!(args.contains(&"-reconnect".to_string()));
        assert!(args.contains(&"-reconnect_streamed".to_string()));
        assert!(args.contains(&"-user_agent".to_string()));
        assert!(args.contains(&"CustomAgent/1.0".to_string()));

        let hdr_pos = args.iter().position(|a| a == "-headers").expect("-headers present");
        let hdr_val = &args[hdr_pos + 1];
        assert!(hdr_val.contains("Referer: https://www.youtube.com/\r\n"));
        assert!(hdr_val.contains("Origin: https://www.youtube.com\r\n"));

        let vf_pos = args.iter().position(|a| a == "-vf").expect("-vf present");
        assert_eq!(args[vf_pos + 1], "scale='min(1920,iw)':-2,fps=30");
    }

    #[test]
    fn ffmpeg_args_omit_http_flags_for_local_files() {
        let headers = vec![("User-Agent".to_string(), "Ignored".to_string())];
        let args = build_audio_ffmpeg_args("C:\\Users\\Mark\\Videos\\clip.mp4", &headers, 0.0);

        assert!(!args.contains(&"-reconnect".to_string()));
        assert!(!args.contains(&"-headers".to_string()));
        assert!(!args.contains(&"-user_agent".to_string()));
        assert!(!args.contains(&"-ss".to_string()));
        assert!(args.contains(&"f32le".to_string()));
        assert!(args.contains(&"48000".to_string()));
    }

    #[test]
    fn master_clock_and_seek_clamping_math() {
        assert_eq!(clamp_seek_secs(-5.0, Some(120.0)), 0.0);
        assert_eq!(clamp_seek_secs(150.0, Some(120.0)), 120.0);
        assert_eq!(clamp_seek_secs(f64::NAN, Some(120.0)), 0.0);
        assert_eq!(clamp_seek_secs(45.5, None), 45.5);

        let clock = compute_master_clock_secs(10.0, 4.0, 1.5);
        assert!((clock - 16.0).abs() < 1e-6);
    }

    #[test]
    fn parses_ffmpeg_output_rawvideo_dimensions() {
        let line = "  Stream #0:0: Video: rawvideo (RGBA / 0x41424752), rgba(tv, bt709, progressive), 1280x720 [SAR 1:1 DAR 16:9], q=2-31, 30 fps";
        assert_eq!(parse_ffmpeg_output_dimensions(line), Some((1280, 720)));
        assert_eq!(parse_ffmpeg_output_dimensions("Duration: 00:01:23.45"), None);
    }

    #[test]
    fn player_engine_handles_stop_and_drop_cleanly() {
        let engine = PlayerEngine::new();
        engine.send(PlayerCommand::SetVolume(0.5));
        engine.send(PlayerCommand::SetSpeed(1.25));
        engine.send(PlayerCommand::Stop);
        drop(engine);
    }
}
