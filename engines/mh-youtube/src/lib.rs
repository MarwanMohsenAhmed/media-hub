//! MediaHub YouTube engine: fast browsing, home feeds, search,
//! video metadata, channels, and playlists via InnerTube.
//!
//! Standalone by design: this crate must never depend on any other
//! workspace crate. Only apps may compose engines together.
//!
//! Two interchangeable backends live behind one API: `rustypipe`
//! (primary) and `oxipipe`, a maintained rustypipe fork with the
//! same API (fallback). Every operation tries the primary first
//! and retries once on the fallback when the primary fails, so an
//! upstream breakage in one library does not take browsing down.
//! After three consecutive primary failures, traffic routes
//! directly to the fallback for 60 seconds before probing the
//! primary again. Either backend can be made primary via
//! [`YouTubeEngine::new_with_primary`], which is how oxipipe can
//! become the default later without changing callers.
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
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use futures_util::FutureExt;
use thiserror::Error;
use tokio::sync::{Mutex, RwLock};

/// Visitor data used when a fresh one cannot be fetched. Prevents an
/// upstream `unwrap()` panic when `music.youtube.com` is unreachable.
/// Never cached persistently: subsequent calls retry fetching a fresh token.
const FALLBACK_VISITOR_DATA: &str = "CgthZVRCd1dkbTlRWSj3v_miBg==";

const VISITOR_DATA_TTL: Duration = Duration::from_secs(30 * 60);
const FEED_CACHE_TTL: Duration = Duration::from_secs(3 * 60);
const VIDEO_CACHE_TTL: Duration = Duration::from_secs(5 * 60);
const VIDEO_CACHE_MAX_ENTRIES: usize = 128;
const FEED_CACHE_MAX_ENTRIES: usize = 32;
const BACKEND_REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
const PRIMARY_FAILURE_THRESHOLD: u32 = 3;
const PRIMARY_COOLDOWN: Duration = Duration::from_secs(60);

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

/// Which InnerTube library serves requests first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackendKind {
    /// ThetaDev's rustypipe (upstream git revision).
    RustyPipe,
    /// Oxistream's oxipipe, a maintained rustypipe fork.
    OxiPipe,
}

type FeedKey = (FeedCategory, String, String);
type FeedCache = HashMap<FeedKey, (Instant, Paged<VideoCard>)>;
type VideoCache = HashMap<String, (Instant, VideoInfo)>;

/// Simple failure-streak cooldown for the primary backend.
///
/// After [`PRIMARY_FAILURE_THRESHOLD`] consecutive primary failures,
/// requests skip the primary and route directly to the fallback for
/// [`PRIMARY_COOLDOWN`] before probing the primary again.
#[derive(Debug, Default)]
struct PrimaryCircuit {
    consecutive_failures: u32,
    cooldown_until: Option<Instant>,
}

impl PrimaryCircuit {
    fn should_skip_primary(&self, now: Instant) -> bool {
        self.cooldown_until.is_some_and(|until| now < until)
    }

    fn record_primary_success(&mut self) {
        self.consecutive_failures = 0;
        self.cooldown_until = None;
    }

    fn record_primary_failure(&mut self, now: Instant) {
        self.consecutive_failures = self.consecutive_failures.saturating_add(1);
        if self.consecutive_failures >= PRIMARY_FAILURE_THRESHOLD {
            self.cooldown_until = Some(now + PRIMARY_COOLDOWN);
        }
    }
}

/// State shared by both backends: configuration, visitor data,
/// HTTP client, caches, and primary-backend circuit breaker.
#[derive(Clone)]
struct Shared {
    config: Arc<RwLock<YouTubeConfig>>,
    visitor_data: Arc<Mutex<Option<(Instant, String)>>>,
    http: reqwest::Client,
    feed_cache: Arc<Mutex<FeedCache>>,
    video_cache: Arc<Mutex<VideoCache>>,
    circuit: Arc<StdMutex<PrimaryCircuit>>,
}

impl Shared {
    async fn locale(&self) -> (String, String) {
        let config = self.config.read().await;
        (config.country.clone(), config.language.clone())
    }

    /// Best visitor data we have: a fresh one fetched lazily from
    /// youtube.com (serialized behind a mutex and cached with a TTL),
    /// or the static fallback constant for this call only when offline.
    async fn visitor_data(&self) -> String {
        self.visitor_data_with(VISITOR_DATA_TTL, || async {
            let response = self
                .http
                .get("https://www.youtube.com/")
                .send()
                .await
                .ok()?;
            let html = response.text().await.ok()?;
            extract_visitor_data_from_html(&html)
        })
        .await
    }

    async fn visitor_data_with<F, Fut>(&self, ttl: Duration, fetch: F) -> String
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Option<String>>,
    {
        let mut guard = self.visitor_data.lock().await;
        if let Some((fetched_at, value)) = guard.as_ref()
            && fetched_at.elapsed() < ttl
        {
            return value.clone();
        }
        match fetch().await {
            Some(value) => {
                *guard = Some((Instant::now(), value.clone()));
                value
            }
            None => FALLBACK_VISITOR_DATA.to_string(),
        }
    }

    async fn get_cached_feed(&self, key: &FeedKey) -> Option<Paged<VideoCard>> {
        let mut cache = self.feed_cache.lock().await;
        if let Some((fetched_at, page)) = cache.get(key) {
            if fetched_at.elapsed() < FEED_CACHE_TTL {
                return Some(page.clone());
            }
            cache.remove(key);
        }
        None
    }

