//! Managed helper binary discovery, auto-install, and self-update for
//! `yt-dlp`, `deno`, and `rustypipe-botguard` with live progress reporting.
//!
//! All managed binaries are stored inside `<app_data_dir>/bin/` (via `core_types::managed_bin_dir()`).
//! Every child process spawned on Windows sets `CREATE_NO_WINDOW` (`0x08000000`) so no console flashes appear.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use async_channel::Sender;
pub use core_types::managed_bin_dir;
use core_types::{ManagedToolId, ToolProgressEvent, ToolUpdateStage};
use futures_util::StreamExt;
use serde::Deserialize;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

/// Process-wide per-tool single-flight locks preventing concurrent downloads/updates of the same binary.
static YTDLP_INSTALL_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
static DENO_INSTALL_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
static BOTGUARD_INSTALL_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();

fn ytdlp_install_lock() -> &'static tokio::sync::Mutex<()> {
    YTDLP_INSTALL_LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

fn deno_install_lock() -> &'static tokio::sync::Mutex<()> {
    DENO_INSTALL_LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

fn botguard_install_lock() -> &'static tokio::sync::Mutex<()> {
    BOTGUARD_INSTALL_LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

/// Win32 process creation flag that suppresses console windows for background CLI helpers.
#[allow(dead_code)]
pub const CREATE_NO_WINDOW: u32 = 0x08000000;

/// Current discovery & version status of managed extraction helper binaries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineStatus {
    pub ytdlp_path: Option<PathBuf>,
    pub ytdlp_version: Option<String>,
    pub ytdlp_is_managed: bool,
    pub deno_path: Option<PathBuf>,
    pub deno_version: Option<String>,
    pub deno_is_managed: bool,
    pub botguard_path: Option<PathBuf>,
    pub botguard_version: Option<String>,
    pub botguard_is_managed: bool,
    pub js_runtime: Option<(&'static str, PathBuf)>,
    pub managed_bin_dir: PathBuf,
}

impl Default for EngineStatus {
    fn default() -> Self {
        let bin_dir = managed_bin_dir();
        let ytdlp_is_managed = bin_dir.join(ytdlp_binary_name()).is_file();
        let deno_is_managed = bin_dir.join(deno_binary_name()).is_file();
        let botguard_is_managed = bin_dir.join(botguard_binary_name()).is_file();
        let js_runtime = detect_js_runtime();
        let deno_path = if deno_is_managed {
            Some(bin_dir.join(deno_binary_name()))
        } else {
            find_executable_on_path("deno")
        };

        Self {
            ytdlp_path: resolve_ytdlp_path(),
            ytdlp_version: None,
            ytdlp_is_managed,
            deno_path,
            deno_version: None,
            deno_is_managed,
            botguard_path: detect_botguard_path(),
            botguard_version: None,
            botguard_is_managed,
            js_runtime,
            managed_bin_dir: bin_dir,
        }
    }
}

/// Applies `CREATE_NO_WINDOW` (`0x08000000`) on Windows so helper CLI processes never pop up a terminal.
pub fn configure_hidden_command(cmd: &mut Command) {
    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

/// Platform-specific binary filename for managed `yt-dlp`.
pub fn ytdlp_binary_name() -> &'static str {
    if cfg!(windows) {
        "yt-dlp.exe"
    } else {
        "yt-dlp"
    }
}

/// Platform-specific binary filename for managed `deno`.
pub fn deno_binary_name() -> &'static str {
    if cfg!(windows) {
        "deno.exe"
    } else {
        "deno"
    }
}

/// Platform-specific binary filename for managed `rustypipe-botguard`.
pub fn botguard_binary_name() -> &'static str {
    if cfg!(windows) {
        "rustypipe-botguard.exe"
    } else {
        "rustypipe-botguard"
    }
}

/// Official GitHub release URL for the standalone `yt-dlp` binary on the current OS.
pub fn ytdlp_release_url() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe"
    }
    #[cfg(target_os = "macos")]
    {
        "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_macos"
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_linux"
    }
}

/// Official Deno release archive URL for a given tag (e.g. `v2.3.1`).
pub fn deno_release_url(tag: &str) -> Result<String> {
    let normalized = if tag.starts_with('v') {
        tag.to_string()
    } else {
        format!("v{tag}")
    };

    let asset = if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        "deno-x86_64-pc-windows-msvc.zip"
    } else if cfg!(all(target_os = "windows", target_arch = "aarch64")) {
        "deno-aarch64-pc-windows-msvc.zip"
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        "deno-x86_64-apple-darwin.zip"
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        "deno-aarch64-apple-darwin.zip"
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        "deno-x86_64-unknown-linux-gnu.zip"
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        "deno-aarch64-unknown-linux-gnu.zip"
    } else {
        return Err(anyhow!("unsupported OS/architecture for Deno download"));
    };

    Ok(format!(
        "https://dl.deno.land/release/{normalized}/{asset}"
    ))
}

