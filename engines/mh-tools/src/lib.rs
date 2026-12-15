//! MediaHub tools engine: detects and installs the external tools
//! MediaHub relies on (`yt-dlp`, `ffmpeg`, and `deno`).
//!
//! Standalone by design: this crate must never depend on any other
//! workspace crate. Only apps may compose engines together.
//!
//! Detection (managed bin directory, PATH, user-local directories,
//! and version probing) lives in [`detect`]; downloading official
//! release builds into the managed bin directory lives in
//! [`install`].

pub mod detect;
pub mod install;

use std::path::{Path, PathBuf};

use async_channel::Sender;
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Errors from detecting or installing an external tool.
#[derive(Debug, Error)]
pub enum ToolError {
    #[error("network error while fetching tool: {0}")]
    Http(#[from] reqwest::Error),
    #[error("file error while handling tool: {0}")]
    Io(#[from] std::io::Error),
    #[error("tool archive error: {0}")]
    Archive(String),
    #[error("unsupported platform: {0}")]
    UnsupportedPlatform(&'static str),
}

/// One external tool MediaHub can detect and manage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ToolKind {
    YtDlp,
    Ffmpeg,
    Deno,
}

impl ToolKind {
    /// Name shown to the user.
    pub fn display_name(self) -> &'static str {
        match self {
            ToolKind::YtDlp => "yt-dlp",
            ToolKind::Ffmpeg => "FFmpeg",
            ToolKind::Deno => "Deno",
        }
    }

    /// Executable file name on this platform (`.exe` on Windows).
    pub fn executable_name(self) -> &'static str {
        match (self, cfg!(windows)) {
            (ToolKind::YtDlp, true) => "yt-dlp.exe",
            (ToolKind::YtDlp, false) => "yt-dlp",
            (ToolKind::Ffmpeg, true) => "ffmpeg.exe",
            (ToolKind::Ffmpeg, false) => "ffmpeg",
            (ToolKind::Deno, true) => "deno.exe",
            (ToolKind::Deno, false) => "deno",
        }
    }

    /// One plain sentence explaining the tool to a normal user.
    pub fn purpose(self) -> &'static str {
        match self {
            ToolKind::YtDlp => {
                "Fetches video and audio information and downloads media from supported sites."
            }
            ToolKind::Ffmpeg => "Merges, converts, and fixes audio and video files.",
            ToolKind::Deno => "Runs small web scripts some sites need before media can be fetched.",
        }
    }
}

/// Health of one tool, distinguishing a slow start from a
/// genuinely missing or broken binary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ToolStatus {
    Ready,
    #[default]
    Missing,
    Broken,
    TimedOut,
}

/// What is known about one tool on this machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolInfo {
    pub kind: ToolKind,
    pub path: Option<PathBuf>,
    pub version: Option<String>,
    /// True when the copy in use is the one MediaHub manages in its
    /// own bin directory, rather than one the user already had.
    pub is_managed: bool,
    #[serde(default)]
    pub status: ToolStatus,
}

impl ToolInfo {
    /// Ready to use: an executable was found AND it answered a
    /// version probe. A broken shim on PATH (found, but failing
    /// to run) is not ready; setup should install a managed copy.
    pub fn is_ready(&self) -> bool {
        self.path.is_some() && self.version.is_some()
    }
}

/// The state of the whole toolchain at one moment.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolchainSnapshot {
    pub ytdlp: Option<ToolInfo>,
    pub ffmpeg: Option<ToolInfo>,
    pub deno: Option<ToolInfo>,
}

impl ToolchainSnapshot {
    pub fn ytdlp_path(&self) -> Option<&Path> {
        self.ytdlp
            .as_ref()
            .filter(|info| info.is_ready())
            .and_then(|info| info.path.as_deref())
    }

    pub fn ffmpeg_path(&self) -> Option<&Path> {
        self.ffmpeg
            .as_ref()
            .filter(|info| info.is_ready())
            .and_then(|info| info.path.as_deref())
    }

    pub fn deno_path(&self) -> Option<&Path> {
        self.deno
            .as_ref()
            .filter(|info| info.is_ready())
            .and_then(|info| info.path.as_deref())
    }

    /// The essential tools are present. Deno is optional, so it does
    /// not block readiness.
    pub fn all_ready(&self) -> bool {
        let ready = |info: &Option<ToolInfo>| info.as_ref().is_some_and(ToolInfo::is_ready);
        ready(&self.ytdlp) && ready(&self.ffmpeg)
    }
}

/// One progress update while a tool is being installed or updated.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InstallProgress {
    pub tool: ToolKind,
    /// Completion fraction from `0.0` to `1.0`.
    pub fraction: f32,
    pub message: String,
    pub done: bool,
}

