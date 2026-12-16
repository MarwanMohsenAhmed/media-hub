//! Self-contained record types matching the SQLite schema in
//! `migrations/0001_init.sql`. No database code lives here; these
//! structs are what later storage tasks read and write.

use std::path::PathBuf;

use directories::UserDirs;
use serde::{Deserialize, Serialize};

/// User settings, stored as key/value rows in `settings`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredSettings {
    pub download_dir: PathBuf,
    pub default_preset: String,
    pub max_concurrent_downloads: u8,
    pub dark_mode: bool,
    pub country_code: String,
    pub language_code: String,
    /// Check tool updates on startup and when opening Settings.
    #[serde(default = "default_true")]
    pub check_tool_updates: bool,
    /// Patch yt-dlp automatically when an update is found.
    /// FFmpeg/Deno always need explicit approval.
    #[serde(default)]
    pub auto_update_ytdlp: bool,
    /// Top bar theme key.
    #[serde(default = "default_topbar_theme")]
    pub topbar_theme: String,
    /// Logo style key (`"default"`, `"macos"`, `"classic_mac"`, `"win11"`, `"winxp"`, `"minimal"`).
    #[serde(default = "default_topbar_theme")]
    pub logo_style: String,
    /// Sidebar style key (`"default"`, `"macos"`, `"classic_mac"`, `"win11"`, `"winxp"`).
    #[serde(default = "default_topbar_theme")]
    pub sidebar_style: String,
    /// Window caption buttons style key (`"win11"`, `"macos"`, `"classic_mac"`, `"winxp"`, `"win98"`, `"ubuntu"`).
    #[serde(default = "default_window_buttons")]
    pub window_buttons_style: String,
    /// Base canvas and accent theme key (`"default"`, `"macos"`, `"classic_mac"`, `"win11"`, `"winxp"`, `"win98"`, `"ubuntu"`, `"oled"`, `"nord"`, `"catppuccin"`).
    #[serde(default = "default_topbar_theme")]
    pub canvas_theme: String,
}

fn default_true() -> bool {
    true
}

fn default_topbar_theme() -> String {
    "default".to_string()
}

fn default_window_buttons() -> String {
    "win11".to_string()
}

impl Default for StoredSettings {
    fn default() -> Self {
        let download_dir = UserDirs::new()
            .and_then(|dirs| dirs.download_dir().map(PathBuf::from))
            .map(|dir| dir.join("MediaHub"))
            .unwrap_or_else(|| PathBuf::from("MediaHub"));
        Self {
            download_dir,
            default_preset: "best_1080p".to_string(),
            max_concurrent_downloads: 3,
            dark_mode: true,
            country_code: "US".to_string(),
            language_code: "en".to_string(),
            check_tool_updates: true,
            auto_update_ytdlp: false,
            topbar_theme: default_topbar_theme(),
            logo_style: default_topbar_theme(),
            sidebar_style: default_topbar_theme(),
            window_buttons_style: default_window_buttons(),
            canvas_theme: default_topbar_theme(),
        }
    }
}

/// One row of `downloads`. Timestamps are Unix epoch seconds and
/// `progress` is a `0.0..=1.0` fraction.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredDownload {
    pub id: String,
    pub source_url: String,
    pub title: String,
    pub channel_name: String,
    pub thumbnail_url: String,
    pub preset: String,
    pub status: String,
    pub progress: f32,
    pub total_bytes: Option<u64>,
    pub downloaded_bytes: u64,
    pub output_path: Option<String>,
    pub error_message: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// One row of `watch_history`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredHistoryItem {
    pub video_id: String,
    pub title: String,
    pub channel_name: String,
    pub channel_id: String,
    pub thumbnail_url: String,
    pub duration_secs: u64,
    pub source_url: String,
    pub watched_at: i64,
}

/// One row of `subscriptions`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredSubscription {
    pub channel_id: String,
    pub name: String,
    pub avatar_url: String,
    pub subscribed_at: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_defaults_are_sane() {
        let settings = StoredSettings::default();
        assert!(settings.download_dir.ends_with("MediaHub"));
        assert_eq!(settings.default_preset, "best_1080p");
        assert_eq!(settings.max_concurrent_downloads, 3);
        assert!(settings.dark_mode);
        assert_eq!(settings.country_code, "US");
        assert_eq!(settings.language_code, "en");
        assert_eq!(settings.topbar_theme, "default");
        assert_eq!(settings.logo_style, "default");
        assert_eq!(settings.sidebar_style, "default");
        assert_eq!(settings.window_buttons_style, "win11");
        assert_eq!(settings.canvas_theme, "default");
    }

    #[test]
    fn settings_round_trip_through_json() {
        let settings = StoredSettings::default();
        let json = serde_json::to_string(&settings).unwrap();
        let back: StoredSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(settings, back);
    }
}