/// Resolves `yt-dlp` by checking `<app_data_dir>/bin/yt-dlp(.exe)` first, then system `PATH`.
pub fn resolve_ytdlp_path() -> Option<PathBuf> {
    let managed = managed_bin_dir().join(ytdlp_binary_name());
    if managed.is_file() {
        return Some(managed);
    }
    find_executable_on_path("yt-dlp")
}

/// Resolves `rustypipe-botguard` by checking `<app_data_dir>/bin/` first, then system `PATH`.
pub fn detect_botguard_path() -> Option<PathBuf> {
    let managed = managed_bin_dir().join(botguard_binary_name());
    if managed.is_file() {
        return Some(managed);
    }
    find_executable_on_path("rustypipe-botguard")
}

/// Detects an available JavaScript runtime for `yt-dlp` YouTube `n`-challenge solving.
///
/// Priority:
/// 1. `deno` in `<app_data_dir>/bin/deno(.exe)`
/// 2. `deno` in `%USERPROFILE%\.deno\bin\deno.exe` (or `$HOME/.deno/bin/deno` on Unix)
/// 3. `deno` on `PATH`
/// 4. `node` on `PATH`
/// 5. `bun` on `PATH`
pub fn detect_js_runtime() -> Option<(&'static str, PathBuf)> {
    let managed_deno = managed_bin_dir().join(deno_binary_name());
    if managed_deno.is_file() {
        return Some(("deno", managed_deno));
    }

    let user_home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"));
    if let Some(home) = user_home {
        let user_deno = PathBuf::from(home)
            .join(".deno")
            .join("bin")
            .join(deno_binary_name());
        if user_deno.is_file() {
            return Some(("deno", user_deno));
        }
    }

    if let Some(p) = find_executable_on_path("deno") {
        return Some(("deno", p));
    }
    if let Some(p) = find_executable_on_path("node") {
        return Some(("node", p));
    }
    if let Some(p) = find_executable_on_path("bun") {
        return Some(("bun", p));
    }

    None
}

/// Scans `PATH` for an executable binary name (handling `.exe` automatically on Windows).
pub fn find_executable_on_path(binary_name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(binary_name);
        if candidate.is_file() {
            return Some(candidate);
        }
        #[cfg(windows)]
        {
            let exe = dir.join(format!("{binary_name}.exe"));
            if exe.is_file() {
                return Some(exe);
            }
        }
    }
    None
}

async fn run_version_cmd(bin: &Path) -> Option<String> {
    let mut cmd = Command::new(bin);
    cmd.arg("--version");
    configure_hidden_command(&mut cmd);

    let out = tokio::time::timeout(Duration::from_secs(8), cmd.output())
        .await
        .ok()?
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let ver = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!ver.is_empty()).then_some(ver)
}

/// Runs `<yt-dlp> --version` with a short timeout and returns the trimmed version string.
pub async fn read_ytdlp_version(bin: &Path) -> Option<String> {
    run_version_cmd(bin).await
}

/// Parses `"deno 2.3.1 (stable, release, ...)"` -> `"2.3.1"`.
pub fn parse_deno_version_output(raw: &str) -> Option<String> {
    let first_line = raw.lines().next()?.trim();
    let ver = first_line
        .strip_prefix("deno ")
        .unwrap_or(first_line)
        .split_whitespace()
        .next()?
        .trim();
    (!ver.is_empty()).then(|| ver.to_string())
}

async fn read_deno_version(bin: &Path) -> Option<String> {
    let out = run_version_cmd(bin).await?;
    parse_deno_version_output(&out)
}

async fn read_botguard_version(bin: &Path, bin_dir: &Path) -> Option<String> {
    let marker = bin_dir.join(".rustypipe-botguard.version");
    if let Ok(saved) = tokio::fs::read_to_string(&marker).await {
        let trimmed = saved.trim().to_string();
        if !trimmed.is_empty() {
            return Some(trimmed);
        }
    }
    run_version_cmd(bin).await
}

