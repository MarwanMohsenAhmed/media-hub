//! Tool detection: locate external tools and probe their versions.
//!
//! Lookup is fast and synchronous with a strict priority: the managed
//! bin directory first, then the system `PATH`, then common user-local
//! install directories. Version probing is the only step that spawns
//! a subprocess, and it is timeout-bounded.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use tokio::process::Command;
use tokio::time::timeout;

use crate::{ToolInfo, ToolKind, ToolStatus};

/// Find a tool's executable, in strict priority order: managed
/// `bin_dir`, then system `PATH`, then common user-local directories
/// (`~/.deno/bin`, `~/.local/bin`, `~/scoop/shims`).
pub fn find_binary(bin_dir: &Path, kind: ToolKind) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH");
    let home = home_dir();
    find_binary_in(bin_dir, kind, path_var.as_deref(), home.as_deref())
}

fn find_binary_in(
    bin_dir: &Path,
    kind: ToolKind,
    path_var: Option<&OsStr>,
    home: Option<&Path>,
) -> Option<PathBuf> {
    let exe = kind.executable_name();

    let managed = bin_dir.join(exe);
    if managed.is_file() {
        return Some(managed);
    }

    if let Some(path_var) = path_var {
        for dir in std::env::split_paths(path_var) {
            // An empty PATH entry means the current directory; never
            // pick up a tool from there by accident.
            if dir.as_os_str().is_empty() {
                continue;
            }
            let candidate = dir.join(exe);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    if let Some(home) = home {
        for sub in [".deno/bin", ".local/bin", "scoop/shims"] {
            let candidate = home.join(sub).join(exe);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    None
}

fn home_dir() -> Option<PathBuf> {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(var)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// Inspect one tool: locate it, mark whether MediaHub manages the
/// copy in use, and probe its version when present.
pub async fn inspect_tool(bin_dir: &Path, kind: ToolKind) -> ToolInfo {
    let path = find_binary(bin_dir, kind);
    let is_managed = path
        .as_ref()
        .is_some_and(|found| found.starts_with(bin_dir));
    let (version, status) = match &path {
        Some(found) => probe_version(found, kind).await,
        None => (None, ToolStatus::Missing),
    };
    ToolInfo {
        kind,
        path,
        version,
        is_managed,
        status,
    }
}

/// Ask a tool for its version, with a hard timeout so a hung binary
/// can never stall inspection.
async fn probe_version(path: &Path, kind: ToolKind) -> (Option<String>, ToolStatus) {
    let arg = match kind {
        ToolKind::Ffmpeg => "-version",
        ToolKind::YtDlp | ToolKind::Deno => "--version",
    };
    let mut cmd = Command::new(path);
    cmd.arg(arg);
    // CREATE_NO_WINDOW: never flash a console window on Windows.
    #[cfg(target_os = "windows")]
    cmd.creation_flags(0x0800_0000);

    // A slow first probe (cold disk, busy CPU, antivirus scan on
    // Windows) must not mark a present tool missing: on timeout
    // only, retry once with a generous budget. A real failure
    // (non-zero exit, spawn error) is not retried.
    let output = match timeout(Duration::from_secs(10), cmd.output()).await {
        Ok(Ok(output)) => output,
        Ok(Err(_)) => return (None, ToolStatus::Broken),
        Err(_elapsed) => {
            // Cold cache / Defender scan: retry once, longer.
            let mut retry = Command::new(path);
            retry.arg(arg);
            #[cfg(target_os = "windows")]
            retry.creation_flags(0x0800_0000);
            match timeout(Duration::from_secs(20), retry.output()).await {
                Ok(Ok(output)) => output,
                Ok(Err(_)) => return (None, ToolStatus::Broken),
                Err(_) => return (None, ToolStatus::TimedOut),
            }
        }
    };
    if !output.status.success() {
        return (None, ToolStatus::Broken);
    }
    match parse_version(kind, &String::from_utf8_lossy(&output.stdout)) {
        Some(version) => (Some(version), ToolStatus::Ready),
        None => (None, ToolStatus::Broken),
    }
}

/// Extract a clean, short version from the first line of `--version`
/// output, falling back to the whole trimmed line when the expected
/// token is missing.
fn parse_version(kind: ToolKind, stdout: &str) -> Option<String> {
    let line = stdout.lines().next()?.trim();
    if line.is_empty() {
        return None;
    }
    let token = match kind {
        ToolKind::YtDlp => None,
        ToolKind::Ffmpeg => line.split_whitespace().nth(2),
        ToolKind::Deno => line.split_whitespace().nth(1),
    };
    Some(token.unwrap_or(line).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "mh-tools-detect-{tag}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn plant(dir: &Path, kind: ToolKind) -> PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        let exe = dir.join(kind.executable_name());
        std::fs::write(&exe, b"fake").unwrap();
        exe
    }

    #[test]
    fn find_binary_priority_managed_then_path_then_home() {
        let root = temp_dir("priority");
        let bin_dir = root.join("bin");
        let path_dir = root.join("path");
        let home = root.join("home");
        let kind = ToolKind::YtDlp;

        let managed = plant(&bin_dir, kind);
        let on_path = plant(&path_dir, kind);
        let in_home = plant(&home.join(".local/bin"), kind);
        let path_var = std::env::join_paths([&path_dir]).unwrap();

        // Managed copy wins over PATH and home.
        assert_eq!(
            find_binary_in(&bin_dir, kind, Some(&path_var), Some(&home)),
            Some(managed.clone())
        );
        // PATH wins over home once the managed copy is gone.
        std::fs::remove_file(&managed).unwrap();
        assert_eq!(
            find_binary_in(&bin_dir, kind, Some(&path_var), Some(&home)),
            Some(on_path.clone())
        );
        // Home is the last resort.
        std::fs::remove_file(&on_path).unwrap();
        assert_eq!(
            find_binary_in(&bin_dir, kind, Some(&path_var), Some(&home)),
            Some(in_home)
        );
        // Nothing anywhere means None.
        assert_eq!(
            find_binary_in(&bin_dir, ToolKind::Deno, Some(&path_var), Some(&home)),
            None
        );

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn version_string_parsing() {
        assert_eq!(
            parse_version(ToolKind::YtDlp, "2026.01.15\n").as_deref(),
            Some("2026.01.15")
        );
        assert_eq!(
            parse_version(
                ToolKind::Ffmpeg,
                "ffmpeg version 7.1 Copyright (c) 2000-2026\nbuilt with gcc\n"
            )
            .as_deref(),
            Some("7.1")
        );
        assert_eq!(
            parse_version(
                ToolKind::Ffmpeg,
                "ffmpeg version N-118732-g1234abc Copyright\n"
            )
            .as_deref(),
            Some("N-118732-g1234abc")
        );
        assert_eq!(
            parse_version(ToolKind::Deno, "deno 2.1.4 (stable, release)\n").as_deref(),
            Some("2.1.4")
        );
        // Unexpected shapes fall back to the trimmed first line.
        assert_eq!(
            parse_version(ToolKind::Deno, "deno\n").as_deref(),
            Some("deno")
        );
        assert_eq!(parse_version(ToolKind::YtDlp, "  \n"), None);
        assert_eq!(parse_version(ToolKind::YtDlp, ""), None);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn inspect_tool_probes_managed_version() {
        use std::os::unix::fs::PermissionsExt;

        let bin_dir = temp_dir("inspect");
        let exe = bin_dir.join(ToolKind::YtDlp.executable_name());
        std::fs::write(&exe, "#!/bin/sh\necho 2026.01.15\n").unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();

        let info = inspect_tool(&bin_dir, ToolKind::YtDlp).await;
        assert_eq!(info.path, Some(exe));
        assert_eq!(info.version.as_deref(), Some("2026.01.15"));
        assert!(info.is_managed);
        assert!(info.is_ready());

        std::fs::remove_dir_all(&bin_dir).unwrap();
    }
}
