//! Tool installation: download official release builds into the
//! managed bin directory.
//!
//! Downloads stream to a `.part` file in the destination directory
//! and are atomically renamed into place, so a dropped connection
//! can never leave a truncated binary looking installed. Archives
//! are extracted on a blocking thread, pulling out only the one
//! executable MediaHub needs, matched by file-name component so
//! archive paths are never trusted.

use std::ffi::OsString;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use async_channel::Sender;
use futures_util::StreamExt;
use tokio::io::AsyncWriteExt;

use crate::{InstallProgress, ToolError, ToolKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ArchiveKind {
    Raw,
    Zip,
    TarXz,
}

/// Install or update one tool in the managed bin directory,
/// reporting progress when a channel is provided. Returns the
/// installed executable path.
pub async fn install_tool(
    bin_dir: &Path,
    kind: ToolKind,
    progress: Option<Sender<InstallProgress>>,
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

    let dest = match kind {
        ToolKind::YtDlp => install_ytdlp(&client, bin_dir, progress.clone()).await?,
        ToolKind::Ffmpeg => install_ffmpeg(&client, bin_dir, progress.clone()).await?,
        ToolKind::Deno => install_deno(&client, bin_dir, progress.clone()).await?,
    };

    if let Some(sender) = progress {
        let _ = sender
            .send(InstallProgress {
                tool: kind,
                fraction: 1.0,
                message: format!("{} is ready", kind.display_name()),
                done: true,
            })
            .await;
    }
    Ok(dest)
}

async fn install_ytdlp(
    client: &reqwest::Client,
    bin_dir: &Path,
    progress: Option<Sender<InstallProgress>>,
) -> Result<PathBuf, ToolError> {
    install_asset(client, bin_dir, ToolKind::YtDlp, progress).await
}

async fn install_ffmpeg(
    client: &reqwest::Client,
    bin_dir: &Path,
    progress: Option<Sender<InstallProgress>>,
) -> Result<PathBuf, ToolError> {
    install_asset(client, bin_dir, ToolKind::Ffmpeg, progress).await
}

async fn install_deno(
    client: &reqwest::Client,
    bin_dir: &Path,
    progress: Option<Sender<InstallProgress>>,
) -> Result<PathBuf, ToolError> {
    install_asset(client, bin_dir, ToolKind::Deno, progress).await
}

async fn install_asset(
    client: &reqwest::Client,
    bin_dir: &Path,
    kind: ToolKind,
    progress: Option<Sender<InstallProgress>>,
) -> Result<PathBuf, ToolError> {
    let (url, archive, entry) = asset(kind, std::env::consts::OS, std::env::consts::ARCH)?;
    let dest = bin_dir.join(kind.executable_name());

    match archive {
        ArchiveKind::Raw => {
            download_to_file(client, url, &dest, kind, progress.as_ref()).await?;
            set_executable(&dest)?;
        }
        ArchiveKind::Zip | ArchiveKind::TarXz => {
            let ext = match archive {
                ArchiveKind::Zip => "zip",
                ArchiveKind::TarXz => "tar.xz",
                ArchiveKind::Raw => unreachable!(),
            };
            let archive_path = bin_dir.join(format!(".{}-download.{ext}", kind.display_name()));
            let result = async {
                download_to_file(client, url, &archive_path, kind, progress.as_ref()).await?;
                extract_to_dest(&archive_path, archive, entry, &dest).await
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

/// Official release asset for a tool on a platform, as
/// `(url, archive kind, entry file name inside the archive)`.
fn asset(
    kind: ToolKind,
    os: &str,
    arch: &str,
) -> Result<(&'static str, ArchiveKind, &'static str), ToolError> {
    use ArchiveKind::{Raw, TarXz, Zip};
    use ToolKind::{Deno, Ffmpeg, YtDlp};
    Ok(match (kind, os, arch) {
        (YtDlp, "windows", "x86_64") => (
            "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe",
            Raw,
            "yt-dlp.exe",
        ),
        (YtDlp, "macos", "x86_64" | "aarch64") => (
            "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_macos",
            Raw,
            "yt-dlp",
        ),
        (YtDlp, "linux", "x86_64") => (
            "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_linux",
            Raw,
            "yt-dlp",
        ),
        (Deno, "windows", "x86_64") => (
            "https://github.com/denoland/deno/releases/latest/download/deno-x86_64-pc-windows-msvc.zip",
            Zip,
            "deno.exe",
        ),
        (Deno, "linux", "x86_64") => (
            "https://github.com/denoland/deno/releases/latest/download/deno-x86_64-unknown-linux-gnu.zip",
            Zip,
            "deno",
        ),
        (Deno, "macos", "aarch64") => (
            "https://github.com/denoland/deno/releases/latest/download/deno-aarch64-apple-darwin.zip",
            Zip,
            "deno",
        ),
        (Deno, "macos", "x86_64") => (
            "https://github.com/denoland/deno/releases/latest/download/deno-x86_64-apple-darwin.zip",
            Zip,
            "deno",
        ),
        (Ffmpeg, "windows", "x86_64") => (
            "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl.zip",
            Zip,
            "ffmpeg.exe",
        ),
        (Ffmpeg, "linux", "x86_64") => (
            "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-linux64-gpl.tar.xz",
            TarXz,
            "ffmpeg",
        ),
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
    progress: Option<&Sender<InstallProgress>>,
) -> Result<(), ToolError> {
    let mut part_os: OsString = dest.as_os_str().to_owned();
    part_os.push(".part");
    let part = PathBuf::from(part_os);

    let result = download_to_part(client, url, &part, kind, progress).await;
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
    progress: Option<&Sender<InstallProgress>>,
) -> Result<(), ToolError> {
    let response = client.get(url).send().await?.error_for_status()?;
    let total = response.content_length();
    let mut stream = response.bytes_stream();
    let mut file = tokio::fs::File::create(part).await?;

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
            if let Some(sender) = progress {
                let fraction = total.filter(|&total| total > 0).map_or(0.0, |total| {
                    (downloaded as f32 / total as f32).clamp(0.0, 1.0)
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
                let _ = sender.try_send(InstallProgress {
                    tool: kind,
                    fraction,
                    message,
                    done: false,
                });
            }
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
    Ok(())
}

/// Extract one executable from an archive to a temp file beside the
/// destination, mark it executable, and rename it into place, all
/// on a blocking thread.
async fn extract_to_dest(
    archive_path: &Path,
    archive: ArchiveKind,
    entry: &'static str,
    dest: &Path,
) -> Result<(), ToolError> {
    let archive_path = archive_path.to_path_buf();
    let dest = dest.to_path_buf();
    tokio::task::spawn_blocking(move || -> Result<(), ToolError> {
        let mut tmp_os: OsString = dest.as_os_str().to_owned();
        tmp_os.push(".extracting");
        let tmp = PathBuf::from(tmp_os);

        let result = (|| {
            match archive {
                ArchiveKind::Zip => extract_single_from_zip(&archive_path, entry, &tmp),
                ArchiveKind::TarXz => extract_single_from_tar_xz(&archive_path, entry, &tmp),
                ArchiveKind::Raw => unreachable!(),
            }?;
            set_executable(&tmp)?;
            std::fs::rename(&tmp, &dest)?;
            Ok(())
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        result
    })
    .await
    .map_err(|error| ToolError::Archive(format!("tool extraction task failed: {error}")))?
}

/// Pull the single file named `target_name` (matched by file-name
/// component, wherever it sits in the archive) out of a zip archive
/// and write it to `dest`.
fn extract_single_from_zip(
    archive: &Path,
    target_name: &str,
    dest: &Path,
) -> Result<(), ToolError> {
    let mut zip = zip::ZipArchive::new(File::open(archive)?)
        .map_err(|error| ToolError::Archive(error.to_string()))?;
    for index in 0..zip.len() {
        let mut entry = zip
            .by_index(index)
            .map_err(|error| ToolError::Archive(error.to_string()))?;
        if !entry.is_file() {
            continue;
        }
        let matches = entry
            .enclosed_name()
            .and_then(|path| path.file_name().map(|name| name == target_name))
            .unwrap_or(false);
        if matches {
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut out = File::create(dest)?;
            io::copy(&mut entry, &mut out)?;
            return Ok(());
        }
    }
    Err(ToolError::Archive(format!(
        "{target_name} not found in archive {}",
        archive.display()
    )))
}

/// Pull the single file named `target_name` out of a `.tar.xz`
/// archive and write it to `dest`.
fn extract_single_from_tar_xz(
    archive: &Path,
    target_name: &str,
    dest: &Path,
) -> Result<(), ToolError> {
    let decoder = xz2::read::XzDecoder::new(File::open(archive)?);
    let mut tar = tar::Archive::new(decoder);
    for entry in tar.entries()? {
        let mut entry = entry?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        // Scope the path borrow so it ends before copying the entry.
        let matches = entry
            .path()?
            .file_name()
            .is_some_and(|name| name.to_str() == Some(target_name));
        if matches {
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut out = File::create(dest)?;
            io::copy(&mut entry, &mut out)?;
            return Ok(());
        }
    }
    Err(ToolError::Archive(format!(
        "{target_name} not found in archive {}",
        archive.display()
    )))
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

    #[test]
    fn extract_single_from_zip_works() {
        let dir = temp_dir("zip");
        let archive = dir.join("ffmpeg.zip");
        let dest = dir.join("ffmpeg.exe");

        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        writer.start_file("bin/ffprobe.exe", options).unwrap();
        writer.write_all(b"not the one").unwrap();
        writer.start_file("bin/ffmpeg.exe", options).unwrap();
        writer.write_all(b"MZ fake ffmpeg bytes").unwrap();
        let bytes = writer.finish().unwrap().into_inner();
        std::fs::write(&archive, bytes).unwrap();

        extract_single_from_zip(&archive, "ffmpeg.exe", &dest).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"MZ fake ffmpeg bytes");

        // A missing entry is a clean error, not a panic.
        let missing = extract_single_from_zip(&archive, "deno.exe", &dest);
        assert!(matches!(missing, Err(ToolError::Archive(_))));

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn extract_single_from_tar_xz_works() {
        let dir = temp_dir("tarxz");
        let archive = dir.join("ffmpeg.tar.xz");
        let dest = dir.join("ffmpeg");

        let encoder = xz2::write::XzEncoder::new(Vec::new(), 6);
        let mut builder = tar::Builder::new(encoder);
        let payload = b"fake ffmpeg bytes";
        let mut header = tar::Header::new_gnu();
        header.set_size(payload.len() as u64);
        header.set_mode(0o755);
        header.set_cksum();
        builder
            .append_data(&mut header, "ffmpeg-master/bin/ffmpeg", &payload[..])
            .unwrap();
        let bytes = builder.into_inner().unwrap().finish().unwrap();
        std::fs::write(&archive, bytes).unwrap();

        extract_single_from_tar_xz(&archive, "ffmpeg", &dest).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), payload);

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn asset_dispatch_covers_supported_and_unsupported() {
        assert!(asset(ToolKind::YtDlp, "windows", "x86_64").is_ok());
        assert!(asset(ToolKind::YtDlp, "macos", "aarch64").is_ok());
        assert!(asset(ToolKind::Deno, "macos", "aarch64").is_ok());
        assert!(asset(ToolKind::Ffmpeg, "linux", "x86_64").is_ok());
        // BtbN publishes no macOS FFmpeg build.
        assert!(matches!(
            asset(ToolKind::Ffmpeg, "macos", "aarch64"),
            Err(ToolError::UnsupportedPlatform("FFmpeg"))
        ));
        assert!(matches!(
            asset(ToolKind::Deno, "linux", "aarch64"),
            Err(ToolError::UnsupportedPlatform("Deno"))
        ));
    }
}