/// Inspects current `yt-dlp`, `deno`, and `rustypipe-botguard` installation status & versions.
pub async fn inspect_engine_status() -> EngineStatus {
    let bin_dir = managed_bin_dir();

    let ytdlp_managed = bin_dir.join(ytdlp_binary_name());
    let ytdlp_is_managed = ytdlp_managed.is_file();
    let ytdlp_path = resolve_ytdlp_path();
    let ytdlp_version = match &ytdlp_path {
        Some(p) => read_ytdlp_version(p).await,
        None => None,
    };

    let js_runtime = detect_js_runtime();
    let deno_managed = bin_dir.join(deno_binary_name());
    let deno_is_managed = deno_managed.is_file();
    let deno_path = if deno_is_managed {
        Some(deno_managed)
    } else if let Some(("deno", p)) = &js_runtime {
        Some(p.clone())
    } else {
        None
    };
    let deno_version = match &deno_path {
        Some(p) => read_deno_version(p).await,
        None => None,
    };

    let botguard_managed = bin_dir.join(botguard_binary_name());
    let botguard_is_managed = botguard_managed.is_file();
    let botguard_path = detect_botguard_path();
    let botguard_version = match &botguard_path {
        Some(p) => read_botguard_version(p, &bin_dir).await,
        None => None,
    };

    EngineStatus {
        ytdlp_path,
        ytdlp_version,
        ytdlp_is_managed,
        deno_path,
        deno_version,
        deno_is_managed,
        botguard_path,
        botguard_version,
        botguard_is_managed,
        js_runtime,
        managed_bin_dir: bin_dir,
    }
}

fn emit_progress(tx: &Option<Sender<ToolProgressEvent>>, tool: ManagedToolId, stage: ToolUpdateStage) {
    if let Some(tx) = tx {
        let _ = tx.try_send(ToolProgressEvent { tool, stage });
    }
}

fn build_download_client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(30))
        .read_timeout(Duration::from_secs(60))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) MediaHub/0.4")
        .build()
        .context("failed to build tool download HTTP client")
}

/// Parses the total entity size from an HTTP `Content-Range` header (e.g. `bytes 100-199/500` -> `Some(500)`).
pub fn parse_content_range_total(header_val: &str) -> Option<u64> {
    let total_part = header_val.rsplit('/').next()?.trim();
    if total_part == "*" {
        return None;
    }
    total_part.parse::<u64>().ok().filter(|&n| n > 0)
}

/// Compares a local version string against a remote tag/version cleanly (ignoring leading `v`).
pub fn versions_match(local: &str, remote: &str) -> bool {
    let l = local.trim().trim_start_matches(['v', 'V']);
    let r = remote.trim().trim_start_matches(['v', 'V']);
    !l.is_empty() && l == r
}

/// Fetches latest available versions for `yt-dlp`, `Deno`, and `rustypipe-botguard` concurrently.
pub async fn check_latest_youtube_tool_versions() -> HashMap<ManagedToolId, String> {
    let client = match build_download_client() {
        Ok(c) => c,
        Err(_) => return HashMap::new(),
    };

    let (ytdlp_tag, deno_tag, bg_tag) = tokio::join!(
        fetch_latest_ytdlp_tag(),
        fetch_latest_deno_tag(&client),
        fetch_latest_botguard_tag(&client),
    );

    let mut out = HashMap::new();
    if let Some(tag) = ytdlp_tag {
        out.insert(ManagedToolId::YtDlp, tag);
    }
    if let Some(tag) = deno_tag {
        out.insert(ManagedToolId::Deno, tag);
    }
    if let Some(tag) = bg_tag {
        out.insert(ManagedToolId::BotGuard, tag);
    }
    out
}

async fn fetch_latest_deno_tag(client: &reqwest::Client) -> Option<String> {
    let resp = client
        .get("https://dl.deno.land/release-latest.txt")
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?;
    let tag = resp.text().await.ok()?.trim().to_string();
    (!tag.is_empty()).then_some(tag)
}

async fn fetch_latest_botguard_tag(client: &reqwest::Client) -> Option<String> {
    let release: CodebergRelease = client
        .get("https://codeberg.org/api/v1/repos/ThetaDev/rustypipe-botguard/releases/latest")
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?
        .json()
        .await
        .ok()?;
    let tag = release.tag_name.trim().to_string();
    (!tag.is_empty()).then_some(tag)
}

