//! MediaHub headless CLI: a thin composition root over the
//! standalone engines. No business logic lives here; this binary
//! only parses arguments, wires engine inputs together, and
//! prints results.

use std::io::Write;

use anyhow::{Context, Result, bail};
use mh_downloader::DownloadEngine;
use mh_downloader::types::{
    DownloadRequest, DownloaderConfig, JobStatus, QualityPreset, format_bytes, format_speed,
};
use mh_router::RouteIntent;
use mh_tools::{InstallProgress, ToolInfo, ToolKind, ToolManager};
use mh_youtube::{
    FeedCategory, SearchFilter, SearchItem, VideoCard, YouTubeConfig, YouTubeEngine,
    format_duration,
};

/// One parsed command-line action. Pure data so parsing and
/// smart routing are unit-testable offline.
#[derive(Debug, Clone, PartialEq)]
enum CliAction {
    Doctor,
    Setup,
    Feed(FeedCategory),
    Search(String),
    Probe(String),
    Download { url: String, preset: QualityPreset },
    Help,
}

fn parse_preset(alias: &str) -> QualityPreset {
    match alias.to_ascii_lowercase().as_str() {
        "best" => QualityPreset::BestMp4,
        "720p" => QualityPreset::Video720p,
        "480p" => QualityPreset::Video480p,
        "mp3" => QualityPreset::AudioMp3,
        "m4a" => QualityPreset::AudioM4a,
        // "1080p" and anything unknown: the safe default.
        _ => QualityPreset::Video1080p,
    }
}

fn parse_feed_category(name: &str) -> Option<FeedCategory> {
    match name.to_ascii_lowercase().as_str() {
        "trending" => Some(FeedCategory::Trending),
        "music" => Some(FeedCategory::Music),
        "gaming" => Some(FeedCategory::Gaming),
        "tech" => Some(FeedCategory::Tech),
        "news" => Some(FeedCategory::News),
        "sports" => Some(FeedCategory::Sports),
        "education" => Some(FeedCategory::Education),
        _ => None,
    }
}

/// Parse arguments (without the program name) into an action.
/// Unknown first arguments are smart-routed through `mh-router`:
/// media URLs download at 1080p, plain text searches.
fn parse_args(args: &[String]) -> CliAction {
    let Some(first) = args.first() else {
        return CliAction::Help;
    };
    match first.to_ascii_lowercase().as_str() {
        "doctor" => CliAction::Doctor,
        "setup" => CliAction::Setup,
        "feed" => match args.get(1) {
            None => CliAction::Feed(FeedCategory::Trending),
            Some(name) => parse_feed_category(name)
                .map(CliAction::Feed)
                .unwrap_or(CliAction::Help),
        },
        "search" => {
            let query = args[1..].join(" ");
            if query.trim().is_empty() {
                CliAction::Help
            } else {
                CliAction::Search(query)
            }
        }
        "probe" => match args.get(1) {
            Some(url) => CliAction::Probe(url.clone()),
            None => CliAction::Help,
        },
        "download" => match args.get(1) {
            Some(url) => CliAction::Download {
                url: url.clone(),
                preset: args
                    .get(2)
                    .map(|alias| parse_preset(alias))
                    .unwrap_or(QualityPreset::Video1080p),
            },
            None => CliAction::Help,
        },
        "help" | "--help" | "-h" => CliAction::Help,
        _ => match mh_router::classify(&args.join(" ")) {
            RouteIntent::YouTubeVideo { url, .. } | RouteIntent::ExternalMediaUrl { url, .. } => {
                CliAction::Download {
                    url,
                    preset: QualityPreset::Video1080p,
                }
            }
            RouteIntent::SearchQuery(query) => CliAction::Search(query),
            _ => CliAction::Help,
        },
    }
}

fn print_help() {
    println!(
        "MediaHub CLI\n\n\
         Usage:\n  \
         mh-cli doctor                     Check yt-dlp, FFmpeg, and Deno\n  \
         mh-cli setup                      Install any missing tools\n  \
         mh-cli feed [category]            trending|music|gaming|tech|news|sports|education\n  \
         mh-cli search <query...>          Search YouTube\n  \
         mh-cli probe <url>                Show downloadable formats\n  \
         mh-cli download <url> [preset]    1080p|best|720p|480p|mp3|m4a\n\n\
         Smart routing: paste a media URL to download it, or plain text to search."
    );
}

fn print_tool_row(kind: ToolKind, info: Option<&ToolInfo>) {
    let (status, version, path, source) = match info {
        Some(info) if info.is_ready() => (
            "OK",
            info.version.clone().unwrap_or_else(|| "-".to_string()),
            info.path
                .as_ref()
                .map(|path| path.display().to_string())
                .unwrap_or_else(|| "-".to_string()),
            if info.is_managed { "managed" } else { "system" },
        ),
        _ => ("MISSING", "-".to_string(), "-".to_string(), "-"),
    };
    println!(
        "{:<8} {:<8} {:<24} {:<8} {}",
        kind.display_name(),
        status,
        version,
        source,
        path
    );
}

