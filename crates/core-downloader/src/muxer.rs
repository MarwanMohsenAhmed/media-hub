//! FFmpeg sidecar discovery, stream-copy muxing, HLS remuxing, and MP3 conversion.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use async_channel::Sender;
use core_types::{ManagedToolId, ToolProgressEvent, ToolUpdateStage, managed_bin_dir};
use futures_util::StreamExt;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio::sync::{Mutex, RwLock};

static FFMPEG_BIN: OnceLock<RwLock<Option<PathBuf>>> = OnceLock::new();
static FFMPEG_INSTALL_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn ffmpeg_cache() -> &'static RwLock<Option<PathBuf>> {
    FFMPEG_BIN.get_or_init(|| RwLock::new(None))
}

fn ffmpeg_install_lock() -> &'static Mutex<()> {
    FFMPEG_INSTALL_LOCK.get_or_init(|| Mutex::new(()))
}

/// Discovery & version status for FFmpeg.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FfmpegStatus {
    pub path: Option<PathBuf>,
    pub version: Option<String>,
    pub is_managed: bool,
}

pub fn ffmpeg_binary_name() -> &'static str {
    if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    }
}

pub fn managed_ffmpeg_path() -> PathBuf {
    managed_bin_dir().join(ffmpeg_binary_name())
}

/// Parses `"ffmpeg version 7.1-essentials_build-www.gyan.dev ..."` -> `"7.1"`.
pub fn parse_ffmpeg_version_output(raw: &str) -> Option<String> {
    let first_line = raw.lines().next()?.trim();
    let after_prefix = first_line.strip_prefix("ffmpeg version ")?;
    let token = after_prefix.split_whitespace().next()?.trim();
    let short = token.split('-').next().unwrap_or(token).trim();
    (!short.is_empty()).then(|| short.to_string())
}

