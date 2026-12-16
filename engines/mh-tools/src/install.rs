//! Tool installation: download official release builds into the
//! managed bin directory.
//!
//! Downloads stream to a `.part` file in the destination directory
//! and are atomically renamed into place, so a dropped connection
//! can never leave a truncated binary looking installed. Archives
//! are extracted on a blocking thread, pulling out only the specific
//! executables MediaHub needs (such as `ffmpeg` + `ffprobe`), matched
//! by file-name component so archive paths are never trusted.

use std::ffi::OsString;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_channel::Sender;
use futures_util::StreamExt;
use tokio::io::AsyncWriteExt;

use crate::{InstallProgress, ToolError, ToolKind};

/// Upper bound of the download phase in monotonic install progress.
pub(crate) const DOWNLOAD_PROGRESS_END: f32 = 0.85;
/// Upper bound of the extraction phase in monotonic install progress.
pub(crate) const EXTRACT_PROGRESS_END: f32 = 0.98;

/// Monotonic progress reporter shared across inspect, download,
/// extraction, and verification phases so reported progress never
/// moves backward.
#[derive(Clone)]
pub(crate) struct ProgressReporter {
    tool: ToolKind,
    sender: Option<Sender<InstallProgress>>,
    high_water: Arc<Mutex<f32>>,
}

impl ProgressReporter {
    pub(crate) fn new(tool: ToolKind, sender: Option<Sender<InstallProgress>>) -> Self {
        Self {
            tool,
            sender,
            high_water: Arc::new(Mutex::new(0.0)),
        }
    }

    pub(crate) fn current(&self) -> f32 {
        self.high_water.lock().map(|guard| *guard).unwrap_or(0.0)
    }

    /// Emit a non-blocking progress update guaranteed to be
    /// monotonically non-decreasing.
    pub(crate) fn emit(&self, fraction: f32, message: impl Into<String>, done: bool) {
        let clamped = fraction.clamp(0.0, 1.0);
        let next = match self.high_water.lock() {
            Ok(mut guard) => {
                let value = clamped.max(*guard);
                *guard = value;
                value
            }
            Err(poisoned) => {
                let mut guard = poisoned.into_inner();
                let value = clamped.max(*guard);
                *guard = value;
                value
            }
        };
        if let Some(sender) = &self.sender {
            let _ = sender.try_send(InstallProgress {
                tool: self.tool,
                fraction: next,
                message: message.into(),
                done,
            });
        }
    }

