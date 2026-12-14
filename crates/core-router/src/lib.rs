use core_types::{MediaPlatform, RouteAction};
use url::Url;

const DIRECT_MEDIA_EXTENSIONS: &[&str] = &[".mp4", ".m3u8", ".mpd", ".webm", ".mkv"];

/// Classifies user input from the Smart Omni-Bar or clipboard into a `RouteAction`.
///
/// Classification rules:
/// 1. YouTube video URLs (`youtube.com/watch`, `youtu.be/`, `youtube.com/shorts/`) -> `OpenYouTubeVideo`
/// 2. YouTube playlist URLs (`list=`) -> `OpenYouTubePlaylist`
/// 3. Direct media URLs ending with `.mp4`, `.m3u8`, `.mpd`, `.webm`, `.mkv` -> `DirectMediaDownload`
/// 4. Any other valid `http://` or `https://` URL -> `OpenInBrowserSniffer`
/// 5. Plain text (non-URL) -> `SearchYouTube`
pub fn classify_input(input: &str) -> RouteAction {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return RouteAction::SearchYouTube(String::new());
    }

    let Ok(parsed) = Url::parse(trimmed) else {
        return RouteAction::SearchYouTube(trimmed.to_string());
    };

    if !matches!(parsed.scheme(), "http" | "https") {
        return RouteAction::SearchYouTube(trimmed.to_string());
    }

    let Some(host) = parsed.host_str().map(|h| h.to_ascii_lowercase()) else {
        return RouteAction::SearchYouTube(trimmed.to_string());
    };

    // 1 & 2. YouTube video and playlist detection.
    if is_youtube_host(&host) {
        if let Some(video_id) = extract_youtube_video_id(&host, &parsed) {
            return RouteAction::OpenYouTubeVideo(video_id);
        }
        if let Some(playlist_id) = query_param(&parsed, "list") {
            return RouteAction::OpenYouTubePlaylist(playlist_id);
        }
    }

    // 3. Direct media URLs (path ends with supported container/manifest extension).
    let path_lower = parsed.path().to_ascii_lowercase();
    if DIRECT_MEDIA_EXTENSIONS
        .iter()
        .any(|ext| path_lower.ends_with(ext))
    {
        return RouteAction::DirectMediaDownload(trimmed.to_string());
    }

    // 4. Any other valid HTTP(S) URL -> Universal Browser with sniffer.
    RouteAction::OpenInBrowserSniffer(trimmed.to_string())
}

/// Maps a URL's domain to a `MediaPlatform` (YouTube, TikTok, Instagram, X, Facebook, Reddit, Twitch, or Generic).
pub fn detect_platform(url: &str) -> MediaPlatform {
    let Ok(parsed) = Url::parse(url.trim()) else {
        return MediaPlatform::Generic;
    };
    let Some(host) = parsed.host_str().map(|h| h.to_ascii_lowercase()) else {
        return MediaPlatform::Generic;
    };
    let matches_domain = |d: &str| host == d || host.ends_with(&format!(".{d}"));

    if matches_domain("youtube.com") || matches_domain("youtu.be") {
        MediaPlatform::YouTube
    } else if matches_domain("tiktok.com") {
        MediaPlatform::TikTok
    } else if matches_domain("instagram.com") {
        MediaPlatform::Instagram
    } else if matches_domain("x.com") || matches_domain("twitter.com") || matches_domain("t.co") {
        MediaPlatform::X
    } else if matches_domain("facebook.com") || matches_domain("fb.watch") || matches_domain("fb.com") {
        MediaPlatform::Facebook
    } else if matches_domain("reddit.com") || matches_domain("redd.it") {
        MediaPlatform::Reddit
    } else if matches_domain("twitch.tv") {
        MediaPlatform::Twitch
    } else {
        MediaPlatform::Generic
    }
}

fn is_youtube_host(host: &str) -> bool {
    matches!(
        host,
        "youtube.com"
            | "www.youtube.com"
            | "m.youtube.com"
            | "music.youtube.com"
            | "youtu.be"
            | "www.youtu.be"
    )
}

