//! MediaHub System Doctor: verifies runtime libraries, directories, SQLite storage,
//! async bridge health, and upstream network reachability.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use core_storage::{SqliteStorage, StorageService};
use core_types::{
    AppSettings, DoctorCheckItem, DoctorFixAction, DoctorReport, DoctorSeverity, ManagedToolId,
    format_bytes, managed_bin_dir,
};
use core_youtube::RustyPipeService;

use crate::bridge::TokioBridge;

/// Runs all MediaHub health checks concurrently and returns an aggregated `DoctorReport`.
pub async fn run_doctor_checks(
    storage: Arc<SqliteStorage>,
    youtube: Arc<RustyPipeService>,
    settings: AppSettings,
) -> DoctorReport {
    let dl_dir = settings.download_dir.clone();
    let bin_dir = managed_bin_dir();
    eprintln!(
        "[doctor] Running MediaHub System Doctor (download_dir={}, bin_dir={})...",
        dl_dir,
        bin_dir.display()
    );

    let (
        engine_status,
        ffmpeg_status,
        dl_check,
        bin_check,
        db_check,
        tokio_check,
        net_check,
    ) = tokio::join!(
        youtube.engine_status(),
        core_downloader::inspect_ffmpeg_status(),
        check_download_dir(&dl_dir),
        check_managed_bin_dir(&bin_dir),
        check_sqlite_health(storage),
        check_tokio_bridge(),
        check_network_reachability(),
    );

    let mut checks = Vec::with_capacity(9);

    // 1. yt-dlp
    checks.push(if let Some(ref path) = engine_status.ytdlp_path {
        let ver = engine_status.ytdlp_version.as_deref().unwrap_or("installed");
        DoctorCheckItem {
            id: "doc-ytdlp",
            title: "yt-dlp Fallback",
            status: DoctorSeverity::Pass,
            summary: format!("Ready ({ver})"),
            detail: Some(path.display().to_string()),
            fix_action: DoctorFixAction::None,
        }
    } else if settings.enable_ytdlp_fallback {
        DoctorCheckItem {
            id: "doc-ytdlp",
            title: "yt-dlp Fallback",
            status: DoctorSeverity::Warn,
            summary: "Missing (fallback enabled — will slow or fail 403 recovery)".into(),
            detail: None,
            fix_action: DoctorFixAction::InstallTool(ManagedToolId::YtDlp),
        }
    } else {
        DoctorCheckItem {
            id: "doc-ytdlp",
            title: "yt-dlp Fallback",
            status: DoctorSeverity::Warn,
            summary: "Not installed (fallback disabled in Settings)".into(),
            detail: None,
            fix_action: DoctorFixAction::InstallTool(ManagedToolId::YtDlp),
        }
    });

    // 2. FFmpeg
    checks.push(if let Some(ref path) = ffmpeg_status.path {
        let ver = ffmpeg_status.version.as_deref().unwrap_or("installed");
        DoctorCheckItem {
            id: "doc-ffmpeg",
            title: "FFmpeg Muxer",
            status: DoctorSeverity::Pass,
            summary: format!("Ready ({ver})"),
            detail: Some(path.display().to_string()),
            fix_action: DoctorFixAction::None,
        }
    } else {
        DoctorCheckItem {
            id: "doc-ffmpeg",
            title: "FFmpeg Muxer",
            status: if settings.auto_mux_ffmpeg {
                DoctorSeverity::Fail
            } else {
                DoctorSeverity::Warn
            },
            summary: "Missing (required for adaptive DASH muxing & MP3 conversion)".into(),
            detail: None,
            fix_action: DoctorFixAction::InstallTool(ManagedToolId::Ffmpeg),
        }
    });

    // 3. JS Runtime (Deno / Node / Bun)
    checks.push(if let Some((name, ref path)) = engine_status.js_runtime {
        let ver = engine_status
            .deno_version
            .as_deref()
            .filter(|_| name == "deno")
            .unwrap_or("detected");
        DoctorCheckItem {
            id: "doc-js-runtime",
            title: "JavaScript Runtime",
            status: DoctorSeverity::Pass,
            summary: format!("Using {name} ({ver})"),
            detail: Some(path.display().to_string()),
            fix_action: DoctorFixAction::None,
        }
    } else {
        DoctorCheckItem {
            id: "doc-js-runtime",
            title: "JavaScript Runtime",
            status: DoctorSeverity::Warn,
            summary: "Missing (yt-dlp YouTube n-challenges may throttle downloads)".into(),
            detail: None,
            fix_action: DoctorFixAction::InstallTool(ManagedToolId::Deno),
        }
    });

    // 4. BotGuard (optional)
    checks.push(if let Some(ref path) = engine_status.botguard_path {
        let ver = engine_status.botguard_version.as_deref().unwrap_or("detected");
        DoctorCheckItem {
            id: "doc-botguard",
            title: "rustypipe-botguard",
            status: DoctorSeverity::Pass,
            summary: format!("Active ({ver})"),
            detail: Some(path.display().to_string()),
            fix_action: DoctorFixAction::None,
        }
    } else {
        DoctorCheckItem {
            id: "doc-botguard",
            title: "rustypipe-botguard",
            status: DoctorSeverity::Warn,
            summary: "Not installed (optional PO-token solver for native RustyPipe)".into(),
            detail: None,
            fix_action: DoctorFixAction::InstallTool(ManagedToolId::BotGuard),
        }
    });

    checks.push(dl_check);
    checks.push(bin_check);
    checks.push(db_check);
    checks.push(tokio_check);
    checks.push(net_check);

    let report = DoctorReport::from_checks(checks);
    for c in &report.checks {
        let tag = match c.status {
            DoctorSeverity::Pass => "PASS",
            DoctorSeverity::Warn => "WARN",
            DoctorSeverity::Fail => "FAIL",
        };
        match &c.detail {
            Some(detail) => eprintln!("[doctor] [{tag}] {}: {} ({detail})", c.title, c.summary),
            None => eprintln!("[doctor] [{tag}] {}: {}", c.title, c.summary),
        }
    }
    eprintln!(
        "[doctor] Complete: {} passed, {} warning(s), {} failed",
        report.pass_count, report.warn_count, report.fail_count
    );
    report
}