    async fn insert_feed_cache(&self, key: FeedKey, page: Paged<VideoCard>) {
        let mut cache = self.feed_cache.lock().await;
        cache.retain(|_, (fetched_at, _)| fetched_at.elapsed() < FEED_CACHE_TTL);
        if !cache.contains_key(&key)
            && cache.len() >= FEED_CACHE_MAX_ENTRIES
            && let Some(oldest_key) = cache
                .iter()
                .min_by_key(|(_, (fetched_at, _))| *fetched_at)
                .map(|(k, _)| k.clone())
        {
            cache.remove(&oldest_key);
        }
        cache.insert(key, (Instant::now(), page));
    }

    async fn get_cached_video(&self, video_id: &str) -> Option<VideoInfo> {
        let mut cache = self.video_cache.lock().await;
        if let Some((fetched_at, info)) = cache.get(video_id) {
            if fetched_at.elapsed() < VIDEO_CACHE_TTL {
                return Some(info.clone());
            }
            cache.remove(video_id);
        }
        None
    }

    async fn insert_video_cache(&self, video_id: String, info: VideoInfo) {
        let mut cache = self.video_cache.lock().await;
        insert_bounded_cache(
            &mut cache,
            video_id,
            info,
            VIDEO_CACHE_MAX_ENTRIES,
            VIDEO_CACHE_TTL,
        );
    }

    fn should_skip_primary(&self) -> bool {
        self.circuit
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .should_skip_primary(Instant::now())
    }

    fn record_primary_success(&self) {
        self.circuit
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .record_primary_success();
    }

    fn record_primary_failure(&self) {
        self.circuit
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .record_primary_failure(Instant::now());
    }
}

/// Insert into a bounded TTL cache: prune expired entries first, then
/// evict the oldest entry when at capacity.
fn insert_bounded_cache<K, V>(
    cache: &mut HashMap<K, (Instant, V)>,
    key: K,
    value: V,
    max_entries: usize,
    ttl: Duration,
) where
    K: Eq + std::hash::Hash + Clone,
{
    cache.retain(|_, (fetched_at, _)| fetched_at.elapsed() < ttl);
    if !cache.contains_key(&key)
        && cache.len() >= max_entries
        && let Some(oldest_key) = cache
            .iter()
            .min_by_key(|(_, (fetched_at, _))| *fetched_at)
            .map(|(k, _)| k.clone())
    {
        cache.remove(&oldest_key);
    }
    cache.insert(key, (Instant::now(), value));
}

