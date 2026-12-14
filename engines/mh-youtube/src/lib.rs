//! MediaHub YouTube engine: fast browsing, home feeds, search,
//! video metadata, channels, and playlists via `rustypipe`
//! (InnerTube).
//!
//! Standalone by design: this crate must never depend on any other
//! workspace crate. Only apps may compose engines together.
//!
//! Browsing only: no `yt-dlp`, no `ffmpeg`, no stream-URL probing.
//! Downloading lives in the downloader engine. Metadata, search,
//! and channel listing are not gated by the PO-token/SABR checks
//! that protect stream URLs, which keeps this engine comparatively
//! stable; every upstream call is still panic-guarded and cached.

pub mod map;
pub mod types;

pub use types::{
    ChannelInfo, CursorEndpoint, FeedCategory, PageCursor, Paged, PlaylistInfo, SearchFilter,
    SearchItem, VideoCard, VideoInfo, format_compact_count, format_duration,
};

use std::collections::HashMap;
use std::future::Future;
use std::panic::AssertUnwindSafe;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures_util::FutureExt;
use rustypipe::client::{RustyPipe, RustyPipeQuery};
use rustypipe::model::{self as rp, richtext::ToPlaintext};
use rustypipe::param::search_filter::{ItemType, SearchFilter as RpSearchFilter, UploadDate};
use thiserror::Error;
use tokio::sync::{Mutex, RwLock};

/// Visitor data used until a fresh one is fetched. Prevents an
/// upstream `unwrap()` panic in rustypipe 0.11.4 when
/// `music.youtube.com` is unreachable.
const FALLBACK_VISITOR_DATA: &str = "CgthZVRCd1dkbTlRWSj3v_miBg==";

const FEED_CACHE_TTL: Duration = Duration::from_secs(3 * 60);
const VIDEO_CACHE_TTL: Duration = Duration::from_secs(5 * 60);

/// Errors from the YouTube browsing engine.
#[derive(Debug, Error)]
pub enum YouTubeError {
    #[error("YouTube engine initialization failed: {0}")]
    Init(String),
    #[error("YouTube request failed: {0}")]
    Request(String),
    #[error("recovered from an upstream parser panic: {0}")]
    PanicRecovered(String),
    #[error("file error: {0}")]
    Io(#[from] std::io::Error),
}

/// Engine configuration: cache directory and locale.
#[derive(Debug, Clone)]
pub struct YouTubeConfig {
    pub cache_dir: PathBuf,
    pub country: String,
    pub language: String,
}

impl Default for YouTubeConfig {
    fn default() -> Self {
        Self {
            cache_dir: std::env::temp_dir().join("mediahub-v3").join("rustypipe"),
            country: "US".to_string(),
            language: "en".to_string(),
        }
    }
}

type FeedKey = (FeedCategory, String, String);
type FeedCache = HashMap<FeedKey, (Instant, Paged<VideoCard>)>;
type VideoCache = HashMap<String, (Instant, VideoInfo)>;

/// Async YouTube browsing engine. Cheap to clone: clones share the
/// client, configuration, visitor data, and caches.
#[derive(Clone)]
pub struct YouTubeEngine {
    rp: RustyPipe,
    config: Arc<RwLock<YouTubeConfig>>,
    visitor_data: Arc<RwLock<Option<String>>>,
    http: reqwest::Client,
    feed_cache: Arc<Mutex<FeedCache>>,
    video_cache: Arc<Mutex<VideoCache>>,
}

impl YouTubeEngine {
    pub fn new(config: YouTubeConfig) -> Result<Self, YouTubeError> {
        std::fs::create_dir_all(&config.cache_dir)?;
        let rp = RustyPipe::builder()
            .storage_dir(&config.cache_dir)
            .visitor_data(FALLBACK_VISITOR_DATA)
            .no_botguard()
            .build()
            .map_err(|error| YouTubeError::Init(error.to_string()))?;
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(8))
            .user_agent("MediaHub/3.0 (YouTubeEngine)")
            .build()
            .map_err(|error| YouTubeError::Init(error.to_string()))?;
        Ok(Self {
            rp,
            config: Arc::new(RwLock::new(config)),
            visitor_data: Arc::new(RwLock::new(None)),
            http,
            feed_cache: Arc::new(Mutex::new(HashMap::new())),
            video_cache: Arc::new(Mutex::new(HashMap::new())),
        })
    }