async fn check_download_dir(dir: &str) -> DoctorCheckItem {
    let path = Path::new(dir).to_path_buf();
    tokio::task::spawn_blocking(move || {
        if !path.exists() {
            return DoctorCheckItem {
                id: "doc-dl-dir",
                title: "Download Folder",
                status: DoctorSeverity::Warn,
                summary: format!("Folder does not exist yet: {}", path.display()),
                detail: None,
                fix_action: DoctorFixAction::CreateDownloadDir,
            };
        }

        match probe_dir_writable(&path) {
            Ok(()) => DoctorCheckItem {
                id: "doc-dl-dir",
                title: "Download Folder",
                status: DoctorSeverity::Pass,
                summary: "Exists and writable".into(),
                detail: Some(path.display().to_string()),
                fix_action: DoctorFixAction::None,
            },
            Err(err) => DoctorCheckItem {
                id: "doc-dl-dir",
                title: "Download Folder",
                status: DoctorSeverity::Fail,
                summary: format!("Not writable: {err}"),
                detail: Some(path.display().to_string()),
                fix_action: DoctorFixAction::None,
            },
        }
    })
    .await
    .unwrap_or_else(|e| DoctorCheckItem {
        id: "doc-dl-dir",
        title: "Download Folder",
        status: DoctorSeverity::Fail,
        summary: format!("Check panicked: {e}"),
        detail: None,
        fix_action: DoctorFixAction::None,
    })
}

async fn check_managed_bin_dir(bin_dir: &Path) -> DoctorCheckItem {
    let path = bin_dir.to_path_buf();
    tokio::task::spawn_blocking(move || {
        if let Err(err) = std::fs::create_dir_all(&path) {
            return DoctorCheckItem {
                id: "doc-bin-dir",
                title: "Managed Bin Folder",
                status: DoctorSeverity::Fail,
                summary: format!("Cannot create bin folder: {err}"),
                detail: Some(path.display().to_string()),
                fix_action: DoctorFixAction::None,
            };
        }

        if let Err(err) = probe_dir_writable(&path) {
            return DoctorCheckItem {
                id: "doc-bin-dir",
                title: "Managed Bin Folder",
                status: DoctorSeverity::Fail,
                summary: format!("Bin folder not writable: {err}"),
                detail: Some(path.display().to_string()),
                fix_action: DoctorFixAction::None,
            };
        }

        let (stale_count, stale_bytes) = count_stale_part_files(&path);
        if stale_count > 0 {
            DoctorCheckItem {
                id: "doc-bin-dir",
                title: "Managed Bin Folder",
                status: DoctorSeverity::Warn,
                summary: format!(
                    "Writable, with {stale_count} partial temp file(s) ({})",
                    format_bytes(stale_bytes)
                ),
                detail: Some(path.display().to_string()),
                fix_action: DoctorFixAction::CleanStaleParts,
            }
        } else {
            DoctorCheckItem {
                id: "doc-bin-dir",
                title: "Managed Bin Folder",
                status: DoctorSeverity::Pass,
                summary: "Writable and clean".into(),
                detail: Some(path.display().to_string()),
                fix_action: DoctorFixAction::None,
            }
        }
    })
    .await
    .unwrap_or_else(|e| DoctorCheckItem {
        id: "doc-bin-dir",
        title: "Managed Bin Folder",
        status: DoctorSeverity::Fail,
        summary: format!("Check panicked: {e}"),
        detail: None,
        fix_action: DoctorFixAction::None,
    })
}

