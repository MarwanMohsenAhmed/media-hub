//! Execute one yt-dlp download with exact machine-readable
//! progress, FFmpeg merging, Deno JS support, and clean
//! cancellation that leaves the `.part` file for resume.

use std::path::{Path, PathBuf};
use std::process::Stdio;

use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

use crate::types::{DownloadError, QualityPreset};

/// One exact progress update from yt-dlp's progress template.
/// `progress` is `0.0..=1.0`, or `0.0` when the total size is
/// unknown.
#[derive(Debug, Clone, PartialEq)]
pub struct ProgressTick {
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub progress: f32,
    pub speed_bps: u64,
    pub eta_secs: Option<u64>,
}

/// How a download run ended without an error.
#[derive(Debug, Clone)]
pub enum RunOutcome {
    Completed { output_path: Option<PathBuf> },
    Cancelled,
}

fn parse_number(field: &str) -> Option<f64> {
    let field = field.trim();
    if field.is_empty() || field.eq_ignore_ascii_case("na") || field.eq_ignore_ascii_case("none") {
        return None;
    }
    field.parse::<f64>().ok().filter(|value| value.is_finite())
}

fn parse_bytes(field: &str) -> Option<u64> {
    parse_number(field).map(|value| value.max(0.0) as u64)
}

/// Parse one `MH_PROG|<downloaded>|<total>|<estimate>|<speed>|<eta>`
/// line. Pure and offline-testable. Tolerates `NA`, `none`, empty
/// fields, and floating-point values; falls back to the size
/// estimate when the exact total is missing.
pub fn parse_progress_line(line: &str) -> Option<ProgressTick> {
    let rest = line.trim().strip_prefix("MH_PROG|")?;
    let fields: Vec<&str> = rest.split('|').collect();
    if fields.len() < 5 {
        return None;
    }
    let downloaded_bytes = parse_bytes(fields[0]).unwrap_or(0);
    let total_bytes = parse_bytes(fields[1])
        .filter(|total| *total > 0)
        .or_else(|| parse_bytes(fields[2]).filter(|total| *total > 0));
    let progress = match total_bytes {
        Some(total) => (downloaded_bytes as f32 / total as f32).clamp(0.0, 1.0),
        None => 0.0,
    };
    Some(ProgressTick {
        downloaded_bytes,
        total_bytes,
        progress,
        speed_bps: parse_bytes(fields[3]).unwrap_or(0),
        eta_secs: parse_number(fields[4]).map(|value| value.max(0.0) as u64),
    })
}

/// Maps per-stream yt-dlp progress onto one monotonic job
/// progress: video 0-85%, audio 85-95%, merge 95-100%.
/// Audio-only presets map 0-95% plus post-processing.
#[derive(Debug, Clone)]
pub struct UnifiedProgress {
    multi_stream: bool,
    stream: u8,
    last_downloaded: u64,
    peak: f32,
}

impl UnifiedProgress {
    pub fn new(preset: &QualityPreset) -> Self {
        Self {
            multi_stream: !preset.is_audio_only(),
            stream: 0,
            last_downloaded: 0,
            peak: 0.0,
        }
    }

    pub fn map(&mut self, tick: &ProgressTick) -> f32 {
        // A new stream restarts downloaded_bytes near zero.
        if self.multi_stream
            && self.stream == 0
            && self.last_downloaded > 0
            && tick.downloaded_bytes < self.last_downloaded / 2
        {
            self.stream = 1;
        }
        self.last_downloaded = tick.downloaded_bytes;
        let mapped = if !self.multi_stream {
            tick.progress * 0.95
        } else if self.stream == 0 {
            tick.progress * 0.85
        } else {
            0.85 + tick.progress * 0.10
        };
        self.peak = self.peak.max(mapped).clamp(0.0, 1.0);
        self.peak
    }

    pub fn merging(&mut self) -> f32 {
        self.peak = self.peak.max(0.95);
        self.peak
    }
}

/// Free-space gate: 100 MB floor, or 1.25x the known total to
/// leave room for the FFmpeg merge.
pub fn check_disk_space(available: u64, total_bytes: Option<u64>) -> Result<(), DownloadError> {
    let required = match total_bytes {
        Some(total) => (total.saturating_mul(5) / 4).max(100 * 1024 * 1024),
        None => 100 * 1024 * 1024,
    };
    if available < required {
        return Err(DownloadError::InsufficientDiskSpace {
            available_bytes: available,
            required_bytes: required,
        });
    }
    Ok(())
}

fn preflight_disk(output_dir: &Path, total_bytes: Option<u64>) -> Result<(), DownloadError> {
    if let Some(available) = available_space(output_dir) {
        check_disk_space(available, total_bytes)?;
    }
    Ok(())
}

