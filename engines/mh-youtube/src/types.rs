//! Self-contained public types for the YouTube browsing engine.
//!
//! Nothing here references `rustypipe`: the rest of MediaHub only
//! ever sees these types, so the upstream library can be swapped by
//! rewriting `map.rs` alone.

use serde::{Deserialize, Serialize};

/// Home feed categories.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FeedCategory {
    Trending,
    Music,
    Gaming,
    Tech,
    News,
    Sports,
    Education,
}

impl FeedCategory {
    pub const ALL: &'static [FeedCategory] = &[
        FeedCategory::Trending,
        FeedCategory::Music,
        FeedCategory::Gaming,
        FeedCategory::Tech,
        FeedCategory::News,
        FeedCategory::Sports,
        FeedCategory::Education,
    ];

    pub fn label(self) -> &'static str {
        match self {
            FeedCategory::Trending => "Trending",
            FeedCategory::Music => "Music",
            FeedCategory::Gaming => "Gaming",
            FeedCategory::Tech => "Tech",
            FeedCategory::News => "News",
            FeedCategory::Sports => "Sports",
            FeedCategory::Education => "Education",
        }
    }
}

/// Search result filters.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SearchFilter {
    #[default]
    All,
    Videos,
    Channels,
    Playlists,
}

impl SearchFilter {
    pub const ALL: &'static [SearchFilter] = &[
        SearchFilter::All,
        SearchFilter::Videos,
        SearchFilter::Channels,
        SearchFilter::Playlists,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SearchFilter::All => "All",
            SearchFilter::Videos => "Videos",
            SearchFilter::Channels => "Channels",
            SearchFilter::Playlists => "Playlists",
        }
    }
}

/// One video as shown in lists and grids.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoCard {
    pub id: String,
    pub title: String,
    pub channel_name: String,
    pub channel_id: String,
    pub thumbnail_url: String,
    /// Video length in seconds, or `None` when unknown (e.g. `video_details`
    /// responses or live broadcasts). Never uses `0` to mean unknown or live.
    pub duration_secs: Option<u64>,
    pub is_live: bool,
    pub views_text: String,
    pub published_text: String,
    pub watch_url: String,
}

impl VideoCard {
    /// Formatted duration badge (`LIVE`, `M:SS`, `H:MM:SS`, or empty string).
    pub fn duration_label(&self) -> String {
        format_duration(self.duration_secs, self.is_live)
    }
}

/// Full video page data: card, description, counts, related videos.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoInfo {
    pub card: VideoCard,
    pub description: String,
    pub likes_text: Option<String>,
    pub subscriber_count_text: Option<String>,
    pub related: Vec<VideoCard>,
}

/// One mixed search result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SearchItem {
    Video(VideoCard),
    Channel {
        channel_id: String,
        name: String,
        avatar_url: String,
        subscriber_count: Option<String>,
        description: String,
    },
    Playlist {
        playlist_id: String,
        title: String,
        channel_name: String,
        thumbnail_url: String,
        video_count: Option<u64>,
    },
}

/// Channel page data with its latest videos.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelInfo {
    pub channel_id: String,
    pub name: String,
    pub avatar_url: String,
    pub banner_url: Option<String>,
    pub subscriber_count: Option<String>,
    pub description: String,
    pub videos: Vec<VideoCard>,
}

/// Playlist page data with its videos.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaylistInfo {
    pub playlist_id: String,
    pub title: String,
    pub channel_name: String,
    pub video_count: Option<u64>,
    pub videos: Vec<VideoCard>,
}

/// Which InnerTube endpoint a continuation token belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CursorEndpoint {
    Browse,
    Search,
    Next,
    MusicBrowse,
    MusicSearch,
    MusicNext,
}

/// Opaque pagination cursor: pass it back to fetch the next page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageCursor {
    pub ctoken: String,
    pub endpoint: CursorEndpoint,
    pub visitor_data: Option<String>,
}

/// One page of items plus the cursor for the next page, if any.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Paged<T> {
    pub items: Vec<T>,
    pub next_cursor: Option<PageCursor>,
}

impl<T> Paged<T> {
    pub fn empty() -> Self {
        Self {
            items: Vec::new(),
            next_cursor: None,
        }
    }
}

/// Compact count formatting: `950`, `12.4K`, `3.5M`, `1.2B`.
///
/// Promotes boundary values like `999_950` to `1M` instead of `1000K`.
pub fn format_compact_count(n: u64) -> String {
    const UNITS: [(u64, &str); 3] = [(1_000_000_000, "B"), (1_000_000, "M"), (1_000, "K")];
    for (index, &(threshold, suffix)) in UNITS.iter().enumerate() {
        if n >= threshold {
            let scaled = n as f64 / threshold as f64;
            if scaled >= 999.95 && index > 0 {
                let (_, next_suffix) = UNITS[index - 1];
                return format!("1{next_suffix}");
            }
            let text = format!("{scaled:.1}");
            let text = text.strip_suffix(".0").unwrap_or(&text);
            return format!("{text}{suffix}");
        }
    }
    n.to_string()
}

/// Duration formatting: livestreams render as `LIVE`, known VOD durations as
/// `M:SS` or `H:MM:SS`, and unknown VOD durations (`None`) as an empty string.
/// A non-live video never renders as `LIVE`.
pub fn format_duration(secs: Option<u64>, is_live: bool) -> String {
    if is_live {
        return "LIVE".to_string();
    }
    let Some(secs) = secs else {
        return String::new();
    };
    let hours = secs / 3600;
    let minutes = (secs % 3600) / 60;
    let seconds = secs % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}