async fn check_sqlite_health(storage: Arc<SqliteStorage>) -> DoctorCheckItem {
    let started = Instant::now();
    match storage.load_settings().await {
        Ok(_) => {
            let ms = started.elapsed().as_millis();
            DoctorCheckItem {
                id: "doc-sqlite",
                title: "SQLite Database",
                status: DoctorSeverity::Pass,
                summary: format!("Healthy ({ms}ms query)"),
                detail: Some(storage.db_path()),
                fix_action: DoctorFixAction::None,
            }
        }
        Err(err) => DoctorCheckItem {
            id: "doc-sqlite",
            title: "SQLite Database",
            status: DoctorSeverity::Fail,
            summary: format!("Read failed: {err}"),
            detail: Some(storage.db_path()),
            fix_action: DoctorFixAction::None,
        },
    }
}

async fn check_tokio_bridge() -> DoctorCheckItem {
    let (elapsed_ms, thread_name) = TokioBridge::smoke_test_task().await;
    DoctorCheckItem {
        id: "doc-tokio",
        title: "Async Runtime Bridge",
        status: DoctorSeverity::Pass,
        summary: format!("Responsive ({elapsed_ms}ms on {thread_name})"),
        detail: None,
        fix_action: DoctorFixAction::None,
    }
}

async fn check_network_reachability() -> DoctorCheckItem {
    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(4))
        .user_agent("MediaHub-Doctor/0.4")
        .build()
    {
        Ok(c) => c,
        Err(err) => {
            return DoctorCheckItem {
                id: "doc-network",
                title: "Network Connectivity",
                status: DoctorSeverity::Fail,
                summary: format!("HTTP client error: {err}"),
                detail: None,
                fix_action: DoctorFixAction::None,
            };
        }
    };

    let (yt_res, gh_res) = tokio::join!(
        client.head("https://www.youtube.com/").send(),
        client.head("https://github.com/").send(),
    );

    let yt_ok = yt_res.map(|r| r.status().as_u16() < 500).unwrap_or(false);
    let gh_ok = gh_res.map(|r| r.status().as_u16() < 500).unwrap_or(false);

    match (yt_ok, gh_ok) {
        (true, true) => DoctorCheckItem {
            id: "doc-network",
            title: "Network Connectivity",
            status: DoctorSeverity::Pass,
            summary: "YouTube & GitHub reachable".into(),
            detail: None,
            fix_action: DoctorFixAction::None,
        },
        (true, false) => DoctorCheckItem {
            id: "doc-network",
            title: "Network Connectivity",
            status: DoctorSeverity::Warn,
            summary: "YouTube reachable; GitHub unreachable (library updates may fail)".into(),
            detail: None,
            fix_action: DoctorFixAction::None,
        },
        (false, true) => DoctorCheckItem {
            id: "doc-network",
            title: "Network Connectivity",
            status: DoctorSeverity::Warn,
            summary: "GitHub reachable; YouTube unreachable (check network/proxy)".into(),
            detail: None,
            fix_action: DoctorFixAction::None,
        },
        (false, false) => DoctorCheckItem {
            id: "doc-network",
            title: "Network Connectivity",
            status: DoctorSeverity::Fail,
            summary: "Offline or blocked (YouTube and GitHub unreachable)".into(),
            detail: None,
            fix_action: DoctorFixAction::None,
        },
    }
}

pub fn probe_dir_writable(dir: &Path) -> std::io::Result<()> {
    let probe = dir.join(".mediahub-doctor-write-probe");
    std::fs::write(&probe, b"ok")?;
    let _ = std::fs::remove_file(&probe);
    Ok(())
}

pub fn is_stale_part_filename(name: &str) -> bool {
    name.ends_with(".part")
        || name.ends_with(".part.url")
        || name == ".ffmpeg.archive.meta"
        || name.starts_with("ffmpeg-release") && name.ends_with(".zip")
}

pub fn count_stale_part_files(dir: &Path) -> (usize, u64) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return (0, 0);
    };
    let mut count = 0usize;
    let mut bytes = 0u64;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if is_stale_part_filename(&name_str) {
            if let Ok(meta) = entry.metadata() {
                if meta.is_file() {
                    count += 1;
                    bytes = bytes.saturating_add(meta.len());
                }
            }
        }
    }
    (count, bytes)
}

/// Removes leftover `.part` and archive metadata files from `managed_bin_dir()`.
pub fn clean_stale_part_files(dir: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut removed = 0usize;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if is_stale_part_filename(&name_str) && entry.path().is_file() {
            if std::fs::remove_file(entry.path()).is_ok() {
                removed += 1;
            }
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_part_detection_and_cleanup_works() {
        let dir = std::env::temp_dir().join(format!("mediahub-doc-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        std::fs::write(dir.join("yt-dlp.exe.part"), b"partial").unwrap();
        std::fs::write(dir.join("yt-dlp.exe.part.url"), b"https://example").unwrap();
        std::fs::write(dir.join("yt-dlp.exe"), b"keep-me").unwrap();

        let (count, bytes) = count_stale_part_files(&dir);
        assert_eq!(count, 2);
        assert!(bytes > 0);

        let removed = clean_stale_part_files(&dir);
        assert_eq!(removed, 2);
        assert!(dir.join("yt-dlp.exe").is_file());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