async fn doctor() -> Result<()> {
    let snapshot = ToolManager::new_default().inspect_all().await;
    println!(
        "{:<8} {:<8} {:<24} {:<8} Path",
        "Tool", "Status", "Version", "Source"
    );
    print_tool_row(ToolKind::YtDlp, snapshot.ytdlp.as_ref());
    print_tool_row(ToolKind::Ffmpeg, snapshot.ffmpeg.as_ref());
    print_tool_row(ToolKind::Deno, snapshot.deno.as_ref());
    if !snapshot.all_ready() {
        println!("\nSome tools are missing. Run `mh-cli setup` to install them.");
    }
    Ok(())
}

async fn setup() -> Result<()> {
    let manager = ToolManager::new_default();
    let snapshot = manager.inspect_all().await;
    let missing: Vec<ToolKind> = [
        (ToolKind::YtDlp, &snapshot.ytdlp),
        (ToolKind::Ffmpeg, &snapshot.ffmpeg),
        (ToolKind::Deno, &snapshot.deno),
    ]
    .into_iter()
    .filter(|(_, info)| !info.as_ref().is_some_and(ToolInfo::is_ready))
    .map(|(kind, _)| kind)
    .collect();
    if missing.is_empty() {
        println!("All tools are already installed.");
        return doctor().await;
    }
    for kind in missing {
        let (sender, receiver) = async_channel::unbounded::<InstallProgress>();
        let printer = tokio::spawn(async move {
            while let Ok(progress) = receiver.recv().await {
                print!(
                    "\r{:<8} {:>3.0}% {}",
                    progress.tool.display_name(),
                    progress.fraction * 100.0,
                    progress.message
                );
                let _ = std::io::stdout().flush();
                if progress.done {
                    println!();
                }
            }
        });
        let outcome = manager
            .ensure_tool(kind, Some(sender), true)
            .await
            .with_context(|| format!("installing {}", kind.display_name()))?;
        let info = outcome.info().clone();
        let _ = printer.await;
        println!(
            "{} ready{}",
            kind.display_name(),
            info.version
                .map(|version| format!(" ({version})"))
                .unwrap_or_default()
        );
    }
    Ok(())
}

fn print_videos(videos: &[VideoCard]) {
    for (index, video) in videos.iter().take(15).enumerate() {
        println!(
            "{:>2}. [{}] {}\n    {} · {}\n    {}",
            index + 1,
            format_duration(video.duration_secs),
            video.title,
            video.channel_name,
            video.views_text,
            video.watch_url
        );
    }
}

async fn feed(category: FeedCategory) -> Result<()> {
    let engine = YouTubeEngine::new(YouTubeConfig::default())?;
    let page = engine.fetch_feed(category, true).await?;
    print_videos(&page.items);
    Ok(())
}

async fn search(query: &str) -> Result<()> {
    let engine = YouTubeEngine::new(YouTubeConfig::default())?;
    let page = engine.search(query, SearchFilter::Videos).await?;
    let videos: Vec<VideoCard> = page
        .items
        .into_iter()
        .filter_map(|item| match item {
            SearchItem::Video(card) => Some(card),
            _ => None,
        })
        .collect();
    print_videos(&videos);
    Ok(())
}

/// Build a download engine wired to the tools `mh-tools` finds,
/// downloading into the current working directory.
async fn download_engine() -> Result<DownloadEngine> {
    let snapshot = ToolManager::new_default().inspect_all().await;
    let output_dir =
        std::env::current_dir().unwrap_or_else(|_| DownloaderConfig::default().default_output_dir);
    let ready_path = |info: &Option<ToolInfo>| {
        info.as_ref()
            .filter(|info| info.is_ready())
            .and_then(|info| info.path.clone())
    };
    Ok(DownloadEngine::new(DownloaderConfig {
        ytdlp_path: ready_path(&snapshot.ytdlp),
        ffmpeg_path: ready_path(&snapshot.ffmpeg),
        deno_path: ready_path(&snapshot.deno),
        default_output_dir: output_dir,
        ..DownloaderConfig::default()
    }))
}

async fn probe(url: &str) -> Result<()> {
    let engine = download_engine().await?;
    let media = engine.probe(url).await?;
    println!("{}", media.title);
    println!(
        "{} · {}",
        media.uploader,
        format_duration(media.duration_secs)
    );
    for format in &media.formats {
        println!("[{}] {}", format.format_id, format.label);
    }
    Ok(())
}