    /// Update country/language and clear the feed cache so content
    /// refreshes in the new locale.
    pub async fn set_locale(&self, country: impl Into<String>, language: impl Into<String>) {
        {
            let mut config = self.config.write().await;
            config.country = country.into();
            config.language = language.into();
        }
        self.feed_cache.lock().await.clear();
    }

    /// Home feed for a category, cached in memory for 3 minutes
    /// per (category, country, language) unless `force_refresh`.
    pub async fn fetch_feed(
        &self,
        category: FeedCategory,
        force_refresh: bool,
    ) -> Result<Paged<VideoCard>, YouTubeError> {
        let (country, language) = {
            let config = self.config.read().await;
            (config.country.clone(), config.language.clone())
        };
        let key: FeedKey = (category, country, language);
        if !force_refresh
            && let Some((fetched_at, page)) = self.feed_cache.lock().await.get(&key)
            && fetched_at.elapsed() < FEED_CACHE_TTL
        {
            return Ok(page.clone());
        }

        let query = self.query().await;
        let week_videos = RpSearchFilter::new()
            .item_type(ItemType::Video)
            .date(UploadDate::Week);
        let page = match category {
            FeedCategory::Trending => {
                // Trending page plus a fresh popular search, merged
                // and deduplicated; either source alone is enough.
                let (trending, popular) = tokio::join!(
                    run_panic_safe(query.trending()),
                    run_panic_safe(
                        query
                            .search_filter::<rp::VideoItem, _>("popular new videos", &week_videos,),
                    ),
                );
                let mut videos: Vec<VideoCard> = Vec::new();
                let mut next_cursor = None;
                let mut first_error: Option<YouTubeError> = None;
                match trending {
                    Ok(items) => {
                        videos.extend(items.into_iter().map(map::map_video));
                    }
                    Err(error) => first_error = Some(error),
                }
                match popular {
                    Ok(result) => {
                        next_cursor = map::to_cursor(&result.items);
                        videos.extend(result.items.items.into_iter().map(map::map_video));
                    }
                    Err(error) => {
                        if first_error.is_none() {
                            first_error = Some(error);
                        }
                    }
                }
                if videos.is_empty()
                    && let Some(error) = first_error
                {
                    return Err(error);
                }
                Paged {
                    items: map::dedup_videos(videos),
                    next_cursor,
                }
            }
            other => {
                let result = run_panic_safe(
                    query.search_filter::<rp::VideoItem, _>(category_query(other), &week_videos),
                )
                .await?;
                Paged {
                    next_cursor: map::to_cursor(&result.items),
                    items: map::dedup_videos(result.items.items.into_iter().map(map::map_video)),
                }
            }
        };

        self.feed_cache
            .lock()
            .await
            .insert(key, (Instant::now(), page.clone()));
        Ok(page)
    }

    /// Fetch the next page of videos for a cursor.
    pub async fn fetch_more_videos(
        &self,
        cursor: &PageCursor,
    ) -> Result<Paged<VideoCard>, YouTubeError> {
        let query = self.query().await;
        let paginator = run_panic_safe(query.continuation::<rp::VideoItem, _>(
            &cursor.ctoken,
            map::from_cursor_endpoint(cursor.endpoint),
            cursor.visitor_data.as_deref(),
        ))
        .await?;
        Ok(Paged {
            next_cursor: map::to_cursor(&paginator),
            items: map::dedup_videos(paginator.items.into_iter().map(map::map_video)),
        })
    }