/// Outcome of [`ToolManager::ensure_tool`].
#[derive(Debug, Clone, PartialEq)]
pub enum EnsureOutcome {
    /// Already present and current; nothing was downloaded.
    AlreadyReady(ToolInfo),
    /// Was missing everywhere; installed into the managed bin.
    Installed(ToolInfo),
    /// Was present but outdated; patched/updated in place.
    Updated(ToolInfo),
    /// A download is needed but this tool is not critical
    /// (FFmpeg/Deno) and approval was not given; nothing was
    /// downloaded. yt-dlp is the critical tool and updates
    /// without asking because extractors break constantly.
    NeedsApproval(ToolInfo),
}

impl EnsureOutcome {
    pub fn info(&self) -> &ToolInfo {
        match self {
            Self::AlreadyReady(info)
            | Self::Installed(info)
            | Self::Updated(info)
            | Self::NeedsApproval(info) => info,
        }
    }
}

/// Owns the managed bin directory and answers toolchain questions.
#[derive(Debug, Clone)]
pub struct ToolManager {
    bin_dir: PathBuf,
}

impl ToolManager {
    /// Manager using the platform default bin directory.
    pub fn new_default() -> Self {
        Self::with_bin_dir(default_bin_dir())
    }

    pub fn with_bin_dir(bin_dir: PathBuf) -> Self {
        Self { bin_dir }
    }

    pub fn bin_dir(&self) -> &Path {
        &self.bin_dir
    }

    /// Locate a tool: managed bin directory first, then system
    /// `PATH`, then common user-local directories.
    pub fn find(&self, kind: ToolKind) -> Option<PathBuf> {
        detect::find_binary(&self.bin_dir, kind)
    }

    /// Probe all three tools concurrently.
    pub async fn inspect_all(&self) -> ToolchainSnapshot {
        let (ytdlp, ffmpeg, deno) = tokio::join!(
            detect::inspect_tool(&self.bin_dir, ToolKind::YtDlp),
            detect::inspect_tool(&self.bin_dir, ToolKind::Ffmpeg),
            detect::inspect_tool(&self.bin_dir, ToolKind::Deno),
        );
        ToolchainSnapshot {
            ytdlp: Some(ytdlp),
            ffmpeg: Some(ffmpeg),
            deno: Some(deno),
        }
    }

    /// Install or update a tool in the managed bin directory,
    /// reporting progress when a channel is provided, then inspect
    /// the result so the caller gets its path and version.
    pub async fn install_or_update(
        &self,
        kind: ToolKind,
        progress: Option<Sender<InstallProgress>>,
    ) -> Result<ToolInfo, ToolError> {
        install::install_tool(&self.bin_dir, kind, progress).await?;
        Ok(detect::inspect_tool(&self.bin_dir, kind).await)
    }

    /// Latest available version when the installed copy is
    /// outdated, without downloading anything.
    pub async fn check_update(&self, kind: ToolKind) -> Option<String> {
        let current = detect::inspect_tool(&self.bin_dir, kind).await;
        if !current.is_ready() {
            return None;
        }
        let latest = latest_version(kind).await?;
        let installed = current.version.unwrap_or_default();
        version_is_older(&installed, &latest).then_some(latest)
    }