/// Available bytes on the filesystem holding `path`, via the OS
/// directly (statvfs on Unix, GetDiskFreeSpaceExW on Windows) so
/// the engine needs no extra crate.
#[cfg(unix)]
fn available_space(path: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    #[repr(C)]
    struct StatVfs {
        f_bsize: u64,
        f_frsize: u64,
        f_blocks: u64,
        f_bfree: u64,
        f_bavail: u64,
        f_files: u64,
        f_ffree: u64,
        f_favail: u64,
        f_fsid: u64,
        f_flag: u64,
        f_namemax: u64,
        f_spare: [i32; 6],
    }
    unsafe extern "C" {
        fn statvfs(path: *const u8, buf: *mut StatVfs) -> i32;
    }
    let mut c_path = path.as_os_str().as_bytes().to_vec();
    c_path.push(0);
    let mut stat = StatVfs {
        f_bsize: 0,
        f_frsize: 0,
        f_blocks: 0,
        f_bfree: 0,
        f_bavail: 0,
        f_files: 0,
        f_ffree: 0,
        f_favail: 0,
        f_fsid: 0,
        f_flag: 0,
        f_namemax: 0,
        f_spare: [0; 6],
    };
    // SAFETY: c_path is NUL-terminated and stat is a valid out param.
    if unsafe { statvfs(c_path.as_ptr(), &mut stat) } != 0 {
        return None;
    }
    Some(stat.f_bavail.saturating_mul(stat.f_frsize))
}

#[cfg(windows)]
fn available_space(path: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(
            directory: *const u16,
            free_bytes_available: *mut u64,
            total_bytes: *mut u64,
            total_free_bytes: *mut u64,
        ) -> i32;
    }
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut available = 0u64;
    // SAFETY: wide is NUL-terminated; other out params may be null.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut available,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then_some(available)
}

#[cfg(not(any(unix, windows)))]
fn available_space(_path: &Path) -> Option<u64> {
    None
}