/// One InnerTube backend. Generated for both libraries from a
/// single definition so behavior cannot drift between primary and
/// fallback.
macro_rules! define_backend {
    ($name:ident, $krate:ident, $mapmod:ident) => {
        #[derive(Clone)]
        struct $name {
            client: $krate::client::RustyPipe,
            shared: Shared,
        }

        impl $name {
            async fn query(&self, country: &str, language: &str) -> $krate::client::RustyPipeQuery {
                self.client
                    .query()
                    .country(map::$mapmod::parse_country(country))
                    .lang(map::$mapmod::parse_language(language))
                    .visitor_data(self.shared.visitor_data().await)
            }

            /// Home feed for a category using the caller's snapshotted locale.
            async fn fetch_feed(
                &self,
                category: FeedCategory,
                country: &str,
                language: &str,
            ) -> Result<Paged<VideoCard>, YouTubeError> {
                let query = self.query(country, language).await;
                let week_videos = $krate::param::search_filter::SearchFilter::new()
                    .item_type($krate::param::search_filter::ItemType::Video)
                    .date($krate::param::search_filter::UploadDate::Week);
                let page = match category {
                    FeedCategory::Trending => {
                        // Trending page plus a fresh popular search, merged
                        // and deduplicated; either source alone is enough.
                        let (trending, popular) = tokio::join!(
                            run_panic_safe(query.trending()),
                            run_panic_safe(query.search_filter::<$krate::model::VideoItem, _>(
                                "popular new videos",
                                &week_videos,
                            ),),
                        );
                        let mut videos: Vec<VideoCard> = Vec::new();
                        let mut next_cursor = None;
                        let mut first_error: Option<YouTubeError> = None;
                        match trending {
                            Ok(items) => {
                                videos.extend(items.into_iter().map(map::$mapmod::map_video));
                            }
                            Err(error) => first_error = Some(error),
                        }
                        match popular {
                            Ok(result) => {
                                next_cursor = map::$mapmod::to_cursor(&result.items);
                                videos.extend(
                                    result.items.items.into_iter().map(map::$mapmod::map_video),
                                );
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
                            items: map::$mapmod::dedup_videos(videos),
                            next_cursor,
                        }
                    }
                    other => {
                        let result =
                            run_panic_safe(query.search_filter::<$krate::model::VideoItem, _>(
                                category_query(other),
                                &week_videos,
                            ))
                            .await?;
                        Paged {
                            next_cursor: map::$mapmod::to_cursor(&result.items),
                            items: map::$mapmod::dedup_videos(
                                result.items.items.into_iter().map(map::$mapmod::map_video),
                            ),
                        }
                    }
                };
                Ok(page)
            }

            /// Fetch the next page of videos for a cursor.
            async fn fetch_more_videos(
                &self,
                cursor: &PageCursor,
                country: &str,
                language: &str,
            ) -> Result<Paged<VideoCard>, YouTubeError> {
                let query = self.query(country, language).await;
                let paginator = run_panic_safe(query.continuation::<$krate::model::VideoItem, _>(
                    &cursor.ctoken,
                    map::$mapmod::from_cursor_endpoint(cursor.endpoint),
                    cursor.visitor_data.as_deref(),
                ))
                .await?;
                Ok(Paged {
                    next_cursor: map::$mapmod::to_cursor(&paginator),
                    items: map::$mapmod::dedup_videos(
                        paginator.items.into_iter().map(map::$mapmod::map_video),
                    ),
                })
            }

            /// Fetch the next page of mixed search items for a cursor.
            async fn fetch_more_search(
                &self,
                cursor: &PageCursor,
                country: &str,
                language: &str,
            ) -> Result<Paged<SearchItem>, YouTubeError> {
                let query = self.query(country, language).await;
                let paginator = run_panic_safe(query.continuation::<$krate::model::YouTubeItem, _>(
                    &cursor.ctoken,
                    map::$mapmod::from_cursor_endpoint(cursor.endpoint),
                    cursor.visitor_data.as_deref(),
                ))
                .await?;
                Ok(Paged {
                    next_cursor: map::$mapmod::to_cursor(&paginator),
                    items: paginator
                        .items
                        .into_iter()
                        .map(map::$mapmod::map_search_item)
                        .collect(),
                })
            }

            /// Search YouTube.
            async fn search(
                &self,
                query_text: &str,
                filter: SearchFilter,
                country: &str,
                language: &str,
            ) -> Result<Paged<SearchItem>, YouTubeError> {
                let query = self.query(country, language).await;
                match filter {
                    SearchFilter::All => {
                        let result = run_panic_safe(
                            query.search::<$krate::model::YouTubeItem, _>(query_text),
                        )
                        .await?;
                        Ok(Paged {
                            next_cursor: map::$mapmod::to_cursor(&result.items),
                            items: result
                                .items
                                .items
                                .into_iter()
                                .map(map::$mapmod::map_search_item)
                                .collect(),
                        })
                    }
                    SearchFilter::Videos => {
                        let filter = $krate::param::search_filter::SearchFilter::new()
                            .item_type($krate::param::search_filter::ItemType::Video);
                        let result = run_panic_safe(
                            query.search_filter::<$krate::model::VideoItem, _>(query_text, &filter),
                        )
                        .await?;
                        Ok(Paged {
                            next_cursor: map::$mapmod::to_cursor(&result.items),
                            items: result
                                .items
                                .items
                                .into_iter()
                                .map(|video| SearchItem::Video(map::$mapmod::map_video(video)))
                                .collect(),
                        })
                    }
                    SearchFilter::Channels => {
                        let filter = $krate::param::search_filter::SearchFilter::new()
                            .item_type($krate::param::search_filter::ItemType::Channel);
                        let result =
                            run_panic_safe(query.search_filter::<$krate::model::ChannelItem, _>(
                                query_text, &filter,
                            ))
                            .await?;
                        Ok(Paged {
                            next_cursor: map::$mapmod::to_cursor(&result.items),
                            items: result
                                .items
                                .items
                                .into_iter()
                                .map(|channel| {
                                    map::$mapmod::map_search_item(
                                        $krate::model::YouTubeItem::Channel(channel),
                                    )
                                })
                                .collect(),
                        })
                    }
                    SearchFilter::Playlists => {
                        let filter = $krate::param::search_filter::SearchFilter::new()
                            .item_type($krate::param::search_filter::ItemType::Playlist);
                        let result =
                            run_panic_safe(query.search_filter::<$krate::model::PlaylistItem, _>(
                                query_text, &filter,
                            ))
                            .await?;
                        Ok(Paged {
                            next_cursor: map::$mapmod::to_cursor(&result.items),
                            items: result
                                .items
                                .items
                                .into_iter()
                                .map(|playlist| {
                                    map::$mapmod::map_search_item(
                                        $krate::model::YouTubeItem::Playlist(playlist),
                                    )
                                })
                                .collect(),
                        })
                    }
                }
            }

            /// Video page data. Uses `video_details` only: no player or
            /// stream probing, so it stays instant.
            async fn get_video_info(
                &self,
                video_id: &str,
                country: &str,
                language: &str,
            ) -> Result<VideoInfo, YouTubeError> {
                let query = self.query(country, language).await;
                use $krate::model::richtext::ToPlaintext;
                let details = run_panic_safe(query.video_details(video_id)).await?;
                Ok(VideoInfo {
                    card: VideoCard {
                        watch_url: format!("https://www.youtube.com/watch?v={}", details.id),
                        thumbnail_url: format!(
                            "https://i.ytimg.com/vi/{}/hqdefault.jpg",
                            details.id
                        ),
                        id: details.id,
                        title: details.name,
                        channel_name: details.channel.name,
                        channel_id: details.channel.id,
                        duration_secs: None,
                        is_live: details.is_live,
                        views_text: format!("{} views", format_compact_count(details.view_count)),
                        published_text: details.publish_date_txt.unwrap_or_default(),
                    },
                    description: details.description.to_plaintext(),
                    likes_text: details
                        .like_count
                        .map(|likes| format_compact_count(u64::from(likes))),
                    subscriber_count_text: details
                        .channel
                        .subscriber_count
                        .map(format_compact_count),
                    related: map::$mapmod::dedup_videos(
                        details
                            .recommended
                            .items
                            .into_iter()
                            .map(map::$mapmod::map_video),
                    ),
                })
            }

            /// Channel page by channel ID, `@handle`, or full channel URL,
            /// with a cursor for more videos.
            async fn get_channel(
                &self,
                channel_id_or_handle: &str,
                country: &str,
                language: &str,
            ) -> Result<(ChannelInfo, Option<PageCursor>), YouTubeError> {
                let query = self.query(country, language).await;
                let channel_id = if let Some(url) = channel_resolve_url(channel_id_or_handle) {
                    // RustyPipeQuery is not Copy; clone it for the resolve
                    // call so the original stays usable.
                    let target = run_panic_safe(query.clone().resolve_string(url, true)).await?;
                    match target {
                        $krate::model::UrlTarget::Channel { id } => id,
                        other => {
                            return Err(YouTubeError::Request(format!(
                                "{channel_id_or_handle} did not resolve to a channel: {other}"
                            )));
                        }
                    }
                } else {
                    channel_id_or_handle.to_string()
                };
                let channel = run_panic_safe(query.channel_videos(&channel_id)).await?;
                let cursor = map::$mapmod::to_cursor(&channel.content);
                let banner_url = map::$mapmod::best_thumbnail_url(&channel.banner);
                let channel_id_out = channel.id;
                let channel_name_out = channel.name;
                let videos = map::$mapmod::dedup_videos(
                    channel.content.items.into_iter().map(|item| {
                        let mut card = map::$mapmod::map_video(item);
                        if card.channel_name.is_empty() {
                            card.channel_name = channel_name_out.clone();
                        }
                        if card.channel_id.is_empty() {
                            card.channel_id = channel_id_out.clone();
                        }
                        card
                    }),
                );
                let info = ChannelInfo {
                    channel_id: channel_id_out,
                    name: channel_name_out,
                    avatar_url: map::$mapmod::best_thumbnail_url(&channel.avatar),
                    banner_url: (!banner_url.is_empty()).then_some(banner_url),
                    subscriber_count: channel.subscriber_count.map(format_compact_count),
                    description: channel.description,
                    videos,
                };
                Ok((info, cursor))
            }

            /// Playlist page by playlist ID, with a cursor for more videos.
            async fn get_playlist(
                &self,
                playlist_id: &str,
                country: &str,
                language: &str,
            ) -> Result<(PlaylistInfo, Option<PageCursor>), YouTubeError> {
                let query = self.query(country, language).await;
                let playlist = run_panic_safe(query.playlist(playlist_id)).await?;
                let cursor = map::$mapmod::to_cursor(&playlist.videos);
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
                        .map(map::$mapmod::map_video)
                        .collect(),
                };
                Ok((info, cursor))
            }
        }
    };
}