    /// Make sure a tool is present and current, downloading only
    /// when genuinely needed:
    /// 1. Inspect first — managed bin, then PATH, then common
    ///    user-local directories (fallback search).
    /// 2. If ready, compare against the latest upstream release
    ///    where that is knowable (yt-dlp, Deno). Current or
    ///    unknowable (offline, FFmpeg rolling builds) means no
    ///    download at all.
    /// 3. If outdated, patch in place when the managed copy
    ///    supports self-update (yt-dlp `-U`, `deno upgrade`),
    ///    otherwise install the managed copy.
    /// 4. Only a tool missing everywhere is downloaded fresh.
    pub async fn ensure_tool(
        &self,
        kind: ToolKind,
        progress: Option<Sender<InstallProgress>>,
        approved: bool,
    ) -> Result<EnsureOutcome, ToolError> {
        let emit = |fraction: f32, message: &str, done: bool| {
            if let Some(tx) = &progress {
                let _ = tx.try_send(InstallProgress {
                    tool: kind,
                    fraction,
                    message: message.to_string(),
                    done,
                });
            }
        };
        emit(0.08, "Inspecting installed tool...", false);
        let current = detect::inspect_tool(&self.bin_dir, kind).await;
        // yt-dlp is critical (site extractors break weekly) and
        // updates freely; FFmpeg and Deno change slowly, so any
        // download for them needs explicit approval first.
        let may_download = approved;
        if !current.is_ready() {
            if !may_download {
                emit(1.0, "Confirmation required", true);
                return Ok(EnsureOutcome::NeedsApproval(current));
            }
            let info = self.install_or_update(kind, progress).await?;
            return Ok(EnsureOutcome::Installed(info));
        }
        emit(0.25, "Checking latest release...", false);
        let Some(latest) = latest_version(kind).await else {
            emit(1.0, "Up to date", true);
            return Ok(EnsureOutcome::AlreadyReady(current));
        };
        let installed = current.version.clone().unwrap_or_default();
        if !version_is_older(&installed, &latest) {
            emit(1.0, "Already up to date", true);
            return Ok(EnsureOutcome::AlreadyReady(current));
        }
        if !may_download {
            emit(1.0, "Confirmation required", true);
            return Ok(EnsureOutcome::NeedsApproval(current));
        }
        // Outdated: patch the managed copy in place when possible.
        if current.is_managed
            && let Some(path) = &current.path
        {
            emit(0.55, "Updating in place...", false);
            if self_update(kind, path).await {
                let info = detect::inspect_tool(&self.bin_dir, kind).await;
                if info.is_ready() {
                    emit(1.0, "Updated", true);
                    return Ok(EnsureOutcome::Updated(info));
                }
            }
        }
        let info = self.install_or_update(kind, progress).await?;
        Ok(EnsureOutcome::Updated(info))
    }
}

/// Latest upstream version for tools with a knowable release
/// stream. FFmpeg builds are rolling and version strings vary by
/// builder, so a ready FFmpeg is treated as current. Any network
/// failure returns None, which callers treat as "do not download".
async fn latest_version(kind: ToolKind) -> Option<String> {
    let repo = match kind {
        ToolKind::YtDlp => "yt-dlp/yt-dlp",
        ToolKind::Deno => "denoland/deno",
        ToolKind::Ffmpeg => return None,
    };
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(8))
        .user_agent("MediaHub/3.0 (ToolManager)")
        .build()
        .ok()?;
    let body = client
        .get(format!(
            "https://api.github.com/repos/{repo}/releases/latest"
        ))
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?
        .text()
        .await
        .ok()?;
    // Minimal tag extraction; a full JSON dependency is not
    // warranted for one field.
    let marker = "\"tag_name\": \"";
    let start = body.find(marker)? + marker.len();
    let tag = body[start..].split('"').next()?;
    Some(tag.trim_start_matches('v').to_string())
}

/// Numeric dotted-version comparison; non-numeric suffixes are
/// ignored per component.
fn version_is_older(installed: &str, latest: &str) -> bool {
    let parse = |value: &str| -> Vec<u64> {
        value
            .split('.')
            .map(|part| {
                part.chars()
                    .take_while(|ch| ch.is_ascii_digit())
                    .collect::<String>()
                    .parse()
                    .unwrap_or(0)
            })
            .collect()
    };
    parse(installed) < parse(latest)
}

/// Patch a managed copy in place via its own updater. Returns
/// true only when the updater ran successfully.
async fn self_update(kind: ToolKind, path: &std::path::Path) -> bool {
    let arg = match kind {
        ToolKind::YtDlp => "-U",
        ToolKind::Deno => "upgrade",
        ToolKind::Ffmpeg => return false,
    };
    let mut cmd = tokio::process::Command::new(path);
    cmd.arg(arg);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(0x0800_0000);
    matches!(
        tokio::time::timeout(std::time::Duration::from_secs(120), cmd.output()).await,
        Ok(Ok(output)) if output.status.success()
    )
}

