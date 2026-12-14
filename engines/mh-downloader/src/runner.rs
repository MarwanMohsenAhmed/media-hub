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

    loop {
        tokio::select! {
            _ = cancel.cancelled() => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                let _ = stderr_task.await;
                return Ok(RunOutcome::Cancelled);
            }
            line = lines.next_line() => {
                match line {
                    Ok(Some(line)) => {
                        let line = line.trim();
                        if let Some(tick) = parse_progress_line(line) {
                            on_progress(tick);
                        } else if let Some(path) = line.strip_prefix("MH_FILE|") {
                            output_path = Some(PathBuf::from(path.trim()));
                        } else if (line.contains("[Merger]")
                            || line.contains("[ExtractAudio]"))
                            && !merging_notified
                        {
                            merging_notified = true;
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
