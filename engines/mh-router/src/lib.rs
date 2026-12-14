//! MediaHub router engine: fast classification of omni-bar and CLI input.
//!
//! Standalone by design: this crate must never depend on any other
//! workspace crate. Only apps may compose engines together.
//!
//! Parsing is zero-regex and allocation-light so it can run on every
//! keystroke: borrowed string scans first, one URL parse only when the
//! input actually looks like a link.

use serde::{Deserialize, Serialize};
use url::Url;

/// A media platform recognized from a URL host or file extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Platform {
    YouTube,
    TikTok,
    Instagram,
    TwitterX,
    Twitch,
    Vimeo,
    SoundCloud,
    Facebook,
    DirectMedia,
    GenericWeb,
}

impl Platform {
    /// Clean user-facing name for badges, lists, and download cards.
    pub fn label(self) -> &'static str {
        match self {
            Platform::YouTube => "YouTube",
            Platform::TikTok => "TikTok",
            Platform::Instagram => "Instagram",
            Platform::TwitterX => "X / Twitter",
            Platform::Twitch => "Twitch",
            Platform::Vimeo => "Vimeo",
            Platform::SoundCloud => "SoundCloud",
            Platform::Facebook => "Facebook",
            Platform::DirectMedia => "Direct Media",
            Platform::GenericWeb => "Generic Web",
        }
    }
}

/// What the user most likely wants, decided from one line of input.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RouteIntent {
    Empty,
    YouTubeVideo { video_id: String, url: String },
    YouTubePlaylist { playlist_id: String, url: String },
    YouTubeChannel { channel_ref: String, url: String },
    ExternalMediaUrl { url: String, platform: Platform },
    SearchQuery(String),
}

/// Classify one line of omni-bar or CLI input.
///
/// Plain words are always a search, even an 11-character word such as
/// `"programming"`: a bare YouTube ID is only accepted by
/// [`extract_youtube_video_id`], never guessed here.
pub fn classify(input: &str) -> RouteIntent {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return RouteIntent::Empty;
    }

    if has_http_scheme(trimmed) {
        return match Url::parse(trimmed) {
            Ok(url) => route_url(url),
            Err(_) => RouteIntent::SearchQuery(trimmed.to_string()),
        };
    }

    if looks_like_bare_domain(trimmed) {
        let with_scheme = format!("https://{trimmed}");
        if let Ok(url) = Url::parse(&with_scheme) {
            return route_url(url);
        }
    }

    RouteIntent::SearchQuery(trimmed.to_string())
}

/// Recognize the platform behind an already-parsed URL.
///
/// Known platform hosts win first; otherwise a direct media file
/// extension in the path (query parameters ignored) means
/// [`Platform::DirectMedia`], and anything else is [`Platform::GenericWeb`].
pub fn detect_platform(url: &Url) -> Platform {
    let host = url.host_str().unwrap_or_default();

    if is_youtube_host(host) {
        Platform::YouTube
    } else if host_matches(host, "tiktok.com") {
        Platform::TikTok
    } else if host_matches(host, "instagram.com") || host_matches(host, "instagr.am") {
        Platform::Instagram
    } else if host_matches(host, "twitter.com")
        || host_matches(host, "x.com")
        || host_matches(host, "t.co")
    {
        Platform::TwitterX
    } else if host_matches(host, "twitch.tv") {
        Platform::Twitch
    } else if host_matches(host, "vimeo.com") {
        Platform::Vimeo
    } else if host_matches(host, "soundcloud.com") || host_matches(host, "snd.sc") {
        Platform::SoundCloud
    } else if host_matches(host, "facebook.com")
        || host_matches(host, "fb.watch")
        || host_matches(host, "fb.com")
    {
        Platform::Facebook
    } else if has_direct_media_extension(url.path()) {
        Platform::DirectMedia
    } else {
        Platform::GenericWeb
    }
}

/// Extract a YouTube video ID from a bare 11-character ID or from any
/// YouTube video URL shape accepted by [`classify`].
pub fn extract_youtube_video_id(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if is_valid_video_id(trimmed) {
        return Some(trimmed.to_string());
    }

    match classify(trimmed) {
        RouteIntent::YouTubeVideo { video_id, .. } => Some(video_id),
        _ => None,
    }
}

