//! MediaHub self-updater & GitHub Releases version checker.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use serde::Deserialize;
use tokio::io::AsyncWriteExt;

pub const CURRENT_APP_VERSION: &str = env!("CARGO_PKG_VERSION");
const GITHUB_RELEASES_API: &str =
    "https://api.github.com/repos/MarwanMohsenAhmed/media-hub/releases?per_page=8";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppReleaseInfo {
    pub tag_name: String,
    pub version: String,
    pub download_url: String,
    pub html_url: String,
    pub asset_name: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum AppUpdateState {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(AppReleaseInfo),
    Downloading {
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
    },
    ReadyToRestart(PathBuf),
    Error(String),
}

#[derive(Debug, Deserialize)]
struct GhRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Debug, Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

/// Removes any leftover `.old` executable left behind by a previous self-update.
pub fn cleanup_old_binary() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let old = exe.with_extension("exe.old");
    if old.exists() {
        let _ = std::fs::remove_file(old);
    }
}

/// Queries GitHub Releases (including beta prereleases) and returns `Some(AppReleaseInfo)`
/// if a newer version than `CURRENT_APP_VERSION` with a Windows x64 zip asset exists.
pub async fn check_latest_app_release() -> Result<Option<AppReleaseInfo>> {
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(15))
        .user_agent(format!("MediaHub/{CURRENT_APP_VERSION}"))
        .build()?;

    let resp = client
        .get(GITHUB_RELEASES_API)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .context("failed to query GitHub Releases")?;

    if !resp.status().is_success() {
        return Err(anyhow!("GitHub API returned HTTP {}", resp.status().as_u16()));
    }

    let releases: Vec<GhRelease> = resp
        .json()
        .await
        .context("failed to parse GitHub Releases JSON")?;

    let mut best: Option<AppReleaseInfo> = None;
    for rel in releases {
        if rel.draft {
            continue;
        }
        let ver = rel.tag_name.trim_start_matches('v').to_string();
        if !is_newer_version(&ver, CURRENT_APP_VERSION) {
            continue;
        }
        let Some(asset) = rel
            .assets
            .into_iter()
            .find(|a| a.name.to_ascii_lowercase().ends_with(".zip") && a.name.to_ascii_lowercase().contains("windows"))
        else {
            continue;
        };
        let replace = best
            .as_ref()
            .map(|b| is_newer_version(&ver, &b.version))
            .unwrap_or(true);
        if replace {
            best = Some(AppReleaseInfo {
                tag_name: rel.tag_name,
                version: ver,
                download_url: asset.browser_download_url,
                html_url: rel.html_url,
                asset_name: asset.name,
                size_bytes: asset.size,
            });
        }
    }

    Ok(best)
}

/// Downloads the release `.zip`, extracts `media-hub.exe`, swaps the running binary to `.exe.old`,
/// and stages the new `media-hub.exe` ready for relaunch.
pub async fn download_and_stage_app_update<F>(
    info: &AppReleaseInfo,
    mut on_progress: F,
) -> Result<PathBuf>
where
    F: FnMut(u64, Option<u64>) + Send,
{
    let exe_path = std::env::current_exe().context("cannot locate current executable")?;
    let exe_dir = exe_path
        .parent()
        .ok_or_else(|| anyhow!("executable has no parent directory"))?
        .to_path_buf();

    let zip_path = exe_dir.join("media-hub-update.zip");
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(60))
        .user_agent(format!("MediaHub/{CURRENT_APP_VERSION}"))
        .build()?;

    let resp = client
        .get(&info.download_url)
        .send()
        .await
        .context("failed to download MediaHub update zip")?;
    if !resp.status().is_success() {
        return Err(anyhow!("Update download returned HTTP {}", resp.status().as_u16()));
    }

    let total = resp.content_length().or(Some(info.size_bytes).filter(|&s| s > 0));
    let mut resp = resp;
    let mut file = tokio::fs::File::create(&zip_path).await?;
    let mut downloaded = 0u64;

    while let Some(bytes) = resp.chunk().await.context("error reading update stream")? {
        file.write_all(&bytes).await?;
        downloaded = downloaded.saturating_add(bytes.len() as u64);
        on_progress(downloaded, total);
    }
    file.flush().await?;
    drop(file);

    let staged_exe = tokio::task::spawn_blocking(move || -> Result<PathBuf> {
        let new_exe = extract_exe_from_zip(&zip_path, &exe_dir)?;
        let _ = std::fs::remove_file(&zip_path);
        let old_exe = exe_path.with_extension("exe.old");
        if old_exe.exists() {
            let _ = std::fs::remove_file(&old_exe);
        }
        std::fs::rename(&exe_path, &old_exe)
            .context("failed to move running binary aside for update")?;
        if let Err(err) = std::fs::rename(&new_exe, &exe_path) {
            let _ = std::fs::rename(&old_exe, &exe_path);
            return Err(err).context("failed to activate new media-hub.exe");
        }
        Ok(exe_path)
    })
    .await??;

    Ok(staged_exe)
}

fn extract_exe_from_zip(zip_path: &Path, out_dir: &Path) -> Result<PathBuf> {
    let f = std::fs::File::open(zip_path)?;
    let mut archive = zip::ZipArchive::new(f)?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        if entry.name()?.to_ascii_lowercase().ends_with("media-hub.exe") {
            let dest = out_dir.join("media-hub.exe.new");
            let mut out = std::fs::File::create(&dest)?;
            std::io::copy(&mut entry, &mut out)?;
            return Ok(dest);
        }
    }
    Err(anyhow!("media-hub.exe not found inside update archive"))
}

/// Compares two semver-like strings (`"0.6.0-beta.2"` > `"0.6.0-beta.1"`, `"0.6.0"` > `"0.6.0-beta.1"`).
pub fn is_newer_version(remote: &str, local: &str) -> bool {
    parse_semver_key(remote) > parse_semver_key(local)
}

fn parse_semver_key(raw: &str) -> (u64, u64, u64, u8, u64) {
    let clean = raw.trim().trim_start_matches('v');
    let (core, pre) = match clean.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (clean, None),
    };
    let mut nums = core.split('.').map(|s| s.parse::<u64>().unwrap_or(0));
    let major = nums.next().unwrap_or(0);
    let minor = nums.next().unwrap_or(0);
    let patch = nums.next().unwrap_or(0);
    // Stable release (no prerelease) sorts higher (1) than any prerelease (0).
    let (is_stable, pre_num) = match pre {
        None => (1u8, 0u64),
        Some(p) => {
            let num = p
                .rsplit(|c: char| !c.is_ascii_digit())
                .find(|s| !s.is_empty())
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0);
            (0u8, num)
        }
    };
    (major, minor, patch, is_stable, pre_num)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_semver_and_beta_prereleases() {
        assert!(is_newer_version("0.6.0-beta.2", "0.6.0-beta.1"));
        assert!(is_newer_version("0.6.0", "0.6.0-beta.1"));
        assert!(is_newer_version("v0.7.0", "0.6.0-beta.1"));
        assert!(!is_newer_version("0.6.0-beta.1", "0.6.0-beta.1"));
        assert!(!is_newer_version("0.5.9", "0.6.0-beta.1"));
        assert!(!is_newer_version("0.6.0-beta.1", "0.6.0"));
    }
}