/// Strip noisy URL query strings from an error message so signed
/// media URLs do not flood the UI.
fn clean_error_message(message: &str) -> String {
    message
        .split_whitespace()
        .map(|token| match token.find('?') {
            Some(index) if token.contains("://") => &token[..index],
            _ => token,
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Extract the clean `ERROR:` line from drained stderr.
fn extract_error(stderr: &str) -> String {
    for line in stderr.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("ERROR:") {
            return clean_error_message(rest.trim());
        }
    }
    let fallback = stderr
        .lines()
        .map(str::trim)
        .rfind(|line| !line.is_empty())
        .unwrap_or("yt-dlp failed without an error message");
    clean_error_message(fallback)
}

/// Run one download to completion, cancellation, or failure.
///
/// Progress arrives through `on_progress` as exact ticks;
/// `on_merging` fires once when FFmpeg merging or audio
/// extraction starts. Cancelling kills the process and returns
/// [`RunOutcome::Cancelled`], leaving the `.part` file intact so
/// a later run resumes with `--continue`.
#[allow(clippy::too_many_arguments)]
pub async fn run_ytdlp_download(
    ytdlp_path: &Path,
    ffmpeg_path: Option<&Path>,
    deno_path: Option<&Path>,
    url: &str,
    preset: &QualityPreset,
    output_dir: &Path,
    concurrent_fragments: u8,
    cancel: CancellationToken,
    mut on_progress: impl FnMut(ProgressTick) + Send,
    mut on_merging: impl FnMut() + Send,
) -> Result<RunOutcome, DownloadError> {
    if url.trim().is_empty() {
        return Err(DownloadError::InvalidUrl("URL is empty".to_string()));
    }
    tokio::fs::create_dir_all(output_dir).await?;
    preflight_disk(output_dir, None)?;

    let mut cmd = Command::new(ytdlp_path);
    cmd.args([
        "--no-playlist",
        "--continue",
        "--newline",
        // --print implies --quiet; without this, progress and
        // merger lines never reach stdout.
        "--no-quiet",
        "--no-colors",
        "--windows-filenames",
        "--retries",
        "5",
        "--fragment-retries",
        "5",
        "--retry-sleep",
        "linear=1::2",
        "--socket-timeout",
        "20",
        "--concurrent-fragments",
        &concurrent_fragments.clamp(1, 16).to_string(),
        "--progress-template",
        "download:MH_PROG|%(progress.downloaded_bytes)s|%(progress.total_bytes)s|%(progress.total_bytes_estimate)s|%(progress.speed)s|%(progress.eta)s",
        "--print",
        "after_move:MH_FILE|%(filepath)s",
        "-o",
    ]);
    cmd.arg(output_dir.join("%(title).120B [%(id)s].%(ext)s"));
    cmd.arg("-f").arg(preset.ytdlp_format_selector());
    match preset {
        QualityPreset::AudioMp3 => {
            cmd.args(["-x", "--audio-format", "mp3", "--audio-quality", "0"]);
        }
        QualityPreset::AudioM4a => {
            cmd.args(["-x", "--audio-format", "m4a", "--audio-quality", "0"]);
        }
        _ => {
            cmd.args(["--merge-output-format", "mp4"]);
        }
    }
    if let Some(parent) = ffmpeg_path.and_then(|ffmpeg| ffmpeg.parent()) {
        cmd.arg("--ffmpeg-location").arg(parent);
    }
    if let Some(deno) = deno_path {
        cmd.arg("--js-runtimes")
            .arg(format!("deno:{}", deno.display()));
    }
    cmd.arg("--").arg(url);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW

    let mut child = cmd.spawn().map_err(|error| {
        DownloadError::MissingYtDlp(format!("could not run {}: {error}", ytdlp_path.display()))
    })?;

    // Drain stderr concurrently so its pipe can never deadlock the
    // download; keep only the tail for error extraction.
    let mut stderr_pipe = child.stderr.take().expect("stderr piped");
    let stderr_task = tokio::spawn(async move {
        let mut buffer = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            match stderr_pipe.read(&mut chunk).await {
                Ok(0) | Err(_) => break,
                Ok(read) => {
                    buffer.extend_from_slice(&chunk[..read]);
                    if buffer.len() > 64 * 1024 {
                        let excess = buffer.len() - 64 * 1024;
                        buffer.drain(..excess);
                    }
                }
            }
        }
        String::from_utf8_lossy(&buffer).into_owned()
    });

    let stdout_pipe = child.stdout.take().expect("stdout piped");
    let mut lines = BufReader::new(stdout_pipe).lines();
    let mut output_path: Option<PathBuf> = None;
    let mut merging_notified = false;
    let mut unified = UnifiedProgress::new(preset);
    let mut disk_checked_total = false;
    let mut last_activity = tokio::time::Instant::now();

    loop {
        tokio::select! {
            _ = cancel.cancelled() => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                let _ = stderr_task.await;
                return Ok(RunOutcome::Cancelled);
            }
            // Merging a multi-GB file with FFmpeg emits no stdout
            // for minutes; the 90s stall watchdog must not kill it
            // (found live: a completed 2.5 GiB best download was
            // reported stalled during merge). Downloads keep 90s.
            _ = tokio::time::sleep_until(
                last_activity
                    + std::time::Duration::from_secs(if merging_notified {
                        30 * 60
                    } else {
                        90
                    }),
            ) => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                let _ = stderr_task.await;
                return Err(DownloadError::Stalled);
            }
            line = lines.next_line() => {
                last_activity = tokio::time::Instant::now();
                match line {
                    Ok(Some(line)) => {
                        let line = line.trim();
                        if let Some(mut tick) = parse_progress_line(line) {
                            if !disk_checked_total
                                && let Some(total) = tick.total_bytes
                            {
                                disk_checked_total = true;
                                if let Err(error) = preflight_disk(output_dir, Some(total)) {
                                    let _ = child.kill().await;
                                    let _ = child.wait().await;
                                    return Err(error);
                                }
                            }
                            tick.progress = unified.map(&tick);
                            on_progress(tick);
                        } else if let Some(path) = line.strip_prefix("MH_FILE|") {
                            output_path = Some(PathBuf::from(path.trim()));
                        } else if (line.contains("[Merger]")
                            || line.contains("[ExtractAudio]"))
                            && !merging_notified
                        {
                            merging_notified = true;
                            let _ = unified.merging();
                            on_merging();
                        }
                    }
                    Ok(None) => break,
                    Err(error) => return Err(DownloadError::Io(error)),
                }
            }
        }
    }

    let status = child.wait().await?;
    let stderr = stderr_task.await.unwrap_or_default();
    if status.success() {
        Ok(RunOutcome::Completed { output_path })
    } else {
        Err(DownloadError::ProcessFailed(extract_error(&stderr)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_exact_progress() {
        let tick =
            parse_progress_line("MH_PROG|524288|1048576|1048576|262144|2").expect("valid line");
        assert_eq!(tick.downloaded_bytes, 524_288);
        assert_eq!(tick.total_bytes, Some(1_048_576));
        assert!((tick.progress - 0.5).abs() < f32::EPSILON);
        assert_eq!(tick.speed_bps, 262_144);
        assert_eq!(tick.eta_secs, Some(2));
    }

    #[test]
    fn tolerates_missing_and_float_fields() {
        let tick =
            parse_progress_line("MH_PROG|1000.9|NA|4000.5|500.7|none").expect("estimate fallback");
        assert_eq!(tick.downloaded_bytes, 1000);
        assert_eq!(tick.total_bytes, Some(4000));
        assert!((tick.progress - 0.25).abs() < 0.001);
        assert_eq!(tick.speed_bps, 500);
        assert_eq!(tick.eta_secs, None);

        let tick = parse_progress_line("MH_PROG||none|||").expect("empty fields");
        assert_eq!(tick.downloaded_bytes, 0);
        assert_eq!(tick.total_bytes, None);
        assert_eq!(tick.progress, 0.0);

        assert!(parse_progress_line("[download] 50%").is_none());
        assert!(parse_progress_line("MH_PROG|1|2").is_none());
    }

    #[test]
    fn clamps_progress_and_cleans_errors() {
        let tick = parse_progress_line("MH_PROG|2000|1000|1000|10|0").expect("over-complete");
        assert_eq!(tick.progress, 1.0);
        let stderr = "ERROR: Unable to download https://example.com/v?sig=secret&x=1 failed";
        assert_eq!(
            extract_error(stderr),
            "Unable to download https://example.com/v failed"
        );
    }
}