/// Streams an HTTP download to `part_path` with throttled `ToolProgressEvent` emissions
/// and automatic `HTTP Range` resume when `part_path` matches the same URL.
async fn stream_url_to_part(
    client: &reqwest::Client,
    url: &str,
    part_path: &Path,
    min_bytes: u64,
    tool: ManagedToolId,
    progress_tx: &Option<Sender<ToolProgressEvent>>,
) -> Result<u64> {
    let url_meta_path = part_path.with_extension("part.url");
    let existing_len = match tokio::fs::metadata(part_path).await {
        Ok(meta) if meta.len() > 0 => {
            let saved_url = tokio::fs::read_to_string(&url_meta_path).await.ok();
            if saved_url.as_deref().map(str::trim) == Some(url) {
                meta.len()
            } else {
                0
            }
        }
        _ => 0,
    };

    let mut req = client.get(url);
    if existing_len > 0 {
        req = req.header(reqwest::header::RANGE, format!("bytes={existing_len}-"));
    }

    let resp = req
        .send()
        .await
        .with_context(|| format!("failed downloading {} from {url}", tool.display_name()))?;

    let status = resp.status();
    if status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE && existing_len >= min_bytes {
        let _ = tokio::fs::remove_file(&url_meta_path).await;
        return Ok(existing_len);
    }
    if !status.is_success() {
        return Err(anyhow!(
            "server returned HTTP {} downloading {}",
            status,
            tool.display_name()
        ));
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
            "[engine-manager] Resuming {} from {} bytes (total: {:?}) <- {url}",
            tool.display_name(),
            existing_len,
            total_bytes
        );
    } else {
        eprintln!(
            "[engine-manager] Downloading {} (total: {:?} bytes) <- {url}",
            tool.display_name(),
            total_bytes
        );
    }

    let _ = tokio::fs::write(&url_meta_path, url).await;

    let mut file = if is_partial {
        tokio::fs::OpenOptions::new()
            .append(true)
            .open(part_path)
            .await
            .with_context(|| format!("failed opening partial file {}", part_path.display()))?
    } else {
        tokio::fs::File::create(part_path)
            .await
            .with_context(|| format!("failed creating temp file {}", part_path.display()))?
    };

    let mut downloaded_bytes: u64 = if is_partial { existing_len } else { 0 };
    let resumed_from = downloaded_bytes;

    emit_progress(
        progress_tx,
        tool,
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
                // Keep `.part` and `.part.url` on transient errors so the next attempt resumes.
                return Err(err).context("failed reading download stream");
            }
        };
        if let Err(err) = file.write_all(&chunk).await {
            return Err(err)
                .with_context(|| format!("failed writing temp file {}", part_path.display()));
        }

        downloaded_bytes = downloaded_bytes.saturating_add(chunk.len() as u64);
        if last_emit.elapsed() >= Duration::from_millis(80) {
            let elapsed = started_at.elapsed().as_secs_f64().max(0.05);
            let session_bytes = downloaded_bytes.saturating_sub(resumed_from);
            let speed = (session_bytes as f64 / elapsed) as u64;
            emit_progress(
                progress_tx,
                tool,
                ToolUpdateStage::Downloading {
                    downloaded_bytes,
                    total_bytes,
                    speed_bytes_per_sec: speed,
                },
            );
            last_emit = Instant::now();
        }
    }

    file.flush()
        .await
        .context("failed flushing downloaded temp file")?;
    drop(file);

    if downloaded_bytes < min_bytes {
        let _ = tokio::fs::remove_file(part_path).await;
        let _ = tokio::fs::remove_file(&url_meta_path).await;
        return Err(anyhow!(
            "downloaded {} looks truncated ({downloaded_bytes} bytes)",
            tool.display_name()
        ));
    }

    let _ = tokio::fs::remove_file(&url_meta_path).await;

    let elapsed = started_at.elapsed().as_secs_f64().max(0.05);
    let session_bytes = downloaded_bytes.saturating_sub(resumed_from);
    let speed = (session_bytes as f64 / elapsed) as u64;
    eprintln!(
        "[engine-manager] Finished downloading {} ({downloaded_bytes} bytes, avg {} B/s)",
        tool.display_name(),
        speed
    );
    emit_progress(
        progress_tx,
        tool,
        ToolUpdateStage::Downloading {
            downloaded_bytes,
            total_bytes: total_bytes.or(Some(downloaded_bytes)),
            speed_bytes_per_sec: speed,
        },
    );

    Ok(downloaded_bytes)
}

async fn set_executable_permissions(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = std::fs::Permissions::from_mode(0o755);
        tokio::fs::set_permissions(path, perms)
            .await
            .context("failed setting executable permissions")?;
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
    Ok(())
}

/// Extracts the release tag from a GitHub redirect URL (e.g., `.../releases/tag/2026.01.01`).
pub fn parse_github_tag_from_location(location: &str) -> Option<String> {
    let tag = location
        .trim_end_matches('/')
        .rsplit('/')
        .next()?
        .trim();
    (!tag.is_empty()).then(|| tag.to_string())
}

async fn fetch_latest_ytdlp_tag() -> Option<String> {
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .user_agent("MediaHub/0.4")
        .build()
        .ok()?;
    let resp = client
        .get("https://github.com/yt-dlp/yt-dlp/releases/latest")
        .send()
        .await
        .ok()?;
    let loc = resp.headers().get("location")?.to_str().ok()?;
    parse_github_tag_from_location(loc)
}

