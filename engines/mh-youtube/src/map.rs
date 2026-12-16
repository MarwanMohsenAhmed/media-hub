//! Pure conversion helpers from upstream InnerTube models to
//! MediaHub's own types. This module is the only place that knows
//! the upstream model shapes.
//!
//! The same conversions are generated for both backends
//! (`rustypipe` primary, `oxipipe` fallback) from one macro, so a
//! mapping fix applies to both and the fallback can become the
//! primary later without touching callers.

macro_rules! map_module {
    ($name:ident, $krate:ident) => {
        pub mod $name {
            use std::collections::HashSet;

            use $krate::model::{self as rp, paginator};
            use $krate::param::{Country, Language};

            use crate::types::{
                CursorEndpoint, PageCursor, SearchItem, VideoCard, format_compact_count,
            };

            /// Pick the largest thumbnail by pixel area; empty string if none.
            pub fn best_thumbnail_url(thumbs: &[rp::Thumbnail]) -> String {
                thumbs
                    .iter()
                    .max_by_key(|thumb| u64::from(thumb.width) * u64::from(thumb.height))
                    .map(|thumb| thumb.url.clone())
                    .unwrap_or_default()
            }

            /// Format view counts for a video card, falling back to `"LIVE"` only
            /// when the item is an active livestream with no viewer count.
            pub fn format_views_text(view_count: Option<u64>, is_live: bool) -> String {
                match view_count {
                    Some(views) => format!("{} views", format_compact_count(views)),
                    None if is_live => "LIVE".to_string(),
                    None => String::new(),
                }
            }

            /// Convert a rustypipe video list item into a [`VideoCard`].
            pub fn map_video(v: rp::VideoItem) -> VideoCard {
                let thumbnail_url = {
                    let best = best_thumbnail_url(&v.thumbnail);
                    if best.is_empty() {
                        format!("https://i.ytimg.com/vi/{}/hqdefault.jpg", v.id)
                    } else {
                        best
                    }
                };
                let (channel_name, channel_id) = match v.channel {
                    Some(channel) => (channel.name, channel.id),
                    None => (String::new(), String::new()),
                };
                let views_text = format_views_text(v.view_count, v.is_live);
                VideoCard {
                    watch_url: format!("https://www.youtube.com/watch?v={}", v.id),
                    id: v.id,
                    title: v.name,
                    channel_name,
                    channel_id,
                    thumbnail_url,
                    duration_secs: v.duration.map(u64::from),
                    is_live: v.is_live,
                    views_text,
                    published_text: v.publish_date_txt.unwrap_or_default(),
                }
            }

            /// Convert a mixed rustypipe search item into a [`SearchItem`].
            pub fn map_search_item(item: rp::YouTubeItem) -> SearchItem {
                match item {
                    rp::YouTubeItem::Video(video) => SearchItem::Video(map_video(video)),
                    rp::YouTubeItem::Channel(channel) => SearchItem::Channel {
                        channel_id: channel.id,
                        name: channel.name,
                        avatar_url: best_thumbnail_url(&channel.avatar),
                        subscriber_count: channel.subscriber_count.map(format_compact_count),
                        description: channel.short_description,
                    },
                    rp::YouTubeItem::Playlist(playlist) => SearchItem::Playlist {
                        playlist_id: playlist.id,
                        title: playlist.name,
                        channel_name: playlist
                            .channel
                            .map(|channel| channel.name)
                            .unwrap_or_default(),
                        thumbnail_url: best_thumbnail_url(&playlist.thumbnail),
                        video_count: playlist.video_count,
                    },
                }
            }

            /// Drop duplicate video IDs, preserving first-seen order.
            pub fn dedup_videos(items: impl IntoIterator<Item = VideoCard>) -> Vec<VideoCard> {
                let mut seen: HashSet<String> = HashSet::new();
                items
                    .into_iter()
                    .filter(|video| seen.insert(video.id.clone()))
                    .collect()
            }

            /// Convert an upstream continuation endpoint into MediaHub's [`CursorEndpoint`].
            pub fn to_cursor_endpoint(ep: paginator::ContinuationEndpoint) -> CursorEndpoint {
                match ep {
                    paginator::ContinuationEndpoint::Browse => CursorEndpoint::Browse,
                    paginator::ContinuationEndpoint::Search => CursorEndpoint::Search,
                    paginator::ContinuationEndpoint::Next => CursorEndpoint::Next,
                    paginator::ContinuationEndpoint::MusicBrowse => CursorEndpoint::MusicBrowse,
                    paginator::ContinuationEndpoint::MusicSearch => CursorEndpoint::MusicSearch,
                    paginator::ContinuationEndpoint::MusicNext => CursorEndpoint::MusicNext,
                    _ => CursorEndpoint::Browse,
                }
            }

            /// Extract a pagination cursor from a rustypipe paginator, if more
            /// pages exist.
            pub fn to_cursor<T>(paginator: &paginator::Paginator<T>) -> Option<PageCursor> {
                paginator.ctoken.as_ref().map(|ctoken| PageCursor {
                    ctoken: ctoken.clone(),
                    endpoint: to_cursor_endpoint(paginator.endpoint),
                    visitor_data: paginator.visitor_data.clone(),
                })
            }

            /// Convert our cursor endpoint back to rustypipe's.
            pub fn from_cursor_endpoint(ep: CursorEndpoint) -> paginator::ContinuationEndpoint {
                match ep {
                    CursorEndpoint::Browse => paginator::ContinuationEndpoint::Browse,
                    CursorEndpoint::Search => paginator::ContinuationEndpoint::Search,
                    CursorEndpoint::Next => paginator::ContinuationEndpoint::Next,
                    CursorEndpoint::MusicBrowse => paginator::ContinuationEndpoint::MusicBrowse,
                    CursorEndpoint::MusicSearch => paginator::ContinuationEndpoint::MusicSearch,
                    CursorEndpoint::MusicNext => paginator::ContinuationEndpoint::MusicNext,
                }
            }

            /// Parse an ISO 3166-1 country code (case-insensitive) via `FromStr`.
            /// Accepts `"UK"` as an alias for `"GB"`; unknown codes fall back to
            /// `Country::Us` so a bad setting never breaks browsing.
            pub fn parse_country(code: &str) -> Country {
                let normalized = code.trim().to_ascii_uppercase();
                let canonical = match normalized.as_str() {
                    "UK" => "GB",
                    other => other,
                };
                canonical.parse::<Country>().unwrap_or(Country::Us)
            }

            /// Parse an ISO 639-1 / BCP-47 language code (case-insensitive) via
            /// `FromStr`; unknown codes fall back to `Language::En`.
            pub fn parse_language(code: &str) -> Language {
                code.trim()
                    .to_ascii_lowercase()
                    .parse::<Language>()
                    .unwrap_or(Language::En)
            }
        }
    };
}

map_module!(primary, rustypipe);
map_module!(oxi, oxipipe);

pub use primary::*;
