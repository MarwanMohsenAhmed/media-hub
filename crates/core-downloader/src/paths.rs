//! Cross-platform filename sanitization, collision avoidance, and temp artifact paths.

use std::path::{Path, PathBuf};

use core_types::AppSettings;

/// Sanitizes a filename component safely for Windows, macOS, and Linux filesystems
/// with a configurable maximum character length.
pub fn sanitize_component_capped(raw: &str, fallback: &str, max_chars: usize) -> String {
    let sanitized = sanitize_filename::sanitize_with_options(
        raw.trim(),
        sanitize_filename::Options {
            truncate: true,
            windows: true,
            replacement: "_",
        },
    );
    let trimmed = sanitized.trim().trim_matches('.');
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed.chars().take(max_chars).collect()
    }
}

/// Sanitizes a filename stem safely for Windows, macOS, and Linux filesystems.
pub fn sanitize_component(raw: &str, fallback: &str) -> String {
    sanitize_component_capped(raw, fallback, 120)
}

/// Builds a sanitized output file path from `AppSettings` and resolves collisions
/// (`Title [1080p].mp4` -> `Title [1080p] (2).mp4`) if a completed file already exists.
///
/// Individual components (`title`, `channel`, `quality`) are capped BEFORE template
/// interpolation so `{quality}` and `.{ext}` are never truncated on long video titles.
pub fn resolve_output_path(
    settings: &AppSettings,
    title: &str,
    channel: &str,
    quality: &str,
    ext: &str,
) -> PathBuf {
    resolve_output_path_with_reserved(settings, title, channel, quality, ext, |p| p.exists())
}

/// Same as `resolve_output_path`, using a custom `is_taken` predicate so callers can
/// avoid collisions against both on-disk files AND concurrently queued in-flight tasks.
pub fn resolve_output_path_with_reserved<F>(
    settings: &AppSettings,
    title: &str,
    channel: &str,
    quality: &str,
    ext: &str,
    is_taken: F,
) -> PathBuf
where
    F: Fn(&Path) -> bool,
{
    let dir = PathBuf::from(&settings.download_dir);
    let clean_title = sanitize_component_capped(title, "media", 96);
    let clean_channel = sanitize_component_capped(channel, "MediaHub", 48);
    let clean_quality = sanitize_component_capped(quality, "best", 32);
    let clean_ext = sanitize_component_capped(ext.trim_start_matches('.'), "mp4", 12)
        .to_ascii_lowercase();

    let template = if settings.filename_template.trim().is_empty() {
        "{title} [{quality}].{ext}"
    } else {
        settings.filename_template.as_str()
    };

    let rendered = template
        .replace("{title}", &clean_title)
        .replace("{channel}", &clean_channel)
        .replace("{quality}", &clean_quality)
        .replace("{ext}", &clean_ext);

    // Preserve the extension while sanitizing the rendered filename so long titles
    // never truncate `{quality}` or `.{ext}`.
    let ext_suffix = format!(".{clean_ext}");
    let final_name = if let Some(stem_part) = rendered
        .strip_suffix(&ext_suffix)
        .or_else(|| {
            let lower = rendered.to_ascii_lowercase();
            if lower.ends_with(&ext_suffix) {
                Some(&rendered[..rendered.len() - ext_suffix.len()])
            } else {
                None
            }
        }) {
        let safe_stem = sanitize_component_capped(stem_part, &clean_title, 180);
        format!("{safe_stem}.{clean_ext}")
    } else {
        let safe_stem = sanitize_component_capped(&rendered, &clean_title, 180);
        format!("{safe_stem}.{clean_ext}")
    };

    avoid_collision_with_reserved(&dir.join(final_name), is_taken)
}

/// Ensures `path` does not overwrite an existing file by appending ` (2)`, ` (3)`, etc.
pub fn avoid_collision(path: &Path) -> PathBuf {
    avoid_collision_with_reserved(path, |p| p.exists())
}

/// Ensures `path` does not collide with any path for which `is_taken(candidate)` returns true.
pub fn avoid_collision_with_reserved<F>(path: &Path, is_taken: F) -> PathBuf
where
    F: Fn(&Path) -> bool,
{
    if !is_taken(path) {
        return path.to_path_buf();
    }

    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("media");
    let ext = path.extension().and_then(|e| e.to_str());

    for idx in 2..=9999 {
        let candidate_name = match ext {
            Some(e) if !e.is_empty() => format!("{stem} ({idx}).{e}"),
            _ => format!("{stem} ({idx})"),
        };
        let candidate = parent.join(candidate_name);
        if !is_taken(&candidate) {
            return candidate;
        }
    }

    // Extreme fallback: append a UUID suffix.
    let fallback_name = match ext {
        Some(e) if !e.is_empty() => format!("{stem}_{}.{e}", uuid::Uuid::new_v4().simple()),
        _ => format!("{stem}_{}", uuid::Uuid::new_v4().simple()),
    };
    parent.join(fallback_name)
}

/// Returns `<path>.part` for single/range in-progress downloads.
pub fn part_path(target: &Path) -> PathBuf {
    let mut os = target.as_os_str().to_os_string();
    os.push(".part");
    PathBuf::from(os)
}

/// Returns `<path>.state.json` for resumable chunk state persistence.
pub fn state_path(target: &Path) -> PathBuf {
    let mut os = target.as_os_str().to_os_string();
    os.push(".state.json");
    PathBuf::from(os)
}

/// Returns `<path>.video.part` for adaptive video track download prior to FFmpeg muxing.
pub fn video_track_path(target: &Path) -> PathBuf {
    let mut os = target.as_os_str().to_os_string();
    os.push(".video.part");
    PathBuf::from(os)
}

/// Returns `<path>.audio.part` for adaptive audio track download prior to FFmpeg muxing.
pub fn audio_track_path(target: &Path) -> PathBuf {
    let mut os = target.as_os_str().to_os_string();
    os.push(".audio.part");
    PathBuf::from(os)
}

/// Returns `<path>.hls_parts` directory for parallel HLS segment downloads.
pub fn hls_dir_path(target: &Path) -> PathBuf {
    let mut os = target.as_os_str().to_os_string();
    os.push(".hls_parts");
    PathBuf::from(os)
}

/// Removes all temporary partial files associated with `target` (used on Cancel / Delete).
pub async fn cleanup_partial_artifacts(target: &Path) {
    let _ = tokio::fs::remove_file(part_path(target)).await;
    let _ = tokio::fs::remove_file(state_path(target)).await;

    let video_tmp = video_track_path(target);
    let _ = tokio::fs::remove_file(&video_tmp).await;
    let _ = tokio::fs::remove_file(part_path(&video_tmp)).await;
    let _ = tokio::fs::remove_file(state_path(&video_tmp)).await;

    let audio_tmp = audio_track_path(target);
    let _ = tokio::fs::remove_file(&audio_tmp).await;
    let _ = tokio::fs::remove_file(part_path(&audio_tmp)).await;
    let _ = tokio::fs::remove_file(state_path(&audio_tmp)).await;

    let hls_dir = hls_dir_path(target);
    if hls_dir.exists() {
        let _ = tokio::fs::remove_dir_all(&hls_dir).await;
    }
}