/// Installs or updates `yt-dlp` without progress reporting (kept for compatibility).
pub async fn install_or_update_ytdlp() -> Result<EngineStatus> {
    install_or_update_ytdlp_with_progress(None).await
}

/// Installs or updates `yt-dlp` into `<app_data_dir>/bin/` while streaming `ToolProgressEvent`s.
pub async fn install_or_update_ytdlp_with_progress(
    progress_tx: Option<Sender<ToolProgressEvent>>,
) -> Result<EngineStatus> {
    let _guard = ytdlp_install_lock().lock().await;
    match install_or_update_ytdlp_locked(false, &progress_tx).await {
        Ok(status) => Ok(status),
        Err(err) => {
            emit_progress(
                &progress_tx,
                ManagedToolId::YtDlp,
                ToolUpdateStage::Failed(err.to_string()),
            );
            Err(err)
        }
    }
}

async fn install_or_update_ytdlp_locked(
    skip_update_if_present: bool,
    progress_tx: &Option<Sender<ToolProgressEvent>>,
) -> Result<EngineStatus> {
    let bin_dir = managed_bin_dir();
    tokio::fs::create_dir_all(&bin_dir)
        .await
        .with_context(|| format!("failed to create managed bin dir {}", bin_dir.display()))?;

    let target_path = bin_dir.join(ytdlp_binary_name());

    if target_path.is_file() {
        if skip_update_if_present {
            return Ok(inspect_engine_status().await);
        }

        emit_progress(
            progress_tx,
            ManagedToolId::YtDlp,
            ToolUpdateStage::CheckingVersion,
        );
        let local_ver = read_ytdlp_version(&target_path).await;
        if let (Some(local), Some(remote)) = (local_ver.as_deref(), fetch_latest_ytdlp_tag().await) {
            if local.trim() == remote.trim_start_matches('v') {
                eprintln!("[engine-manager] yt-dlp is already up to date ({local})");
                emit_progress(
                    progress_tx,
                    ManagedToolId::YtDlp,
                    ToolUpdateStage::UpToDate {
                        version: Some(local.to_string()),
                    },
                );
                return Ok(inspect_engine_status().await);
            }
            eprintln!("[engine-manager] yt-dlp update available: {local} -> {remote}");
        }
    }

    let url = ytdlp_release_url();
    let dl_client = build_download_client()?;
    let part_path = bin_dir.join(format!("{}.part", ytdlp_binary_name()));
    stream_url_to_part(
        &dl_client,
        url,
        &part_path,
        100_000,
        ManagedToolId::YtDlp,
        progress_tx,
    )
    .await?;

    emit_progress(
        progress_tx,
        ManagedToolId::YtDlp,
        ToolUpdateStage::Verifying,
    );
    set_executable_permissions(&part_path).await?;
    tokio::fs::rename(&part_path, &target_path)
        .await
        .with_context(|| format!("failed moving yt-dlp into {}", target_path.display()))?;

    let status = inspect_engine_status().await;
    eprintln!(
        "[engine-manager] yt-dlp ready at {} (version: {:?})",
        target_path.display(),
        status.ytdlp_version
    );
    emit_progress(
        progress_tx,
        ManagedToolId::YtDlp,
        ToolUpdateStage::Completed {
            version: status.ytdlp_version.clone(),
        },
    );
    Ok(status)
}

/// Ensures `yt-dlp` is available when `enable_ytdlp_fallback` is true.
pub async fn ensure_ytdlp_ready_if_enabled(enable_ytdlp_fallback: bool) -> Option<PathBuf> {
    if !enable_ytdlp_fallback {
        return None;
    }

    if let Some(existing) = resolve_ytdlp_path() {
        return Some(existing);
    }

    let _guard = ytdlp_install_lock().lock().await;
    if let Some(existing) = resolve_ytdlp_path() {
        return Some(existing);
    }

    eprintln!(
        "[engine-manager] Tier 1 extraction needed fallback; auto-installing yt-dlp into {}",
        managed_bin_dir().display()
    );
    match install_or_update_ytdlp_locked(true, &None).await {
        Ok(status) => status.ytdlp_path,
        Err(err) => {
            eprintln!("[engine-manager] Auto-install of yt-dlp failed: {err}");
            None
        }
    }
}

/// Installs or updates managed `Deno` into `<app_data_dir>/bin/` with progress reporting.
pub async fn install_or_update_deno_with_progress(
    progress_tx: Option<Sender<ToolProgressEvent>>,
) -> Result<EngineStatus> {
    let _guard = deno_install_lock().lock().await;
    match install_or_update_deno_locked(&progress_tx).await {
        Ok(status) => Ok(status),
        Err(err) => {
            emit_progress(
                &progress_tx,
                ManagedToolId::Deno,
                ToolUpdateStage::Failed(err.to_string()),
            );
            Err(err)
        }
    }
}

