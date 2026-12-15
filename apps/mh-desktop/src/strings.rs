//! Every user-visible string in one catalog, keyed by meaning.
//! Screens read `Strings::global(cx)` and never embed literals,
//! so a new language is a new catalog with the same keys —
//! translation becomes data, not a rewrite.

#![allow(dead_code)] // Catalog grows with Phases 9-11 screens.

use gpui::{App, Global};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    En,
    // Ar joins when the Arabic catalog is translated; until then
    // Arabic settings fall back to English strings with RTL
    // editing already supported by the text input.
}

impl Language {
    pub fn from_code(_code: &str) -> Self {
        // Only English catalog exists today; Arabic joins as a
        // second catalog without touching any screen.
        Self::En
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Strings {
    pub app_name: &'static str,
    pub app_tagline: &'static str,
    pub omnibar_placeholder: &'static str,
    pub omnibar_go: &'static str,
    pub refresh: &'static str,
    pub menu: &'static str,
    pub nav_home: &'static str,
    pub nav_downloads: &'static str,
    pub nav_library: &'static str,
    pub nav_settings: &'static str,
    pub paste_any_link: &'static str,
    pub paste_any_link_hint: &'static str,
    pub setup_banner: &'static str,
    pub setup_now: &'static str,
    pub refresh_toast: &'static str,
    pub stage_coming: &'static str,
    pub categories: [&'static str; 7],
    pub download: &'static str,
    pub download_added: &'static str,
    pub download_failed: &'static str,
    pub load_failed: &'static str,
    pub retry: &'static str,
    pub load_more: &'static str,
    pub loading_more: &'static str,
    pub subscribe: &'static str,
    pub subscribed: &'static str,
    pub download_all: &'static str,
    pub no_results: &'static str,
    pub search_filters: [&'static str; 4],
    pub loading_video: &'static str,
    pub watch_in_browser: &'static str,
    pub inspect_formats: &'static str,
    pub probing_formats: &'static str,
    pub related_videos: &'static str,
    pub description: &'static str,
    pub show_more: &'static str,
    pub show_less: &'static str,
    pub inspecting_url: &'static str,
    pub try_direct_download: &'static str,
    pub exact_formats: &'static str,
    pub downloads_title: &'static str,
    pub open_downloads_folder: &'static str,
    pub tab_all: &'static str,
    pub tab_active: &'static str,
    pub tab_completed: &'static str,
    pub downloads_empty: &'static str,
    pub status_queued: &'static str,
    pub status_downloading: &'static str,
    pub status_merging: &'static str,
    pub status_paused: &'static str,
    pub status_completed: &'static str,
    pub status_cancelled: &'static str,
    pub status_failed: &'static str,
    pub merging_message: &'static str,
    pub pause: &'static str,
    pub resume: &'static str,
    pub retry_download: &'static str,
    pub cancel: &'static str,
    pub play: &'static str,
    pub open_folder: &'static str,
    pub remove: &'static str,
    pub library_title: &'static str,
    pub tab_history: &'static str,
    pub tab_subscriptions: &'static str,
    pub clear_history: &'static str,
    pub history_empty: &'static str,
    pub subscriptions_empty: &'static str,
    pub unsubscribe: &'static str,
    pub history_cleared: &'static str,
    pub unsubscribed: &'static str,
}

impl Global for Strings {}

impl Strings {
    pub fn for_language(language: Language) -> Self {
        match language {
            Language::En => Self::en(),
        }
    }

    pub fn en() -> Self {
        Self {
            app_name: "MediaHub",
            app_tagline: "Watch · Download · Keep",
            omnibar_placeholder: "Search YouTube or paste any link...",
            omnibar_go: "Go",
            refresh: "Refresh",
            menu: "MENU",
            nav_home: "Home",
            nav_downloads: "Downloads",
            nav_library: "Library",
            nav_settings: "Settings",
            paste_any_link: "Paste any link",
            paste_any_link_hint: "YouTube, TikTok, Instagram and 1,000+ sites. Ctrl+L to jump to the bar.",
            setup_banner: "MediaHub needs yt-dlp and FFmpeg to download. Set them up in one click.",
            setup_now: "Set up now",
            refresh_toast: "Refresh arrives with the Home feed.",
            stage_coming: "Real content lands here in Phases 9-11, on this design language.",
            download: "Download",
            download_added: "Added to downloads.",
            download_failed: "Could not start the download.",
            load_failed: "Could not load. Check your connection and refresh.",
            retry: "Retry",
            load_more: "Load More Videos",
            loading_more: "Loading more...",
            subscribe: "Subscribe",
            subscribed: "Subscribed",
            download_all: "Download All",
            no_results: "No results. Try a different search.",
            search_filters: ["All", "Videos", "Channels", "Playlists"],
            loading_video: "Loading video...",
            watch_in_browser: "Watch in Browser",
            inspect_formats: "Inspect Exact Formats (yt-dlp)",
            probing_formats: "Probing exact formats with yt-dlp...",
            related_videos: "Related Videos",
            description: "Description",
            show_more: "Show more",
            show_less: "Show less",
            inspecting_url: "Inspecting link with yt-dlp...",
            try_direct_download: "Try Direct Download Anyway",
            exact_formats: "Exact formats",
            downloads_title: "Downloads",
            open_downloads_folder: "Open Downloads Folder",
            tab_all: "All",
            tab_active: "Active",
            tab_completed: "Completed",
            downloads_empty: "Nothing here yet. Downloads you start will appear in this list.",
            status_queued: "Queued",
            status_downloading: "Downloading",
            status_merging: "Merging",
            status_paused: "Paused",
            status_completed: "Completed",
            status_cancelled: "Cancelled",
            status_failed: "Failed",
            merging_message: "Merging video and audio...",
            pause: "Pause",
            resume: "Resume",
            retry_download: "Retry",
            cancel: "Cancel",
            play: "Play",
            open_folder: "Folder",
            remove: "Remove",
            library_title: "Library",
            tab_history: "Watch History",
            tab_subscriptions: "Subscriptions",
            clear_history: "Clear History",
            history_empty: "No watch history yet. Videos you open will appear here.",
            subscriptions_empty: "No subscriptions yet. Subscribe to a channel and it will appear here.",
            unsubscribe: "Unsubscribe",
            history_cleared: "Watch history cleared.",
            unsubscribed: "Unsubscribed.",
            categories: [
                "Trending",
                "Music",
                "Gaming",
                "Tech",
                "News",
                "Sports",
                "Education",
            ],
        }
    }

    pub fn global(cx: &App) -> &Self {
        cx.global::<Self>()
    }

    // Templates with values stay in the catalog too, so word
    // order can change per language.
    pub fn results_for(&self, query: &str) -> String {
        format!("Results for \u{201c}{query}\u{201d}")
    }
    pub fn tab_count(&self, label: &str, count: usize) -> String {
        format!("{label} ({count})")
    }
    pub fn download_telemetry(
        &self,
        pct: f32,
        speed: &str,
        downloaded: &str,
        total: &str,
        eta_secs: u64,
    ) -> String {
        format!("{pct:.1}% \u{b7} {speed} \u{b7} {downloaded} / {total} \u{b7} ETA {eta_secs}s")
    }
    pub fn download_preset(&self, label: &str) -> String {
        format!("Download {label}")
    }
    pub fn subscribers(&self, count: &str) -> String {
        format!("{count} subscribers")
    }
    pub fn likes(&self, count: &str) -> String {
        format!("{count} likes")
    }
    pub fn videos_count(&self, count: usize) -> String {
        format!("{count} videos")
    }
    pub fn stage_home(&self) -> String {
        "Home feed arrives in Phase 9.".to_string()
    }
    pub fn stage_search(&self, query: &str) -> String {
        format!("Search results for “{query}” arrive in Phase 9.")
    }
    pub fn stage_watch(&self, video_id: &str) -> String {
        format!("Watch {video_id} arrives in Phase 10.")
    }
    pub fn stage_external(&self, url: &str) -> String {
        format!("Download options for {url} arrive in Phase 10.")
    }
    pub fn stage_channel(&self, channel_ref: &str) -> String {
        format!("Channel {channel_ref} arrives in Phase 10.")
    }
    pub fn stage_playlist(&self, playlist_id: &str) -> String {
        format!("Playlist {playlist_id} arrives in Phase 10.")
    }
    pub fn stage_downloads(&self) -> String {
        "Downloads arrive in Phase 11.".to_string()
    }
    pub fn stage_library(&self) -> String {
        "Library arrives in Phase 11.".to_string()
    }
    pub fn stage_settings(&self) -> String {
        "Settings arrive in Phase 11.".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_is_complete_and_templates_render() {
        let strings = Strings::en();
        assert!(!strings.app_name.is_empty());
        assert_eq!(strings.categories.len(), 7);
        assert!(strings.stage_search("rust").contains("rust"));
        assert_eq!(Language::from_code("ar"), Language::En);
    }
}