/// Default directory for tools MediaHub manages itself, inside the
/// platform local data directory for the app.
pub fn default_bin_dir() -> PathBuf {
    ProjectDirs::from("com", "MediaHub", "MediaHubV3")
        .map(|dirs| dirs.data_local_dir().join("bin"))
        .unwrap_or_else(|| PathBuf::from("bin"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(kind: ToolKind, ready: bool) -> Option<ToolInfo> {
        Some(ToolInfo {
            kind,
            path: ready.then(|| PathBuf::from(kind.executable_name())),
            version: ready.then(|| "1.0.0".to_string()),
            is_managed: ready,
            status: if ready {
                ToolStatus::Ready
            } else {
                ToolStatus::Missing
            },
        })
    }

    #[test]
    fn tool_names_and_purposes() {
        assert_eq!(ToolKind::YtDlp.display_name(), "yt-dlp");
        assert_eq!(ToolKind::Ffmpeg.display_name(), "FFmpeg");
        assert_eq!(ToolKind::Deno.display_name(), "Deno");
        for kind in [ToolKind::YtDlp, ToolKind::Ffmpeg, ToolKind::Deno] {
            assert!(!kind.purpose().is_empty());
            if cfg!(windows) {
                assert!(kind.executable_name().ends_with(".exe"));
            } else {
                assert!(!kind.executable_name().contains('.'));
            }
        }
    }

    #[test]
    fn snapshot_readiness_ignores_deno() {
        let snapshot = ToolchainSnapshot {
            ytdlp: info(ToolKind::YtDlp, true),
            ffmpeg: info(ToolKind::Ffmpeg, true),
            deno: info(ToolKind::Deno, false),
        };
        assert!(snapshot.all_ready());
        assert!(snapshot.ytdlp_path().is_some());
        assert!(snapshot.ffmpeg_path().is_some());
        assert!(snapshot.deno_path().is_none());

        let missing_ffmpeg = ToolchainSnapshot {
            ffmpeg: info(ToolKind::Ffmpeg, false),
            ..snapshot
        };
        assert!(!missing_ffmpeg.all_ready());
        assert!(!ToolchainSnapshot::default().all_ready());
    }

    #[test]
    fn default_bin_dir_ends_with_bin() {
        assert!(default_bin_dir().ends_with("bin"));
    }

    #[tokio::test]
    async fn find_and_inspect_managed_tool() {
        let dir = std::env::temp_dir().join(format!("mh-tools-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join(ToolKind::YtDlp.executable_name());
        std::fs::write(&exe, b"fake").unwrap();

        let manager = ToolManager::with_bin_dir(dir.clone());
        assert_eq!(manager.bin_dir(), dir.as_path());
        // Managed copy wins regardless of what the machine has on PATH.
        assert_eq!(manager.find(ToolKind::YtDlp), Some(exe));

        let snapshot = manager.inspect_all().await;
        // The fake binary cannot answer a version probe, so its
        // path must not leak downstream as ready.
        assert!(snapshot.ytdlp_path().is_none());
        // The managed copy is the one in use, whatever else the
        // machine happens to have on PATH.
        assert!(snapshot.ytdlp.as_ref().is_some_and(|info| info.is_managed));

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn finds_managed_binary_first() {
        let dir =
            std::env::temp_dir().join(format!("mh-tools-managed-first-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join(ToolKind::YtDlp.executable_name());
        std::fs::write(&exe, b"fake").unwrap();

        let manager = ToolManager::with_bin_dir(dir.clone());
        assert_eq!(manager.find(ToolKind::YtDlp), Some(exe.clone()));

        let info = detect::inspect_tool(&dir, ToolKind::YtDlp).await;
        assert_eq!(info.path, Some(exe));
        assert!(info.is_managed);
        // Found but not runnable (fake bytes, no version answer):
        // not ready, so setup would install a working copy.
        assert!(!info.is_ready());

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn version_comparison_is_numeric() {
        assert!(version_is_older("2026.12.12", "2027.01.01"));
        assert!(!version_is_older("2026.12.12", "2026.12.12"));
        assert!(!version_is_older("2.9.9", "2.9.8"));
        assert!(version_is_older("2.9.9", "2.10.0"));
    }

    #[test]
    fn path_helpers_filter_non_ready_tools() {
        let mut snapshot = ToolchainSnapshot {
            ytdlp: info(ToolKind::YtDlp, true),
            ffmpeg: info(ToolKind::Ffmpeg, false),
            deno: info(ToolKind::Deno, true),
        };
        assert!(snapshot.ytdlp_path().is_some());
        assert!(snapshot.ffmpeg_path().is_none());
        // Timed out: present on disk but never leaked downstream.
        if let Some(deno) = &mut snapshot.deno {
            deno.version = None;
            deno.status = ToolStatus::TimedOut;
        }
        assert!(snapshot.deno_path().is_none());
        assert_ne!(ToolStatus::TimedOut, ToolStatus::Missing);
        assert_ne!(ToolStatus::TimedOut, ToolStatus::Broken);
    }

    #[test]
    fn toolchain_snapshot_all_ready_logic() {
        let ready = ToolchainSnapshot {
            ytdlp: info(ToolKind::YtDlp, true),
            ffmpeg: info(ToolKind::Ffmpeg, true),
            deno: None,
        };
        // Deno is optional: yt-dlp + ffmpeg are enough.
        assert!(ready.all_ready());

        let no_ytdlp = ToolchainSnapshot {
            ytdlp: info(ToolKind::YtDlp, false),
            ..ready.clone()
        };
        assert!(!no_ytdlp.all_ready());

        let no_ffmpeg = ToolchainSnapshot {
            ffmpeg: None,
            ..ready
        };
        assert!(!no_ffmpeg.all_ready());
    }
}