define_backend!(RustyBackend, rustypipe, primary);
define_backend!(OxiBackend, oxipipe, oxi);

/// A backend instance, whichever library it wraps.
#[derive(Clone)]
enum Backend {
    Rusty(RustyBackend),
    Oxi(OxiBackend),
}

macro_rules! dispatch {
    ($($method:ident($($arg:ident: $ty:ty),*) -> $ret:ty);* $(;)?) => {
        impl Backend {
            $(
                async fn $method(&self, $($arg: $ty),*) -> $ret {
                    match self {
                        Backend::Rusty(backend) => backend.$method($($arg),*).await,
                        Backend::Oxi(backend) => backend.$method($($arg),*).await,
                    }
                }
            )*
        }
    };
}

dispatch! {
    fetch_feed(category: FeedCategory, country: &str, language: &str) -> Result<Paged<VideoCard>, YouTubeError>;
    fetch_more_videos(cursor: &PageCursor, country: &str, language: &str) -> Result<Paged<VideoCard>, YouTubeError>;
    fetch_more_search(cursor: &PageCursor, country: &str, language: &str) -> Result<Paged<SearchItem>, YouTubeError>;
    search(query_text: &str, filter: SearchFilter, country: &str, language: &str) -> Result<Paged<SearchItem>, YouTubeError>;
    get_video_info(video_id: &str, country: &str, language: &str) -> Result<VideoInfo, YouTubeError>;
    get_channel(channel_id_or_handle: &str, country: &str, language: &str) -> Result<(ChannelInfo, Option<PageCursor>), YouTubeError>;
    get_playlist(playlist_id: &str, country: &str, language: &str) -> Result<(PlaylistInfo, Option<PageCursor>), YouTubeError>
}

/// Async YouTube browsing engine with an automatic fallback
/// backend. Cheap to clone: clones share both clients,
/// configuration, visitor data, caches, and circuit-breaker state.
#[derive(Clone)]
pub struct YouTubeEngine {
    primary: Backend,
    fallback: Backend,
    shared: Shared,
}

impl YouTubeEngine {
    /// Engine with rustypipe primary and oxipipe fallback.
    pub fn new(config: YouTubeConfig) -> Result<Self, YouTubeError> {
        Self::new_with_primary(config, BackendKind::RustyPipe)
    }