fn extract_youtube_video_id(host: &str, url: &Url) -> Option<String> {
    if host == "youtu.be" || host == "www.youtu.be" {
        return url
            .path_segments()
            .and_then(|mut segs| segs.next())
            .filter(|seg| !seg.is_empty())
            .map(|seg| seg.to_string());
    }

    let path = url.path();

    // Standard watch URL: https://www.youtube.com/watch?v=<id>
    if path == "/watch" || path.starts_with("/watch/") {
        if let Some(v) = query_param(url, "v") {
            return Some(v);
        }
    }

    // Shorts URL: https://www.youtube.com/shorts/<id>
    if let Some(rest) = path.strip_prefix("/shorts/") {
        let id = rest.split('/').next().unwrap_or("");
        if !id.is_empty() {
            return Some(id.to_string());
        }
    }

    None
}

fn query_param(url: &Url, key: &str) -> Option<String> {
    url.query_pairs()
        .find(|(k, v)| k == key && !v.trim().is_empty())
        .map(|(_, v)| v.into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_youtube_watch_url() {
        let action = classify_input("https://www.youtube.com/watch?v=dQw4w9WgXcQ");
        assert_eq!(
            action,
            RouteAction::OpenYouTubeVideo("dQw4w9WgXcQ".to_string())
        );
    }

    #[test]
    fn classifies_youtube_short_link_youtu_be() {
        let action = classify_input("https://youtu.be/jNQXAC9IVRw?t=12");
        assert_eq!(
            action,
            RouteAction::OpenYouTubeVideo("jNQXAC9IVRw".to_string())
        );
    }

    #[test]
    fn classifies_youtube_shorts_url() {
        let action = classify_input("https://youtube.com/shorts/abc123XYZ?feature=share");
        assert_eq!(
            action,
            RouteAction::OpenYouTubeVideo("abc123XYZ".to_string())
        );
    }

    #[test]
    fn classifies_youtube_playlist_url() {
        let action = classify_input("https://www.youtube.com/playlist?list=PL1234567890ABCDEF");
        assert_eq!(
            action,
            RouteAction::OpenYouTubePlaylist("PL1234567890ABCDEF".to_string())
        );
    }

    #[test]
    fn classifies_direct_media_urls() {
        let cases = [
            "https://cdn.example.com/videos/sample.mp4",
            "https://stream.example.com/live/master.m3u8?token=abc",
            "https://dash.example.com/manifest.MPD",
            "https://media.example.org/clip.webm",
            "http://files.example.net/movie.mkv#chapter1",
        ];

        for raw in cases {
            assert_eq!(
                classify_input(raw),
                RouteAction::DirectMediaDownload(raw.to_string()),
                "failed for {raw}"
            );
        }
    }

    #[test]
    fn classifies_generic_http_url_to_browser_sniffer() {
        let url = "https://www.tiktok.com/@creator/video/7123456789";
        assert_eq!(
            classify_input(url),
            RouteAction::OpenInBrowserSniffer(url.to_string())
        );
    }

    #[test]
    fn classifies_plain_text_as_youtube_search() {
        assert_eq!(
            classify_input("  rust gpui tutorial 2026  "),
            RouteAction::SearchYouTube("rust gpui tutorial 2026".to_string())
        );
    }

    #[test]
    fn classifies_non_http_scheme_as_search() {
        assert_eq!(
            classify_input("ftp://files.example.com/video.mp4"),
            RouteAction::SearchYouTube("ftp://files.example.com/video.mp4".to_string())
        );
    }

    #[test]
    fn detects_social_and_generic_platforms() {
        assert_eq!(
            detect_platform("https://www.tiktok.com/@creator/video/123"),
            MediaPlatform::TikTok
        );
        assert_eq!(
            detect_platform("https://www.instagram.com/reel/abc123/"),
            MediaPlatform::Instagram
        );
        assert_eq!(
            detect_platform("https://x.com/user/status/123456"),
            MediaPlatform::X
        );
        assert_eq!(
            detect_platform("https://fb.watch/xyz/"),
            MediaPlatform::Facebook
        );
        assert_eq!(
            detect_platform("https://www.reddit.com/r/rust/comments/abc/"),
            MediaPlatform::Reddit
        );
        assert_eq!(
            detect_platform("https://www.twitch.tv/videos/98765"),
            MediaPlatform::Twitch
        );
        assert_eq!(
            detect_platform("https://vimeo.com/12345678"),
            MediaPlatform::Generic
        );
    }
}