fn route_url(url: Url) -> RouteIntent {
    let host = url.host_str().unwrap_or_default();
    if is_youtube_host(host) {
        if let Some(intent) = youtube_intent(&url) {
            return intent;
        }
        return RouteIntent::ExternalMediaUrl {
            url: url.into(),
            platform: Platform::YouTube,
        };
    }

    let platform = detect_platform(&url);
    RouteIntent::ExternalMediaUrl {
        url: url.into(),
        platform,
    }
}

fn youtube_intent(url: &Url) -> Option<RouteIntent> {
    let host = url.host_str().unwrap_or_default();
    let mut segments = url.path_segments()?;
    let first = segments.next().unwrap_or_default();

    if host_matches(host, "youtu.be") {
        return video_intent(first);
    }

    match first {
        "watch" => {
            let mut video_id = None;
            let mut playlist_id = None;
            for (key, value) in url.query_pairs() {
                match key.as_ref() {
                    "v" if video_id.is_none() => video_id = Some(value.into_owned()),
                    "list" if playlist_id.is_none() => playlist_id = Some(value.into_owned()),
                    _ => {}
                }
            }
            if let Some(id) = video_id.as_deref()
                && let Some(intent) = video_intent(id)
            {
                return Some(intent);
            }
            playlist_id.as_deref().and_then(playlist_intent)
        }
        "shorts" | "embed" | "live" => segments.next().and_then(video_intent),
        "playlist" => url
            .query_pairs()
            .find(|(key, _)| key == "list")
            .and_then(|(_, value)| playlist_intent(&value)),
        "channel" => segments.next().and_then(|id| channel_intent(id, id)),
        "c" | "user" => segments
            .next()
            .and_then(|name| channel_intent(name, &format!("{first}/{name}"))),
        handle if handle.starts_with('@') && handle.len() > 1 => channel_intent(handle, handle),
        _ => None,
    }
}

fn video_intent(video_id: &str) -> Option<RouteIntent> {
    if !is_valid_video_id(video_id) {
        return None;
    }
    Some(RouteIntent::YouTubeVideo {
        url: format!("https://www.youtube.com/watch?v={video_id}"),
        video_id: video_id.to_string(),
    })
}

fn playlist_intent(playlist_id: &str) -> Option<RouteIntent> {
    if !is_valid_youtube_ref(playlist_id) {
        return None;
    }
    Some(RouteIntent::YouTubePlaylist {
        url: format!("https://www.youtube.com/playlist?list={playlist_id}"),
        playlist_id: playlist_id.to_string(),
    })
}

fn channel_intent(channel_ref: &str, url_path: &str) -> Option<RouteIntent> {
    if !is_valid_youtube_ref(channel_ref.trim_start_matches('@')) {
        return None;
    }
    let url = if url_path.starts_with('@') || url_path.contains('/') {
        format!("https://www.youtube.com/{url_path}")
    } else {
        format!("https://www.youtube.com/channel/{url_path}")
    };
    Some(RouteIntent::YouTubeChannel {
        channel_ref: channel_ref.to_string(),
        url,
    })
}

fn is_valid_video_id(value: &str) -> bool {
    value.len() == 11 && value.bytes().all(is_youtube_id_byte)
}

fn is_valid_youtube_ref(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(is_youtube_id_byte)
}

fn is_youtube_id_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-'
}

fn is_youtube_host(host: &str) -> bool {
    host_matches(host, "youtube.com")
        || host_matches(host, "youtu.be")
        || host_matches(host, "youtube-nocookie.com")
}

/// True for `domain` itself and any subdomain of it, never for a host
/// that merely ends with the same letters (`notyoutube.com`).
fn host_matches(host: &str, domain: &str) -> bool {
    match host.strip_suffix(domain) {
        Some("") => true,
        Some(prefix) => prefix.ends_with('.'),
        None => false,
    }
}

fn has_http_scheme(input: &str) -> bool {
    let bytes = input.as_bytes();
    (bytes.len() > 7 && bytes[..7].eq_ignore_ascii_case(b"http://"))
        || (bytes.len() > 8 && bytes[..8].eq_ignore_ascii_case(b"https://"))
}