    /// Search YouTube. A blank query returns an empty page without
    /// touching the network.
    pub async fn search(
        &self,
        query_text: &str,
        filter: SearchFilter,
    ) -> Result<Paged<SearchItem>, YouTubeError> {
        let query_text = query_text.trim();
        if query_text.is_empty() {
            return Ok(Paged::empty());
        }
        let query = self.query().await;
        match filter {
            SearchFilter::All => {
                let result = run_panic_safe(query.search::<rp::YouTubeItem, _>(query_text)).await?;
                Ok(Paged {
                    next_cursor: map::to_cursor(&result.items),
                    items: result
                        .items
                        .items
                        .into_iter()
                        .map(map::map_search_item)
                        .collect(),
                })
            }
            SearchFilter::Videos => {
                let filter = RpSearchFilter::new().item_type(ItemType::Video);
                let result =
                    run_panic_safe(query.search_filter::<rp::VideoItem, _>(query_text, &filter))
                        .await?;
                Ok(Paged {
                    next_cursor: map::to_cursor(&result.items),
                    items: result
                        .items
                        .items
                        .into_iter()
                        .map(|video| SearchItem::Video(map::map_video(video)))
                        .collect(),
                })
            }
            SearchFilter::Channels => {
                let filter = RpSearchFilter::new().item_type(ItemType::Channel);
                let result =
                    run_panic_safe(query.search_filter::<rp::ChannelItem, _>(query_text, &filter))
                        .await?;
                Ok(Paged {
                    next_cursor: map::to_cursor(&result.items),
                    items: result
                        .items
                        .items
                        .into_iter()
                        .map(|channel| map::map_search_item(rp::YouTubeItem::Channel(channel)))
                        .collect(),
                })
            }
            SearchFilter::Playlists => {
                let filter = RpSearchFilter::new().item_type(ItemType::Playlist);
                let result =
                    run_panic_safe(query.search_filter::<rp::PlaylistItem, _>(query_text, &filter))
                        .await?;
                Ok(Paged {
                    next_cursor: map::to_cursor(&result.items),
                    items: result
                        .items
                        .items
                        .into_iter()
                        .map(|playlist| map::map_search_item(rp::YouTubeItem::Playlist(playlist)))
                        .collect(),
                })
            }
        }
    }

    /// Video page data, cached in memory for 5 minutes. Uses
    /// `video_details` only: no player or stream probing, so it
    /// stays instant.
    pub async fn get_video_info(&self, video_id: &str) -> Result<VideoInfo, YouTubeError> {
        let video_id = video_id.trim();
        if let Some((fetched_at, info)) = self.video_cache.lock().await.get(video_id)
            && fetched_at.elapsed() < VIDEO_CACHE_TTL
        {
            return Ok(info.clone());
        }
        let query = self.query().await;
        let details = run_panic_safe(query.video_details(video_id)).await?;
        let info = VideoInfo {
            card: VideoCard {
                watch_url: format!("https://www.youtube.com/watch?v={}", details.id),
                thumbnail_url: format!("https://i.ytimg.com/vi/{}/hqdefault.jpg", details.id),
                id: details.id,
                title: details.name,
                channel_name: details.channel.name,
                channel_id: details.channel.id,
                duration_secs: 0,
                views_text: format!("{} views", format_compact_count(details.view_count)),
                published_text: details.publish_date_txt.unwrap_or_default(),
            },
            description: details.description.to_plaintext(),
            likes_text: details
                .like_count
                .map(|likes| format_compact_count(u64::from(likes))),
            subscriber_count_text: details.channel.subscriber_count.map(format_compact_count),
            related: map::dedup_videos(details.recommended.items.into_iter().map(map::map_video)),
        };
        self.video_cache
            .lock()
            .await
            .insert(video_id.to_string(), (Instant::now(), info.clone()));
        Ok(info)
    }