async fn install_or_update_deno_locked(
    progress_tx: &Option<Sender<ToolProgressEvent>>,
) -> Result<EngineStatus> {
    let bin_dir = managed_bin_dir();
    tokio::fs::create_dir_all(&bin_dir)
        .await
        .with_context(|| format!("failed to create managed bin dir {}", bin_dir.display()))?;

    let target_path = bin_dir.join(deno_binary_name());
    emit_progress(
        progress_tx,
        ManagedToolId::Deno,
        ToolUpdateStage::CheckingVersion,
    );

    let dl_client = build_download_client()?;
    let latest_tag = dl_client
        .get("https://dl.deno.land/release-latest.txt")
        .send()
        .await
        .context("failed checking latest Deno version")?
        .error_for_status()
        .context("Deno release-latest.txt returned error")?
        .text()
        .await
        .context("failed reading Deno release-latest.txt")?
        .trim()
        .to_string();

    if latest_tag.is_empty() {
        return Err(anyhow!("Deno release-latest.txt returned an empty tag"));
    }

    if target_path.is_file() {
        if let Some(local_ver) = read_deno_version(&target_path).await {
            if local_ver.trim() == latest_tag.trim_start_matches('v') {
                emit_progress(
                    progress_tx,
                    ManagedToolId::Deno,
                    ToolUpdateStage::UpToDate {
                        version: Some(local_ver),
                    },
                );
                return Ok(inspect_engine_status().await);
            }
        }
    }

    let archive_url = deno_release_url(&latest_tag)?;
    let archive_part = bin_dir.join("deno-release.zip.part");
    stream_url_to_part(
        &dl_client,
        &archive_url,
        &archive_part,
        1_000_000,
        ManagedToolId::Deno,
        progress_tx,
    )
    .await?;

    emit_progress(progress_tx, ManagedToolId::Deno, ToolUpdateStage::Extracting);
    let bin_name = deno_binary_name().to_string();
    let bin_part = bin_dir.join(format!("{bin_name}.part"));
    let archive_clone = archive_part.clone();
    let bin_part_clone = bin_part.clone();

    let extract_res = tokio::task::spawn_blocking(move || -> Result<()> {
        extract_binary_from_zip(&archive_clone, &bin_name, &bin_part_clone)
    })
    .await
    .context("Deno extraction task panicked")?;

    let _ = tokio::fs::remove_file(&archive_part).await;
    extract_res?;

    emit_progress(progress_tx, ManagedToolId::Deno, ToolUpdateStage::Verifying);
    set_executable_permissions(&bin_part).await?;
    tokio::fs::rename(&bin_part, &target_path)
        .await
        .with_context(|| format!("failed moving deno into {}", target_path.display()))?;

    let status = inspect_engine_status().await;
    eprintln!(
        "[engine-manager] yt-dlp ready at {} (version: {:?})",
        target_path.display(),
        status.ytdlp_version
    );
    emit_progress(
        progress_tx,
        ManagedToolId::Deno,
        ToolUpdateStage::Completed {
            version: status.deno_version.clone(),
        },
    );
    Ok(status)
}

#[derive(Debug, Deserialize)]
struct CodebergRelease {
    tag_name: String,
    #[serde(default)]
    assets: Vec<CodebergAsset>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CodebergAsset {
    pub name: String,
    pub browser_download_url: String,
}

/// Picks the best matching `rustypipe-botguard` asset for the current OS and architecture.
pub fn select_botguard_asset<'a>(
    assets: &'a [CodebergAsset],
    target_os: &str,
    target_arch: &str,
) -> Option<&'a CodebergAsset> {
    let arch_needle = match target_arch {
        "x86_64" => "x86_64",
        "aarch64" => "aarch64",
        other => other,
    };
    let os_needles: &[&str] = match target_os {
        "windows" => &["windows-msvc", "windows"],
        "macos" => &["apple-darwin", "macos", "darwin"],
        "linux" => &["linux-gnu", "linux-musl", "linux"],
        other => &[other],
    };

    for os_needle in os_needles {
        if let Some(found) = assets.iter().find(|a| {
            let lower = a.name.to_ascii_lowercase();
            lower.contains(arch_needle)
                && lower.contains(os_needle)
                && !lower.ends_with(".sha256")
                && !lower.ends_with(".sig")
        }) {
            return Some(found);
        }
    }
    None
}