async fn read_ffmpeg_version(bin: &Path) -> Option<String> {
    let mut cmd = build_command(bin);
    cmd.arg("-version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let out = tokio::time::timeout(Duration::from_secs(6), cmd.output())
        .await
        .ok()?
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    parse_ffmpeg_version_output(&stdout)
}

async fn detect_existing_ffmpeg() -> Option<(PathBuf, bool)> {
    let managed = managed_ffmpeg_path();
    if managed.is_file() && is_executable_on_path(&managed).await {
        return Some((managed, true));
    }

    let sidecar_path = ffmpeg_sidecar::paths::ffmpeg_path();
    if is_executable_on_path(&sidecar_path).await {
        return Some((sidecar_path, false));
    }

    let bare = PathBuf::from("ffmpeg");
    if is_executable_on_path(&bare).await {
        return Some((bare, false));
    }

    None
}

/// Queries the latest available FFmpeg release version string.
pub async fn check_latest_ffmpeg_version() -> Option<String> {
    tokio::task::spawn_blocking(ffmpeg_sidecar::download::check_latest_version)
        .await
        .ok()
        .and_then(|r| r.ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn parse_content_range_total(header_val: &str) -> Option<u64> {
    let total_part = header_val.rsplit('/').next()?.trim();
    if total_part == "*" {
        return None;
    }
    total_part.parse::<u64>().ok().filter(|&n| n > 0)
}

/// Inspects current FFmpeg availability, path, and version.
pub async fn inspect_ffmpeg_status() -> FfmpegStatus {
    let managed_path = managed_ffmpeg_path();
    if let Some((path, is_managed)) = detect_existing_ffmpeg().await {
        let mut version = read_ffmpeg_version(&path).await;
        if version.is_none() && is_managed {
            let marker = managed_bin_dir().join(".ffmpeg.version");
            if let Ok(saved) = tokio::fs::read_to_string(marker).await {
                let trimmed = saved.trim().to_string();
                if !trimmed.is_empty() {
                    version = Some(trimmed);
                }
            }
        }
        return FfmpegStatus {
            path: Some(path),
            version,
            is_managed,
        };
    }

    FfmpegStatus {
        path: None,
        version: None,
        is_managed: managed_path.is_file(),
    }
}

fn emit_progress(tx: &Option<Sender<ToolProgressEvent>>, stage: ToolUpdateStage) {
    if let Some(tx) = tx {
        let _ = tx.try_send(ToolProgressEvent {
            tool: ManagedToolId::Ffmpeg,
            stage,
        });
    }
}

/// Installs or updates managed FFmpeg into `<app_data_dir>/bin/` while streaming `ToolProgressEvent`s.
pub async fn install_or_update_ffmpeg_with_progress(
    progress_tx: Option<Sender<ToolProgressEvent>>,
) -> Result<FfmpegStatus> {
    let _guard = ffmpeg_install_lock().lock().await;
    match install_or_update_ffmpeg_locked(false, &progress_tx).await {
        Ok(status) => Ok(status),
        Err(err) => {
            emit_progress(&progress_tx, ToolUpdateStage::Failed(err.to_string()));
            Err(err)
        }
    }
}

async fn install_or_update_ffmpeg_locked(
    skip_update_if_present: bool,
    progress_tx: &Option<Sender<ToolProgressEvent>>,
) -> Result<FfmpegStatus> {
    let bin_dir = managed_bin_dir();
    tokio::fs::create_dir_all(&bin_dir)
        .await
        .with_context(|| format!("failed creating managed bin dir {}", bin_dir.display()))?;

    let managed_target = managed_ffmpeg_path();
    let version_marker = bin_dir.join(".ffmpeg.version");

    if managed_target.is_file() && skip_update_if_present {
        let status = inspect_ffmpeg_status().await;
        *ffmpeg_cache().write().await = status.path.clone();
        return Ok(status);
    }

    emit_progress(progress_tx, ToolUpdateStage::CheckingVersion);
    let latest_ver = tokio::task::spawn_blocking(ffmpeg_sidecar::download::check_latest_version)
        .await
        .ok()
        .and_then(|r| r.ok())
        .map(|s| s.trim().to_string());

    if managed_target.is_file() {
        let local_cli = read_ffmpeg_version(&managed_target).await;
        let local_marker = tokio::fs::read_to_string(&version_marker)
            .await
            .ok()
            .map(|s| s.trim().to_string());

        if let Some(ref latest) = latest_ver {
            let matches_marker = local_marker.as_deref() == Some(latest.as_str());
            let matches_cli = local_cli
                .as_deref()
                .map(|c| latest.starts_with(c) || c == latest.as_str())
                .unwrap_or(false);
            if matches_marker || matches_cli {
                eprintln!("[ffmpeg] Already up to date (version: {latest})");
                emit_progress(
                    progress_tx,
                    ToolUpdateStage::UpToDate {
                        version: local_cli.or(Some(latest.clone())),
                    },
                );
                let status = inspect_ffmpeg_status().await;
                *ffmpeg_cache().write().await = status.path.clone();
                return Ok(status);
            }
            eprintln!(
                "[ffmpeg] Update available: {:?} -> {}",
                local_cli.or(local_marker),
                latest
            );
        }
    }

    let download_url = ffmpeg_sidecar::download::ffmpeg_download_url()
        .map_err(|e| anyhow!("FFmpeg download URL unavailable for this platform: {e}"))?;
    let archive_name = Path::new(download_url)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("ffmpeg-release.zip");
    let archive_path = bin_dir.join(archive_name);

    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(30))
        .read_timeout(Duration::from_secs(60))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) MediaHub/0.4")
        .build()
        .context("failed building FFmpeg HTTP client")?;

    let meta_path = bin_dir.join(".ffmpeg.archive.meta");
    let expected_meta = format!("{}|{}", download_url, latest_ver.as_deref().unwrap_or(""));
    let existing_len = match tokio::fs::metadata(&archive_path).await {
        Ok(meta) if meta.len() > 0 => {
            let saved = tokio::fs::read_to_string(&meta_path).await.ok();
            if saved.as_deref().map(str::trim) == Some(expected_meta.as_str()) {
                meta.len()
            } else {
                0
            }
        }
        _ => 0,
    };

    let mut req = client.get(download_url);
    if existing_len > 0 {
        req = req.header(reqwest::header::RANGE, format!("bytes={existing_len}-"));
    }

    let resp = req
        .send()
        .await
        .with_context(|| format!("failed downloading FFmpeg from {download_url}"))?;

    let status = resp.status();
    let skip_download = status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE && existing_len > 1_000_000;
    if !skip_download {
        if !status.is_success() {
            bail!("FFmpeg download server returned HTTP {}", status);
        }

        let is_partial = status == reqwest::StatusCode::PARTIAL_CONTENT && existing_len > 0;
        let total_bytes = if is_partial {
            resp.headers()
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
                .and_then(parse_content_range_total)
                .or_else(|| resp.content_length().map(|rem| existing_len + rem))
        } else {
            resp.content_length().filter(|&n| n > 0)
        };

        if is_partial {
            eprintln!(
                "[ffmpeg] Resuming archive download from {} bytes (total: {:?}) <- {download_url}",
                existing_len,
                total_bytes
            );
        } else {
            eprintln!(
                "[ffmpeg] Downloading archive (total: {:?} bytes) <- {download_url}",
                total_bytes
            );
        }

        let _ = tokio::fs::write(&meta_path, &expected_meta).await;

        let mut file = if is_partial {
            tokio::fs::OpenOptions::new()
                .append(true)
                .open(&archive_path)
                .await
                .with_context(|| format!("failed opening partial archive {}", archive_path.display()))?
        } else {
            tokio::fs::File::create(&archive_path)
                .await
                .with_context(|| format!("failed creating archive {}", archive_path.display()))?
        };

        let mut downloaded_bytes: u64 = if is_partial { existing_len } else { 0 };
        let resumed_from = downloaded_bytes;

        emit_progress(
            progress_tx,
            ToolUpdateStage::Downloading {
                downloaded_bytes,
                total_bytes,
                speed_bytes_per_sec: 0,
            },
        );

        let mut stream = resp.bytes_stream();
        let started_at = Instant::now();
        let mut last_emit = Instant::now();

        while let Some(chunk_res) = stream.next().await {
            let chunk = match chunk_res {
                Ok(c) => c,
                Err(err) => {
                    // Keep partial archive + metadata so the next attempt resumes via Range.
                    return Err(err).context("failed reading FFmpeg archive stream");
                }
            };
            if let Err(err) = file.write_all(&chunk).await {
                return Err(err).context("failed writing FFmpeg archive");
            }
            downloaded_bytes = downloaded_bytes.saturating_add(chunk.len() as u64);
            if last_emit.elapsed() >= Duration::from_millis(80) {
                let elapsed = started_at.elapsed().as_secs_f64().max(0.05);
                let session_bytes = downloaded_bytes.saturating_sub(resumed_from);
                let speed = (session_bytes as f64 / elapsed) as u64;
                emit_progress(
                    progress_tx,
                    ToolUpdateStage::Downloading {
                        downloaded_bytes,
                        total_bytes,
                        speed_bytes_per_sec: speed,
                    },
                );
                last_emit = Instant::now();
            }
        }

        file.flush().await.context("failed flushing FFmpeg archive")?;
        drop(file);

        let elapsed = started_at.elapsed().as_secs_f64().max(0.05);
        let session_bytes = downloaded_bytes.saturating_sub(resumed_from);
        let speed = (session_bytes as f64 / elapsed) as u64;
        emit_progress(
            progress_tx,
            ToolUpdateStage::Downloading {
                downloaded_bytes,
                total_bytes: total_bytes.or(Some(downloaded_bytes)),
                speed_bytes_per_sec: speed,
            },
        );
    }

    let _ = tokio::fs::remove_file(&meta_path).await;

    emit_progress(progress_tx, ToolUpdateStage::Extracting);
    let archive_clone = archive_path.clone();
    let bin_dir_clone = bin_dir.clone();
    let managed_clone = managed_target.clone();
    tokio::task::spawn_blocking(move || -> Result<()> {
        if managed_clone.exists() {
            let _ = std::fs::remove_file(&managed_clone);
        }
        ffmpeg_sidecar::download::unpack_ffmpeg_without_extras(&archive_clone, &bin_dir_clone)
            .map_err(|e| anyhow!("failed unpacking FFmpeg archive: {e}"))
    })
    .await
    .context("FFmpeg unpack task panicked")??;

    emit_progress(progress_tx, ToolUpdateStage::Verifying);
    if !is_executable_on_path(&managed_target).await {
        bail!(
            "FFmpeg binary not found or not executable after download ({})",
            managed_target.display()
        );
    }

    if let Some(ref latest) = latest_ver {
        let _ = tokio::fs::write(&version_marker, latest).await;
    }

    *ffmpeg_cache().write().await = Some(managed_target.clone());
    let status = inspect_ffmpeg_status().await;
    eprintln!(
        "[ffmpeg] Ready at {} (version: {:?})",
        managed_target.display(),
        status.version
    );
    emit_progress(
        progress_tx,
        ToolUpdateStage::Completed {
            version: status.version.clone(),
        },
    );
    Ok(status)
}

/// Resolves an executable `ffmpeg` binary, preferring `<app_data_dir>/bin/`, sidecar, or `PATH`,
/// and downloading into `<app_data_dir>/bin/` on demand if absent.
pub async fn resolve_ffmpeg_binary() -> Result<PathBuf> {
    if let Some(cached) = ffmpeg_cache().read().await.clone() {
        if cached.exists() || is_executable_on_path(&cached).await {
            return Ok(cached);
        }
    }

    if let Some((path, _)) = detect_existing_ffmpeg().await {
        *ffmpeg_cache().write().await = Some(path.clone());
        return Ok(path);
    }

    let _guard = ffmpeg_install_lock().lock().await;
    if let Some((path, _)) = detect_existing_ffmpeg().await {
        *ffmpeg_cache().write().await = Some(path.clone());
        return Ok(path);
    }

    let status = install_or_update_ffmpeg_locked(true, &None).await?;
    status
        .path
        .ok_or_else(|| anyhow!("FFmpeg binary unavailable after install"))
}

/// Checks whether a given FFmpeg path responds to `-version`.
async fn is_executable_on_path(bin: &Path) -> bool {
    let mut cmd = build_command(bin);
    cmd.arg("-version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    matches!(cmd.status().await, Ok(status) if status.success())
}

/// Builds a `tokio::process::Command` that suppresses console windows on Windows.
fn build_command(bin: &Path) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(bin);
    #[cfg(target_os = "windows")]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Muxes separate video and audio tracks into `output_path`.
///
/// Uses lossless `-c copy` first; if the container rejects the audio codec (e.g., Opus in MP4),
/// automatically falls back to `-c:v copy -c:a aac -b:a 192k`.
pub async fn mux_video_audio(
    video_path: &Path,
    audio_path: &Path,
    output_path: &Path,
) -> Result<()> {
    let ffmpeg = resolve_ffmpeg_binary().await?;

    let ext = output_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("mp4")
        .to_ascii_lowercase();

    // Fast lossless stream copy first.
    let mut args: Vec<String> = vec![
        "-y".into(),
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-i".into(),
        video_path.to_string_lossy().into_owned(),
        "-i".into(),
        audio_path.to_string_lossy().into_owned(),
        "-c".into(),
        "copy".into(),
        "-map".into(),
        "0:v:0".into(),
        "-map".into(),
        "1:a:0".into(),
    ];
    if ext == "mp4" || ext == "m4v" || ext == "mov" {
        args.push("-movflags".into());
        args.push("+faststart".into());
    }
    args.push(output_path.to_string_lossy().into_owned());

    let output = build_command(&ffmpeg)
        .args(&args)
        .stdin(Stdio::null())
        .output()
        .await
        .context("failed to spawn FFmpeg for muxing")?;

    if output.status.success() {
        return Ok(());
    }

    // Fallback: copy video, transcode audio to AAC for MP4 compatibility.
    let mut fallback_args: Vec<String> = vec![
        "-y".into(),
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-i".into(),
        video_path.to_string_lossy().into_owned(),
        "-i".into(),
        audio_path.to_string_lossy().into_owned(),
        "-c:v".into(),
        "copy".into(),
        "-c:a".into(),
        "aac".into(),
        "-b:a".into(),
        "192k".into(),
        "-map".into(),
        "0:v:0".into(),
        "-map".into(),
        "1:a:0".into(),
    ];
    if ext == "mp4" || ext == "m4v" || ext == "mov" {
        fallback_args.push("-movflags".into());
        fallback_args.push("+faststart".into());
    }
    fallback_args.push(output_path.to_string_lossy().into_owned());

    let fallback_out = build_command(&ffmpeg)
        .args(&fallback_args)
        .stdin(Stdio::null())
        .output()
        .await
        .context("failed to spawn FFmpeg fallback muxer")?;

    if !fallback_out.status.success() {
        let stderr = String::from_utf8_lossy(&fallback_out.stderr);
        bail!("FFmpeg muxing failed: {}", stderr.trim());
    }

    Ok(())
}

/// Converts an audio or video source file to MP3 (`libmp3lame`).
pub async fn convert_to_mp3(
    input_path: &Path,
    output_path: &Path,
    bitrate_kbps: u32,
) -> Result<()> {
    let ffmpeg = resolve_ffmpeg_binary().await?;
    let bitrate = format!("{}k", bitrate_kbps.clamp(96, 320));

    let output = build_command(&ffmpeg)
        .args([
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-i",
            &input_path.to_string_lossy(),
            "-vn",
            "-codec:a",
            "libmp3lame",
            "-b:a",
            &bitrate,
            &output_path.to_string_lossy(),
        ])
        .stdin(Stdio::null())
        .output()
        .await
        .context("failed to spawn FFmpeg for MP3 conversion")?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!("FFmpeg MP3 conversion failed: {}", stderr.trim());
    }
    Ok(())
}

/// Remuxes an FFmpeg concat manifest (`concat.txt`) of HLS segments into a clean MP4 container.
pub async fn remux_hls_concat(concat_list_path: &Path, output_path: &Path) -> Result<()> {
    let ffmpeg = resolve_ffmpeg_binary().await?;
    let output = build_command(&ffmpeg)
        .args([
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "concat",
            "-safe",
            "0",
            "-i",
            &concat_list_path.to_string_lossy(),
            "-c",
            "copy",
            "-movflags",
            "+faststart",
            &output_path.to_string_lossy(),
        ])
        .stdin(Stdio::null())
        .output()
        .await
        .context("failed to spawn FFmpeg for HLS remux")?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!("FFmpeg HLS remux failed: {}", stderr.trim());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_ffmpeg_version_extracts_semver() {
        let out = "ffmpeg version 7.1.1-essentials_build-www.gyan.dev Copyright (c) 2000-2025\nbuilt with gcc";
        assert_eq!(parse_ffmpeg_version_output(out).as_deref(), Some("7.1.1"));
    }
}