async fn download(url: String, preset: QualityPreset) -> Result<()> {
    let engine = download_engine().await?;
    let mut events = engine.subscribe();
    let output_dir =
        std::env::current_dir().unwrap_or_else(|_| DownloaderConfig::default().default_output_dir);
    let job = engine
        .enqueue(DownloadRequest {
            url,
            title: String::new(),
            channel_name: String::new(),
            thumbnail_url: String::new(),
            preset,
            output_dir: Some(output_dir),
        })
        .await?;
    println!("Downloading {} ...", job.url);
    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {
                engine.pause(&job.id).await?;
                println!("\nPaused. The partial file is kept; run the same command to resume.");
                return Ok(());
            }
            event = events.recv() => {
                let event = match event {
                    Ok(event) => event,
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(error) => bail!("event channel closed: {error}"),
                };
                if event.job.id != job.id {
                    continue;
                }
                match event.job.status {
                    JobStatus::Downloading => {
                        let total = event.job.total_bytes
                            .map(format_bytes)
                            .unwrap_or_else(|| "?".to_string());
                        let eta = event.job.eta_secs
                            .map(|secs| format!("{secs}s"))
                            .unwrap_or_else(|| "?".to_string());
                        print!(
                            "\r{:>5.1}%  {} / {}  {}  ETA {}   ",
                            event.job.progress * 100.0,
                            format_bytes(event.job.downloaded_bytes),
                            total,
                            format_speed(event.job.speed_bps),
                            eta
                        );
                        let _ = std::io::stdout().flush();
                    }
                    JobStatus::Merging => {
                        println!("\nMerging with FFmpeg ...");
                    }
                    JobStatus::Completed => {
                        match &event.job.output_path {
                            Some(path) => println!("\nDone: {}", path.display()),
                            None => println!("\nDone."),
                        }
                        return Ok(());
                    }
                    JobStatus::Failed => {
                        bail!(
                            "download failed: {}",
                            event.job.error.unwrap_or_else(|| "unknown error".to_string())
                        );
                    }
                    _ => {}
                }
            }
        }
    }
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match parse_args(&args) {
        CliAction::Doctor => doctor().await,
        CliAction::Setup => setup().await,
        CliAction::Feed(category) => feed(category).await,
        CliAction::Search(query) => search(&query).await,
        CliAction::Probe(url) => probe(&url).await,
        CliAction::Download { url, preset } => download(url, preset).await,
        CliAction::Help => {
            print_help();
            Ok(())
        }
    };
    if let Err(error) = result {
        eprintln!("Error: {error:#}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    #[test]
    fn parses_explicit_subcommands() {
        assert_eq!(parse_args(&args(&["doctor"])), CliAction::Doctor);
        assert_eq!(parse_args(&args(&["setup"])), CliAction::Setup);
        assert_eq!(
            parse_args(&args(&["feed"])),
            CliAction::Feed(FeedCategory::Trending)
        );
        assert_eq!(
            parse_args(&args(&["feed", "tech"])),
            CliAction::Feed(FeedCategory::Tech)
        );
        assert_eq!(
            parse_args(&args(&["feed", "MUSIC"])),
            CliAction::Feed(FeedCategory::Music)
        );
        assert_eq!(
            parse_args(&args(&["search", "rust", "gpui"])),
            CliAction::Search("rust gpui".to_string())
        );
        assert_eq!(
            parse_args(&args(&["probe", "https://youtu.be/dQw4w9WgXcQ"])),
            CliAction::Probe("https://youtu.be/dQw4w9WgXcQ".to_string())
        );
        assert_eq!(
            parse_args(&args(&["download", "https://youtu.be/dQw4w9WgXcQ", "mp3"])),
            CliAction::Download {
                url: "https://youtu.be/dQw4w9WgXcQ".to_string(),
                preset: QualityPreset::AudioMp3,
            }
        );
        assert_eq!(
            parse_args(&args(&["download", "https://youtu.be/dQw4w9WgXcQ"])),
            CliAction::Download {
                url: "https://youtu.be/dQw4w9WgXcQ".to_string(),
                preset: QualityPreset::Video1080p,
            }
        );
    }

    #[test]
    fn smart_routes_unrecognized_first_arg() {
        assert_eq!(
            parse_args(&args(&["https://youtu.be/dQw4w9WgXcQ"])),
            CliAction::Download {
                url: "https://www.youtube.com/watch?v=dQw4w9WgXcQ".to_string(),
                preset: QualityPreset::Video1080p,
            }
        );
        assert_eq!(
            parse_args(&args(&["https://www.tiktok.com/@user/video/123"])),
            CliAction::Download {
                url: "https://www.tiktok.com/@user/video/123".to_string(),
                preset: QualityPreset::Video1080p,
            }
        );
        assert_eq!(
            parse_args(&args(&["rust", "tutorial"])),
            CliAction::Search("rust tutorial".to_string())
        );
        assert_eq!(parse_args(&args(&[])), CliAction::Help);
        assert_eq!(parse_args(&args(&["--help"])), CliAction::Help);
        assert_eq!(parse_args(&args(&["-h"])), CliAction::Help);
    }

    #[test]
    fn parses_all_preset_aliases() {
        assert_eq!(parse_preset("1080p"), QualityPreset::Video1080p);
        assert_eq!(parse_preset("best"), QualityPreset::BestMp4);
        assert_eq!(parse_preset("720p"), QualityPreset::Video720p);
        assert_eq!(parse_preset("480p"), QualityPreset::Video480p);
        assert_eq!(parse_preset("mp3"), QualityPreset::AudioMp3);
        assert_eq!(parse_preset("m4a"), QualityPreset::AudioM4a);
        assert_eq!(parse_preset("unknown"), QualityPreset::Video1080p);
    }
}
