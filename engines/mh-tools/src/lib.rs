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
use std::sync::Arc;

use async_channel::Sender;
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio::sync::{Mutex, MutexGuard};

use crate::install::{EXTRACT_PROGRESS_END, ProgressReporter};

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

    /// Companion executable file names managed alongside the primary
    /// binary inside `bin_dir` (e.g. `ffprobe` for `FFmpeg`).
    fn managed_companion_names(self) -> &'static [&'static str] {
        match (self, cfg!(windows)) {
            (ToolKind::Ffmpeg, true) => &["ffprobe.exe"],
            (ToolKind::Ffmpeg, false) => &["ffprobe"],
            _ => &[],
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
    /// A download or update is needed, and explicit approval was not
    /// given; nothing was downloaded. All tools — including yt-dlp,
    /// FFmpeg, and Deno — require approval before downloading.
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

/// Per-tool async mutexes shared across cloned [`ToolManager`]
/// handles so concurrent installs of the same tool serialize while
/// different tools can still install in parallel.
#[derive(Debug, Default)]
struct InstallLocks {
    ytdlp: Mutex<()>,
    ffmpeg: Mutex<()>,
    deno: Mutex<()>,
}

impl InstallLocks {
    async fn lock_for(&self, kind: ToolKind) -> MutexGuard<'_, ()> {
        match kind {
            ToolKind::YtDlp => self.ytdlp.lock().await,
            ToolKind::Ffmpeg => self.ffmpeg.lock().await,
            ToolKind::Deno => self.deno.lock().await,
        }
    }
}

/// Owns the managed bin directory and answers toolchain questions.
#[derive(Debug, Clone)]
pub struct ToolManager {
    bin_dir: PathBuf,
    install_locks: Arc<InstallLocks>,
}

impl ToolManager {
    /// Manager using the platform default bin directory.
    pub fn new_default() -> Self {
        Self::with_bin_dir(default_bin_dir())
    }

    pub fn with_bin_dir(bin_dir: PathBuf) -> Self {
        Self {
            bin_dir,
            install_locks: Arc::new(InstallLocks::default()),
        }
    }

    pub fn bin_dir(&self) -> &Path {
        &self.bin_dir
    }

    /// Locate a tool: managed bin directory first, then system
    /// `PATH`, then common user-local directories (and standard
    /// Homebrew/local paths on macOS).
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
    /// reporting monotonic progress when a channel is provided, then
    /// inspect the result so the caller gets its path and version.
    /// Concurrent installs of the same tool serialize automatically.
    pub async fn install_or_update(
        &self,
        kind: ToolKind,
        progress: Option<Sender<InstallProgress>>,
    ) -> Result<ToolInfo, ToolError> {
        let _guard = self.install_locks.lock_for(kind).await;
        let reporter = ProgressReporter::new(kind, progress);
        self.install_or_update_unlocked(kind, &reporter).await
    }

    async fn install_or_update_unlocked(
        &self,
        kind: ToolKind,
        reporter: &ProgressReporter,
    ) -> Result<ToolInfo, ToolError> {
        install::install_tool_with_reporter(&self.bin_dir, kind, reporter, false).await?;
        reporter.emit(
            EXTRACT_PROGRESS_END,
            format!("Verifying {}...", kind.display_name()),
            false,
        );
        let info = detect::inspect_tool(&self.bin_dir, kind).await;
        reporter
            .finish(format!("{} is ready", kind.display_name()))
            .await;
        Ok(info)
    }

    /// Remove the MediaHub-managed copy of `kind` (and any managed
    /// companion binaries such as `ffprobe` for `FFmpeg`) from
    /// `bin_dir`. Never touches system `PATH` binaries. Returns
    /// `Ok(true)` if at least one managed file was removed, or
    /// `Ok(false)` if no managed copy existed in `bin_dir`.
    pub async fn remove_managed(&self, kind: ToolKind) -> Result<bool, ToolError> {
        let _guard = self.install_locks.lock_for(kind).await;
        let mut removed_any = false;

        for name in std::iter::once(kind.executable_name())
            .chain(kind.managed_companion_names().iter().copied())
        {
            let path = self.bin_dir.join(name);
            match tokio::fs::remove_file(&path).await {
                Ok(()) => removed_any = true,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(ToolError::Io(error)),
            }
        }

        Ok(removed_any)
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
    /// when genuinely needed and explicitly approved:
    /// 1. Inspect first — managed bin, then PATH, then common
    ///    user-local directories (fallback search).
    /// 2. If ready, compare against the latest upstream release
    ///    where that is knowable (yt-dlp, Deno). Current or
    ///    unknowable (offline, FFmpeg rolling builds) means no
    ///    download at all.
    /// 3. If outdated and approved, patch in place when the managed
    ///    copy supports self-update (yt-dlp `-U`, `deno upgrade`),
    ///    otherwise install the managed copy.
    /// 4. Only a tool missing everywhere is downloaded fresh.
    pub async fn ensure_tool(
        &self,
        kind: ToolKind,
        progress: Option<Sender<InstallProgress>>,
        approved: bool,
    ) -> Result<EnsureOutcome, ToolError> {
        let _guard = self.install_locks.lock_for(kind).await;
        let reporter = ProgressReporter::new(kind, progress);

        reporter.emit(0.02, "Inspecting installed tool...", false);
        let current = detect::inspect_tool(&self.bin_dir, kind).await;
        // All tools — including yt-dlp, FFmpeg, and Deno — require
        // explicit approval before downloading or updating.
        let may_download = approved;
        if !current.is_ready() {
            if !may_download {
                reporter.finish("Confirmation required").await;
                return Ok(EnsureOutcome::NeedsApproval(current));
            }
            let info = self.install_or_update_unlocked(kind, &reporter).await?;
            return Ok(EnsureOutcome::Installed(info));
        }
        reporter.emit(0.05, "Checking latest release...", false);
        let Some(latest) = latest_version(kind).await else {
            reporter.finish("Up to date").await;
            return Ok(EnsureOutcome::AlreadyReady(current));
        };
        let installed = current.version.clone().unwrap_or_default();
        if !version_is_older(&installed, &latest) {
            reporter.finish("Already up to date").await;
            return Ok(EnsureOutcome::AlreadyReady(current));
        }
        if !may_download {
            reporter.finish("Confirmation required").await;
            return Ok(EnsureOutcome::NeedsApproval(current));
        }
        // Outdated: patch the managed copy in place when possible.
        if current.is_managed
            && let Some(path) = &current.path
        {
            reporter.emit(0.55, "Updating in place...", false);
            if self_update(kind, path).await {
                reporter.emit(
                    EXTRACT_PROGRESS_END,
                    format!("Verifying {}...", kind.display_name()),
                    false,
                );
                let info = detect::inspect_tool(&self.bin_dir, kind).await;
                if info.is_ready() {
                    reporter.finish("Updated").await;
                    return Ok(EnsureOutcome::Updated(info));
                }
            }
        }
        let info = self.install_or_update_unlocked(kind, &reporter).await?;
        Ok(EnsureOutcome::Updated(info))
    }
}

/// Latest upstream version for tools with a knowable release stream,
/// resolved via a `HEAD` request to `github.com/{repo}/releases/latest`
/// with redirects disabled so we avoid the GitHub REST API and its
/// unauthenticated rate limit. FFmpeg builds are rolling and version
/// strings vary by builder, so a ready FFmpeg is treated as current.
/// Any network failure returns `None`, which callers treat as "do not
/// download".
async fn latest_version(kind: ToolKind) -> Option<String> {
    let repo = match kind {
        ToolKind::YtDlp => "yt-dlp/yt-dlp",
        ToolKind::Deno => "denoland/deno",
        ToolKind::Ffmpeg => return None,
    };
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(8))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("MediaHub/3.0 (ToolManager)")
        .build()
        .ok()?;
    let response = client
        .head(format!("https://github.com/{repo}/releases/latest"))
        .send()
        .await
        .ok()?;
    let location = response
        .headers()
        .get(reqwest::header::LOCATION)?
        .to_str()
        .ok()?;
    parse_release_tag_from_location(location)
}

/// Extract a release version tag from a GitHub `/releases/tag/<tag>`
/// redirect `Location` header, stripping a leading `v`.
fn parse_release_tag_from_location(location: &str) -> Option<String> {
    let without_query = location.split(['?', '#']).next()?.trim_end_matches('/');
    let marker = "/releases/tag/";
    let start = without_query.find(marker)? + marker.len();
    let tag = &without_query[start..];
    if tag.is_empty() || tag.contains('/') {
        return None;
    }
    let normalized = tag.trim_start_matches('v');
    (!normalized.is_empty()).then(|| normalized.to_string())
}

/// Numeric dotted-version comparison; non-numeric suffixes are
/// ignored per component, shorter vectors are padded with trailing
/// zeros, and values whose first component has no leading digits
/// return `false` so unparseable strings never trigger update loops.
fn version_is_older(installed: &str, latest: &str) -> bool {
    let parse = |value: &str| -> Option<Vec<u64>> {
        let mut parts = value.split('.');
        let first = parts.next()?;
        let first_digits: String = first.chars().take_while(|ch| ch.is_ascii_digit()).collect();
        if first_digits.is_empty() {
            return None;
        }
        let mut nums = vec![first_digits.parse::<u64>().ok()?];
        for part in parts {
            let digits: String = part.chars().take_while(|ch| ch.is_ascii_digit()).collect();
            nums.push(digits.parse::<u64>().unwrap_or(0));
        }
        Some(nums)
    };
    let (Some(mut installed_nums), Some(mut latest_nums)) = (parse(installed), parse(latest)) else {
        return false;
    };
    let len = installed_nums.len().max(latest_nums.len());
    installed_nums.resize(len, 0);
    latest_nums.resize(len, 0);
    installed_nums < latest_nums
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
    cmd.kill_on_drop(true);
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

    fn write_fake_exe(path: &Path) {
        std::fs::write(path, b"fake").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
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
        write_fake_exe(&exe);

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
        write_fake_exe(&exe);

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

    #[tokio::test]
    async fn remove_managed_deletes_only_managed_binaries_and_ffprobe() {
        let root = std::env::temp_dir().join(format!("mh-tools-remove-{}", std::process::id()));
        let bin_dir = root.join("bin");
        let system_dir = root.join("system");
        std::fs::create_dir_all(&bin_dir).unwrap();
        std::fs::create_dir_all(&system_dir).unwrap();

        let managed_ffmpeg = bin_dir.join(ToolKind::Ffmpeg.executable_name());
        let managed_ffprobe = bin_dir.join(if cfg!(windows) {
            "ffprobe.exe"
        } else {
            "ffprobe"
        });
        let system_ffmpeg = system_dir.join(ToolKind::Ffmpeg.executable_name());

        write_fake_exe(&managed_ffmpeg);
        write_fake_exe(&managed_ffprobe);
        write_fake_exe(&system_ffmpeg);

        let manager = ToolManager::with_bin_dir(bin_dir.clone());

        // First removal deletes managed ffmpeg + ffprobe and returns true.
        assert!(manager.remove_managed(ToolKind::Ffmpeg).await.unwrap());
        assert!(!managed_ffmpeg.exists());
        assert!(!managed_ffprobe.exists());
        // System binary outside bin_dir is never touched.
        assert!(system_ffmpeg.exists());

        // Second removal finds nothing in bin_dir and returns false.
        assert!(!manager.remove_managed(ToolKind::Ffmpeg).await.unwrap());
        assert!(!manager.remove_managed(ToolKind::YtDlp).await.unwrap());

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn version_comparison_is_numeric_padded_and_safe() {
        assert!(version_is_older("2026.12.12", "2027.01.01"));
        assert!(!version_is_older("2026.12.12", "2026.12.12"));
        assert!(!version_is_older("2.9.9", "2.9.8"));
        assert!(version_is_older("2.9.9", "2.10.0"));
        // Trailing-zero padding avoids false positives on equal versions.
        assert!(!version_is_older("2.1", "2.1.0"));
        assert!(!version_is_older("2.1.0", "2.1"));
        assert!(version_is_older("2.1", "2.1.1"));
        // Non-digit first component returns false instead of parsing as 0.
        assert!(!version_is_older("deno", "2.1.4"));
        assert!(!version_is_older("v2.1.4", "2.2.0"));
        assert!(!version_is_older("", "1.0.0"));
        assert!(!version_is_older("2.1.0", "invalid"));
    }

    #[test]
    fn parse_release_tag_from_github_location() {
        assert_eq!(
            parse_release_tag_from_location(
                "https://github.com/yt-dlp/yt-dlp/releases/tag/2026.12.12"
            )
            .as_deref(),
            Some("2026.12.12")
        );
        assert_eq!(
            parse_release_tag_from_location(
                "https://github.com/denoland/deno/releases/tag/v2.1.4"
            )
            .as_deref(),
            Some("2.1.4")
        );
        assert_eq!(
            parse_release_tag_from_location("/denoland/deno/releases/tag/v2.9.8/?foo=bar")
                .as_deref(),
            Some("2.9.8")
        );
        // Redirects without `/releases/tag/<tag>` must return None.
        assert_eq!(
            parse_release_tag_from_location("https://github.com/yt-dlp/yt-dlp/releases"),
            None
        );
        assert_eq!(
            parse_release_tag_from_location("https://github.com/yt-dlp/yt-dlp/releases/tag/"),
            None
        );
    }

    #[tokio::test]
    async fn per_tool_install_lock_serializes_same_tool_and_allows_parallel_others() {
        let manager = ToolManager::with_bin_dir(std::env::temp_dir());
        let cloned = manager.clone();

        // Hold the FFmpeg lock on the original manager.
        let guard = manager.install_locks.lock_for(ToolKind::Ffmpeg).await;

        // A cloned manager must NOT be able to acquire FFmpeg immediately.
        assert!(cloned.install_locks.ffmpeg.try_lock().is_err());
        // Different tools remain unlocked and can proceed in parallel.
        assert!(cloned.install_locks.ytdlp.try_lock().is_ok());
        assert!(cloned.install_locks.deno.try_lock().is_ok());

        drop(guard);
        // Once released, FFmpeg can be acquired again.
        assert!(cloned.install_locks.ffmpeg.try_lock().is_ok());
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