/// Installs or updates `rustypipe-botguard` into `<app_data_dir>/bin/` with progress reporting.
pub async fn install_or_update_botguard_with_progress(
    progress_tx: Option<Sender<ToolProgressEvent>>,
) -> Result<EngineStatus> {
    let _guard = botguard_install_lock().lock().await;
    match install_or_update_botguard_locked(&progress_tx).await {
        Ok(status) => Ok(status),
        Err(err) => {
            emit_progress(
                &progress_tx,
                ManagedToolId::BotGuard,
                ToolUpdateStage::Failed(err.to_string()),
            );
            Err(err)
        }
    }
}

async fn install_or_update_botguard_locked(
    progress_tx: &Option<Sender<ToolProgressEvent>>,
) -> Result<EngineStatus> {
    let bin_dir = managed_bin_dir();
    tokio::fs::create_dir_all(&bin_dir)
        .await
        .with_context(|| format!("failed to create managed bin dir {}", bin_dir.display()))?;

    let target_path = bin_dir.join(botguard_binary_name());
    emit_progress(
        progress_tx,
        ManagedToolId::BotGuard,
        ToolUpdateStage::CheckingVersion,
    );

    let dl_client = build_download_client()?;
    let release: CodebergRelease = dl_client
        .get("https://codeberg.org/api/v1/repos/ThetaDev/rustypipe-botguard/releases/latest")
        .send()
        .await
        .context("failed checking latest rustypipe-botguard release")?
        .error_for_status()
        .context("Codeberg releases API returned an error")?
        .json()
        .await
        .context("failed parsing rustypipe-botguard release metadata")?;

    let version_marker = bin_dir.join(".rustypipe-botguard.version");
    if target_path.is_file() {
        if let Ok(saved) = tokio::fs::read_to_string(&version_marker).await {
            if saved.trim() == release.tag_name.trim() {
                emit_progress(
                    progress_tx,
                    ManagedToolId::BotGuard,
                    ToolUpdateStage::UpToDate {
                        version: Some(saved.trim().to_string()),
                    },
                );
                return Ok(inspect_engine_status().await);
            }
        }
    }

    let asset = select_botguard_asset(
        &release.assets,
        std::env::consts::OS,
        std::env::consts::ARCH,
    )
    .ok_or_else(|| {
        anyhow!(
            "no rustypipe-botguard release binary found for {}/{}",
            std::env::consts::OS,
            std::env::consts::ARCH
        )
    })?
    .clone();

    let asset_lower = asset.name.to_ascii_lowercase();
    let dl_part = bin_dir.join(format!("{}.part", asset.name));
    stream_url_to_part(
        &dl_client,
        &asset.browser_download_url,
        &dl_part,
        100_000,
        ManagedToolId::BotGuard,
        progress_tx,
    )
    .await?;

    let bin_name = botguard_binary_name().to_string();
    let bin_part = bin_dir.join(format!("{bin_name}.part"));

    if asset_lower.ends_with(".zip") {
        emit_progress(
            progress_tx,
            ManagedToolId::BotGuard,
            ToolUpdateStage::Extracting,
        );
        let dl_clone = dl_part.clone();
        let part_clone = bin_part.clone();
        let res = tokio::task::spawn_blocking(move || {
            extract_binary_from_zip(&dl_clone, &bin_name, &part_clone)
        })
        .await
        .context("BotGuard zip extraction panicked")?;
        let _ = tokio::fs::remove_file(&dl_part).await;
        res?;
    } else if asset_lower.ends_with(".tar.xz") || asset_lower.ends_with(".txz") {
        emit_progress(
            progress_tx,
            ManagedToolId::BotGuard,
            ToolUpdateStage::Extracting,
        );
        let dl_clone = dl_part.clone();
        let part_clone = bin_part.clone();
        let res = tokio::task::spawn_blocking(move || {
            extract_binary_from_tar_xz(&dl_clone, &bin_name, &part_clone)
        })
        .await
        .context("BotGuard tar.xz extraction panicked")?;
        let _ = tokio::fs::remove_file(&dl_part).await;
        res?;
    } else {
        tokio::fs::rename(&dl_part, &bin_part)
            .await
            .context("failed staging downloaded rustypipe-botguard binary")?;
    }

    emit_progress(
        progress_tx,
        ManagedToolId::BotGuard,
        ToolUpdateStage::Verifying,
    );
    set_executable_permissions(&bin_part).await?;
    tokio::fs::rename(&bin_part, &target_path)
        .await
        .with_context(|| format!("failed moving botguard into {}", target_path.display()))?;
    let _ = tokio::fs::write(&version_marker, release.tag_name.trim()).await;

    let status = inspect_engine_status().await;
    eprintln!(
        "[engine-manager] yt-dlp ready at {} (version: {:?})",
        target_path.display(),
        status.ytdlp_version
    );
    emit_progress(
        progress_tx,
        ManagedToolId::BotGuard,
        ToolUpdateStage::Completed {
            version: status.botguard_version.clone(),
        },
    );
    Ok(status)
}