/// A single token shaped like `host.tld` optionally followed by a path,
/// query, or fragment, where the TLD is purely alphabetic. This keeps
/// file names such as `video.mp4` and plain words out of URL parsing.
fn looks_like_bare_domain(input: &str) -> bool {
    if input.bytes().any(|byte| byte.is_ascii_whitespace()) {
        return false;
    }

    let host_and_port = input.split(['/', '?', '#']).next().unwrap_or_default();
    let host = match host_and_port.rsplit_once(':') {
        Some((host, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => host,
        _ => host_and_port,
    };

    let mut labels = host.split('.');
    let Some(first) = labels.next() else {
        return false;
    };
    if !is_valid_domain_label(first) {
        return false;
    }

    let mut label_count = 1;
    let mut tld = "";
    for label in labels {
        if !is_valid_domain_label(label) {
            return false;
        }
        label_count += 1;
        tld = label;
    }

    label_count >= 2 && tld.len() >= 2 && tld.bytes().all(|byte| byte.is_ascii_alphabetic())
}

fn is_valid_domain_label(label: &str) -> bool {
    !label.is_empty()
        && !label.starts_with('-')
        && !label.ends_with('-')
        && label
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

fn has_direct_media_extension(path: &str) -> bool {
    const EXTENSIONS: [&str; 14] = [
        "mp4", "webm", "mkv", "mov", "m4v", "avi", "mp3", "m4a", "wav", "flac", "ogg", "opus",
        "m3u8", "mpd",
    ];

    let Some(file_name) = path.rsplit('/').next() else {
        return false;
    };
    let Some((_, extension)) = file_name.rsplit_once('.') else {
        return false;
    };
    EXTENSIONS
        .iter()
        .any(|known| extension.eq_ignore_ascii_case(known))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "dQw4w9WgXcQ";

    fn video() -> RouteIntent {
        RouteIntent::YouTubeVideo {
            video_id: ID.to_string(),
            url: format!("https://www.youtube.com/watch?v={ID}"),
        }
    }

    #[test]
    fn empty_and_search_input() {
        assert_eq!(classify(""), RouteIntent::Empty);
        assert_eq!(classify("   \t\n"), RouteIntent::Empty);
        assert_eq!(
            classify("  lofi beats to study  "),
            RouteIntent::SearchQuery("lofi beats to study".to_string())
        );
        // An 11-character word is a search, never a guessed video ID.
        assert_eq!(
            classify("programming"),
            RouteIntent::SearchQuery("programming".to_string())
        );
        assert_eq!(
            classify("video.mp4"),
            RouteIntent::SearchQuery("video.mp4".to_string())
        );
    }

    #[test]
    fn youtube_video_url_shapes() {
        for input in [
            format!("https://www.youtube.com/watch?v={ID}&t=42s"),
            format!("https://youtube.com/watch?si=xyz&v={ID}"),
            format!("https://m.youtube.com/watch?v={ID}"),
            format!("https://youtu.be/{ID}?si=xyz"),
            format!("youtu.be/{ID}"),
            format!("www.youtube.com/shorts/{ID}"),
            format!("https://www.youtube.com/shorts/{ID}?feature=share"),
            format!("https://www.youtube.com/embed/{ID}"),
            format!("https://www.youtube-nocookie.com/embed/{ID}"),
            format!("https://www.youtube.com/live/{ID}"),
        ] {
            assert_eq!(classify(&input), video(), "input: {input}");
        }
    }

    #[test]
    fn youtube_playlist_and_channel() {
        assert_eq!(
            classify("https://www.youtube.com/playlist?list=PLabc123_-XYZ&si=1"),
            RouteIntent::YouTubePlaylist {
                playlist_id: "PLabc123_-XYZ".to_string(),
                url: "https://www.youtube.com/playlist?list=PLabc123_-XYZ".to_string(),
            }
        );
        assert_eq!(
            classify("https://www.youtube.com/@somehandle/videos"),
            RouteIntent::YouTubeChannel {
                channel_ref: "@somehandle".to_string(),
                url: "https://www.youtube.com/@somehandle".to_string(),
            }
        );
        assert_eq!(
            classify("youtube.com/channel/UCabc123_-XYZ"),
            RouteIntent::YouTubeChannel {
                channel_ref: "UCabc123_-XYZ".to_string(),
                url: "https://www.youtube.com/channel/UCabc123_-XYZ".to_string(),
            }
        );
    }

    #[test]
    fn external_platforms_and_bare_domains() {
        let cases = [
            ("tiktok.com/@a/video/1", Platform::TikTok),
            ("https://www.instagram.com/reel/abc/", Platform::Instagram),
            ("https://x.com/user/status/1", Platform::TwitterX),
            ("https://twitter.com/user/status/1", Platform::TwitterX),
            ("https://www.twitch.tv/videos/1", Platform::Twitch),
            ("https://vimeo.com/123456", Platform::Vimeo),
            ("https://soundcloud.com/artist/track", Platform::SoundCloud),
            ("https://www.facebook.com/watch/?v=1", Platform::Facebook),
            ("https://fb.watch/abc123/", Platform::Facebook),
            ("https://example.com/some/page", Platform::GenericWeb),
        ];
        for (input, platform) in cases {
            match classify(input) {
                RouteIntent::ExternalMediaUrl { platform: got, .. } => {
                    assert_eq!(got, platform, "input: {input}");
                }
                other => panic!("input {input} classified as {other:?}"),
            }
        }
    }

    #[test]
    fn direct_media_extensions_ignore_query() {
        for ext in [
            "mp4", "webm", "mkv", "mov", "m4v", "avi", "mp3", "m4a", "wav", "flac", "ogg", "opus",
            "m3u8", "mpd",
        ] {
            let url = Url::parse(&format!("https://cdn.example.com/file.{ext}?token=abc")).unwrap();
            assert_eq!(detect_platform(&url), Platform::DirectMedia, "ext: {ext}");
        }
        let upper = Url::parse("https://cdn.example.com/FILE.MP4").unwrap();
        assert_eq!(detect_platform(&upper), Platform::DirectMedia);
        let page = Url::parse("https://example.com/watch.html").unwrap();
        assert_eq!(detect_platform(&page), Platform::GenericWeb);
        let fake = Url::parse("https://notyoutube.com/watch").unwrap();
        assert_eq!(detect_platform(&fake), Platform::GenericWeb);
    }

    #[test]
    fn extract_video_id() {
        assert_eq!(extract_youtube_video_id(ID).as_deref(), Some(ID));
        assert_eq!(
            extract_youtube_video_id(&format!("https://youtu.be/{ID}")).as_deref(),
            Some(ID)
        );
        assert_eq!(
            extract_youtube_video_id(&format!("youtube.com/shorts/{ID}")).as_deref(),
            Some(ID)
        );
        assert_eq!(extract_youtube_video_id("too-short"), None);
        assert_eq!(extract_youtube_video_id("https://example.com/page"), None);
        assert_eq!(extract_youtube_video_id(""), None);
    }

    #[test]
    fn phase_1_2_youtube_video_urls() {
        let cases = [
            ("https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=42s", ID),
            ("https://m.youtube.com/watch?v=dQw4w9WgXcQ", ID),
            (
                "https://music.youtube.com/watch?v=aB3_dE6-gH9",
                "aB3_dE6-gH9",
            ),
            ("youtu.be/dQw4w9WgXcQ?si=xyz", ID),
            ("https://youtube.com/shorts/abcdefghijk", "abcdefghijk"),
            ("https://www.youtube.com/live/1234567890_", "1234567890_"),
            ("https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ", ID),
        ];
        for (input, video_id) in cases {
            assert_eq!(
                classify(input),
                RouteIntent::YouTubeVideo {
                    video_id: video_id.to_string(),
                    url: format!("https://www.youtube.com/watch?v={video_id}"),
                },
                "input: {input}"
            );
        }
    }

    #[test]
    fn phase_1_2_youtube_playlists_and_channels() {
        assert_eq!(
            classify("https://www.youtube.com/playlist?list=PL5dDx681T4bR7ZF1IuWzOv1omlRbE7PiJ"),
            RouteIntent::YouTubePlaylist {
                playlist_id: "PL5dDx681T4bR7ZF1IuWzOv1omlRbE7PiJ".to_string(),
                url: "https://www.youtube.com/playlist?list=\
                      PL5dDx681T4bR7ZF1IuWzOv1omlRbE7PiJ"
                    .to_string(),
            }
        );
        assert_eq!(
            classify("https://www.youtube.com/@mkbhd"),
            RouteIntent::YouTubeChannel {
                channel_ref: "@mkbhd".to_string(),
                url: "https://www.youtube.com/@mkbhd".to_string(),
            }
        );
        assert_eq!(
            classify("https://www.youtube.com/channel/UCBJycsmduvYEL83R_U4JriQ"),
            RouteIntent::YouTubeChannel {
                channel_ref: "UCBJycsmduvYEL83R_U4JriQ".to_string(),
                url: "https://www.youtube.com/channel/UCBJycsmduvYEL83R_U4JriQ".to_string(),
            }
        );
    }

    #[test]
    fn phase_1_2_external_platforms_and_direct_media() {
        let cases = [
            ("https://www.tiktok.com/@user/video/123", Platform::TikTok),
            (
                "https://www.instagram.com/reel/abc123/",
                Platform::Instagram,
            ),
            ("https://x.com/user/status/123", Platform::TwitterX),
            ("https://twitter.com/user/status/123", Platform::TwitterX),
            ("https://www.twitch.tv/somechannel", Platform::Twitch),
            ("https://vimeo.com/123456789", Platform::Vimeo),
            (
                "https://soundcloud.com/artist/some-track",
                Platform::SoundCloud,
            ),
            ("https://fb.watch/abc123/", Platform::Facebook),
            (
                "https://cdn.example.com/video/clip.mp4?token=abc",
                Platform::DirectMedia,
            ),
            ("https://example.com/some/article", Platform::GenericWeb),
        ];
        for (input, platform) in cases {
            match classify(input) {
                RouteIntent::ExternalMediaUrl { url, platform: got } => {
                    assert_eq!(got, platform, "input: {input}");
                    assert!(url.starts_with("https://"), "input: {input}");
                }
                other => panic!("input {input} classified as {other:?}"),
            }
        }
    }

    #[test]
    fn phase_1_2_search_queries_and_edge_cases() {
        assert_eq!(classify(""), RouteIntent::Empty);
        assert_eq!(classify("   "), RouteIntent::Empty);
        assert_eq!(
            classify("programming"),
            RouteIntent::SearchQuery("programming".to_string())
        );
        assert_eq!(
            classify("best rust tutorials for beginners"),
            RouteIntent::SearchQuery("best rust tutorials for beginners".to_string())
        );
        // Multi-word Arabic query, written with escapes so the source
        // stays ASCII: the text is an Arabic search phrase.
        let arabic_query = "\u{0623}\u{063a}\u{0627}\u{0646}\u{064a} \
                            \u{0639}\u{0631}\u{0628}\u{064a}\u{0629} \
                            \u{0642}\u{062f}\u{064a}\u{0645}\u{0629}";
        assert_eq!(
            classify(arabic_query),
            RouteIntent::SearchQuery(arabic_query.to_string())
        );

        // A ?v= parameter alone does not make a URL a YouTube video.
        match classify("https://example.com/watch?v=dQw4w9WgXcQ") {
            RouteIntent::ExternalMediaUrl { platform, .. } => {
                assert_eq!(platform, Platform::GenericWeb);
            }
            other => panic!("non-YouTube ?v= URL classified as {other:?}"),
        }
    }

    #[test]
    fn phase_1_2_extract_youtube_video_id() {
        assert_eq!(extract_youtube_video_id(ID).as_deref(), Some(ID));
        assert_eq!(
            extract_youtube_video_id("https://www.youtube.com/watch?v=dQw4w9WgXcQ").as_deref(),
            Some(ID)
        );
        assert_eq!(
            extract_youtube_video_id("youtu.be/dQw4w9WgXcQ?si=xyz").as_deref(),
            Some(ID)
        );
        assert_eq!(extract_youtube_video_id("not a video id!"), None);
        assert_eq!(extract_youtube_video_id("short"), None);
        assert_eq!(
            extract_youtube_video_id("https://www.youtube.com/@mkbhd"),
            None
        );
        assert_eq!(extract_youtube_video_id(""), None);
    }

    #[test]
    fn platform_labels() {
        assert_eq!(Platform::YouTube.label(), "YouTube");
        assert_eq!(Platform::TwitterX.label(), "X / Twitter");
        assert_eq!(Platform::DirectMedia.label(), "Direct Media");
        assert_eq!(Platform::GenericWeb.label(), "Generic Web");
    }
}