    /// Channel page by channel ID or `@handle`, with a cursor for
    /// more videos.
    pub async fn get_channel(
        &self,
        channel_id_or_handle: &str,
    ) -> Result<(ChannelInfo, Option<PageCursor>), YouTubeError> {
        let raw = channel_id_or_handle.trim();
        let query = self.query().await;
        let channel_id = if raw.starts_with('@') {
            // RustyPipeQuery is not Copy; clone it for the resolve
            // call so the original stays usable.
            let target = run_panic_safe(
                query
                    .clone()
                    .resolve_string(format!("https://www.youtube.com/{raw}"), true),
            )
            .await?;
            match target {
                rp::UrlTarget::Channel { id } => id,
                other => {
                    return Err(YouTubeError::Request(format!(
                        "{raw} did not resolve to a channel: {other}"
                    )));
                }
            }
        } else {
            raw.to_string()
        };
        let channel = run_panic_safe(query.channel_videos(&channel_id)).await?;
        let cursor = map::to_cursor(&channel.content);
        let banner_url = map::best_thumbnail_url(&channel.banner);
        let info = ChannelInfo {
            channel_id: channel.id,
            name: channel.name,
            avatar_url: map::best_thumbnail_url(&channel.avatar),
            banner_url: (!banner_url.is_empty()).then_some(banner_url),
            subscriber_count: channel.subscriber_count.map(format_compact_count),
            description: channel.description,
            videos: map::dedup_videos(channel.content.items.into_iter().map(map::map_video)),
        };
        Ok((info, cursor))
    }

    /// Playlist page by playlist ID, with a cursor for more videos.
    pub async fn get_playlist(
        &self,
        playlist_id: &str,
    ) -> Result<(PlaylistInfo, Option<PageCursor>), YouTubeError> {
        let query = self.query().await;
        let playlist = run_panic_safe(query.playlist(playlist_id.trim())).await?;
        let cursor = map::to_cursor(&playlist.videos);
        let info = PlaylistInfo {
            playlist_id: playlist.id,
            title: playlist.name,
            channel_name: playlist
                .channel
                .map(|channel| channel.name)
                .unwrap_or_default(),
            video_count: Some(playlist.video_count),
            videos: playlist
                .videos
                .items
                .into_iter()
                .map(map::map_video)
                .collect(),
        };
        Ok((info, cursor))
    }

    /// Build a locale-aware query with the best visitor data we
    /// have: a fresh one fetched lazily from youtube.com, or the
    /// fallback constant when offline or blocked.
    async fn query(&self) -> RustyPipeQuery {
        let (country, language) = {
            let config = self.config.read().await;
            (config.country.clone(), config.language.clone())
        };
        self.rp
            .query()
            .country(map::parse_country(&country))
            .lang(map::parse_language(&language))
            .visitor_data(self.visitor_data().await)
    }

    async fn visitor_data(&self) -> String {
        if let Some(cached) = self.visitor_data.read().await.clone() {
            return cached;
        }
        let fetched = self.fetch_visitor_data().await;
        let value = fetched.unwrap_or_else(|| FALLBACK_VISITOR_DATA.to_string());
        *self.visitor_data.write().await = Some(value.clone());
        value
    }

    async fn fetch_visitor_data(&self) -> Option<String> {
        let response = self
            .http
            .get("https://www.youtube.com/")
            .send()
            .await
            .ok()?;
        let html = response.text().await.ok()?;
        extract_visitor_data_from_html(&html)
    }
}

fn category_query(category: FeedCategory) -> &'static str {
    match category {
        FeedCategory::Trending => "popular new videos",
        FeedCategory::Music => "new music videos",
        FeedCategory::Gaming => "new gaming videos",
        FeedCategory::Tech => "new technology videos",
        FeedCategory::News => "breaking news today",
        FeedCategory::Sports => "sports highlights today",
        FeedCategory::Education => "educational videos",
    }
}

/// Extract `"visitorData":"..."` from YouTube homepage HTML.
/// Returns `None` when the marker is missing or the value is empty.
pub(crate) fn extract_visitor_data_from_html(html: &str) -> Option<String> {
    const MARKER: &str = "\"visitorData\":\"";
    let start = html.find(MARKER)? + MARKER.len();
    let rest = &html[start..];
    let end = rest.find('"')?;
    let value = &rest[..end];
    (!value.is_empty()).then(|| value.to_string())
}