fn extract_binary_from_zip(archive_path: &Path, binary_name: &str, dest_part: &Path) -> Result<()> {
    let file = std::fs::File::open(archive_path)
        .with_context(|| format!("failed opening zip archive {}", archive_path.display()))?;
    let mut archive = zip::ZipArchive::new(file).context("failed reading zip archive")?;

    for idx in 0..archive.len() {
        let mut entry = archive.by_index(idx)?;
        if entry.is_dir() {
            continue;
        }
        let Ok(entry_name) = entry.name() else {
            continue;
        };
        let matches = Path::new(entry_name.as_ref())
            .file_name()
            .and_then(|n| n.to_str())
            .map(|n| n.eq_ignore_ascii_case(binary_name))
            .unwrap_or(false);
        if !matches {
            continue;
        }

        let mut out = std::fs::File::create(dest_part)
            .with_context(|| format!("failed creating {}", dest_part.display()))?;
        std::io::copy(&mut entry, &mut out)?;
        out.flush()?;
        return Ok(());
    }

    Err(anyhow!(
        "archive {} did not contain {binary_name}",
        archive_path.display()
    ))
}

fn extract_binary_from_tar_xz(
    archive_path: &Path,
    binary_name: &str,
    dest_part: &Path,
) -> Result<()> {
    let file = std::fs::File::open(archive_path)
        .with_context(|| format!("failed opening tar.xz archive {}", archive_path.display()))?;
    let decoder = xz2::read::XzDecoder::new(file);
    let mut archive = tar::Archive::new(decoder);

    for entry_res in archive.entries()? {
        let mut entry = entry_res?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let matches = entry
            .path()?
            .file_name()
            .and_then(|n| n.to_str())
            .map(|n| n.eq_ignore_ascii_case(binary_name))
            .unwrap_or(false);
        if !matches {
            continue;
        }

        let mut out = std::fs::File::create(dest_part)
            .with_context(|| format!("failed creating {}", dest_part.display()))?;
        let mut buf = [0u8; 64 * 1024];
        loop {
            let n = entry.read(&mut buf)?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n])?;
        }
        out.flush()?;
        return Ok(());
    }

    Err(anyhow!(
        "archive {} did not contain {binary_name}",
        archive_path.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_github_tag_extracts_version() {
        let tag = parse_github_tag_from_location(
            "https://github.com/yt-dlp/yt-dlp/releases/tag/2026.03.17",
        );
        assert_eq!(tag.as_deref(), Some("2026.03.17"));
    }

    #[test]
    fn parse_deno_version_parses_cli_output() {
        let ver = parse_deno_version_output(
            "deno 2.4.3 (stable, release, x86_64-pc-windows-msvc)\nv8 13.7.152.14",
        );
        assert_eq!(ver.as_deref(), Some("2.4.3"));
    }

    #[test]
    fn select_botguard_asset_matches_os_and_arch() {
        let assets = vec![
            CodebergAsset {
                name: "rustypipe-botguard-v0.1.2-x86_64-unknown-linux-gnu.tar.xz".into(),
                browser_download_url: "https://example.invalid/linux.tar.xz".into(),
            },
            CodebergAsset {
                name: "rustypipe-botguard-v0.1.2-x86_64-pc-windows-msvc.zip".into(),
                browser_download_url: "https://example.invalid/win.zip".into(),
            },
            CodebergAsset {
                name: "rustypipe-botguard-v0.1.2-x86_64-pc-windows-msvc.zip.sha256".into(),
                browser_download_url: "https://example.invalid/win.zip.sha256".into(),
            },
        ];

        let win = select_botguard_asset(&assets, "windows", "x86_64").unwrap();
        assert_eq!(win.browser_download_url, "https://example.invalid/win.zip");

        let linux = select_botguard_asset(&assets, "linux", "x86_64").unwrap();
        assert_eq!(linux.browser_download_url, "https://example.invalid/linux.tar.xz");
    }

    #[test]
    fn content_range_and_version_matching_helpers() {
        assert_eq!(
            parse_content_range_total("bytes 1024-2047/104857600"),
            Some(104_857_600)
        );
        assert_eq!(parse_content_range_total("bytes 0-99/*"), None);
        assert!(versions_match("2.4.3", "v2.4.3"));
        assert!(!versions_match("2.1", "v2.10"));
    }
}