    /// Engine with the chosen backend primary and the other as
    /// fallback. This is how oxipipe becomes the default later:
    /// one argument, no caller changes.
    pub fn new_with_primary(
        config: YouTubeConfig,
        primary_kind: BackendKind,
    ) -> Result<Self, YouTubeError> {
        std::fs::create_dir_all(&config.cache_dir)?;
        let oxi_dir = config.cache_dir.join("oxipipe");
        std::fs::create_dir_all(&oxi_dir)?;
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(8))
            .user_agent("MediaHub/3.0 (YouTubeEngine)")
            .build()
            .map_err(|error| YouTubeError::Init(error.to_string()))?;
        let shared = Shared {
            config: Arc::new(RwLock::new(config.clone())),
            visitor_data: Arc::new(Mutex::new(None)),
            http,
            feed_cache: Arc::new(Mutex::new(HashMap::new())),
            video_cache: Arc::new(Mutex::new(HashMap::new())),
            circuit: Arc::new(StdMutex::new(PrimaryCircuit::default())),
        };
        let rusty = Backend::Rusty(RustyBackend {
            client: rustypipe::client::RustyPipe::builder()
                .storage_dir(&config.cache_dir)
                .visitor_data(FALLBACK_VISITOR_DATA)
                .timeout(BACKEND_REQUEST_TIMEOUT)
                .no_botguard()
                .build()
                .map_err(|error| YouTubeError::Init(error.to_string()))?,
            shared: shared.clone(),
        });
        let oxi = Backend::Oxi(OxiBackend {
            client: oxipipe::client::RustyPipe::builder()
                .storage_dir(&oxi_dir)
                .visitor_data(FALLBACK_VISITOR_DATA)
                .timeout(BACKEND_REQUEST_TIMEOUT)
                .no_botguard()
                .build()
                .map_err(|error| YouTubeError::Init(error.to_string()))?,
            shared: shared.clone(),
        });
        let (primary, fallback) = match primary_kind {
            BackendKind::RustyPipe => (rusty, oxi),
            BackendKind::OxiPipe => (oxi, rusty),
        };
        Ok(Self {
            primary,
            fallback,
            shared,
        })
    }

    /// Execute an operation with the primary-failure cooldown circuit breaker.
    async fn execute<T, F1, F2, Fut1, Fut2>(
        &self,
        primary: F1,
        fallback: F2,
    ) -> Result<T, YouTubeError>
    where
        F1: FnOnce() -> Fut1,
        F2: FnOnce() -> Fut2,
        Fut1: Future<Output = Result<T, YouTubeError>>,
        Fut2: Future<Output = Result<T, YouTubeError>>,
    {
        if self.shared.should_skip_primary() {
            return fallback().await;
        }
        match primary().await {
            Ok(value) => {
                self.shared.record_primary_success();
                Ok(value)
            }
            Err(primary_error) => {
                self.shared.record_primary_failure();
                match fallback().await {
                    Ok(value) => Ok(value),
                    Err(fallback_error) => Err(YouTubeError::Request(format!(
                        "primary backend failed: {primary_error}; fallback backend failed: {fallback_error}"
                    ))),
                }
            }
        }
    }

    /// Update country/language and clear both feed and video caches so
    /// content refreshes in the new locale.
    pub async fn set_locale(&self, country: impl Into<String>, language: impl Into<String>) {
        {
            let mut config = self.shared.config.write().await;
            config.country = country.into();
            config.language = language.into();
        }
        self.shared.feed_cache.lock().await.clear();
        self.shared.video_cache.lock().await.clear();
    }

    /// Home feed for a category, cached in memory for 3 minutes
    /// per (category, country, language) unless `force_refresh`.
    pub async fn fetch_feed(
        &self,
        category: FeedCategory,
        force_refresh: bool,
    ) -> Result<Paged<VideoCard>, YouTubeError> {
        let (country, language) = self.shared.locale().await;
        let key: FeedKey = (category, country.clone(), language.clone());
        if !force_refresh
            && let Some(page) = self.shared.get_cached_feed(&key).await
        {
            return Ok(page);
        }
        let page = self
            .execute(
                || self.primary.fetch_feed(category, &country, &language),
                || self.fallback.fetch_feed(category, &country, &language),
            )
            .await?;
        self.shared.insert_feed_cache(key, page.clone()).await;
        Ok(page)
    }

    /// Fetch the next page of videos for a cursor.
    pub async fn fetch_more_videos(
        &self,
        cursor: &PageCursor,
    ) -> Result<Paged<VideoCard>, YouTubeError> {
        let (country, language) = self.shared.locale().await;
        self.execute(
            || self.primary.fetch_more_videos(cursor, &country, &language),
            || self.fallback.fetch_more_videos(cursor, &country, &language),
        )
        .await
    }

    /// Fetch the next page of search results for any [`SearchFilter`] variant.
    pub async fn fetch_more_search(
        &self,
        cursor: &PageCursor,
    ) -> Result<Paged<SearchItem>, YouTubeError> {
        let (country, language) = self.shared.locale().await;
        self.execute(
            || self.primary.fetch_more_search(cursor, &country, &language),
            || self.fallback.fetch_more_search(cursor, &country, &language),
        )
        .await
    }

    /// Search YouTube. A blank query returns an empty page without
    /// touching the network (and without engaging the fallback).
    pub async fn search(
        &self,
        query_text: &str,
        filter: SearchFilter,
    ) -> Result<Paged<SearchItem>, YouTubeError> {
        let query_text = query_text.trim();
        if query_text.is_empty() {
            return Ok(Paged::empty());
        }
        let (country, language) = self.shared.locale().await;
        self.execute(
            || self.primary.search(query_text, filter, &country, &language),
            || self.fallback.search(query_text, filter, &country, &language),
        )
        .await
    }

    /// Video page data, cached in memory for 5 minutes (capped at 128
    /// entries). Uses `video_details` only: no player or stream probing,
    /// so it stays instant.
    pub async fn get_video_info(&self, video_id: &str) -> Result<VideoInfo, YouTubeError> {
        let video_id = video_id.trim();
        if video_id.is_empty() {
            return Err(YouTubeError::Request("video_id cannot be empty".to_string()));
        }
        if let Some(info) = self.shared.get_cached_video(video_id).await {
            return Ok(info);
        }
        let (country, language) = self.shared.locale().await;
        let info = self
            .execute(
                || self.primary.get_video_info(video_id, &country, &language),
                || self.fallback.get_video_info(video_id, &country, &language),
            )
            .await?;
        self.shared
            .insert_video_cache(video_id.to_string(), info.clone())
            .await;
        Ok(info)
    }

    /// Channel page by channel ID, `@handle`, or full channel URL,
    /// with a cursor for more videos.
    pub async fn get_channel(
        &self,
        channel_id_or_handle: &str,
    ) -> Result<(ChannelInfo, Option<PageCursor>), YouTubeError> {
        let raw = channel_id_or_handle.trim();
        if raw.is_empty() {
            return Err(YouTubeError::Request(
                "channel_id_or_handle cannot be empty".to_string(),
            ));
        }
        let (country, language) = self.shared.locale().await;
        self.execute(
            || self.primary.get_channel(raw, &country, &language),
            || self.fallback.get_channel(raw, &country, &language),
        )
        .await
    }

    /// Playlist page by playlist ID, with a cursor for more videos.
    pub async fn get_playlist(
        &self,
        playlist_id: &str,
    ) -> Result<(PlaylistInfo, Option<PageCursor>), YouTubeError> {
        let playlist_id = playlist_id.trim();
        if playlist_id.is_empty() {
            return Err(YouTubeError::Request(
                "playlist_id cannot be empty".to_string(),
            ));
        }
        let (country, language) = self.shared.locale().await;
        self.execute(
            || self.primary.get_playlist(playlist_id, &country, &language),
            || self.fallback.get_playlist(playlist_id, &country, &language),
        )
        .await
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

/// Normalize a channel handle, relative path, or full YouTube channel URL
/// into a URL suitable for `resolve_string`. Returns `None` for bare
/// channel IDs (e.g. `UC...`) that can be queried directly.
pub(crate) fn channel_resolve_url(input: &str) -> Option<String> {
    let raw = input.trim();
    if raw.starts_with('@') {
        Some(format!("https://www.youtube.com/{raw}"))
    } else if raw.starts_with("https://") || raw.starts_with("http://") {
        Some(raw.to_string())
    } else if raw.starts_with("youtube.com/")
        || raw.starts_with("www.youtube.com/")
        || raw.starts_with("m.youtube.com/")
    {
        Some(format!("https://{raw}"))
    } else if raw.starts_with("/@")
        || raw.starts_with("/c/")
        || raw.starts_with("/user/")
        || raw.starts_with("/channel/")
    {
        Some(format!("https://www.youtube.com{raw}"))
    } else {
        None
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
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn card(id: &str) -> VideoCard {
        VideoCard {
            id: id.to_string(),
            title: format!("Video {id}"),
            channel_name: String::new(),
            channel_id: String::new(),
            thumbnail_url: String::new(),
            duration_secs: Some(60),
            is_live: false,
            views_text: String::new(),
            published_text: String::new(),
            watch_url: format!("https://www.youtube.com/watch?v={id}"),
        }
    }

    fn video_info(id: &str) -> VideoInfo {
        VideoInfo {
            card: card(id),
            description: format!("Description for {id}"),
            likes_text: None,
            subscriber_count_text: None,
            related: Vec::new(),
        }
    }

    fn temp_engine(primary: BackendKind) -> (YouTubeEngine, PathBuf) {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "mh-youtube-test-{}-{nanos}-{seq}",
            std::process::id()
        ));
        let engine = YouTubeEngine::new_with_primary(
            YouTubeConfig {
                cache_dir: dir.clone(),
                country: "EG".to_string(),
                language: "ar".to_string(),
            },
            primary,
        )
        .unwrap();
        (engine, dir)
    }

    #[test]
    fn format_compact_count_and_boundaries() {
        assert_eq!(format_compact_count(0), "0");
        assert_eq!(format_compact_count(950), "950");
        assert_eq!(format_compact_count(999), "999");
        assert_eq!(format_compact_count(1_000), "1K");
        assert_eq!(format_compact_count(12_400), "12.4K");
        assert_eq!(format_compact_count(999_949), "999.9K");
        assert_eq!(format_compact_count(999_950), "1M");
        assert_eq!(format_compact_count(999_999), "1M");
        assert_eq!(format_compact_count(3_500_000), "3.5M");
        assert_eq!(format_compact_count(999_949_999), "999.9M");
        assert_eq!(format_compact_count(999_950_000), "1B");
        assert_eq!(format_compact_count(1_200_000_000), "1.2B");
    }

    #[test]
    fn format_duration_and_live_mapping() {
        // Livestreams always render as LIVE regardless of duration value.
        assert_eq!(format_duration(None, true), "LIVE");
        assert_eq!(format_duration(Some(0), true), "LIVE");
        assert_eq!(format_duration(Some(120), true), "LIVE");

        // Unknown VOD duration is empty, never LIVE.
        assert_eq!(format_duration(None, false), "");
        // Zero-second VOD renders as 0:00, never LIVE.
        assert_eq!(format_duration(Some(0), false), "0:00");
        assert_eq!(format_duration(Some(5), false), "0:05");
        assert_eq!(format_duration(Some(65), false), "1:05");
        assert_eq!(format_duration(Some(3661), false), "1:01:01");

        // VideoCard::duration_label mirrors format_duration.
        let mut live_card = card("live1");
        live_card.duration_secs = None;
        live_card.is_live = true;
        assert_eq!(live_card.duration_label(), "LIVE");

        let mut unknown_vod = card("vod1");
        unknown_vod.duration_secs = None;
        unknown_vod.is_live = false;
        assert_eq!(unknown_vod.duration_label(), "");

        // Views mapping distinguishes live vs VOD with missing count.
        assert_eq!(map::format_views_text(Some(1_500), false), "1.5K views");
        assert_eq!(map::format_views_text(None, true), "LIVE");
        assert_eq!(map::format_views_text(None, false), "");
    }

    #[test]
    fn parse_country_and_language_via_from_str() {
        use rustypipe::param::{Country, Language};
        assert_eq!(map::parse_country("EG"), Country::Eg);
        assert_eq!(map::parse_country("eg"), Country::Eg);
        assert_eq!(map::parse_country("uk"), Country::Gb);
        assert_eq!(map::parse_country("UK"), Country::Gb);
        assert_eq!(map::parse_country("KW"), Country::Kw);
        assert_eq!(map::parse_country("kr"), Country::Kr);
        assert_eq!(map::parse_country("TR"), Country::Tr);
        assert_eq!(map::parse_country("XX"), Country::Us);
        assert_eq!(map::parse_country(""), Country::Us);

        assert_eq!(map::parse_language("ar"), Language::Ar);
        assert_eq!(map::parse_language("AR"), Language::Ar);
        assert_eq!(map::parse_language("de"), Language::De);
        assert_eq!(map::parse_language("tr"), Language::Tr);
        assert_eq!(map::parse_language("en-US"), Language::En);
        assert_eq!(map::parse_language("xx"), Language::En);
        assert_eq!(map::parse_language(""), Language::En);
    }

    #[test]
    fn cursor_endpoint_round_trip_both_backends() {
        let all = [
            CursorEndpoint::Browse,
            CursorEndpoint::Search,
            CursorEndpoint::Next,
            CursorEndpoint::MusicBrowse,
            CursorEndpoint::MusicSearch,
            CursorEndpoint::MusicNext,
        ];
        for endpoint in all {
            let rp_ep = map::primary::from_cursor_endpoint(endpoint);
            assert_eq!(map::primary::to_cursor_endpoint(rp_ep), endpoint);

            let oxi_ep = map::oxi::from_cursor_endpoint(endpoint);
            assert_eq!(map::oxi::to_cursor_endpoint(oxi_ep), endpoint);
        }
    }

    #[test]
    fn dedup_videos_preserves_first_seen_order() {
        let deduped = map::dedup_videos([card("a"), card("b"), card("a"), card("c"), card("b")]);
        let ids: Vec<&str> = deduped.iter().map(|video| video.id.as_str()).collect();
        assert_eq!(ids, ["a", "b", "c"]);
    }

    #[test]
    fn channel_resolve_url_handles_handles_urls_and_ids() {
        assert_eq!(
            channel_resolve_url("@veritasium").as_deref(),
            Some("https://www.youtube.com/@veritasium")
        );
        assert_eq!(
            channel_resolve_url("https://www.youtube.com/@veritasium").as_deref(),
            Some("https://www.youtube.com/@veritasium")
        );
        assert_eq!(
            channel_resolve_url("https://youtube.com/c/Veritasium").as_deref(),
            Some("https://youtube.com/c/Veritasium")
        );
        assert_eq!(
            channel_resolve_url("youtube.com/@veritasium").as_deref(),
            Some("https://youtube.com/@veritasium")
        );
        assert_eq!(
            channel_resolve_url("/channel/UCHnyfMqiRRG1u-2MsSQLbXA").as_deref(),
            Some("https://www.youtube.com/channel/UCHnyfMqiRRG1u-2MsSQLbXA")
        );
        assert_eq!(channel_resolve_url("UCHnyfMqiRRG1u-2MsSQLbXA"), None);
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
    async fn visitor_data_never_pins_fallback_and_respects_ttl() {
        let (engine, dir) = temp_engine(BackendKind::RustyPipe);
        let calls = Arc::new(AtomicUsize::new(0));

        // First attempt fails -> returns fallback but does NOT cache it.
        let c1 = calls.clone();
        let v1 = engine
            .shared
            .visitor_data_with(Duration::from_secs(60), move || async move {
                c1.fetch_add(1, Ordering::SeqCst);
                None
            })
            .await;
        assert_eq!(v1, FALLBACK_VISITOR_DATA);
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // Second attempt succeeds -> caches real token.
        let c2 = calls.clone();
        let v2 = engine
            .shared
            .visitor_data_with(Duration::from_secs(60), move || async move {
                c2.fetch_add(1, Ordering::SeqCst);
                Some("FRESH_TOKEN_1".to_string())
            })
            .await;
        assert_eq!(v2, "FRESH_TOKEN_1");
        assert_eq!(calls.load(Ordering::SeqCst), 2);

        // Third attempt within TTL -> hits cache without calling fetcher.
        let c3 = calls.clone();
        let v3 = engine
            .shared
            .visitor_data_with(Duration::from_secs(60), move || async move {
                c3.fetch_add(1, Ordering::SeqCst);
                Some("SHOULD_NOT_RUN".to_string())
            })
            .await;
        assert_eq!(v3, "FRESH_TOKEN_1");
        assert_eq!(calls.load(Ordering::SeqCst), 2);

        // Expired TTL -> re-fetches and updates cache.
        let c4 = calls.clone();
        let v4 = engine
            .shared
            .visitor_data_with(Duration::ZERO, move || async move {
                c4.fetch_add(1, Ordering::SeqCst);
                Some("FRESH_TOKEN_2".to_string())
            })
            .await;
        assert_eq!(v4, "FRESH_TOKEN_2");
        assert_eq!(calls.load(Ordering::SeqCst), 3);

        drop(engine);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn cache_ttl_bounds_and_locale_invalidation() {
        let (engine, dir) = temp_engine(BackendKind::OxiPipe);

        // Feed cache hit + locale invalidation.
        let feed_key: FeedKey = (FeedCategory::Tech, "EG".to_string(), "ar".to_string());
        engine
            .shared
            .insert_feed_cache(
                feed_key.clone(),
                Paged {
                    items: vec![card("v1")],
                    next_cursor: None,
                },
            )
            .await;
        assert!(engine.shared.get_cached_feed(&feed_key).await.is_some());

        // Video cache hit + bounded eviction at VIDEO_CACHE_MAX_ENTRIES.
        for i in 0..(VIDEO_CACHE_MAX_ENTRIES + 5) {
            let id = format!("vid-{i}");
            engine
                .shared
                .insert_video_cache(id.clone(), video_info(&id))
                .await;
        }
        assert_eq!(
            engine.shared.video_cache.lock().await.len(),
            VIDEO_CACHE_MAX_ENTRIES
        );

        // Expired entry is treated as a miss and removed.
        {
            let mut cache = engine.shared.video_cache.lock().await;
            cache.insert(
                "expired".to_string(),
                (
                    Instant::now() - VIDEO_CACHE_TTL - Duration::from_secs(1),
                    video_info("expired"),
                ),
            );
        }
        assert!(engine.shared.get_cached_video("expired").await.is_none());

        // set_locale clears BOTH feed_cache and video_cache.
        engine.set_locale("US", "en").await;
        assert!(engine.shared.feed_cache.lock().await.is_empty());
        assert!(engine.shared.video_cache.lock().await.is_empty());

        drop(engine);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn primary_circuit_cooldown_lifecycle() {
        let mut circuit = PrimaryCircuit::default();
        let t0 = Instant::now();

        assert!(!circuit.should_skip_primary(t0));
        circuit.record_primary_failure(t0);
        circuit.record_primary_failure(t0);
        assert!(!circuit.should_skip_primary(t0));

        // 3rd consecutive failure opens 60s cooldown.
        circuit.record_primary_failure(t0);
        assert!(circuit.should_skip_primary(t0));
        assert!(circuit.should_skip_primary(t0 + Duration::from_secs(59)));

        // After 60s, primary is probed again.
        let t_after = t0 + PRIMARY_COOLDOWN;
        assert!(!circuit.should_skip_primary(t_after));

        // A probe failure immediately re-opens cooldown.
        circuit.record_primary_failure(t_after);
        assert!(circuit.should_skip_primary(t_after + Duration::from_secs(1)));

        // A probe success resets the circuit.
        circuit.record_primary_success();
        assert!(!circuit.should_skip_primary(t_after + Duration::from_secs(1)));
        assert_eq!(circuit.consecutive_failures, 0);
    }

    #[tokio::test]
    async fn engine_execute_skips_primary_during_cooldown() {
        let (engine, dir) = temp_engine(BackendKind::RustyPipe);
        let primary_hits = Arc::new(AtomicUsize::new(0));
        let fallback_hits = Arc::new(AtomicUsize::new(0));

        // 3 primary failures trip the circuit; fallback succeeds each time.
        for _ in 0..PRIMARY_FAILURE_THRESHOLD {
            let p = primary_hits.clone();
            let f = fallback_hits.clone();
            let res: Result<u32, YouTubeError> = engine
                .execute(
                    move || async move {
                        p.fetch_add(1, Ordering::SeqCst);
                        Err(YouTubeError::Request("primary down".into()))
                    },
                    move || async move {
                        f.fetch_add(1, Ordering::SeqCst);
                        Ok(42)
                    },
                )
                .await;
            assert_eq!(res.unwrap(), 42);
        }
        assert_eq!(primary_hits.load(Ordering::SeqCst), 3);
        assert_eq!(fallback_hits.load(Ordering::SeqCst), 3);

        // 4th call during cooldown bypasses primary completely.
        let p = primary_hits.clone();
        let f = fallback_hits.clone();
        let res: Result<u32, YouTubeError> = engine
            .execute(
                move || async move {
                    p.fetch_add(1, Ordering::SeqCst);
                    Ok(99)
                },
                move || async move {
                    f.fetch_add(1, Ordering::SeqCst);
                    Ok(42)
                },
            )
            .await;
        assert_eq!(res.unwrap(), 42);
        assert_eq!(primary_hits.load(Ordering::SeqCst), 3);
        assert_eq!(fallback_hits.load(Ordering::SeqCst), 4);

        drop(engine);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn empty_input_guards_and_offline_init() {
        let (engine, dir) = temp_engine(BackendKind::RustyPipe);
        engine.set_locale("US", "en").await;

        let page = engine.search("   ", SearchFilter::All).await.unwrap();
        assert!(page.items.is_empty());
        assert!(page.next_cursor.is_none());

        assert!(engine.get_video_info("   ").await.is_err());
        assert!(engine.get_channel("").await.is_err());
        assert!(engine.get_playlist(" \t ").await.is_err());

        drop(engine);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn execute_retries_on_fallback_and_reports_both_errors() {
        let (engine, dir) = temp_engine(BackendKind::RustyPipe);
        let ok: Result<u32, YouTubeError> = engine
            .execute(
                || async { Err(YouTubeError::Request("primary down".into())) },
                || async { Ok(7) },
            )
            .await;
        assert_eq!(ok.unwrap(), 7);

        let both: Result<u32, YouTubeError> = engine
            .execute(
                || async { Err(YouTubeError::Request("primary down".into())) },
                || async { Err(YouTubeError::PanicRecovered("fallback exploded".into())) },
            )
            .await;
        let message = both.unwrap_err().to_string();
        assert!(message.contains("primary down"), "{message}");
        assert!(message.contains("fallback exploded"), "{message}");

        drop(engine);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