    /// Emit the terminal `1.0` completion event, awaiting channel
    /// capacity so the final status is never dropped.
    pub(crate) async fn finish(&self, message: impl Into<String>) {
        if let Ok(mut guard) = self.high_water.lock() {
            *guard = 1.0;
        }
        if let Some(sender) = &self.sender {
            let _ = sender
                .send(InstallProgress {
                    tool: self.tool,
                    fraction: 1.0,
                    message: message.into(),
                    done: true,
                })
                .await;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ArchiveKind {
    Raw,
    Zip,
    TarXz,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AssetSpec {
    url: &'static str,
    archive: ArchiveKind,
    primary: &'static str,
    companions: &'static [&'static str],
}

struct StagedEntry {
    name: &'static str,
    tmp: PathBuf,
    dest: PathBuf,
}

/// Install or update one tool in the managed bin directory,
/// reporting monotonic progress when a channel is provided. Returns
/// the installed executable path.
pub async fn install_tool(
    bin_dir: &Path,
    kind: ToolKind,
    progress: Option<Sender<InstallProgress>>,
) -> Result<PathBuf, ToolError> {
    let reporter = ProgressReporter::new(kind, progress);
    install_tool_with_reporter(bin_dir, kind, &reporter, true).await
}

pub(crate) async fn install_tool_with_reporter(
    bin_dir: &Path,
    kind: ToolKind,
    reporter: &ProgressReporter,
    emit_done: bool,
) -> Result<PathBuf, ToolError> {
    tokio::fs::create_dir_all(bin_dir).await?;
    // 300s is a per-read stall timeout, not a total deadline: a big
    // FFmpeg archive on a slow link may legitimately take longer
    // than five minutes, but five minutes with no bytes at all
    // means the connection is dead.
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(30))
        .read_timeout(Duration::from_secs(300))
        .user_agent("MediaHub/3.0 (ToolManager)")
        .build()?;

    let dest = install_asset(&client, bin_dir, kind, reporter).await?;

    if emit_done {
        reporter
            .finish(format!("{} is ready", kind.display_name()))
            .await;
    }
    Ok(dest)
}

async fn install_asset(
    client: &reqwest::Client,
    bin_dir: &Path,
    kind: ToolKind,
    reporter: &ProgressReporter,
) -> Result<PathBuf, ToolError> {
    let spec = asset(kind, std::env::consts::OS, std::env::consts::ARCH)?;
    let dest = bin_dir.join(kind.executable_name());

    match spec.archive {
        ArchiveKind::Raw => {
            download_to_file(client, spec.url, &dest, kind, reporter).await?;
            set_executable(&dest)?;
            reporter.emit(
                EXTRACT_PROGRESS_END,
                format!("Finalizing {}...", kind.display_name()),
                false,
            );
        }
        ArchiveKind::Zip | ArchiveKind::TarXz => {
            let ext = match spec.archive {
                ArchiveKind::Zip => "zip",
                ArchiveKind::TarXz => "tar.xz",
                ArchiveKind::Raw => unreachable!(),
            };
            let archive_path = bin_dir.join(format!(".{}-download.{ext}", kind.display_name()));
            let result = async {
                download_to_file(client, spec.url, &archive_path, kind, reporter).await?;
                extract_entries_to_dir(&archive_path, spec, bin_dir, kind, reporter).await
            }
            .await;
            // The temporary archive goes away whether extraction
            // succeeded or not.
            let _ = tokio::fs::remove_file(&archive_path).await;
            result?;
        }
    }
    Ok(dest)
}

/// Official release asset specification for a tool on a platform.
fn asset(kind: ToolKind, os: &str, arch: &str) -> Result<AssetSpec, ToolError> {
    use ArchiveKind::{Raw, TarXz, Zip};
    use ToolKind::{Deno, Ffmpeg, YtDlp};
    Ok(match (kind, os, arch) {
        (YtDlp, "windows", "x86_64") => AssetSpec {
            url: "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe",
            archive: Raw,
            primary: "yt-dlp.exe",
            companions: &[],
        },
        (YtDlp, "windows", "aarch64") => AssetSpec {
            url: "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_arm64.exe",
            archive: Raw,
            primary: "yt-dlp.exe",
            companions: &[],
        },
        (YtDlp, "macos", "x86_64" | "aarch64") => AssetSpec {
            url: "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_macos",
            archive: Raw,
            primary: "yt-dlp",
            companions: &[],
        },
        (YtDlp, "linux", "x86_64") => AssetSpec {
            url: "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_linux",
            archive: Raw,
            primary: "yt-dlp",
            companions: &[],
        },
        (YtDlp, "linux", "aarch64") => AssetSpec {
            url: "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_linux_aarch64",
            archive: Raw,
            primary: "yt-dlp",
            companions: &[],
        },
        (Deno, "windows", "x86_64") => AssetSpec {
            url: "https://github.com/denoland/deno/releases/latest/download/deno-x86_64-pc-windows-msvc.zip",
            archive: Zip,
            primary: "deno.exe",
            companions: &[],
        },
        (Deno, "windows", "aarch64") => AssetSpec {
            url: "https://github.com/denoland/deno/releases/latest/download/deno-aarch64-pc-windows-msvc.zip",
            archive: Zip,
            primary: "deno.exe",
            companions: &[],
        },
        (Deno, "linux", "x86_64") => AssetSpec {
            url: "https://github.com/denoland/deno/releases/latest/download/deno-x86_64-unknown-linux-gnu.zip",
            archive: Zip,
            primary: "deno",
            companions: &[],
        },
        (Deno, "linux", "aarch64") => AssetSpec {
            url: "https://github.com/denoland/deno/releases/latest/download/deno-aarch64-unknown-linux-gnu.zip",
            archive: Zip,
            primary: "deno",
            companions: &[],
        },
        (Deno, "macos", "aarch64") => AssetSpec {
            url: "https://github.com/denoland/deno/releases/latest/download/deno-aarch64-apple-darwin.zip",
            archive: Zip,
            primary: "deno",
            companions: &[],
        },
        (Deno, "macos", "x86_64") => AssetSpec {
            url: "https://github.com/denoland/deno/releases/latest/download/deno-x86_64-apple-darwin.zip",
            archive: Zip,
            primary: "deno",
            companions: &[],
        },
        (Ffmpeg, "windows", "x86_64") => AssetSpec {
            url: "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl.zip",
            archive: Zip,
            primary: "ffmpeg.exe",
            companions: &["ffprobe.exe"],
        },
        (Ffmpeg, "windows", "aarch64") => AssetSpec {
            url: "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-winarm64-gpl.zip",
            archive: Zip,
            primary: "ffmpeg.exe",
            companions: &["ffprobe.exe"],
        },
        (Ffmpeg, "linux", "x86_64") => AssetSpec {
            url: "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-linux64-gpl.tar.xz",
            archive: TarXz,
            primary: "ffmpeg",
            companions: &["ffprobe"],
        },
        (Ffmpeg, "linux", "aarch64") => AssetSpec {
            url: "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-linuxarm64-gpl.tar.xz",
            archive: TarXz,
            primary: "ffmpeg",
            companions: &["ffprobe"],
        },
        (Ffmpeg, "macos", "aarch64") => AssetSpec {
            url: "https://ffmpeg.martin-riedl.de/redirect/latest/macos/arm64/release/ffmpeg.zip",
            archive: Zip,
            primary: "ffmpeg",
            companions: &[],
        },
        (Ffmpeg, "macos", "x86_64") => AssetSpec {
            url: "https://ffmpeg.martin-riedl.de/redirect/latest/macos/amd64/release/ffmpeg.zip",
            archive: Zip,
            primary: "ffmpeg",
            companions: &[],
        },
        (YtDlp, _, _) => return Err(ToolError::UnsupportedPlatform("yt-dlp")),
        (Deno, _, _) => return Err(ToolError::UnsupportedPlatform("Deno")),
        (Ffmpeg, _, _) => return Err(ToolError::UnsupportedPlatform("FFmpeg")),
    })
}

/// Stream a URL to `dest` atomically: bytes land in a `.part` file
/// beside the destination, are flushed to disk, and are renamed
/// into place only when the download is complete.
async fn download_to_file(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    kind: ToolKind,
    reporter: &ProgressReporter,
) -> Result<(), ToolError> {
    let mut part_os: OsString = dest.as_os_str().to_owned();
    part_os.push(".part");
    let part = PathBuf::from(part_os);

    let result = download_to_part(client, url, &part, kind, reporter).await;
    match result {
        Ok(()) => {
            tokio::fs::rename(&part, dest).await?;
            Ok(())
        }
        Err(error) => {
            let _ = tokio::fs::remove_file(&part).await;
            Err(error)
        }
    }
}

async fn download_to_part(
    client: &reqwest::Client,
    url: &str,
    part: &Path,
    kind: ToolKind,
    reporter: &ProgressReporter,
) -> Result<(), ToolError> {
    let response = client.get(url).send().await?.error_for_status()?;
    let total = response.content_length();
    let mut stream = response.bytes_stream();
    let mut file = tokio::fs::File::create(part).await?;

    let download_start = reporter.current().min(DOWNLOAD_PROGRESS_END);
    let download_span = (DOWNLOAD_PROGRESS_END - download_start).max(0.0);

    let mut downloaded: u64 = 0;
    let mut last_report: Option<Instant> = None;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        file.write_all(&chunk).await?;
        downloaded += chunk.len() as u64;

        // Throttle progress to about ten updates per second, and
        // never let a slow UI consumer stall the download.
        if last_report.is_none_or(|at| at.elapsed() >= Duration::from_millis(100)) {
            last_report = Some(Instant::now());
            let fraction = total
                .filter(|&total| total > 0)
                .map_or(download_start, |total| {
                    let ratio = (downloaded as f32 / total as f32).clamp(0.0, 1.0);
                    download_start + ratio * download_span
                });
            let message = match total {
                Some(total) => format!(
                    "Downloading {}: {:.1} / {:.1} MB",
                    kind.display_name(),
                    downloaded as f64 / 1_000_000.0,
                    total as f64 / 1_000_000.0
                ),
                None => format!(
                    "Downloading {}: {:.1} MB",
                    kind.display_name(),
                    downloaded as f64 / 1_000_000.0
                ),
            };
            reporter.emit(fraction, message, false);
        }
    }

    if let Some(total) = total
        && downloaded != total
    {
        return Err(ToolError::Archive(format!(
            "{} download incomplete: {downloaded} of {total} bytes",
            kind.display_name()
        )));
    }

    file.flush().await?;
    file.sync_all().await?;
    reporter.emit(
        DOWNLOAD_PROGRESS_END,
        format!("Downloaded {}", kind.display_name()),
        false,
    );
    Ok(())
}

/// Extract the primary executable and any companion executables
/// (such as `ffprobe`) from an archive into `bin_dir` via `.extracting`
/// temp files, mark each executable, and rename them into place, all
/// on a blocking thread.
async fn extract_entries_to_dir(
    archive_path: &Path,
    spec: AssetSpec,
    bin_dir: &Path,
    kind: ToolKind,
    reporter: &ProgressReporter,
) -> Result<(), ToolError> {
    reporter.emit(
        DOWNLOAD_PROGRESS_END,
        format!("Extracting {}...", kind.display_name()),
        false,
    );

    let archive_path = archive_path.to_path_buf();
    let bin_dir = bin_dir.to_path_buf();
    let reporter = reporter.clone();

    tokio::task::spawn_blocking(move || -> Result<(), ToolError> {
        let mut targets: Vec<&'static str> = Vec::with_capacity(1 + spec.companions.len());
        targets.push(spec.primary);
        targets.extend_from_slice(spec.companions);

        let staged: Vec<StagedEntry> = targets
            .iter()
            .map(|&name| {
                let dest = bin_dir.join(name);
                let mut tmp_os: OsString = dest.as_os_str().to_owned();
                tmp_os.push(".extracting");
                StagedEntry {
                    name,
                    tmp: PathBuf::from(tmp_os),
                    dest,
                }
            })
            .collect();

        let result = (|| -> Result<(), ToolError> {
            match spec.archive {
                ArchiveKind::Zip => {
                    extract_many_from_zip(&archive_path, &staged, kind, &reporter)?
                }
                ArchiveKind::TarXz => {
                    extract_many_from_tar_xz(&archive_path, &staged, kind, &reporter)?
                }
                ArchiveKind::Raw => unreachable!(),
            }
            for entry in &staged {
                set_executable(&entry.tmp)?;
            }
            for entry in &staged {
                std::fs::rename(&entry.tmp, &entry.dest)?;
            }
            Ok(())
        })();

        if result.is_err() {
            for entry in &staged {
                let _ = std::fs::remove_file(&entry.tmp);
            }
        } else {
            reporter.emit(
                EXTRACT_PROGRESS_END,
                format!("Extracted {}", kind.display_name()),
                false,
            );
        }
        result
    })
    .await
    .map_err(|error| ToolError::Archive(format!("tool extraction task failed: {error}")))?
}

fn emit_extract_step(reporter: &ProgressReporter, kind: ToolKind, done: usize, total: usize) {
    let ratio = if total == 0 {
        1.0
    } else {
        (done as f32 / total as f32).clamp(0.0, 1.0)
    };
    let fraction = DOWNLOAD_PROGRESS_END + ratio * (EXTRACT_PROGRESS_END - DOWNLOAD_PROGRESS_END);
    reporter.emit(
        fraction,
        format!("Extracting {} ({done}/{total})...", kind.display_name()),
        false,
    );
}

/// Pull all requested files (matched by file-name component, wherever
/// they sit in the archive) out of a zip archive in a single pass.
fn extract_many_from_zip(
    archive: &Path,
    targets: &[StagedEntry],
    kind: ToolKind,
    reporter: &ProgressReporter,
) -> Result<(), ToolError> {
    let mut zip = zip::ZipArchive::new(File::open(archive)?)
        .map_err(|error| ToolError::Archive(error.to_string()))?;
    let mut found = vec![false; targets.len()];
    let mut extracted_count = 0usize;

    for index in 0..zip.len() {
        let mut entry = zip
            .by_index(index)
            .map_err(|error| ToolError::Archive(error.to_string()))?;
        if !entry.is_file() {
            continue;
        }
        let target_idx = entry.enclosed_name().and_then(|path| {
            let name = path.file_name()?;
            targets
                .iter()
                .enumerate()
                .position(|(i, target)| !found[i] && name == target.name)
        });
        if let Some(i) = target_idx {
            let tmp = &targets[i].tmp;
            if let Some(parent) = tmp.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut out = File::create(tmp)?;
            io::copy(&mut entry, &mut out)?;
            found[i] = true;
            extracted_count += 1;
            emit_extract_step(reporter, kind, extracted_count, targets.len());
            if extracted_count == targets.len() {
                return Ok(());
            }
        }
    }

    for (i, target) in targets.iter().enumerate() {
        if !found[i] {
            return Err(ToolError::Archive(format!(
                "{} not found in archive {}",
                target.name,
                archive.display()
            )));
        }
    }
    Ok(())
}

/// Pull all requested files out of a `.tar.xz` archive in a single pass.
fn extract_many_from_tar_xz(
    archive: &Path,
    targets: &[StagedEntry],
    kind: ToolKind,
    reporter: &ProgressReporter,
) -> Result<(), ToolError> {
    let decoder = xz2::read::XzDecoder::new(File::open(archive)?);
    let mut tar = tar::Archive::new(decoder);
    let mut found = vec![false; targets.len()];
    let mut extracted_count = 0usize;

    for entry in tar.entries()? {
        let mut entry = entry?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        // Scope the path borrow so it ends before copying the entry.
        let target_idx = {
            let path = entry.path()?;
            path.file_name().and_then(|name| {
                let name_str = name.to_str()?;
                targets
                    .iter()
                    .enumerate()
                    .position(|(i, target)| !found[i] && name_str == target.name)
            })
        };
        if let Some(i) = target_idx {
            let tmp = &targets[i].tmp;
            if let Some(parent) = tmp.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut out = File::create(tmp)?;
            io::copy(&mut entry, &mut out)?;
            found[i] = true;
            extracted_count += 1;
            emit_extract_step(reporter, kind, extracted_count, targets.len());
            if extracted_count == targets.len() {
                return Ok(());
            }
        }
    }

    for (i, target) in targets.iter().enumerate() {
        if !found[i] {
            return Err(ToolError::Archive(format!(
                "{} not found in archive {}",
                target.name,
                archive.display()
            )));
        }
    }
    Ok(())
}

/// Mark a file executable on Unix; a no-op on Windows, where the
/// `.exe` extension is enough.
fn set_executable(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write};

    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "mh-tools-install-{tag}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[tokio::test]
    async fn extract_ffmpeg_and_ffprobe_from_zip_with_monotonic_progress() {
        let dir = temp_dir("zip");
        let archive = dir.join("ffmpeg.zip");

        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        writer
            .start_file("ffmpeg-master/bin/ffprobe.exe", options)
            .unwrap();
        writer.write_all(b"MZ fake ffprobe bytes").unwrap();
        writer
            .start_file("ffmpeg-master/bin/ffmpeg.exe", options)
            .unwrap();
        writer.write_all(b"MZ fake ffmpeg bytes").unwrap();
        let bytes = writer.finish().unwrap().into_inner();
        std::fs::write(&archive, bytes).unwrap();

        let (tx, rx) = async_channel::unbounded();
        let reporter = ProgressReporter::new(ToolKind::Ffmpeg, Some(tx));
        let spec = AssetSpec {
            url: "",
            archive: ArchiveKind::Zip,
            primary: "ffmpeg.exe",
            companions: &["ffprobe.exe"],
        };
        extract_entries_to_dir(&archive, spec, &dir, ToolKind::Ffmpeg, &reporter)
            .await
            .unwrap();

        assert_eq!(
            std::fs::read(dir.join("ffmpeg.exe")).unwrap(),
            b"MZ fake ffmpeg bytes"
        );
        assert_eq!(
            std::fs::read(dir.join("ffprobe.exe")).unwrap(),
            b"MZ fake ffprobe bytes"
        );

        let mut prev = 0.0f32;
        let mut count = 0usize;
        while let Ok(update) = rx.try_recv() {
            assert!(
                update.fraction >= prev,
                "progress moved backward: {prev} -> {}",
                update.fraction
            );
            assert!(update.fraction >= DOWNLOAD_PROGRESS_END);
            assert!(update.fraction <= EXTRACT_PROGRESS_END);
            prev = update.fraction;
            count += 1;
        }
        assert!(count >= 2);
        assert!((prev - EXTRACT_PROGRESS_END).abs() < f32::EPSILON);

        // A missing entry is a clean error, not a panic.
        let missing_spec = AssetSpec {
            url: "",
            archive: ArchiveKind::Zip,
            primary: "deno.exe",
            companions: &[],
        };
        let missing = extract_entries_to_dir(
            &archive,
            missing_spec,
            &dir,
            ToolKind::Deno,
            &ProgressReporter::new(ToolKind::Deno, None),
        )
        .await;
        assert!(matches!(missing, Err(ToolError::Archive(_))));

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn extract_ffmpeg_and_ffprobe_from_tar_xz_works() {
        let dir = temp_dir("tarxz");
        let archive = dir.join("ffmpeg.tar.xz");

        let encoder = xz2::write::XzEncoder::new(Vec::new(), 6);
        let mut builder = tar::Builder::new(encoder);

        for (entry_path, payload) in [
            ("ffmpeg-master/bin/ffmpeg", &b"fake ffmpeg bytes"[..]),
            ("ffmpeg-master/bin/ffprobe", &b"fake ffprobe bytes"[..]),
        ] {
            let mut header = tar::Header::new_gnu();
            header.set_size(payload.len() as u64);
            header.set_mode(0o755);
            header.set_cksum();
            builder.append_data(&mut header, entry_path, payload).unwrap();
        }
        let bytes = builder.into_inner().unwrap().finish().unwrap();
        std::fs::write(&archive, bytes).unwrap();

        let reporter = ProgressReporter::new(ToolKind::Ffmpeg, None);
        let spec = AssetSpec {
            url: "",
            archive: ArchiveKind::TarXz,
            primary: "ffmpeg",
            companions: &["ffprobe"],
        };
        extract_entries_to_dir(&archive, spec, &dir, ToolKind::Ffmpeg, &reporter)
            .await
            .unwrap();

        assert_eq!(
            std::fs::read(dir.join("ffmpeg")).unwrap(),
            b"fake ffmpeg bytes"
        );
        assert_eq!(
            std::fs::read(dir.join("ffprobe")).unwrap(),
            b"fake ffprobe bytes"
        );

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn progress_reporter_never_moves_backward() {
        let (tx, rx) = async_channel::unbounded();
        let reporter = ProgressReporter::new(ToolKind::YtDlp, Some(tx));
        reporter.emit(0.25, "step 1", false);
        reporter.emit(0.10, "step 2 (lower input clamped)", false);
        reporter.emit(0.85, "step 3", false);
        reporter.emit(0.50, "step 4 (lower input clamped)", false);
        reporter.emit(0.98, "step 5", false);

        let fractions: Vec<f32> = std::iter::from_fn(|| rx.try_recv().ok())
            .map(|p| p.fraction)
            .collect();
        assert_eq!(fractions, vec![0.25, 0.25, 0.85, 0.85, 0.98]);
    }

    #[test]
    fn asset_dispatch_covers_supported_and_unsupported() {
        // yt-dlp: Windows/Linux x86_64 + aarch64, macOS x86_64 + aarch64.
        assert!(asset(ToolKind::YtDlp, "windows", "x86_64").is_ok());
        assert!(asset(ToolKind::YtDlp, "windows", "aarch64").is_ok());
        assert!(asset(ToolKind::YtDlp, "linux", "x86_64").is_ok());
        assert!(asset(ToolKind::YtDlp, "linux", "aarch64").is_ok());
        assert!(asset(ToolKind::YtDlp, "macos", "x86_64").is_ok());
        assert!(asset(ToolKind::YtDlp, "macos", "aarch64").is_ok());

        // Deno: Windows/Linux/macOS x86_64 + aarch64.
        assert!(asset(ToolKind::Deno, "windows", "x86_64").is_ok());
        assert!(asset(ToolKind::Deno, "windows", "aarch64").is_ok());
        assert!(asset(ToolKind::Deno, "linux", "x86_64").is_ok());
        assert!(asset(ToolKind::Deno, "linux", "aarch64").is_ok());
        assert!(asset(ToolKind::Deno, "macos", "x86_64").is_ok());
        assert!(asset(ToolKind::Deno, "macos", "aarch64").is_ok());

        // FFmpeg: Windows/Linux x86_64 + aarch64 (with ffprobe) and macOS x86_64 + aarch64.
        let win64 = asset(ToolKind::Ffmpeg, "windows", "x86_64").unwrap();
        assert_eq!(win64.companions, &["ffprobe.exe"]);
        let winarm64 = asset(ToolKind::Ffmpeg, "windows", "aarch64").unwrap();
        assert_eq!(winarm64.companions, &["ffprobe.exe"]);
        let lin64 = asset(ToolKind::Ffmpeg, "linux", "x86_64").unwrap();
        assert_eq!(lin64.companions, &["ffprobe"]);
        let linarm64 = asset(ToolKind::Ffmpeg, "linux", "aarch64").unwrap();
        assert_eq!(linarm64.companions, &["ffprobe"]);
        assert!(asset(ToolKind::Ffmpeg, "macos", "aarch64").is_ok());
        assert!(asset(ToolKind::Ffmpeg, "macos", "x86_64").is_ok());

        // Unsupported architectures/OSes still return clean errors.
        assert!(matches!(
            asset(ToolKind::Ffmpeg, "freebsd", "x86_64"),
            Err(ToolError::UnsupportedPlatform("FFmpeg"))
        ));
        assert!(matches!(
            asset(ToolKind::Deno, "linux", "riscv64"),
            Err(ToolError::UnsupportedPlatform("Deno"))
        ));
        assert!(matches!(
            asset(ToolKind::YtDlp, "linux", "riscv64"),
            Err(ToolError::UnsupportedPlatform("yt-dlp"))
        ));
    }
}