/// Run an upstream future so a parser panic becomes
/// [`YouTubeError::PanicRecovered`] instead of crashing the app.
pub(crate) async fn run_panic_safe<T, E, F>(fut: F) -> Result<T, YouTubeError>
where
    F: Future<Output = Result<T, E>>,
    E: std::fmt::Display,
{
    match AssertUnwindSafe(fut).catch_unwind().await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => Err(YouTubeError::Request(error.to_string())),
        Err(payload) => {
            let message = if let Some(text) = payload.downcast_ref::<&str>() {
                (*text).to_string()
            } else if let Some(text) = payload.downcast_ref::<String>() {
                text.clone()
            } else {
                "unknown upstream panic".to_string()
            };
            Err(YouTubeError::PanicRecovered(message))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(id: &str) -> VideoCard {
        VideoCard {
            id: id.to_string(),
            title: format!("Video {id}"),
            channel_name: String::new(),
            channel_id: String::new(),
            thumbnail_url: String::new(),
            duration_secs: 60,
            views_text: String::new(),
            published_text: String::new(),
            watch_url: format!("https://www.youtube.com/watch?v={id}"),
        }
    }

    #[test]
    fn format_helpers() {
        assert_eq!(format_compact_count(0), "0");
        assert_eq!(format_compact_count(950), "950");
        assert_eq!(format_compact_count(1_000), "1K");
        assert_eq!(format_compact_count(12_400), "12.4K");
        assert_eq!(format_compact_count(3_500_000), "3.5M");
        assert_eq!(format_compact_count(1_200_000_000), "1.2B");

        assert_eq!(format_duration(0), "LIVE");
        assert_eq!(format_duration(5), "0:05");
        assert_eq!(format_duration(65), "1:05");
        assert_eq!(format_duration(3661), "1:01:01");
    }

    #[test]
    fn parse_country_and_language_with_fallbacks() {
        use rustypipe::param::{Country, Language};
        assert_eq!(map::parse_country("EG"), Country::Eg);
        assert_eq!(map::parse_country("eg"), Country::Eg);
        assert_eq!(map::parse_country("uk"), Country::Gb);
        assert_eq!(map::parse_country("XX"), Country::Us);
        assert_eq!(map::parse_country(""), Country::Us);

        assert_eq!(map::parse_language("ar"), Language::Ar);
        assert_eq!(map::parse_language("AR"), Language::Ar);
        assert_eq!(map::parse_language("de"), Language::De);
        assert_eq!(map::parse_language("xx"), Language::En);
        assert_eq!(map::parse_language(""), Language::En);
    }

    #[test]
    fn dedup_videos_preserves_first_seen_order() {
        let deduped = map::dedup_videos([card("a"), card("b"), card("a"), card("c"), card("b")]);
        let ids: Vec<&str> = deduped.iter().map(|video| video.id.as_str()).collect();
        assert_eq!(ids, ["a", "b", "c"]);
    }

    #[test]
    fn extract_visitor_data_from_html_cases() {
        assert_eq!(
            extract_visitor_data_from_html(
                r#"{"visitorData":"CgthZVRCd1dkbTlRWSj3v_miBg==","x":1}"#
            ),
            Some("CgthZVRCd1dkbTlRWSj3v_miBg==".to_string())
        );
        assert_eq!(
            extract_visitor_data_from_html(r#"{"visitorData":""}"#),
            None
        );
        assert_eq!(extract_visitor_data_from_html("<html>nope</html>"), None);
    }

    #[tokio::test]
    async fn run_panic_safe_recovers_from_panic() {
        let result: Result<(), YouTubeError> = run_panic_safe(async {
            panic!("upstream parser exploded");
            #[allow(unreachable_code)]
            Ok::<(), std::io::Error>(())
        })
        .await;
        assert!(matches!(
            result,
            Err(YouTubeError::PanicRecovered(message))
                if message.contains("upstream parser exploded")
        ));
    }

    #[tokio::test]
    async fn initializes_engine_offline_and_blank_search_skips_network() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("mh-youtube-test-{}-{nanos}", std::process::id()));
        let engine = YouTubeEngine::new(YouTubeConfig {
            cache_dir: dir.clone(),
            country: "EG".to_string(),
            language: "ar".to_string(),
        })
        .unwrap();
        engine.set_locale("US", "en").await;
        let page = engine.search("   ", SearchFilter::All).await.unwrap();
        assert!(page.items.is_empty());
        assert!(page.next_cursor.is_none());
        drop(engine);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
