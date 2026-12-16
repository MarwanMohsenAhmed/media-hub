//! MediaHub headless CLI: a thin composition root over the
//! standalone engines. No business logic lives here; this binary
//! only parses arguments, wires engine inputs together, and
//! prints results.

use std::collections::HashMap;
use std::io::{BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, bail};
use mh_downloader::DownloadEngine;
use mh_downloader::runner::resolve_format_selector;
use mh_downloader::types::{
    DownloadJob, DownloadOptions, DownloadRequest, DownloaderConfig, JobStatus, QualityPreset,
    SponsorBlockMode, format_bytes, format_speed,
};
use mh_router::RouteIntent;
use mh_tools::{
    InstallProgress, ToolInfo, ToolKind, ToolManager, ToolStatus, ToolchainSnapshot,
};
use mh_youtube::{
    BackendKind, ChannelInfo, FeedCategory, PageCursor, PlaylistInfo, SearchFilter, SearchItem,
    VideoCard, VideoInfo, YouTubeConfig, YouTubeEngine, format_duration,
};

const VALID_PRESETS: &str = "1080p, best, 720p, 480p, mp3, m4a, opus, flac, wav";
const VALID_AUDIO_FORMATS: &str = "mp3, m4a, opus, flac, wav";
const VALID_SPONSORBLOCK: &str = "mark, remove";
const VALID_CATEGORIES: &str = "trending, music, gaming, tech, news, sports, education";
const VALID_SEARCH_TYPES: &str = "all, videos, channels, playlists";
const VALID_BACKENDS: &str = "rustypipe, oxipipe";
const VALID_TOOLS: &str = "yt-dlp, ffmpeg, deno, all";

const DEFAULT_YT_LIMIT: usize = 15;
const DEFAULT_YT_PAGES: usize = 1;
const MAX_YT_PAGES: usize = 10;
const YT_CHECK_PROBE_VIDEO_ID: &str = "dQw4w9WgXcQ";

/// Shared flags for YouTube browsing commands (`feed`, `search`,
/// `info`, `channel`, `playlist`).
#[derive(Debug, Clone, PartialEq, Eq)]
struct YouTubeOpts {
    /// Max items to output; `0` means no truncation.
    limit: usize,
    /// Number of pages to fetch (`1..=10`).
    pages: usize,
    /// Explicit `--country` override; falls back to `MH_COUNTRY` then `"US"`.
    country: Option<String>,
    /// Explicit `--lang` override; falls back to `MH_LANG` then `"en"`.
    lang: Option<String>,
    /// Primary InnerTube backend.
    backend: BackendKind,
    /// Print one URL per line.
    urls: bool,
    /// Print JSON output.
    json: bool,
}

impl Default for YouTubeOpts {
    fn default() -> Self {
        Self {
            limit: DEFAULT_YT_LIMIT,
            pages: DEFAULT_YT_PAGES,
            country: None,
            lang: None,
            backend: BackendKind::RustyPipe,
            urls: false,
            json: false,
        }
    }
}

/// One or all managed tools targeted by a `tools` subcommand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ToolTarget {
    All,
    One(ToolKind),
}

impl ToolTarget {
    fn kinds(self) -> Vec<ToolKind> {
        match self {
            ToolTarget::All => vec![ToolKind::YtDlp, ToolKind::Ffmpeg, ToolKind::Deno],
            ToolTarget::One(kind) => vec![kind],
        }
    }
}

/// Subcommands under `mh-cli tools`.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ToolsAction {
    Status,
    Check {
        target: ToolTarget,
    },
    Install {
        target: ToolTarget,
        force: bool,
        dry_run: bool,
        yes: bool,
    },
    Update {
        target: ToolTarget,
        dry_run: bool,
        yes: bool,
    },
    Path {
        tool: Option<ToolKind>,
    },
    Remove {
        target: ToolTarget,
        yes: bool,
    },
}

/// Optional explicit tool binary overrides for probe/download commands.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct ToolOverrides {
    ytdlp: Option<PathBuf>,
    ffmpeg: Option<PathBuf>,
    deno: Option<PathBuf>,
}

/// Shared options for `probe`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct ProbeCliOpts {
    json: bool,
    video_only: bool,
    audio_only: bool,
    verbose: bool,
    tools: ToolOverrides,
    download_opts: DownloadOptions,
}

/// Shared options for `download`, `audio`, `batch`,
/// `download-playlist`, and `download-channel`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct DownloadCliOpts {
    preset: Option<QualityPreset>,
    output_dir: Option<PathBuf>,
    concurrency: Option<usize>,
    fragments: Option<u8>,
    dry_run: bool,
    json: bool,
    quiet: bool,
    no_progress: bool,
    print_path: bool,
    continue_on_error: bool,
    subfolder: bool,
    tools: ToolOverrides,
    engine_opts: DownloadOptions,
}

/// Per-subcommand help topic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HelpTopic {
    Download,
    Audio,
    Batch,
    DownloadPlaylist,
    DownloadChannel,
    Probe,
    Presets,
}

/// One parsed command-line action. Pure data so parsing and
/// smart routing are unit-testable offline.
#[derive(Debug, Clone, PartialEq)]
enum CliAction {
    Doctor,
    Setup {
        dry_run: bool,
        yes: bool,
    },
    Tools(ToolsAction),
    Feed {
        category: FeedCategory,
        opts: YouTubeOpts,
    },
    Search {
        query: String,
        filter: SearchFilter,
        opts: YouTubeOpts,
    },
    Info {
        target: String,
        desc: bool,
        related: bool,
        opts: YouTubeOpts,
    },
    Channel {
        target: String,
        opts: YouTubeOpts,
    },
    Playlist {
        target: String,
        opts: YouTubeOpts,
    },
    YtCheck {
        country: Option<String>,
        lang: Option<String>,
    },
    Presets,
    Probe {
        url: String,
        opts: ProbeCliOpts,
    },
    Download {
        urls: Vec<String>,
        preset: QualityPreset,
        opts: DownloadCliOpts,
    },
    Batch {
        source: String,
        preset: QualityPreset,
        opts: DownloadCliOpts,
    },
    DownloadPlaylist {
        target: String,
        preset: QualityPreset,
        yt_opts: YouTubeOpts,
        dl_opts: DownloadCliOpts,
    },
    DownloadChannel {
        target: String,
        preset: QualityPreset,
        yt_opts: YouTubeOpts,
        dl_opts: DownloadCliOpts,
    },
    Version,
    Help,
    HelpTopic(HelpTopic),
}

fn parse_preset(alias: &str) -> Result<QualityPreset> {
    match alias.to_ascii_lowercase().as_str() {
        "1080p" => Ok(QualityPreset::Video1080p),
        "best" => Ok(QualityPreset::BestMp4),
        "720p" => Ok(QualityPreset::Video720p),
        "480p" => Ok(QualityPreset::Video480p),
        "mp3" => Ok(QualityPreset::AudioMp3),
        "m4a" => Ok(QualityPreset::AudioM4a),
        "opus" => Ok(QualityPreset::AudioOpus),
        "flac" => Ok(QualityPreset::AudioFlac),
        "wav" => Ok(QualityPreset::AudioWav),
        other => bail!("unknown preset '{other}'. Valid presets: {VALID_PRESETS}"),
    }
}

fn parse_audio_format_preset(alias: &str) -> Result<QualityPreset> {
    match alias.to_ascii_lowercase().as_str() {
        "mp3" => Ok(QualityPreset::AudioMp3),
        "m4a" => Ok(QualityPreset::AudioM4a),
        "opus" => Ok(QualityPreset::AudioOpus),
        "flac" => Ok(QualityPreset::AudioFlac),
        "wav" => Ok(QualityPreset::AudioWav),
        other => bail!("unknown audio format '{other}'. Valid formats: {VALID_AUDIO_FORMATS}"),
    }
}

fn parse_sponsorblock(raw: &str) -> Result<SponsorBlockMode> {
    match raw.to_ascii_lowercase().as_str() {
        "mark" => Ok(SponsorBlockMode::Mark),
        "remove" => Ok(SponsorBlockMode::Remove),
        other => bail!("unknown sponsorblock mode '{other}'. Valid modes: {VALID_SPONSORBLOCK}"),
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

fn parse_search_filter(name: &str) -> Result<SearchFilter> {
    match name.to_ascii_lowercase().as_str() {
        "all" => Ok(SearchFilter::All),
        "videos" | "video" => Ok(SearchFilter::Videos),
        "channels" | "channel" => Ok(SearchFilter::Channels),
        "playlists" | "playlist" => Ok(SearchFilter::Playlists),
        other => bail!("unknown search type '{other}'. Valid types: {VALID_SEARCH_TYPES}"),
    }
}

fn parse_backend_kind(name: &str) -> Result<BackendKind> {
    match name.to_ascii_lowercase().as_str() {
        "rustypipe" => Ok(BackendKind::RustyPipe),
        "oxipipe" => Ok(BackendKind::OxiPipe),
        other => bail!("unknown backend '{other}'. Valid backends: {VALID_BACKENDS}"),
    }
}

fn parse_tool_kind(name: &str) -> Option<ToolKind> {
    match name.to_ascii_lowercase().as_str() {
        "yt-dlp" | "ytdlp" => Some(ToolKind::YtDlp),
        "ffmpeg" => Some(ToolKind::Ffmpeg),
        "deno" => Some(ToolKind::Deno),
        _ => None,
    }
}

fn parse_tool_target(name: &str) -> Result<ToolTarget> {
    if name.eq_ignore_ascii_case("all") {
        return Ok(ToolTarget::All);
    }
    parse_tool_kind(name)
        .map(ToolTarget::One)
        .ok_or_else(|| anyhow::anyhow!("unknown tool '{name}'. Valid tools: {VALID_TOOLS}"))
}

fn tool_slug(kind: ToolKind) -> &'static str {
    match kind {
        ToolKind::YtDlp => "yt-dlp",
        ToolKind::Ffmpeg => "ffmpeg",
        ToolKind::Deno => "deno",
    }
}

fn take_flag_value<'a>(args: &'a [String], index: &mut usize, flag: &str) -> Result<&'a str> {
    let Some(val) = args.get(*index + 1) else {
        bail!("missing value after {flag}");
    };
    if val.trim().is_empty() {
        bail!("missing value after {flag}");
    }
    *index += 2;
    Ok(val.as_str())
}

fn parse_limit_value(raw: &str) -> Result<usize> {
    raw.trim()
        .parse::<usize>()
        .map_err(|_| anyhow::anyhow!("invalid --limit value '{raw}': expected a non-negative integer"))
}

fn parse_pages_value(raw: &str) -> Result<usize> {
    let pages = raw
        .trim()
        .parse::<usize>()
        .map_err(|_| anyhow::anyhow!("invalid --pages value '{raw}': expected 1..={MAX_YT_PAGES}"))?;
    if pages == 0 || pages > MAX_YT_PAGES {
        bail!("invalid --pages value '{raw}': expected 1..={MAX_YT_PAGES}");
    }
    Ok(pages)
}

fn parse_non_empty_flag_value(raw: &str, flag: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("missing value after {flag}");
    }
    Ok(trimmed.to_string())
}

/// Extract shared [`YouTubeOpts`] flags from `args`, returning remaining
/// positional tokens and unknown flags untouched for command-specific parsing.
/// Unknown `--` flags are rejected when `reject_unknown_flags` is true.
fn extract_youtube_opts(
    args: &[String],
    reject_unknown_flags: bool,
) -> Result<(Vec<String>, YouTubeOpts)> {
    let mut positional = Vec::new();
    let mut opts = YouTubeOpts::default();
    let mut index = 0;

    while index < args.len() {
        let arg = &args[index];
        if arg == "--limit" || arg == "-n" {
            let val = take_flag_value(args, &mut index, arg)?;
            opts.limit = parse_limit_value(val)?;
        } else if let Some(val) = arg
            .strip_prefix("--limit=")
            .or_else(|| arg.strip_prefix("-n="))
        {
            opts.limit = parse_limit_value(val)?;
            index += 1;
        } else if arg == "--pages" {
            let val = take_flag_value(args, &mut index, arg)?;
            opts.pages = parse_pages_value(val)?;
        } else if let Some(val) = arg.strip_prefix("--pages=") {
            opts.pages = parse_pages_value(val)?;
            index += 1;
        } else if arg == "--country" {
            let val = take_flag_value(args, &mut index, arg)?;
            opts.country = Some(parse_non_empty_flag_value(val, arg)?);
        } else if let Some(val) = arg.strip_prefix("--country=") {
            opts.country = Some(parse_non_empty_flag_value(val, "--country=")?);
            index += 1;
        } else if arg == "--lang" {
            let val = take_flag_value(args, &mut index, arg)?;
            opts.lang = Some(parse_non_empty_flag_value(val, arg)?);
        } else if let Some(val) = arg.strip_prefix("--lang=") {
            opts.lang = Some(parse_non_empty_flag_value(val, "--lang=")?);
            index += 1;
        } else if arg == "--backend" {
            let val = take_flag_value(args, &mut index, arg)?;
            opts.backend = parse_backend_kind(val)?;
        } else if let Some(val) = arg.strip_prefix("--backend=") {
            opts.backend = parse_backend_kind(val)?;
            index += 1;
        } else if arg == "--urls" {
            opts.urls = true;
            index += 1;
        } else if arg == "--json" {
            opts.json = true;
            index += 1;
        } else if reject_unknown_flags && arg.starts_with('-') {
            bail!(
                "unknown flag '{arg}'. Valid YouTube flags: --limit/-n, --pages, --country, --lang, --backend, --urls, --json"
            );
        } else {
            positional.push(arg.clone());
            index += 1;
        }
    }

    if opts.urls && opts.json {
        bail!("cannot combine --urls and --json");
    }

    Ok((positional, opts))
}

fn parse_feed_args(args: &[String]) -> Result<CliAction> {
    let (positional, opts) = extract_youtube_opts(args, true)?;
    let category = match positional.as_slice() {
        [] => FeedCategory::Trending,
        [name] => parse_feed_category(name).ok_or_else(|| {
            anyhow::anyhow!("unknown feed category '{name}'. Valid categories: {VALID_CATEGORIES}")
        })?,
        [_, extra, ..] => {
            bail!("unexpected extra argument '{extra}' for feed. Usage: mh-cli feed [category] [options]")
        }
    };
    Ok(CliAction::Feed { category, opts })
}

fn parse_search_args(args: &[String]) -> Result<CliAction> {
    if args.is_empty() {
        return Ok(CliAction::Help);
    }
    let (remaining, opts) = extract_youtube_opts(args, false)?;
    let mut filter = SearchFilter::Videos;
    let mut words = Vec::new();
    let mut index = 0;

    while index < remaining.len() {
        let arg = &remaining[index];
        if arg == "--type" {
            let val = take_flag_value(&remaining, &mut index, arg)?;
            filter = parse_search_filter(val)?;
        } else if let Some(val) = arg.strip_prefix("--type=") {
            filter = parse_search_filter(val)?;
            index += 1;
        } else if arg.starts_with('-') {
            bail!(
                "unknown flag '{arg}' for search. Valid flags: --type, --limit/-n, --pages, --country, --lang, --backend, --urls, --json"
            );
        } else {
            words.push(arg.clone());
            index += 1;
        }
    }

    let query = words.join(" ");
    if query.trim().is_empty() {
        bail!("missing search query. Usage: mh-cli search <query...> [--type <{VALID_SEARCH_TYPES}>] [options]");
    }
    Ok(CliAction::Search {
        query,
        filter,
        opts,
    })
}

fn parse_info_args(args: &[String]) -> Result<CliAction> {
    if args.is_empty() {
        return Ok(CliAction::Help);
    }
    let (remaining, opts) = extract_youtube_opts(args, false)?;
    let mut desc = false;
    let mut related = false;
    let mut positional = Vec::new();

    for arg in remaining {
        match arg.as_str() {
            "--desc" => desc = true,
            "--related" => related = true,
            other if other.starts_with('-') => {
                bail!(
                    "unknown flag '{other}' for info. Valid flags: --desc, --related, --limit/-n, --country, --lang, --backend, --urls, --json"
                );
            }
            _ => positional.push(arg),
        }
    }

    let target = match positional.as_slice() {
        [] => bail!("missing video ID or URL for info. Usage: mh-cli info <id-or-url> [--desc] [--related] [options]"),
        [target] => target.clone(),
        [_, extra, ..] => {
            bail!("unexpected extra argument '{extra}' for info. Usage: mh-cli info <id-or-url> [--desc] [--related] [options]")
        }
    };

    Ok(CliAction::Info {
        target,
        desc,
        related,
        opts,
    })
}

fn parse_channel_args(args: &[String]) -> Result<CliAction> {
    if args.is_empty() {
        return Ok(CliAction::Help);
    }
    let (positional, opts) = extract_youtube_opts(args, true)?;
    let target = match positional.as_slice() {
        [] => bail!("missing channel handle, ID, or URL. Usage: mh-cli channel <@handle|id|url> [options]"),
        [target] => target.clone(),
        [_, extra, ..] => {
            bail!("unexpected extra argument '{extra}' for channel. Usage: mh-cli channel <@handle|id|url> [options]")
        }
    };
    Ok(CliAction::Channel { target, opts })
}

fn parse_playlist_args(args: &[String]) -> Result<CliAction> {
    if args.is_empty() {
        return Ok(CliAction::Help);
    }
    let (positional, opts) = extract_youtube_opts(args, true)?;
    let target = match positional.as_slice() {
        [] => bail!("missing playlist ID or URL. Usage: mh-cli playlist <id-or-url> [options]"),
        [target] => target.clone(),
        [_, extra, ..] => {
            bail!("unexpected extra argument '{extra}' for playlist. Usage: mh-cli playlist <id-or-url> [options]")
        }
    };
    Ok(CliAction::Playlist { target, opts })
}

fn parse_yt_check_args(args: &[String]) -> Result<CliAction> {
    let mut country = None;
    let mut lang = None;
    let mut index = 0;

    while index < args.len() {
        let arg = &args[index];
        if arg == "--country" {
            let val = take_flag_value(args, &mut index, arg)?;
            country = Some(parse_non_empty_flag_value(val, arg)?);
        } else if let Some(val) = arg.strip_prefix("--country=") {
            country = Some(parse_non_empty_flag_value(val, "--country=")?);
            index += 1;
        } else if arg == "--lang" {
            let val = take_flag_value(args, &mut index, arg)?;
            lang = Some(parse_non_empty_flag_value(val, arg)?);
        } else if let Some(val) = arg.strip_prefix("--lang=") {
            lang = Some(parse_non_empty_flag_value(val, "--lang=")?);
            index += 1;
        } else if arg.starts_with('-') {
            bail!("unknown flag '{arg}' for yt-check. Valid flags: --country, --lang");
        } else {
            bail!("unexpected argument '{arg}' for yt-check");
        }
    }

    Ok(CliAction::YtCheck { country, lang })
}

fn parse_concurrency_value(raw: &str) -> Result<usize> {
    let value = raw
        .parse::<usize>()
        .with_context(|| format!("invalid concurrency '{raw}' (expected 1..=8)"))?;
    if !(1..=8).contains(&value) {
        bail!("invalid concurrency '{raw}' (expected 1..=8)");
    }
    Ok(value)
}

fn parse_fragments_value(raw: &str) -> Result<u8> {
    let value = raw
        .parse::<u8>()
        .with_context(|| format!("invalid fragments '{raw}' (expected 1..=16)"))?;
    if !(1..=16).contains(&value) {
        bail!("invalid fragments '{raw}' (expected 1..=16)");
    }
    Ok(value)
}

fn parse_flag_or_eq<'a>(
    args: &'a [String],
    index: &mut usize,
    short: Option<&str>,
    long: &str,
) -> Result<Option<&'a str>> {
    let arg = &args[*index];
    if short.is_some_and(|s| arg == s) || arg == long {
        let val = take_flag_value(args, index, arg)?;
        return Ok(Some(val));
    }
    let prefix = format!("{long}=");
    if let Some(val) = arg.strip_prefix(&prefix) {
        if val.trim().is_empty() {
            bail!("missing value after {prefix}");
        }
        *index += 1;
        return Ok(Some(val));
    }
    Ok(None)
}

/// Extract all Phase A + Phase B download flags and remaining
/// positional tokens. If `allow_yt_opts` is true, also parses
/// `YouTubeOpts` flags for `download-playlist` / `download-channel`.
fn extract_download_options(
    args: &[String],
    allow_yt_opts: bool,
) -> Result<(Vec<String>, DownloadCliOpts, YouTubeOpts, bool)> {
    let mut positional = Vec::new();
    let mut opts = DownloadCliOpts::default();
    let mut yt_opts = YouTubeOpts::default();
    let mut saw_help = false;
    let mut index = 0;

    while index < args.len() {
        let arg = &args[index];
        if arg == "--help" || arg == "-h" {
            saw_help = true;
            index += 1;
        } else if let Some(dir) = parse_flag_or_eq(args, &mut index, Some("-o"), "--output")? {
            if dir.trim().is_empty() {
                bail!("missing directory after --output");
            }
            opts.output_dir = Some(PathBuf::from(dir));
        } else if let Some(fmt) = parse_flag_or_eq(args, &mut index, Some("-f"), "--format")? {
            opts.preset = Some(QualityPreset::CustomFormat(
                parse_non_empty_flag_value(fmt, "--format")?,
            ));
        } else if let Some(preset) = parse_flag_or_eq(args, &mut index, Some("-p"), "--preset")? {
            opts.preset = Some(parse_preset(preset)?);
        } else if let Some(fmt) = parse_flag_or_eq(args, &mut index, None, "--audio-format")? {
            opts.preset = Some(parse_audio_format_preset(fmt)?);
        } else if let Some(j) = parse_flag_or_eq(args, &mut index, Some("-j"), "--concurrency")? {
            opts.concurrency = Some(parse_concurrency_value(j)?);
        } else if let Some(frags) = parse_flag_or_eq(args, &mut index, None, "--fragments")? {
            opts.fragments = Some(parse_fragments_value(frags)?);
        } else if arg == "--dry-run" {
            opts.dry_run = true;
            index += 1;
        } else if arg == "--json" {
            opts.json = true;
            index += 1;
        } else if arg == "--quiet" || arg == "-q" {
            opts.quiet = true;
            index += 1;
        } else if arg == "--no-progress" {
            opts.no_progress = true;
            index += 1;
        } else if arg == "--print-path" {
            opts.print_path = true;
            index += 1;
        } else if arg == "--continue-on-error" {
            opts.continue_on_error = true;
            index += 1;
        } else if arg == "--subfolder" {
            opts.subfolder = true;
            index += 1;
        } else if let Some(path) = parse_flag_or_eq(args, &mut index, None, "--ytdlp")? {
            opts.tools.ytdlp = Some(PathBuf::from(parse_non_empty_flag_value(path, "--ytdlp")?));
        } else if let Some(path) = parse_flag_or_eq(args, &mut index, None, "--ffmpeg")? {
            opts.tools.ffmpeg = Some(PathBuf::from(parse_non_empty_flag_value(path, "--ffmpeg")?));
        } else if let Some(path) = parse_flag_or_eq(args, &mut index, None, "--deno")? {
            opts.tools.deno = Some(PathBuf::from(parse_non_empty_flag_value(path, "--deno")?));
        } else if let Some(file) = parse_flag_or_eq(args, &mut index, None, "--cookies")? {
            opts.engine_opts.cookies_file = Some(PathBuf::from(parse_non_empty_flag_value(
                file,
                "--cookies",
            )?));
        } else if let Some(browser) =
            parse_flag_or_eq(args, &mut index, None, "--cookies-from-browser")?
        {
            opts.engine_opts.cookies_from_browser =
                Some(parse_non_empty_flag_value(browser, "--cookies-from-browser")?);
        } else if let Some(clip) = parse_flag_or_eq(args, &mut index, None, "--clip")? {
            opts.engine_opts.clip_section = Some(parse_non_empty_flag_value(clip, "--clip")?);
        } else if let Some(clip) = parse_flag_or_eq(args, &mut index, None, "--section")? {
            opts.engine_opts.clip_section = Some(parse_non_empty_flag_value(clip, "--section")?);
        } else if let Some(langs) = arg.strip_prefix("--subs=") {
            opts.engine_opts.embed_subs = true;
            opts.engine_opts.sub_langs = Some(parse_non_empty_flag_value(langs, "--subs=")?);
            index += 1;
        } else if arg == "--subs" {
            opts.engine_opts.embed_subs = true;
            if let Some(next) = args.get(index + 1)
                && !next.starts_with('-')
                && !next.contains("://")
                && parse_preset(next).is_err()
            {
                opts.engine_opts.sub_langs = Some(next.clone());
                index += 2;
            } else {
                index += 1;
            }
        } else if let Some(langs) = parse_flag_or_eq(args, &mut index, None, "--sub-langs")? {
            opts.engine_opts.embed_subs = true;
            opts.engine_opts.sub_langs = Some(parse_non_empty_flag_value(langs, "--sub-langs")?);
        } else if arg == "--embed-metadata" {
            opts.engine_opts.embed_metadata = true;
            index += 1;
        } else if arg == "--embed-thumb" || arg == "--embed-thumbnail" {
            opts.engine_opts.embed_thumbnail = true;
            index += 1;
        } else if arg == "--embed-chapters" {
            opts.engine_opts.embed_chapters = true;
            index += 1;
        } else if let Some(mode) = parse_flag_or_eq(args, &mut index, None, "--sponsorblock")? {
            opts.engine_opts.sponsorblock = Some(parse_sponsorblock(mode)?);
        } else if let Some(rate) = parse_flag_or_eq(args, &mut index, None, "--limit-rate")? {
            opts.engine_opts.limit_rate = Some(parse_non_empty_flag_value(rate, "--limit-rate")?);
        } else if let Some(proxy) = parse_flag_or_eq(args, &mut index, None, "--proxy")? {
            opts.engine_opts.proxy = Some(parse_non_empty_flag_value(proxy, "--proxy")?);
        } else if let Some(lang) = parse_flag_or_eq(args, &mut index, None, "--audio-lang")? {
            opts.engine_opts.audio_lang = Some(parse_non_empty_flag_value(lang, "--audio-lang")?);
        } else if let Some(archive) = parse_flag_or_eq(args, &mut index, None, "--archive")? {
            opts.engine_opts.archive_file =
                Some(PathBuf::from(parse_non_empty_flag_value(archive, "--archive")?));
        } else if allow_yt_opts
            && let Some(lim) = parse_flag_or_eq(args, &mut index, Some("-n"), "--limit")?
        {
            yt_opts.limit = parse_limit_value(lim)?;
        } else if allow_yt_opts
            && let Some(pages) = parse_flag_or_eq(args, &mut index, None, "--pages")?
        {
            yt_opts.pages = parse_pages_value(pages)?;
        } else if allow_yt_opts
            && let Some(cc) = parse_flag_or_eq(args, &mut index, None, "--country")?
        {
            yt_opts.country = Some(parse_non_empty_flag_value(cc, "--country")?);
        } else if allow_yt_opts
            && let Some(ll) = parse_flag_or_eq(args, &mut index, None, "--lang")?
        {
            yt_opts.lang = Some(parse_non_empty_flag_value(ll, "--lang")?);
        } else if allow_yt_opts
            && let Some(backend) = parse_flag_or_eq(args, &mut index, None, "--backend")?
        {
            yt_opts.backend = parse_backend_kind(backend)?;
        } else if arg.starts_with('-') && arg != "-" {
            bail!("unknown flag '{arg}'");
        } else {
            positional.push(arg.clone());
            index += 1;
        }
    }

    Ok((positional, opts, yt_opts, saw_help))
}

fn parse_probe_args(args: &[String]) -> Result<CliAction> {
    let mut url: Option<String> = None;
    let mut opts = ProbeCliOpts::default();
    let mut index = 0;

    while index < args.len() {
        let arg = &args[index];
        if arg == "--help" || arg == "-h" {
            return Ok(CliAction::HelpTopic(HelpTopic::Probe));
        } else if arg == "--json" {
            opts.json = true;
            index += 1;
        } else if arg == "--video" {
            opts.video_only = true;
            index += 1;
        } else if arg == "--audio" {
            opts.audio_only = true;
            index += 1;
        } else if arg == "--verbose" {
            opts.verbose = true;
            index += 1;
        } else if let Some(path) = parse_flag_or_eq(args, &mut index, None, "--ytdlp")? {
            opts.tools.ytdlp = Some(PathBuf::from(parse_non_empty_flag_value(path, "--ytdlp")?));
        } else if let Some(path) = parse_flag_or_eq(args, &mut index, None, "--deno")? {
            opts.tools.deno = Some(PathBuf::from(parse_non_empty_flag_value(path, "--deno")?));
        } else if let Some(file) = parse_flag_or_eq(args, &mut index, None, "--cookies")? {
            opts.download_opts.cookies_file = Some(PathBuf::from(parse_non_empty_flag_value(
                file,
                "--cookies",
            )?));
        } else if let Some(browser) =
            parse_flag_or_eq(args, &mut index, None, "--cookies-from-browser")?
        {
            opts.download_opts.cookies_from_browser =
                Some(parse_non_empty_flag_value(browser, "--cookies-from-browser")?);
        } else if let Some(proxy) = parse_flag_or_eq(args, &mut index, None, "--proxy")? {
            opts.download_opts.proxy = Some(parse_non_empty_flag_value(proxy, "--proxy")?);
        } else if arg.starts_with('-') {
            bail!("unknown flag '{arg}' for probe");
        } else if url.is_none() {
            url = Some(arg.clone());
            index += 1;
        } else {
            bail!("unexpected extra argument '{arg}' for probe. Usage: mh-cli probe <url> [flags]");
        }
    }

    if opts.video_only && opts.audio_only {
        bail!("--video and --audio cannot be combined");
    }
    let Some(url) = url else {
        return Ok(CliAction::HelpTopic(HelpTopic::Probe));
    };
    Ok(CliAction::Probe { url, opts })
}

fn looks_like_url(token: &str) -> bool {
    token.starts_with("http://") || token.starts_with("https://")
}

fn parse_download_args(args: &[String], audio_shortcut: bool) -> Result<CliAction> {
    let (positional, mut opts, _, saw_help) = extract_download_options(args, false)?;
    let topic = if audio_shortcut {
        HelpTopic::Audio
    } else {
        HelpTopic::Download
    };
    if saw_help || positional.is_empty() {
        return Ok(CliAction::HelpTopic(topic));
    }

    let mut urls = Vec::new();
    let mut trailing_preset: Option<QualityPreset> = None;

    for (pos_idx, token) in positional.iter().enumerate() {
        if looks_like_url(token) {
            urls.push(token.clone());
        } else if !audio_shortcut
            && urls.len() == 1
            && pos_idx == positional.len() - 1
            && opts.preset.is_none()
        {
            trailing_preset = Some(parse_preset(token)?);
        } else if audio_shortcut
            && urls.len() == 1
            && pos_idx == positional.len() - 1
            && opts.preset.is_none()
        {
            trailing_preset = Some(parse_audio_format_preset(token)?);
        } else {
            bail!(
                "unexpected argument '{token}'. Pass http(s) URLs or use --preset/-p <preset>."
            );
        }
    }

    if urls.is_empty() {
        return Ok(CliAction::HelpTopic(topic));
    }

    let preset = opts
        .preset
        .take()
        .or(trailing_preset)
        .unwrap_or(if audio_shortcut {
            QualityPreset::AudioM4a
        } else {
            QualityPreset::Video1080p
        });

    Ok(CliAction::Download { urls, preset, opts })
}

fn parse_batch_args(args: &[String]) -> Result<CliAction> {
    let (positional, mut opts, _, saw_help) = extract_download_options(args, false)?;
    if saw_help || positional.is_empty() {
        return Ok(CliAction::HelpTopic(HelpTopic::Batch));
    }
    if positional.len() > 1 {
        bail!(
            "unexpected extra argument '{}'. Usage: mh-cli batch <file|-> [flags]",
            positional[1]
        );
    }
    let preset = opts.preset.take().unwrap_or(QualityPreset::Video1080p);
    Ok(CliAction::Batch {
        source: positional[0].clone(),
        preset,
        opts,
    })
}

fn parse_download_collection_args(args: &[String], is_playlist: bool) -> Result<CliAction> {
    let (positional, mut dl_opts, yt_opts, saw_help) = extract_download_options(args, true)?;
    let topic = if is_playlist {
        HelpTopic::DownloadPlaylist
    } else {
        HelpTopic::DownloadChannel
    };
    if saw_help || positional.is_empty() {
        return Ok(CliAction::HelpTopic(topic));
    }
    if positional.len() > 1 {
        bail!("unexpected extra argument '{}'", positional[1]);
    }
    let preset = dl_opts.preset.take().unwrap_or(QualityPreset::Video1080p);
    if is_playlist {
        Ok(CliAction::DownloadPlaylist {
            target: positional[0].clone(),
            preset,
            yt_opts,
            dl_opts,
        })
    } else {
        Ok(CliAction::DownloadChannel {
            target: positional[0].clone(),
            preset,
            yt_opts,
            dl_opts,
        })
    }
}

fn parse_setup_args(args: &[String]) -> Result<CliAction> {
    let mut dry_run = false;
    let mut yes = false;
    for arg in args {
        match arg.as_str() {
            "--dry-run" => dry_run = true,
            "-y" | "--yes" => yes = true,
            other => bail!("unknown flag '{other}' for setup. Valid flags: --dry-run, -y/--yes"),
        }
    }
    Ok(CliAction::Setup { dry_run, yes })
}

fn parse_tools_args(args: &[String]) -> Result<CliAction> {
    let Some(sub) = args.first() else {
        return Ok(CliAction::Help);
    };
    let rest = &args[1..];
    match sub.to_ascii_lowercase().as_str() {
        "status" => {
            if let Some(extra) = rest.first() {
                bail!("unexpected argument '{extra}' for tools status");
            }
            Ok(CliAction::Tools(ToolsAction::Status))
        }
        "check" => {
            let target = match rest {
                [] => ToolTarget::All,
                [name] => parse_tool_target(name)?,
                [_, extra, ..] => bail!("unexpected argument '{extra}' for tools check"),
            };
            Ok(CliAction::Tools(ToolsAction::Check { target }))
        }
        "install" => {
            let mut target: Option<ToolTarget> = None;
            let mut force = false;
            let mut dry_run = false;
            let mut yes = false;
            for arg in rest {
                match arg.as_str() {
                    "--force" => force = true,
                    "--dry-run" => dry_run = true,
                    "-y" | "--yes" => yes = true,
                    other if other.starts_with('-') => {
                        bail!(
                            "unknown flag '{other}' for tools install. Valid flags: --force, --dry-run, -y/--yes"
                        );
                    }
                    other => {
                        if target.is_some() {
                            bail!("unexpected extra argument '{other}' for tools install");
                        }
                        target = Some(parse_tool_target(other)?);
                    }
                }
            }
            Ok(CliAction::Tools(ToolsAction::Install {
                target: target.unwrap_or(ToolTarget::All),
                force,
                dry_run,
                yes,
            }))
        }
        "update" => {
            let mut target: Option<ToolTarget> = None;
            let mut dry_run = false;
            let mut yes = false;
            for arg in rest {
                match arg.as_str() {
                    "--dry-run" => dry_run = true,
                    "-y" | "--yes" => yes = true,
                    other if other.starts_with('-') => {
                        bail!(
                            "unknown flag '{other}' for tools update. Valid flags: --dry-run, -y/--yes"
                        );
                    }
                    other => {
                        if target.is_some() {
                            bail!("unexpected extra argument '{other}' for tools update");
                        }
                        target = Some(parse_tool_target(other)?);
                    }
                }
            }
            Ok(CliAction::Tools(ToolsAction::Update {
                target: target.unwrap_or(ToolTarget::All),
                dry_run,
                yes,
            }))
        }
        "path" => match rest {
            [] => Ok(CliAction::Tools(ToolsAction::Path { tool: None })),
            [name] => {
                let kind = parse_tool_kind(name).ok_or_else(|| {
                    anyhow::anyhow!(
                        "unknown tool '{name}' for tools path. Valid tools: yt-dlp, ffmpeg, deno"
                    )
                })?;
                Ok(CliAction::Tools(ToolsAction::Path { tool: Some(kind) }))
            }
            [_, extra, ..] => bail!("unexpected argument '{extra}' for tools path"),
        },
        "remove" => {
            let mut target: Option<ToolTarget> = None;
            let mut yes = false;
            for arg in rest {
                match arg.as_str() {
                    "-y" | "--yes" => yes = true,
                    other if other.starts_with('-') => {
                        bail!("unknown flag '{other}' for tools remove. Valid flags: -y/--yes");
                    }
                    other => {
                        if target.is_some() {
                            bail!("unexpected extra argument '{other}' for tools remove");
                        }
                        target = Some(parse_tool_target(other)?);
                    }
                }
            }
            let Some(target) = target else {
                bail!(
                    "missing tool target for tools remove. Usage: mh-cli tools remove <{VALID_TOOLS}> [-y]"
                );
            };
            Ok(CliAction::Tools(ToolsAction::Remove { target, yes }))
        }
        "help" | "--help" | "-h" => Ok(CliAction::Help),
        other => bail!(
            "unknown tools subcommand '{other}'. Valid subcommands: status, check, install, update, path, remove"
        ),
    }
}

/// Strip scheme and `www.`/`m.` prefixes from a YouTube host, returning the
/// path+query starting at `/` (e.g. `"/@veritasium"` or `"/playlist?list=PL..."`).
fn youtube_url_path(input: &str) -> Option<&str> {
    let raw = input.trim();
    let without_scheme = raw
        .strip_prefix("https://")
        .or_else(|| raw.strip_prefix("http://"))
        .unwrap_or(raw);
    for host in [
        "www.youtube.com/",
        "youtube.com/",
        "m.youtube.com/",
        "music.youtube.com/",
    ] {
        if let Some(rest) = without_scheme.strip_prefix(host) {
            return Some(rest);
        }
    }
    None
}

/// True if `input` is a bare `@handle` or a YouTube channel URL
/// (`/@...`, `/channel/...`, `/c/...`, `/user/...`).
fn is_youtube_channel_target(input: &str) -> bool {
    let raw = input.trim();
    if let Some(handle) = raw.strip_prefix('@') {
        return !handle.is_empty() && !handle.contains(char::is_whitespace);
    }
    if let Some(path) = youtube_url_path(raw) {
        return path.starts_with('@')
            || path.starts_with("channel/")
            || path.starts_with("c/")
            || path.starts_with("user/");
    }
    false
}

/// True if `input` is a YouTube playlist URL (`/playlist?...list=...`).
fn is_youtube_playlist_url(input: &str) -> bool {
    let Some(path) = youtube_url_path(input) else {
        return false;
    };
    path.starts_with("playlist?") && extract_query_param(path, "list").is_some()
}

fn extract_query_param<'a>(url_or_path: &'a str, key: &str) -> Option<&'a str> {
    let (_, query) = url_or_path.split_once('?')?;
    let query = query.split('#').next().unwrap_or(query);
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=')
            && k == key
            && !v.is_empty()
        {
            return Some(v);
        }
    }
    None
}

/// Extract a bare YouTube video ID from a URL or return the trimmed input.
fn extract_video_id(input: &str) -> String {
    let raw = input.trim();
    if let Some(path) = youtube_url_path(raw) {
        if let Some(v) = extract_query_param(path, "v") {
            return v.to_string();
        }
        for prefix in ["shorts/", "live/", "embed/", "v/"] {
            if let Some(rest) = path.strip_prefix(prefix) {
                let id = rest.split(['?', '&', '/', '#']).next().unwrap_or("");
                if !id.is_empty() {
                    return id.to_string();
                }
            }
        }
    }
    let without_scheme = raw
        .strip_prefix("https://")
        .or_else(|| raw.strip_prefix("http://"))
        .unwrap_or(raw);
    if let Some(rest) = without_scheme.strip_prefix("youtu.be/") {
        let id = rest.split(['?', '&', '/', '#']).next().unwrap_or("");
        if !id.is_empty() {
            return id.to_string();
        }
    }
    raw.to_string()
}

/// Extract a bare YouTube playlist ID from a URL (`list=...`) or return the trimmed input.
fn extract_playlist_id(input: &str) -> String {
    let raw = input.trim();
    if let Some(list) = extract_query_param(raw, "list") {
        return list.to_string();
    }
    raw.to_string()
}

/// Parse arguments (without the program name) into an action.
/// Unknown first arguments are smart-routed:
/// - bare `@handle` or YouTube channel URL -> `channel`
/// - YouTube playlist URL -> `playlist`
/// - media URLs -> `download` (with optional trailing preset and `-o`/`--output`)
/// - plain text -> `search`
fn parse_help_topic(topic: &str) -> Option<HelpTopic> {
    match topic.to_ascii_lowercase().as_str() {
        "download" | "dl" | "get" => Some(HelpTopic::Download),
        "audio" => Some(HelpTopic::Audio),
        "batch" => Some(HelpTopic::Batch),
        "download-playlist" => Some(HelpTopic::DownloadPlaylist),
        "download-channel" => Some(HelpTopic::DownloadChannel),
        "probe" => Some(HelpTopic::Probe),
        "presets" => Some(HelpTopic::Presets),
        _ => None,
    }
}

fn parse_args(args: &[String]) -> Result<CliAction> {
    let Some(first) = args.first() else {
        return Ok(CliAction::Help);
    };
    match first.to_ascii_lowercase().as_str() {
        "doctor" => Ok(CliAction::Doctor),
        "setup" => parse_setup_args(&args[1..]),
        "tools" => parse_tools_args(&args[1..]),
        "feed" => parse_feed_args(&args[1..]),
        "search" => parse_search_args(&args[1..]),
        "info" => parse_info_args(&args[1..]),
        "channel" => parse_channel_args(&args[1..]),
        "playlist" => parse_playlist_args(&args[1..]),
        "yt-check" => parse_yt_check_args(&args[1..]),
        "presets" => {
            if args.get(1).is_some_and(|a| a == "--help" || a == "-h") {
                Ok(CliAction::HelpTopic(HelpTopic::Presets))
            } else {
                Ok(CliAction::Presets)
            }
        }
        "probe" => parse_probe_args(&args[1..]),
        "download" | "dl" | "get" => parse_download_args(&args[1..], false),
        "audio" => parse_download_args(&args[1..], true),
        "batch" => parse_batch_args(&args[1..]),
        "download-playlist" => parse_download_collection_args(&args[1..], true),
        "download-channel" => parse_download_collection_args(&args[1..], false),
        "--version" | "-v" => Ok(CliAction::Version),
        "help" => match args.get(1).and_then(|t| parse_help_topic(t)) {
            Some(topic) => Ok(CliAction::HelpTopic(topic)),
            None => Ok(CliAction::Help),
        },
        "--help" | "-h" => Ok(CliAction::Help),
        _ => {
            // Smart-route YouTube channels and playlists before generic media URLs.
            if is_youtube_channel_target(first) {
                let (extra, opts) = extract_youtube_opts(&args[1..], true)?;
                if let Some(unexpected) = extra.first() {
                    bail!("unexpected extra argument '{unexpected}' after channel target");
                }
                return Ok(CliAction::Channel {
                    target: first.clone(),
                    opts,
                });
            }
            if is_youtube_playlist_url(first) {
                let (extra, opts) = extract_youtube_opts(&args[1..], true)?;
                if let Some(unexpected) = extra.first() {
                    bail!("unexpected extra argument '{unexpected}' after playlist URL");
                }
                return Ok(CliAction::Playlist {
                    target: first.clone(),
                    opts,
                });
            }

            // Smart-route a direct media URL first so trailing `<preset>` and
            // download flags are preserved instead of turning `<url> <preset>`
            // into a search query.
            match mh_router::classify(first) {
                RouteIntent::YouTubeVideo { url, .. }
                | RouteIntent::ExternalMediaUrl { url, .. } => {
                    let (positional, mut opts, _, saw_help) =
                        extract_download_options(&args[1..], false)?;
                    if saw_help {
                        return Ok(CliAction::HelpTopic(HelpTopic::Download));
                    }
                    let mut urls = vec![url];
                    let mut trailing_preset = None;
                    for (pos_idx, token) in positional.iter().enumerate() {
                        if looks_like_url(token) {
                            urls.push(token.clone());
                        } else if urls.len() == 1
                            && pos_idx == positional.len() - 1
                            && opts.preset.is_none()
                        {
                            trailing_preset = Some(parse_preset(token)?);
                        } else {
                            bail!(
                                "unexpected extra argument '{token}'. Usage: mh-cli <url> [preset] [flags]"
                            );
                        }
                    }
                    let preset = opts
                        .preset
                        .take()
                        .or(trailing_preset)
                        .unwrap_or(QualityPreset::Video1080p);
                    Ok(CliAction::Download { urls, preset, opts })
                }
                _ => match mh_router::classify(&args.join(" ")) {
                    RouteIntent::YouTubeVideo { url, .. }
                    | RouteIntent::ExternalMediaUrl { url, .. } => Ok(CliAction::Download {
                        urls: vec![url],
                        preset: QualityPreset::Video1080p,
                        opts: DownloadCliOpts::default(),
                    }),
                    RouteIntent::SearchQuery(query) => Ok(CliAction::Search {
                        query,
                        filter: SearchFilter::Videos,
                        opts: YouTubeOpts::default(),
                    }),
                    _ => Ok(CliAction::Help),
                },
            }
        }
    }
}

fn print_help() {
    println!(
        "MediaHub CLI\n\n\
         Usage:\n  \
         mh-cli doctor                                         Check yt-dlp, FFmpeg, and Deno\n  \
         mh-cli setup [--dry-run] [-y|--yes]                   Install missing or outdated tools\n  \
         mh-cli tools <status|check|install|update|path|remove> Manage yt-dlp, FFmpeg, and Deno\n  \
         mh-cli feed [category] [yt-opts]                      trending|music|gaming|tech|news|sports|education\n  \
         mh-cli search <query...> [--type <t>] [yt-opts]       all|videos|channels|playlists (default: videos)\n  \
         mh-cli info <id-or-url> [--desc] [--related] [yt-opts] Inspect YouTube video metadata\n  \
         mh-cli channel <@handle|id|url> [yt-opts]             List a channel's info and latest videos\n  \
         mh-cli playlist <id-or-url> [yt-opts]                 List a playlist's videos\n  \
         mh-cli yt-check [--country <CC>] [--lang <LL>]        Probe rustypipe and oxipipe backends\n  \
         mh-cli presets                                        List quality presets and codec selectors\n  \
         mh-cli probe <url> [probe-opts]                       Show downloadable formats\n  \
         mh-cli download|dl|get <url...> [preset] [dl-opts]    Download one or more URLs\n  \
         mh-cli audio <url...> [mp3|m4a|opus|flac|wav] [opts]  Audio-only shortcut (default: m4a)\n  \
         mh-cli batch <file|-> [dl-opts]                       Download URLs from a file or stdin\n  \
         mh-cli download-playlist <id-or-url> [yt+dl-opts]     Download videos from a playlist\n  \
         mh-cli download-channel <@handle|id|url> [yt+dl-opts] Download latest videos from a channel\n  \
         mh-cli --version | -v                                 Print CLI version\n\n\
         Run `mh-cli <command> --help` for detailed flags on download, audio, batch, probe, or presets.\n\n\
         Smart routing: paste a video URL to download, @handle or channel URL to browse channel,\n\
         playlist URL to browse playlist, or plain text to search."
    );
}

fn print_help_topic(topic: HelpTopic) {
    match topic {
        HelpTopic::Download
        | HelpTopic::Audio
        | HelpTopic::Batch
        | HelpTopic::DownloadPlaylist
        | HelpTopic::DownloadChannel => {
            let header = match topic {
                HelpTopic::Audio => "Usage: mh-cli audio <url...> [mp3|m4a|opus|flac|wav] [dl-opts]",
                HelpTopic::Batch => "Usage: mh-cli batch <file|-> [dl-opts]",
                HelpTopic::DownloadPlaylist => {
                    "Usage: mh-cli download-playlist <id-or-url> [yt-opts] [dl-opts]"
                }
                HelpTopic::DownloadChannel => {
                    "Usage: mh-cli download-channel <@handle|id|url> [yt-opts] [dl-opts]"
                }
                _ => "Usage: mh-cli download|dl|get <url...> [preset] [dl-opts]",
            };
            println!(
                "{header}\n\n\
                 Quality & Format:\n  \
                 -p, --preset <name>          1080p|best|720p|480p|mp3|m4a|opus|flac|wav\n  \
                 -f, --format <id>            Custom yt-dlp format ID (auto-pairs audio for video-only)\n  \
                 --audio-format <fmt>         mp3|m4a|opus|flac|wav\n  \
                 --audio-lang <lang>          Prefer audio language track over auto-dubs (e.g. en, ar)\n\n\
                 Output & Queue:\n  \
                 -o, --output <dir>           Output directory (default: current working directory)\n  \
                 --subfolder                  Create a playlist/channel subfolder under output dir\n  \
                 -j, --concurrency <1..8>     Parallel downloads (default: 1 single, 3 batch)\n  \
                 --fragments <1..16>          Concurrent DASH/HLS fragments (default: 4)\n  \
                 --continue-on-error          Keep going in multi-URL/batch runs and print summary\n  \
                 --dry-run                    Show resolved plan without downloading\n  \
                 --json                       Emit NDJSON progress/result events\n  \
                 -q, --quiet                  Suppress progress and status text\n  \
                 --no-progress                Disable progress bar (auto-disabled when not a TTY)\n  \
                 --print-path                 Print only final output path(s) to stdout\n\n\
                 Advanced Options:\n  \
                 --cookies <file>             Netscape cookies file (contents are never logged)\n  \
                 --cookies-from-browser <b>   Read cookies from browser (chrome, edge, firefox, brave)\n  \
                 --clip <start-end>           Download time slice (e.g. 01:15-02:30)\n  \
                 --subs [langs]               Embed subtitles (optional comma-separated langs, e.g. en,ar)\n  \
                 --embed-metadata             Embed media metadata tags\n  \
                 --embed-thumb                Embed thumbnail as cover art\n  \
                 --embed-chapters             Embed video chapters\n  \
                 --sponsorblock <mark|remove> Mark or cut SponsorBlock segments\n  \
                 --limit-rate <rate>          Bandwidth cap (e.g. 5M, 500K)\n  \
                 --proxy <url>                HTTP/SOCKS5 proxy URL\n  \
                 --archive <file>             Skip already-downloaded IDs via yt-dlp archive file\n  \
                 --ytdlp|--ffmpeg|--deno <p>  Override managed tool binary paths"
            );
        }
        HelpTopic::Probe => println!(
            "Usage: mh-cli probe <url> [flags]\n\n\
             Flags:\n  \
             --json                     Print ProbedMedia as JSON\n  \
             --video                    Show video formats only\n  \
             --audio                    Show audio-only formats only\n  \
             --verbose                  Include raw vcodec/acodec strings\n  \
             --cookies <file>           Netscape cookies file\n  \
             --cookies-from-browser <b> Read cookies from browser\n  \
             --proxy <url>              HTTP/SOCKS5 proxy URL\n  \
             --ytdlp <path>             Override yt-dlp binary path\n  \
             --deno <path>              Override Deno binary path"
        ),
        HelpTopic::Presets => println!(
            "Usage: mh-cli presets\n\n\
             Lists all built-in quality presets, their codec priority, and yt-dlp selectors."
        ),
    }
}

fn format_tool_row(kind: ToolKind, info: Option<&ToolInfo>) -> String {
    let (status, version, path, source) = match info {
        Some(info) => {
            let status = match info.status {
                ToolStatus::Ready => "OK",
                ToolStatus::Missing => "MISSING",
                ToolStatus::Broken => "BROKEN",
                ToolStatus::TimedOut => "TIMEOUT",
            };
            let version = info.version.clone().unwrap_or_else(|| "-".to_string());
            let (path, source) = match &info.path {
                Some(path) => (
                    path.display().to_string(),
                    if info.is_managed { "managed" } else { "system" },
                ),
                None => ("-".to_string(), "-"),
            };
            (status, version, path, source)
        }
        None => ("MISSING", "-".to_string(), "-".to_string(), "-"),
    };
    format!(
        "{:<8} {:<8} {:<24} {:<8} {}",
        kind.display_name(),
        status,
        version,
        source,
        path
    )
}

fn snapshot_info(snapshot: &ToolchainSnapshot, kind: ToolKind) -> Option<&ToolInfo> {
    match kind {
        ToolKind::YtDlp => snapshot.ytdlp.as_ref(),
        ToolKind::Ffmpeg => snapshot.ffmpeg.as_ref(),
        ToolKind::Deno => snapshot.deno.as_ref(),
    }
}

fn print_snapshot(snapshot: &ToolchainSnapshot, bin_dir: &Path) {
    println!(
        "{:<8} {:<8} {:<24} {:<8} Path",
        "Tool", "Status", "Version", "Source"
    );
    println!("{}", format_tool_row(ToolKind::YtDlp, snapshot.ytdlp.as_ref()));
    println!(
        "{}",
        format_tool_row(ToolKind::Ffmpeg, snapshot.ffmpeg.as_ref())
    );
    println!("{}", format_tool_row(ToolKind::Deno, snapshot.deno.as_ref()));
    println!("\nManaged bin: {}", bin_dir.display());
}

fn confirm_proceed() -> Result<bool> {
    print!("Proceed? [y/N] ");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    Ok(matches!(line.trim().to_ascii_lowercase().as_str(), "y" | "yes"))
}

enum PlanStep {
    Install,
    Reinstall,
    Update { installed: String, latest: String },
}

fn format_plan_line(kind: ToolKind, step: &PlanStep) -> String {
    match step {
        PlanStep::Install => format!("  - {}: install", kind.display_name()),
        PlanStep::Reinstall => format!("  - {}: reinstall managed copy (--force)", kind.display_name()),
        PlanStep::Update { installed, latest } => {
            format!("  - {}: update {installed} -> {latest}", kind.display_name())
        }
    }
}

async fn run_tool_plan(
    manager: &ToolManager,
    plan: Vec<(ToolKind, PlanStep)>,
    dry_run: bool,
    yes: bool,
) -> Result<()> {
    println!("Planned actions:");
    for (kind, step) in &plan {
        println!("{}", format_plan_line(*kind, step));
    }
    if dry_run {
        println!("Dry run: no changes made.");
        return Ok(());
    }
    if !yes && !confirm_proceed()? {
        println!("Aborted.");
        return Ok(());
    }

    for (kind, step) in plan {
        let (sender, receiver) = async_channel::unbounded::<InstallProgress>();
        let printer = tokio::spawn(async move {
            let mut printed_any = false;
            let mut ended_with_newline = false;
            while let Ok(progress) = receiver.recv().await {
                printed_any = true;
                print!(
                    "\r{:<8} {:>3.0}% {}\x1b[K",
                    progress.tool.display_name(),
                    progress.fraction * 100.0,
                    progress.message
                );
                let _ = std::io::stdout().flush();
                if progress.done {
                    println!();
                    ended_with_newline = true;
                } else {
                    ended_with_newline = false;
                }
            }
            if printed_any && !ended_with_newline {
                println!();
            }
        });

        let result = match step {
            PlanStep::Reinstall => manager.install_or_update(kind, Some(sender)).await,
            PlanStep::Install | PlanStep::Update { .. } => manager
                .ensure_tool(kind, Some(sender), true)
                .await
                .map(|outcome| outcome.info().clone()),
        };
        // Always drain and finish the progress printer cleanly before
        // propagating any error so stderr never collides with `\r`.
        let _ = printer.await;
        let info = result.with_context(|| format!("installing {}", kind.display_name()))?;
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

async fn check_updates_for(
    manager: &ToolManager,
    snapshot: &ToolchainSnapshot,
    kinds: &[ToolKind],
) -> Vec<(ToolKind, Option<String>)> {
    let check_one = |kind: ToolKind| async move {
        if snapshot_info(snapshot, kind).is_some_and(ToolInfo::is_ready) {
            manager.check_update(kind).await
        } else {
            None
        }
    };
    let (ytdlp, ffmpeg, deno) = tokio::join!(
        async {
            if kinds.contains(&ToolKind::YtDlp) {
                check_one(ToolKind::YtDlp).await
            } else {
                None
            }
        },
        async {
            if kinds.contains(&ToolKind::Ffmpeg) {
                check_one(ToolKind::Ffmpeg).await
            } else {
                None
            }
        },
        async {
            if kinds.contains(&ToolKind::Deno) {
                check_one(ToolKind::Deno).await
            } else {
                None
            }
        },
    );
    kinds
        .iter()
        .copied()
        .map(|kind| {
            let latest = match kind {
                ToolKind::YtDlp => ytdlp.clone(),
                ToolKind::Ffmpeg => ffmpeg.clone(),
                ToolKind::Deno => deno.clone(),
            };
            (kind, latest)
        })
        .collect()
}

async fn doctor() -> Result<()> {
    let manager = ToolManager::new_default();
    let snapshot = manager.inspect_all().await;
    print_snapshot(&snapshot, manager.bin_dir());
    if !snapshot.all_ready() {
        println!("\nSome tools are missing or not ready. Run `mh-cli setup` to fix them.");
    }
    Ok(())
}

async fn setup(dry_run: bool, yes: bool) -> Result<()> {
    let manager = ToolManager::new_default();
    let snapshot = manager.inspect_all().await;
    let kinds = ToolTarget::All.kinds();
    let updates = check_updates_for(&manager, &snapshot, &kinds).await;

    let mut plan = Vec::new();
    for (kind, latest) in updates {
        let info = snapshot_info(&snapshot, kind);
        if !info.is_some_and(ToolInfo::is_ready) {
            plan.push((kind, PlanStep::Install));
        } else if let Some(latest) = latest {
            let installed = info
                .and_then(|i| i.version.clone())
                .unwrap_or_else(|| "unknown".to_string());
            plan.push((kind, PlanStep::Update { installed, latest }));
        }
    }

    if plan.is_empty() {
        println!("All tools are already installed and up to date.");
        print_snapshot(&snapshot, manager.bin_dir());
        return Ok(());
    }

    run_tool_plan(&manager, plan, dry_run, yes).await
}

async fn tools_check(target: ToolTarget) -> Result<()> {
    let manager = ToolManager::new_default();
    let snapshot = manager.inspect_all().await;
    let kinds = target.kinds();
    let updates = check_updates_for(&manager, &snapshot, &kinds).await;

    for (kind, latest) in updates {
        let info = snapshot_info(&snapshot, kind);
        match info {
            Some(info) if info.is_ready() => {
                let installed = info.version.as_deref().unwrap_or("unknown");
                if let Some(latest) = latest {
                    println!(
                        "{:<8} {installed} -> {latest} (update available)",
                        kind.display_name()
                    );
                } else if kind == ToolKind::Ffmpeg {
                    println!(
                        "{:<8} {installed} (rolling build; up to date)",
                        kind.display_name()
                    );
                } else {
                    println!("{:<8} {installed} (up to date)", kind.display_name());
                }
            }
            Some(info) => {
                let status = match info.status {
                    ToolStatus::Ready => "OK",
                    ToolStatus::Missing => "MISSING",
                    ToolStatus::Broken => "BROKEN",
                    ToolStatus::TimedOut => "TIMEOUT",
                };
                println!(
                    "{:<8} {status} (run `mh-cli tools install {}`)",
                    kind.display_name(),
                    tool_slug(kind)
                );
            }
            None => {
                println!(
                    "{:<8} MISSING (run `mh-cli tools install {}`)",
                    kind.display_name(),
                    tool_slug(kind)
                );
            }
        }
    }
    Ok(())
}

async fn tools_install(target: ToolTarget, force: bool, dry_run: bool, yes: bool) -> Result<()> {
    let manager = ToolManager::new_default();
    let snapshot = manager.inspect_all().await;

    let mut plan = Vec::new();
    for kind in target.kinds() {
        let ready = snapshot_info(&snapshot, kind).is_some_and(ToolInfo::is_ready);
        if force {
            plan.push((kind, PlanStep::Reinstall));
        } else if !ready {
            plan.push((kind, PlanStep::Install));
        }
    }

    if plan.is_empty() {
        println!("Requested tool(s) are already installed. Use --force to reinstall a managed copy.");
        return Ok(());
    }

    run_tool_plan(&manager, plan, dry_run, yes).await
}

async fn tools_update(target: ToolTarget, dry_run: bool, yes: bool) -> Result<()> {
    let manager = ToolManager::new_default();
    let snapshot = manager.inspect_all().await;
    let kinds = target.kinds();
    let updates = check_updates_for(&manager, &snapshot, &kinds).await;

    let mut plan = Vec::new();
    for (kind, latest) in updates {
        let info = snapshot_info(&snapshot, kind);
        if !info.is_some_and(ToolInfo::is_ready) {
            println!(
                "{} is not installed; run `mh-cli tools install {}` first.",
                kind.display_name(),
                tool_slug(kind)
            );
            continue;
        }
        if let Some(latest) = latest {
            let installed = info
                .and_then(|i| i.version.clone())
                .unwrap_or_else(|| "unknown".to_string());
            plan.push((kind, PlanStep::Update { installed, latest }));
        }
    }

    if plan.is_empty() {
        println!("Requested tool(s) are already up to date.");
        return Ok(());
    }

    run_tool_plan(&manager, plan, dry_run, yes).await
}

fn tools_path(tool: Option<ToolKind>) -> Result<()> {
    let manager = ToolManager::new_default();
    match tool {
        None => {
            println!("{}", manager.bin_dir().display());
            Ok(())
        }
        Some(kind) => match manager.find(kind) {
            Some(path) => {
                println!("{}", path.display());
                Ok(())
            }
            None => bail!("{} not found", kind.display_name()),
        },
    }
}

async fn tools_remove(target: ToolTarget, yes: bool) -> Result<()> {
    let manager = ToolManager::new_default();
    let kinds = target.kinds();

    println!(
        "Planned removals (managed copies only in {}):",
        manager.bin_dir().display()
    );
    for kind in &kinds {
        if *kind == ToolKind::Ffmpeg {
            println!("  - {} (and ffprobe)", kind.display_name());
        } else {
            println!("  - {}", kind.display_name());
        }
    }
    if !yes && !confirm_proceed()? {
        println!("Aborted.");
        return Ok(());
    }

    for kind in kinds {
        let removed = manager
            .remove_managed(kind)
            .await
            .with_context(|| format!("removing managed {}", kind.display_name()))?;
        if removed {
            println!("Removed managed {}.", kind.display_name());
        } else {
            println!("{}: no managed copy found.", kind.display_name());
        }
    }
    Ok(())
}

async fn run_tools(action: ToolsAction) -> Result<()> {
    match action {
        ToolsAction::Status => doctor().await,
        ToolsAction::Check { target } => tools_check(target).await,
        ToolsAction::Install {
            target,
            force,
            dry_run,
            yes,
        } => tools_install(target, force, dry_run, yes).await,
        ToolsAction::Update {
            target,
            dry_run,
            yes,
        } => tools_update(target, dry_run, yes).await,
        ToolsAction::Path { tool } => tools_path(tool),
        ToolsAction::Remove { target, yes } => tools_remove(target, yes).await,
    }
}

fn env_non_empty(var: &str) -> Option<String> {
    std::env::var(var)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn resolve_youtube_config(country: Option<&str>, lang: Option<&str>) -> YouTubeConfig {
    let defaults = YouTubeConfig::default();
    YouTubeConfig {
        cache_dir: defaults.cache_dir,
        country: country
            .map(ToString::to_string)
            .or_else(|| env_non_empty("MH_COUNTRY"))
            .unwrap_or(defaults.country),
        language: lang
            .map(ToString::to_string)
            .or_else(|| env_non_empty("MH_LANG"))
            .unwrap_or(defaults.language),
    }
}

fn build_youtube_engine(opts: &YouTubeOpts) -> Result<YouTubeEngine> {
    let config = resolve_youtube_config(opts.country.as_deref(), opts.lang.as_deref());
    Ok(YouTubeEngine::new_with_primary(config, opts.backend)?)
}

fn apply_limit<T>(items: &mut Vec<T>, limit: usize) {
    if limit > 0 && items.len() > limit {
        items.truncate(limit);
    }
}

fn search_item_url(item: &SearchItem) -> String {
    match item {
        SearchItem::Video(video) => video.watch_url.clone(),
        SearchItem::Channel { channel_id, .. } => {
            format!("https://www.youtube.com/channel/{channel_id}")
        }
        SearchItem::Playlist { playlist_id, .. } => {
            format!("https://www.youtube.com/playlist?list={playlist_id}")
        }
    }
}

fn print_video_row(index: usize, video: &VideoCard) {
    let duration = format_duration(video.duration_secs, video.is_live);
    let badge = if duration.is_empty() {
        String::new()
    } else {
        format!("[{duration}] ")
    };
    println!("{:>2}. {badge}{}", index + 1, video.title);
    let meta: Vec<&str> = [video.channel_name.trim(), video.views_text.trim()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect();
    if !meta.is_empty() {
        println!("    {}", meta.join(" · "));
    }
    println!("    {}", video.watch_url);
}

fn print_videos(videos: &[VideoCard]) {
    if videos.is_empty() {
        println!("No videos found.");
        return;
    }
    for (index, video) in videos.iter().enumerate() {
        print_video_row(index, video);
    }
}

fn print_search_items(items: &[SearchItem]) {
    if items.is_empty() {
        println!("No results found.");
        return;
    }
    for (index, item) in items.iter().enumerate() {
        match item {
            SearchItem::Video(video) => print_video_row(index, video),
            SearchItem::Channel {
                channel_id,
                name,
                subscriber_count,
                description,
                ..
            } => {
                let subs = subscriber_count
                    .as_deref()
                    .map(|s| format!("{s} subscribers"))
                    .unwrap_or_else(|| "Channel".to_string());
                println!(
                    "{:>2}. [CHANNEL] {name}\n    {subs} · https://www.youtube.com/channel/{channel_id}",
                    index + 1
                );
                if !description.trim().is_empty() {
                    println!("    {}", description.trim());
                }
            }
            SearchItem::Playlist {
                playlist_id,
                title,
                channel_name,
                video_count,
                ..
            } => {
                let count = video_count
                    .map(|n| format!("{n} videos"))
                    .unwrap_or_else(|| "Playlist".to_string());
                let owner = if channel_name.is_empty() {
                    String::new()
                } else {
                    format!("{channel_name} · ")
                };
                println!(
                    "{:>2}. [PLAYLIST] {title}\n    {owner}{count} · https://www.youtube.com/playlist?list={playlist_id}",
                    index + 1
                );
            }
        }
    }
}

async fn paginate_videos(
    engine: &YouTubeEngine,
    mut items: Vec<VideoCard>,
    mut cursor: Option<PageCursor>,
    opts: &YouTubeOpts,
) -> Result<Vec<VideoCard>> {
    let mut fetched_pages = 1;
    while fetched_pages < opts.pages
        && (opts.limit == 0 || items.len() < opts.limit)
        && let Some(next) = cursor
    {
        let page = engine.fetch_more_videos(&next).await?;
        items.extend(page.items);
        cursor = page.next_cursor;
        fetched_pages += 1;
    }
    apply_limit(&mut items, opts.limit);
    Ok(items)
}

async fn feed(category: FeedCategory, opts: YouTubeOpts) -> Result<()> {
    let engine = build_youtube_engine(&opts)?;
    let first = engine.fetch_feed(category, true).await?;
    let videos = paginate_videos(&engine, first.items, first.next_cursor, &opts).await?;
    if opts.json {
        println!("{}", serde_json::to_string_pretty(&videos)?);
    } else if opts.urls {
        for video in &videos {
            println!("{}", video.watch_url);
        }
    } else {
        print_videos(&videos);
    }
    Ok(())
}

async fn search(query: &str, filter: SearchFilter, opts: YouTubeOpts) -> Result<()> {
    let engine = build_youtube_engine(&opts)?;
    let first = engine.search(query, filter).await?;
    let mut items = first.items;
    let mut cursor = first.next_cursor;
    let mut fetched_pages = 1;
    while fetched_pages < opts.pages
        && (opts.limit == 0 || items.len() < opts.limit)
        && let Some(next) = cursor
    {
        let page = engine.fetch_more_search(&next).await?;
        items.extend(page.items);
        cursor = page.next_cursor;
        fetched_pages += 1;
    }
    apply_limit(&mut items, opts.limit);

    if opts.json {
        println!("{}", serde_json::to_string_pretty(&items)?);
    } else if opts.urls {
        for item in &items {
            println!("{}", search_item_url(item));
        }
    } else {
        print_search_items(&items);
    }
    Ok(())
}

fn print_video_info(info: &VideoInfo, show_desc: bool, show_related: bool, limit: usize) {
    let duration = format_duration(info.card.duration_secs, info.card.is_live);
    if duration.is_empty() {
        println!("{}", info.card.title);
    } else {
        println!("[{duration}] {}", info.card.title);
    }

    let subs = info
        .subscriber_count_text
        .as_deref()
        .map(|s| format!(" ({s} subscribers)"))
        .unwrap_or_default();
    println!("Channel: {}{subs}", info.card.channel_name);

    let mut stats = Vec::new();
    if !info.card.views_text.is_empty() {
        stats.push(info.card.views_text.clone());
    }
    if let Some(likes) = &info.likes_text {
        stats.push(format!("{likes} likes"));
    }
    if !info.card.published_text.is_empty() {
        stats.push(info.card.published_text.clone());
    }
    if !stats.is_empty() {
        println!("Stats:   {}", stats.join(" · "));
    }
    println!("URL:     {}", info.card.watch_url);

    let desc = info.description.trim();
    if !desc.is_empty() {
        println!();
        if show_desc {
            println!("{desc}");
        } else {
            let preview: Vec<&str> = desc
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .take(3)
                .collect();
            println!("{}", preview.join("\n"));
            if desc.lines().filter(|l| !l.trim().is_empty()).count() > 3 {
                println!("... (use --desc for full description)");
            }
        }
    }

    if show_related {
        println!("\nRelated videos:");
        let mut related = info.related.clone();
        apply_limit(&mut related, limit);
        print_videos(&related);
    }
}

async fn info(target: &str, show_desc: bool, show_related: bool, opts: YouTubeOpts) -> Result<()> {
    let engine = build_youtube_engine(&opts)?;
    let video_id = extract_video_id(target);
    let info = engine.get_video_info(&video_id).await?;
    if opts.json {
        println!("{}", serde_json::to_string_pretty(&info)?);
    } else if opts.urls {
        if show_related {
            let mut related = info.related;
            apply_limit(&mut related, opts.limit);
            for video in &related {
                println!("{}", video.watch_url);
            }
        } else {
            println!("{}", info.card.watch_url);
        }
    } else {
        print_video_info(&info, show_desc, show_related, opts.limit);
    }
    Ok(())
}

fn print_channel(info: &ChannelInfo) {
    let subs = info
        .subscriber_count
        .as_deref()
        .map(|s| format!(" · {s} subscribers"))
        .unwrap_or_default();
    println!("{}{subs}", info.name);
    println!("https://www.youtube.com/channel/{}", info.channel_id);
    if !info.description.trim().is_empty() {
        let first_line = info
            .description
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or("");
        if !first_line.is_empty() {
            println!("{first_line}");
        }
    }
    println!();
    print_videos(&info.videos);
}

async fn channel(target: &str, opts: YouTubeOpts) -> Result<()> {
    let engine = build_youtube_engine(&opts)?;
    let (mut info, cursor) = engine.get_channel(target).await?;
    info.videos = paginate_videos(&engine, info.videos, cursor, &opts).await?;
    if opts.json {
        println!("{}", serde_json::to_string_pretty(&info)?);
    } else if opts.urls {
        for video in &info.videos {
            println!("{}", video.watch_url);
        }
    } else {
        print_channel(&info);
    }
    Ok(())
}

fn print_playlist(info: &PlaylistInfo) {
    let mut meta = Vec::new();
    if !info.channel_name.is_empty() {
        meta.push(info.channel_name.clone());
    }
    if let Some(count) = info.video_count {
        meta.push(format!("{count} videos"));
    }
    println!("{}", info.title);
    if !meta.is_empty() {
        println!("{}", meta.join(" · "));
    }
    println!("https://www.youtube.com/playlist?list={}", info.playlist_id);
    println!();
    print_videos(&info.videos);
}

async fn playlist(target: &str, opts: YouTubeOpts) -> Result<()> {
    let engine = build_youtube_engine(&opts)?;
    let playlist_id = extract_playlist_id(target);
    let (mut info, cursor) = engine.get_playlist(&playlist_id).await?;
    info.videos = paginate_videos(&engine, info.videos, cursor, &opts).await?;
    if opts.json {
        println!("{}", serde_json::to_string_pretty(&info)?);
    } else if opts.urls {
        for video in &info.videos {
            println!("{}", video.watch_url);
        }
    } else {
        print_playlist(&info);
    }
    Ok(())
}

async fn probe_backend(
    label: &str,
    kind: BackendKind,
    base_config: &YouTubeConfig,
) -> (String, bool) {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let temp_dir = std::env::temp_dir().join(format!(
        "mh-cli-yt-check-{label}-{}-{nanos}",
        std::process::id()
    ));
    let config = YouTubeConfig {
        cache_dir: temp_dir.clone(),
        country: base_config.country.clone(),
        language: base_config.language.clone(),
    };
    let started = Instant::now();
    // Note: YouTubeEngine wraps both backends with automatic failover, so each
    // isolated instance probes with `kind` as primary and reports combined errors
    // if both fail.
    let result = match YouTubeEngine::new_with_primary(config, kind) {
        Ok(engine) => engine
            .get_video_info(YT_CHECK_PROBE_VIDEO_ID)
            .await
            .map(|_| ()),
        Err(error) => Err(error),
    };
    let elapsed_ms = started.elapsed().as_millis();
    let _ = std::fs::remove_dir_all(&temp_dir);

    match result {
        Ok(()) => (format!("{label:<10} OK    ({elapsed_ms} ms)"), true),
        Err(error) => (format!("{label:<10} FAIL  ({elapsed_ms} ms) — {error}"), false),
    }
}

async fn yt_check(country: Option<String>, lang: Option<String>) -> Result<()> {
    let base_config = resolve_youtube_config(country.as_deref(), lang.as_deref());
    let (rusty, oxi) = tokio::join!(
        probe_backend("rustypipe", BackendKind::RustyPipe, &base_config),
        probe_backend("oxipipe", BackendKind::OxiPipe, &base_config),
    );
    println!("{}", rusty.0);
    println!("{}", oxi.0);
    if !rusty.1 && !oxi.1 {
        bail!("both YouTube backends failed health check");
    }
    Ok(())
}

/// Build a download engine using explicit `--ytdlp`/`--ffmpeg`/`--deno`
/// overrides when provided, falling back to `mh-tools` auto-detection.
async fn build_download_engine(
    output_dir: PathBuf,
    concurrency: usize,
    fragments: u8,
    overrides: &ToolOverrides,
) -> Result<DownloadEngine> {
    let (ytdlp_path, ffmpeg_path, deno_path) = if overrides.ytdlp.is_some() {
        (
            overrides.ytdlp.clone(),
            overrides.ffmpeg.clone(),
            overrides.deno.clone(),
        )
    } else {
        let snapshot = ToolManager::new_default().inspect_all().await;
        if snapshot.ytdlp_path().is_none() {
            bail!("yt-dlp is not ready. Run `mh-cli setup` to install required tools.");
        }
        (
            snapshot.ytdlp_path().map(Path::to_path_buf),
            overrides
                .ffmpeg
                .clone()
                .or_else(|| snapshot.ffmpeg_path().map(Path::to_path_buf)),
            overrides
                .deno
                .clone()
                .or_else(|| snapshot.deno_path().map(Path::to_path_buf)),
        )
    };
    Ok(DownloadEngine::new(DownloaderConfig {
        ytdlp_path,
        ffmpeg_path,
        deno_path,
        default_output_dir: output_dir,
        max_concurrent: concurrency.clamp(1, 8),
        concurrent_fragments: fragments.clamp(1, 16),
    }))
}

fn resolve_output_dir(output_dir: Option<PathBuf>) -> PathBuf {
    output_dir.unwrap_or_else(|| {
        std::env::current_dir().unwrap_or_else(|_| DownloaderConfig::default().default_output_dir)
    })
}

fn sanitize_folder_name(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        "MediaHub".to_string()
    } else {
        trimmed.chars().take(80).collect()
    }
}

fn print_presets() {
    let all = [
        ("1080p", QualityPreset::Video1080p),
        ("best", QualityPreset::BestMp4),
        ("720p", QualityPreset::Video720p),
        ("480p", QualityPreset::Video480p),
        ("mp3", QualityPreset::AudioMp3),
        ("m4a", QualityPreset::AudioM4a),
        ("opus", QualityPreset::AudioOpus),
        ("flac", QualityPreset::AudioFlac),
        ("wav", QualityPreset::AudioWav),
    ];
    for (alias, preset) in all {
        println!(
            "{:<6} {:<20} -f {}",
            alias,
            preset.label(),
            preset.ytdlp_format_selector()
        );
    }
}

async fn probe(url: &str, opts: ProbeCliOpts) -> Result<()> {
    let engine = build_download_engine(resolve_output_dir(None), 1, 4, &opts.tools).await?;
    let mut media = engine.probe_with_options(url, &opts.download_opts).await?;
    if opts.video_only {
        media.formats.retain(|f| !f.is_audio_only);
    } else if opts.audio_only {
        media.formats.retain(|f| f.is_audio_only);
    }
    if opts.json {
        println!("{}", serde_json::to_string_pretty(&media)?);
        return Ok(());
    }
    println!("{}", media.title);
    let duration = format_duration((media.duration_secs > 0).then_some(media.duration_secs), false);
    if duration.is_empty() {
        println!("{}", media.uploader);
    } else {
        println!("{} · {}", media.uploader, duration);
    }
    for format in &media.formats {
        if opts.verbose {
            let vcodec = format.vcodec.as_deref().unwrap_or("-");
            let acodec = format.acodec.as_deref().unwrap_or("-");
            println!(
                "[{}] {}  (vcodec={vcodec}, acodec={acodec})",
                format.format_id, format.label
            );
        } else {
            println!("[{}] {}", format.format_id, format.label);
        }
    }
    Ok(())
}

/// Outcome of handling one `DownloadJob` state transition in the CLI.
enum LoopAction {
    Continue,
    Done(Result<()>),
}

fn handle_status_transition(
    status: JobStatus,
    output_path: Option<&Path>,
    error: Option<&str>,
    printed_merging: &mut bool,
) -> LoopAction {
    match status {
        JobStatus::Queued | JobStatus::Downloading => LoopAction::Continue,
        JobStatus::Merging => {
            if !*printed_merging {
                *printed_merging = true;
                println!("\nMerging with FFmpeg ...");
            }
            LoopAction::Continue
        }
        JobStatus::Completed => {
            match output_path {
                Some(path) => println!("\nDone: {}", path.display()),
                None => println!("\nDone."),
            }
            LoopAction::Done(Ok(()))
        }
        JobStatus::Paused => {
            println!("\nPaused. The partial file is kept; run the same command to resume.");
            LoopAction::Done(Ok(()))
        }
        JobStatus::Cancelled => {
            println!();
            LoopAction::Done(Err(anyhow::anyhow!("download cancelled")))
        }
        JobStatus::Failed => {
            println!();
            LoopAction::Done(Err(anyhow::anyhow!(
                "download failed: {}",
                error.unwrap_or("unknown error")
            )))
        }
    }
}

fn handle_job_update(job: DownloadJob, printed_merging: &mut bool, show_progress: bool) -> LoopAction {
    if matches!(job.status, JobStatus::Downloading) {
        if show_progress {
            let total = job
                .total_bytes
                .map(format_bytes)
                .unwrap_or_else(|| "?".to_string());
            let eta = job
                .eta_secs
                .map(|secs| format!("{secs}s"))
                .unwrap_or_else(|| "?".to_string());
            print!(
                "\r{:>5.1}%  {} / {}  {}  ETA {}\x1b[K",
                job.progress * 100.0,
                format_bytes(job.downloaded_bytes),
                total,
                format_speed(job.speed_bps),
                eta
            );
            let _ = std::io::stdout().flush();
        }
        return LoopAction::Continue;
    }
    handle_status_transition(
        job.status,
        job.output_path.as_deref(),
        job.error.as_deref(),
        printed_merging,
    )
}

fn print_dry_run(
    requests: &[DownloadRequest],
    target_dir: &Path,
    concurrency: usize,
    fragments: u8,
    preset: &QualityPreset,
    opts: &DownloadCliOpts,
) {
    let selector = resolve_format_selector(preset, opts.engine_opts.audio_lang.as_deref());
    println!("Dry run ({} item(s)):", requests.len());
    println!("  Output dir:   {}", target_dir.display());
    println!("  Preset:       {} (-f {selector})", preset.label());
    println!("  Concurrency:  {concurrency} (fragments: {fragments})");
    if let Some(file) = &opts.engine_opts.cookies_file {
        // Security: print only the path, never read or print cookie contents.
        println!("  Cookies:      file ({})", file.display());
    } else if let Some(browser) = &opts.engine_opts.cookies_from_browser {
        println!("  Cookies:      browser ({browser})");
    }
    if let Some(clip) = &opts.engine_opts.clip_section {
        println!("  Clip section: {clip}");
    }
    if opts.engine_opts.embed_subs {
        let langs = opts.engine_opts.sub_langs.as_deref().unwrap_or("default");
        println!("  Subtitles:    embed ({langs})");
    }
    if let Some(sb) = opts.engine_opts.sponsorblock {
        println!("  SponsorBlock: {sb:?}");
    }
    if let Some(rate) = &opts.engine_opts.limit_rate {
        println!("  Rate limit:   {rate}");
    }
    if let Some(proxy) = &opts.engine_opts.proxy {
        println!("  Proxy:        {proxy}");
    }
    if let Some(archive) = &opts.engine_opts.archive_file {
        println!("  Archive:      {}", archive.display());
    }
    for (idx, req) in requests.iter().enumerate() {
        println!("  {:>2}. {}", idx + 1, req.url);
    }
}

fn emit_job_ndjson(job: &DownloadJob) {
    if let Ok(line) = job.to_json() {
        println!("{line}");
    }
}

fn is_terminal_status(status: JobStatus) -> bool {
    matches!(
        status,
        JobStatus::Completed | JobStatus::Failed | JobStatus::Cancelled | JobStatus::Paused
    )
}

async fn drain_all_jobs(engine: &DownloadEngine, active_ids: &[String]) {
    for id in active_ids {
        let _ = engine.pause_and_wait(id).await;
    }
}

async fn download_requests(
    requests: Vec<DownloadRequest>,
    preset: QualityPreset,
    opts: DownloadCliOpts,
) -> Result<()> {
    if requests.is_empty() {
        bail!("no URLs to download");
    }
    let target_dir = resolve_output_dir(opts.output_dir.clone());
    let default_concurrency = if requests.len() > 1 { 3 } else { 1 };
    let concurrency = opts.concurrency.unwrap_or(default_concurrency).clamp(1, 8);
    let fragments = opts.fragments.unwrap_or(4).clamp(1, 16);

    if opts.dry_run {
        print_dry_run(&requests, &target_dir, concurrency, fragments, &preset, &opts);
        return Ok(());
    }

    let engine = build_download_engine(target_dir.clone(), concurrency, fragments, &opts.tools).await?;
    let mut events = engine.subscribe();
    let show_progress = !opts.quiet
        && !opts.no_progress
        && !opts.json
        && !opts.print_path
        && requests.len() == 1
        && std::io::stdout().is_terminal();

    let mut tracked: HashMap<String, DownloadJob> = HashMap::new();
    let mut ordered_ids: Vec<String> = Vec::with_capacity(requests.len());
    for mut req in requests {
        req.output_dir = Some(target_dir.clone());
        let job = engine.enqueue(req).await?;
        if !opts.quiet && !opts.json && !opts.print_path && ordered_ids.is_empty() {
            println!("Downloading {} ...", job.url);
        }
        ordered_ids.push(job.id.clone());
        tracked.insert(job.id.clone(), job);
    }

    if ordered_ids.len() > 1 && !opts.quiet && !opts.json && !opts.print_path {
        println!(
            "Queued {} downloads (concurrency: {concurrency}) -> {}",
            ordered_ids.len(),
            target_dir.display()
        );
    }

    let mut printed_merging = false;
    let mut finished_ids: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut succeeded = 0usize;
    let mut failed = 0usize;
    let mut first_error: Option<String> = None;

    while finished_ids.len() < ordered_ids.len() {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {
                let remaining: Vec<String> = ordered_ids
                    .iter()
                    .filter(|id| !finished_ids.contains(*id))
                    .cloned()
                    .collect();
                drain_all_jobs(&engine, &remaining).await;
                if !opts.quiet && !opts.json && !opts.print_path {
                    println!("\nPaused. Partial file(s) kept; re-run to resume.");
                }
                return Ok(());
            }
            event = events.recv() => {
                let updates: Vec<DownloadJob> = match event {
                    Ok(ev) => vec![ev.job],
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        engine.list_jobs().await
                    }
                    Err(error) => bail!("event channel closed: {error}"),
                };

                for job in updates {
                    if !tracked.contains_key(&job.id) || finished_ids.contains(&job.id) {
                        continue;
                    }
                    if opts.json {
                        emit_job_ndjson(&job);
                    }
                    if ordered_ids.len() == 1 && !opts.json && !opts.quiet && !opts.print_path {
                        if let LoopAction::Done(res) = handle_job_update(job.clone(), &mut printed_merging, show_progress) {
                            return res;
                        }
                        continue;
                    }

                    if is_terminal_status(job.status) {
                        finished_ids.insert(job.id.clone());
                        match job.status {
                            JobStatus::Completed => {
                                succeeded += 1;
                                if opts.print_path {
                                    if let Some(path) = &job.output_path {
                                        println!("{}", path.display());
                                    }
                                } else if !opts.quiet && !opts.json {
                                    match &job.output_path {
                                        Some(path) => println!("[OK] {}", path.display()),
                                        None => println!("[OK] {}", job.url),
                                    }
                                }
                            }
                            JobStatus::Failed => {
                                failed += 1;
                                let msg = job.error.clone().unwrap_or_else(|| "unknown error".into());
                                if !opts.quiet && !opts.json {
                                    eprintln!("[FAIL] {} — {msg}", job.url);
                                }
                                if first_error.is_none() {
                                    first_error = Some(msg);
                                }
                                if !opts.continue_on_error {
                                    let remaining: Vec<String> = ordered_ids
                                        .iter()
                                        .filter(|id| !finished_ids.contains(*id))
                                        .cloned()
                                        .collect();
                                    drain_all_jobs(&engine, &remaining).await;
                                    bail!("download failed: {}", first_error.unwrap_or_default());
                                }
                            }
                            JobStatus::Cancelled | JobStatus::Paused => {
                                failed += 1;
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
    }

    if ordered_ids.len() > 1 && !opts.quiet && !opts.json && !opts.print_path {
        println!(
            "Summary: {succeeded} succeeded, {failed} failed (total: {})",
            ordered_ids.len()
        );
    }
    if failed > 0 && !opts.continue_on_error {
        bail!(
            "download failed: {}",
            first_error.unwrap_or_else(|| "one or more downloads failed".into())
        );
    }
    if failed > 0 && succeeded == 0 {
        bail!(
            "all {} downloads failed (first error: {})",
            failed,
            first_error.unwrap_or_else(|| "unknown".into())
        );
    }
    Ok(())
}

async fn download(urls: Vec<String>, preset: QualityPreset, opts: DownloadCliOpts) -> Result<()> {
    let requests: Vec<DownloadRequest> = urls
        .into_iter()
        .map(|url| DownloadRequest {
            url,
            title: String::new(),
            channel_name: String::new(),
            thumbnail_url: String::new(),
            preset: preset.clone(),
            output_dir: opts.output_dir.clone(),
            options: opts.engine_opts.clone(),
        })
        .collect();
    download_requests(requests, preset, opts).await
}

fn read_batch_urls(source: &str) -> Result<Vec<String>> {
    let raw_lines: Vec<String> = if source == "-" {
        let stdin = std::io::stdin();
        stdin
            .lock()
            .lines()
            .collect::<std::io::Result<Vec<_>>>()
            .context("reading URLs from stdin")?
    } else {
        let content = std::fs::read_to_string(source)
            .with_context(|| format!("reading batch file '{source}'"))?;
        content.lines().map(str::to_string).collect()
    };
    let urls: Vec<String> = raw_lines
        .into_iter()
        .map(|line| line.trim().to_string())
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect();
    if urls.is_empty() {
        bail!("no URLs found in batch source '{source}'");
    }
    Ok(urls)
}

async fn batch(source: String, preset: QualityPreset, opts: DownloadCliOpts) -> Result<()> {
    let urls = read_batch_urls(&source)?;
    download(urls, preset, opts).await
}

async fn download_playlist(
    target: &str,
    preset: QualityPreset,
    yt_opts: YouTubeOpts,
    mut dl_opts: DownloadCliOpts,
) -> Result<()> {
    let yt_engine = build_youtube_engine(&yt_opts)?;
    let playlist_id = extract_playlist_id(target);
    let (mut info, cursor) = yt_engine.get_playlist(&playlist_id).await?;
    info.videos = paginate_videos(&yt_engine, info.videos, cursor, &yt_opts).await?;
    if info.videos.is_empty() {
        bail!("playlist '{playlist_id}' has no videos");
    }
    if dl_opts.subfolder {
        let base = resolve_output_dir(dl_opts.output_dir.take());
        dl_opts.output_dir = Some(base.join(sanitize_folder_name(&info.title)));
    }
    let requests: Vec<DownloadRequest> = info
        .videos
        .into_iter()
        .map(|v| DownloadRequest {
            url: v.watch_url,
            title: v.title,
            channel_name: v.channel_name,
            thumbnail_url: String::new(),
            preset: preset.clone(),
            output_dir: dl_opts.output_dir.clone(),
            options: dl_opts.engine_opts.clone(),
        })
        .collect();
    download_requests(requests, preset, dl_opts).await
}

async fn download_channel(
    target: &str,
    preset: QualityPreset,
    yt_opts: YouTubeOpts,
    mut dl_opts: DownloadCliOpts,
) -> Result<()> {
    let yt_engine = build_youtube_engine(&yt_opts)?;
    let (mut info, cursor) = yt_engine.get_channel(target).await?;
    info.videos = paginate_videos(&yt_engine, info.videos, cursor, &yt_opts).await?;
    if info.videos.is_empty() {
        bail!("channel '{target}' has no videos");
    }
    if dl_opts.subfolder {
        let base = resolve_output_dir(dl_opts.output_dir.take());
        dl_opts.output_dir = Some(base.join(sanitize_folder_name(&info.name)));
    }
    let requests: Vec<DownloadRequest> = info
        .videos
        .into_iter()
        .map(|v| DownloadRequest {
            url: v.watch_url,
            title: v.title,
            channel_name: v.channel_name,
            thumbnail_url: String::new(),
            preset: preset.clone(),
            output_dir: dl_opts.output_dir.clone(),
            options: dl_opts.engine_opts.clone(),
        })
        .collect();
    download_requests(requests, preset, dl_opts).await
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match parse_args(&args) {
        Ok(CliAction::Doctor) => doctor().await,
        Ok(CliAction::Setup { dry_run, yes }) => setup(dry_run, yes).await,
        Ok(CliAction::Tools(action)) => run_tools(action).await,
        Ok(CliAction::Feed { category, opts }) => feed(category, opts).await,
        Ok(CliAction::Search {
            query,
            filter,
            opts,
        }) => search(&query, filter, opts).await,
        Ok(CliAction::Info {
            target,
            desc,
            related,
            opts,
        }) => info(&target, desc, related, opts).await,
        Ok(CliAction::Channel { target, opts }) => channel(&target, opts).await,
        Ok(CliAction::Playlist { target, opts }) => playlist(&target, opts).await,
        Ok(CliAction::YtCheck { country, lang }) => yt_check(country, lang).await,
        Ok(CliAction::Presets) => {
            print_presets();
            Ok(())
        }
        Ok(CliAction::Probe { url, opts }) => probe(&url, opts).await,
        Ok(CliAction::Download { urls, preset, opts }) => download(urls, preset, opts).await,
        Ok(CliAction::Batch {
            source,
            preset,
            opts,
        }) => batch(source, preset, opts).await,
        Ok(CliAction::DownloadPlaylist {
            target,
            preset,
            yt_opts,
            dl_opts,
        }) => download_playlist(&target, preset, yt_opts, dl_opts).await,
        Ok(CliAction::DownloadChannel {
            target,
            preset,
            yt_opts,
            dl_opts,
        }) => download_channel(&target, preset, yt_opts, dl_opts).await,
        Ok(CliAction::Version) => {
            println!("mh-cli {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Ok(CliAction::Help) => {
            print_help();
            Ok(())
        }
        Ok(CliAction::HelpTopic(topic)) => {
            print_help_topic(topic);
            Ok(())
        }
        Err(error) => Err(error),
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
        assert_eq!(parse_args(&args(&["doctor"])).unwrap(), CliAction::Doctor);
        assert_eq!(
            parse_args(&args(&["setup"])).unwrap(),
            CliAction::Setup {
                dry_run: false,
                yes: false,
            }
        );
        assert_eq!(
            parse_args(&args(&["setup", "--dry-run", "-y"])).unwrap(),
            CliAction::Setup {
                dry_run: true,
                yes: true,
            }
        );
        assert_eq!(
            parse_args(&args(&["--version"])).unwrap(),
            CliAction::Version
        );
        assert_eq!(parse_args(&args(&["-v"])).unwrap(), CliAction::Version);
        assert_eq!(
            parse_args(&args(&["feed"])).unwrap(),
            CliAction::Feed {
                category: FeedCategory::Trending,
                opts: YouTubeOpts::default(),
            }
        );
        assert_eq!(
            parse_args(&args(&["feed", "tech"])).unwrap(),
            CliAction::Feed {
                category: FeedCategory::Tech,
                opts: YouTubeOpts::default(),
            }
        );
        assert_eq!(
            parse_args(&args(&["feed", "MUSIC"])).unwrap(),
            CliAction::Feed {
                category: FeedCategory::Music,
                opts: YouTubeOpts::default(),
            }
        );
        assert_eq!(
            parse_args(&args(&["search", "rust", "gpui"])).unwrap(),
            CliAction::Search {
                query: "rust gpui".to_string(),
                filter: SearchFilter::Videos,
                opts: YouTubeOpts::default(),
            }
        );
        assert_eq!(
            parse_args(&args(&["probe", "https://youtu.be/dQw4w9WgXcQ"])).unwrap(),
            CliAction::Probe {
                url: "https://youtu.be/dQw4w9WgXcQ".to_string(),
                opts: ProbeCliOpts::default(),
            }
        );
        assert_eq!(
            parse_args(&args(&["download", "https://youtu.be/dQw4w9WgXcQ", "mp3"])).unwrap(),
            CliAction::Download {
                urls: vec!["https://youtu.be/dQw4w9WgXcQ".to_string()],
                preset: QualityPreset::AudioMp3,
                opts: DownloadCliOpts::default(),
            }
        );
        assert_eq!(
            parse_args(&args(&["download", "https://youtu.be/dQw4w9WgXcQ"])).unwrap(),
            CliAction::Download {
                urls: vec!["https://youtu.be/dQw4w9WgXcQ".to_string()],
                preset: QualityPreset::Video1080p,
                opts: DownloadCliOpts::default(),
            }
        );
    }

    #[test]
    fn parses_youtube_subcommands_and_shared_opts() {
        assert_eq!(
            parse_args(&args(&[
                "feed",
                "gaming",
                "-n",
                "0",
                "--pages",
                "3",
                "--country",
                "EG",
                "--lang=ar",
                "--backend",
                "oxipipe",
                "--json"
            ]))
            .unwrap(),
            CliAction::Feed {
                category: FeedCategory::Gaming,
                opts: YouTubeOpts {
                    limit: 0,
                    pages: 3,
                    country: Some("EG".to_string()),
                    lang: Some("ar".to_string()),
                    backend: BackendKind::OxiPipe,
                    urls: false,
                    json: true,
                },
            }
        );

        assert_eq!(
            parse_args(&args(&[
                "search",
                "rust",
                "async",
                "--type",
                "channels",
                "--limit=5",
                "--pages=2",
                "--urls"
            ]))
            .unwrap(),
            CliAction::Search {
                query: "rust async".to_string(),
                filter: SearchFilter::Channels,
                opts: YouTubeOpts {
                    limit: 5,
                    pages: 2,
                    urls: true,
                    ..YouTubeOpts::default()
                },
            }
        );

        assert_eq!(
            parse_args(&args(&[
                "search",
                "--type=all",
                "gpui",
                "--backend=rustypipe"
            ]))
            .unwrap(),
            CliAction::Search {
                query: "gpui".to_string(),
                filter: SearchFilter::All,
                opts: YouTubeOpts::default(),
            }
        );

        assert_eq!(
            parse_args(&args(&[
                "info",
                "https://youtu.be/dQw4w9WgXcQ",
                "--desc",
                "--related",
                "--limit",
                "8",
                "--json"
            ]))
            .unwrap(),
            CliAction::Info {
                target: "https://youtu.be/dQw4w9WgXcQ".to_string(),
                desc: true,
                related: true,
                opts: YouTubeOpts {
                    limit: 8,
                    json: true,
                    ..YouTubeOpts::default()
                },
            }
        );

        assert_eq!(
            parse_args(&args(&["channel", "@veritasium", "--pages", "2", "--urls"])).unwrap(),
            CliAction::Channel {
                target: "@veritasium".to_string(),
                opts: YouTubeOpts {
                    pages: 2,
                    urls: true,
                    ..YouTubeOpts::default()
                },
            }
        );

        assert_eq!(
            parse_args(&args(&[
                "playlist",
                "https://www.youtube.com/playlist?list=PL12345",
                "--limit",
                "20",
                "--json"
            ]))
            .unwrap(),
            CliAction::Playlist {
                target: "https://www.youtube.com/playlist?list=PL12345".to_string(),
                opts: YouTubeOpts {
                    limit: 20,
                    json: true,
                    ..YouTubeOpts::default()
                },
            }
        );

        assert_eq!(
            parse_args(&args(&["yt-check"])).unwrap(),
            CliAction::YtCheck {
                country: None,
                lang: None,
            }
        );
        assert_eq!(
            parse_args(&args(&["yt-check", "--country", "EG", "--lang=ar"])).unwrap(),
            CliAction::YtCheck {
                country: Some("EG".to_string()),
                lang: Some("ar".to_string()),
            }
        );
    }

    #[test]
    fn rejects_invalid_youtube_flags_and_trailing_args() {
        // Strict trailing argument checks.
        assert!(parse_args(&args(&["feed", "tech", "extra"])).is_err());
        assert!(parse_args(&args(&["probe", "https://youtu.be/dQw4w9WgXcQ", "extra"])).is_err());
        assert!(parse_args(&args(&["info", "abc", "extra"])).is_err());
        assert!(parse_args(&args(&["channel", "@foo", "extra"])).is_err());
        assert!(parse_args(&args(&["playlist", "PL123", "extra"])).is_err());
        assert!(parse_args(&args(&["yt-check", "extra"])).is_err());

        // Missing required targets when flags are given.
        assert!(parse_args(&args(&["search", "--type", "videos"])).is_err());
        assert!(parse_args(&args(&["info", "--desc"])).is_err());
        assert!(parse_args(&args(&["channel", "--urls"])).is_err());
        assert!(parse_args(&args(&["playlist", "--json"])).is_err());

        // Invalid option values and mutually exclusive flags.
        assert!(parse_args(&args(&["feed", "--pages", "0"])).is_err());
        assert!(parse_args(&args(&["feed", "--pages", "11"])).is_err());
        assert!(parse_args(&args(&["feed", "--limit", "abc"])).is_err());
        assert!(parse_args(&args(&["feed", "--backend", "invidious"])).is_err());
        assert!(parse_args(&args(&["feed", "--urls", "--json"])).is_err());
        assert!(parse_args(&args(&["feed", "--bogus"])).is_err());
        assert!(parse_args(&args(&["search", "rust", "--type", "shorts"])).is_err());
        assert!(parse_args(&args(&["info", "abc", "--bogus"])).is_err());
        assert!(parse_args(&args(&["yt-check", "--json"])).is_err());
        assert!(parse_args(&args(&["feed", "--country"])).is_err());
        assert!(parse_args(&args(&["feed", "--lang="])).is_err());
    }

    #[test]
    fn smart_routes_channels_playlists_videos_and_queries() {
        // Bare @handle and channel URLs -> Channel.
        assert_eq!(
            parse_args(&args(&["@veritasium"])).unwrap(),
            CliAction::Channel {
                target: "@veritasium".to_string(),
                opts: YouTubeOpts::default(),
            }
        );
        assert_eq!(
            parse_args(&args(&["@veritasium", "--limit", "5", "--urls"])).unwrap(),
            CliAction::Channel {
                target: "@veritasium".to_string(),
                opts: YouTubeOpts {
                    limit: 5,
                    urls: true,
                    ..YouTubeOpts::default()
                },
            }
        );
        assert_eq!(
            parse_args(&args(&["https://www.youtube.com/@veritasium"])).unwrap(),
            CliAction::Channel {
                target: "https://www.youtube.com/@veritasium".to_string(),
                opts: YouTubeOpts::default(),
            }
        );
        assert_eq!(
            parse_args(&args(&["https://youtube.com/channel/UC123456"])).unwrap(),
            CliAction::Channel {
                target: "https://youtube.com/channel/UC123456".to_string(),
                opts: YouTubeOpts::default(),
            }
        );

        // Playlist URLs -> Playlist.
        assert_eq!(
            parse_args(&args(&[
                "https://www.youtube.com/playlist?list=PLabcdef",
                "--pages",
                "2"
            ]))
            .unwrap(),
            CliAction::Playlist {
                target: "https://www.youtube.com/playlist?list=PLabcdef".to_string(),
                opts: YouTubeOpts {
                    pages: 2,
                    ..YouTubeOpts::default()
                },
            }
        );

        // Extra positional arg after smart-routed channel/playlist is rejected.
        assert!(parse_args(&args(&["@veritasium", "unexpected"])).is_err());
        assert!(
            parse_args(&args(&[
                "https://www.youtube.com/playlist?list=PLabcdef",
                "unexpected"
            ]))
            .is_err()
        );
    }

    #[test]
    fn extracts_video_and_playlist_ids() {
        assert_eq!(extract_video_id("dQw4w9WgXcQ"), "dQw4w9WgXcQ");
        assert_eq!(
            extract_video_id("https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=42s"),
            "dQw4w9WgXcQ"
        );
        assert_eq!(
            extract_video_id("https://youtu.be/dQw4w9WgXcQ?si=abc"),
            "dQw4w9WgXcQ"
        );
        assert_eq!(
            extract_video_id("https://www.youtube.com/shorts/dQw4w9WgXcQ"),
            "dQw4w9WgXcQ"
        );
        assert_eq!(
            extract_video_id("https://m.youtube.com/live/dQw4w9WgXcQ?feature=share"),
            "dQw4w9WgXcQ"
        );

        assert_eq!(extract_playlist_id("PL12345"), "PL12345");
        assert_eq!(
            extract_playlist_id("https://www.youtube.com/playlist?list=PL12345&si=xyz"),
            "PL12345"
        );
    }

    #[test]
    fn parses_tools_subcommands_targets_and_flags() {
        assert_eq!(
            parse_args(&args(&["tools", "status"])).unwrap(),
            CliAction::Tools(ToolsAction::Status)
        );
        assert_eq!(
            parse_args(&args(&["tools", "check"])).unwrap(),
            CliAction::Tools(ToolsAction::Check {
                target: ToolTarget::All
            })
        );
        assert_eq!(
            parse_args(&args(&["tools", "check", "yt-dlp"])).unwrap(),
            CliAction::Tools(ToolsAction::Check {
                target: ToolTarget::One(ToolKind::YtDlp)
            })
        );
        assert_eq!(
            parse_args(&args(&["tools", "install"])).unwrap(),
            CliAction::Tools(ToolsAction::Install {
                target: ToolTarget::All,
                force: false,
                dry_run: false,
                yes: false,
            })
        );
        assert_eq!(
            parse_args(&args(&[
                "tools",
                "install",
                "ffmpeg",
                "--force",
                "--dry-run",
                "--yes"
            ]))
            .unwrap(),
            CliAction::Tools(ToolsAction::Install {
                target: ToolTarget::One(ToolKind::Ffmpeg),
                force: true,
                dry_run: true,
                yes: true,
            })
        );
        assert_eq!(
            parse_args(&args(&["tools", "install", "-y", "deno"])).unwrap(),
            CliAction::Tools(ToolsAction::Install {
                target: ToolTarget::One(ToolKind::Deno),
                force: false,
                dry_run: false,
                yes: true,
            })
        );
        assert_eq!(
            parse_args(&args(&["tools", "update", "yt-dlp", "--dry-run"])).unwrap(),
            CliAction::Tools(ToolsAction::Update {
                target: ToolTarget::One(ToolKind::YtDlp),
                dry_run: true,
                yes: false,
            })
        );
        assert_eq!(
            parse_args(&args(&["tools", "update", "-y", "all"])).unwrap(),
            CliAction::Tools(ToolsAction::Update {
                target: ToolTarget::All,
                dry_run: false,
                yes: true,
            })
        );
        assert_eq!(
            parse_args(&args(&["tools", "path"])).unwrap(),
            CliAction::Tools(ToolsAction::Path { tool: None })
        );
        assert_eq!(
            parse_args(&args(&["tools", "path", "ffmpeg"])).unwrap(),
            CliAction::Tools(ToolsAction::Path {
                tool: Some(ToolKind::Ffmpeg)
            })
        );
        assert_eq!(
            parse_args(&args(&["tools", "remove", "yt-dlp"])).unwrap(),
            CliAction::Tools(ToolsAction::Remove {
                target: ToolTarget::One(ToolKind::YtDlp),
                yes: false,
            })
        );
        assert_eq!(
            parse_args(&args(&["tools", "remove", "-y", "all"])).unwrap(),
            CliAction::Tools(ToolsAction::Remove {
                target: ToolTarget::All,
                yes: true,
            })
        );
        assert_eq!(parse_args(&args(&["tools"])).unwrap(), CliAction::Help);
    }

    #[test]
    fn rejects_invalid_tools_subcommands_targets_and_flags() {
        assert!(parse_args(&args(&["tools", "unknown"])).is_err());
        assert!(parse_args(&args(&["tools", "check", "aria2"])).is_err());
        assert!(parse_args(&args(&["tools", "install", "--bogus"])).is_err());
        assert!(parse_args(&args(&["tools", "update", "--force"])).is_err());
        assert!(parse_args(&args(&["tools", "path", "all"])).is_err());
        assert!(parse_args(&args(&["tools", "remove"])).is_err());
        assert!(parse_args(&args(&["tools", "remove", "--dry-run", "deno"])).is_err());
        assert!(parse_args(&args(&["setup", "--force"])).is_err());
    }

    #[test]
    fn parses_output_dir_flag_for_download_and_smart_route() {
        assert_eq!(
            parse_args(&args(&[
                "download",
                "https://youtu.be/dQw4w9WgXcQ",
                "720p",
                "-o",
                "/tmp/media"
            ]))
            .unwrap(),
            CliAction::Download {
                urls: vec!["https://youtu.be/dQw4w9WgXcQ".to_string()],
                preset: QualityPreset::Video720p,
                opts: DownloadCliOpts {
                    output_dir: Some(PathBuf::from("/tmp/media")),
                    ..DownloadCliOpts::default()
                },
            }
        );
        assert_eq!(
            parse_args(&args(&[
                "download",
                "--output=/tmp/out",
                "https://youtu.be/dQw4w9WgXcQ",
                "m4a"
            ]))
            .unwrap(),
            CliAction::Download {
                urls: vec!["https://youtu.be/dQw4w9WgXcQ".to_string()],
                preset: QualityPreset::AudioM4a,
                opts: DownloadCliOpts {
                    output_dir: Some(PathBuf::from("/tmp/out")),
                    ..DownloadCliOpts::default()
                },
            }
        );
        assert_eq!(
            parse_args(&args(&[
                "https://youtu.be/dQw4w9WgXcQ",
                "mp3",
                "--output",
                "/tmp/smart"
            ]))
            .unwrap(),
            CliAction::Download {
                urls: vec!["https://www.youtube.com/watch?v=dQw4w9WgXcQ".to_string()],
                preset: QualityPreset::AudioMp3,
                opts: DownloadCliOpts {
                    output_dir: Some(PathBuf::from("/tmp/smart")),
                    ..DownloadCliOpts::default()
                },
            }
        );
        assert!(parse_args(&args(&["download", "https://youtu.be/dQw4w9WgXcQ", "-o"])).is_err());
    }

    #[test]
    fn rejects_invalid_preset_and_feed_category() {
        let err = parse_preset("ogg").unwrap_err().to_string();
        assert!(err.contains("ogg"));
        assert!(err.contains("1080p"));
        assert!(err.contains("mp3"));

        assert!(
            parse_args(&args(&["download", "https://youtu.be/dQw4w9WgXcQ", "4k"])).is_err()
        );
        assert!(parse_args(&args(&["https://youtu.be/dQw4w9WgXcQ", "4k"])).is_err());
        assert!(parse_args(&args(&["feed", "not-a-category"])).is_err());
    }

    #[test]
    fn smart_routes_unrecognized_first_arg() {
        assert_eq!(
            parse_args(&args(&["https://youtu.be/dQw4w9WgXcQ"])).unwrap(),
            CliAction::Download {
                urls: vec!["https://www.youtube.com/watch?v=dQw4w9WgXcQ".to_string()],
                preset: QualityPreset::Video1080p,
                opts: DownloadCliOpts::default(),
            }
        );
        assert_eq!(
            parse_args(&args(&["https://youtu.be/dQw4w9WgXcQ", "mp3"])).unwrap(),
            CliAction::Download {
                urls: vec!["https://www.youtube.com/watch?v=dQw4w9WgXcQ".to_string()],
                preset: QualityPreset::AudioMp3,
                opts: DownloadCliOpts::default(),
            }
        );
        assert_eq!(
            parse_args(&args(&["https://www.tiktok.com/@user/video/123"])).unwrap(),
            CliAction::Download {
                urls: vec!["https://www.tiktok.com/@user/video/123".to_string()],
                preset: QualityPreset::Video1080p,
                opts: DownloadCliOpts::default(),
            }
        );
        assert_eq!(
            parse_args(&args(&["rust", "tutorial"])).unwrap(),
            CliAction::Search {
                query: "rust tutorial".to_string(),
                filter: SearchFilter::Videos,
                opts: YouTubeOpts::default(),
            }
        );
        assert_eq!(parse_args(&args(&[])).unwrap(), CliAction::Help);
        assert_eq!(parse_args(&args(&["--help"])).unwrap(), CliAction::Help);
        assert_eq!(parse_args(&args(&["-h"])).unwrap(), CliAction::Help);
    }

    #[test]
    fn parses_all_valid_preset_aliases() {
        assert_eq!(parse_preset("1080p").unwrap(), QualityPreset::Video1080p);
        assert_eq!(parse_preset("best").unwrap(), QualityPreset::BestMp4);
        assert_eq!(parse_preset("720p").unwrap(), QualityPreset::Video720p);
        assert_eq!(parse_preset("480p").unwrap(), QualityPreset::Video480p);
        assert_eq!(parse_preset("mp3").unwrap(), QualityPreset::AudioMp3);
        assert_eq!(parse_preset("m4a").unwrap(), QualityPreset::AudioM4a);
        assert_eq!(parse_preset("opus").unwrap(), QualityPreset::AudioOpus);
        assert_eq!(parse_preset("flac").unwrap(), QualityPreset::AudioFlac);
        assert_eq!(parse_preset("wav").unwrap(), QualityPreset::AudioWav);
        assert!(parse_preset("unknown").is_err());
    }

    #[test]
    fn parses_phase_a_and_b_download_commands_and_flags() {
        let action = parse_args(&args(&[
            "dl",
            "https://example.com/a",
            "https://example.com/b",
            "-f",
            "137",
            "-j",
            "4",
            "--fragments",
            "8",
            "--dry-run",
            "--json",
            "--quiet",
            "--no-progress",
            "--print-path",
            "--continue-on-error",
            "--cookies",
            "/tmp/cookies.txt",
            "--clip",
            "01:00-02:00",
            "--subs",
            "en,ar",
            "--embed-metadata",
            "--embed-thumb",
            "--embed-chapters",
            "--sponsorblock",
            "remove",
            "--limit-rate",
            "5M",
            "--proxy",
            "http://127.0.0.1:8080",
            "--audio-lang",
            "ar",
            "--archive",
            "/tmp/archive.txt",
            "--ytdlp",
            "/usr/local/bin/yt-dlp",
        ]))
        .unwrap();
        match action {
            CliAction::Download { urls, preset, opts } => {
                assert_eq!(urls, vec!["https://example.com/a", "https://example.com/b"]);
                assert_eq!(preset, QualityPreset::CustomFormat("137".into()));
                assert_eq!(opts.concurrency, Some(4));
                assert_eq!(opts.fragments, Some(8));
                assert!(opts.dry_run);
                assert!(opts.json);
                assert!(opts.quiet);
                assert!(opts.no_progress);
                assert!(opts.print_path);
                assert!(opts.continue_on_error);
                assert_eq!(opts.tools.ytdlp, Some(PathBuf::from("/usr/local/bin/yt-dlp")));
                assert_eq!(
                    opts.engine_opts.cookies_file,
                    Some(PathBuf::from("/tmp/cookies.txt"))
                );
                assert_eq!(opts.engine_opts.clip_section.as_deref(), Some("01:00-02:00"));
                assert!(opts.engine_opts.embed_subs);
                assert_eq!(opts.engine_opts.sub_langs.as_deref(), Some("en,ar"));
                assert!(opts.engine_opts.embed_metadata);
                assert!(opts.engine_opts.embed_thumbnail);
                assert!(opts.engine_opts.embed_chapters);
                assert_eq!(opts.engine_opts.sponsorblock, Some(SponsorBlockMode::Remove));
                assert_eq!(opts.engine_opts.limit_rate.as_deref(), Some("5M"));
                assert_eq!(opts.engine_opts.proxy.as_deref(), Some("http://127.0.0.1:8080"));
                assert_eq!(opts.engine_opts.audio_lang.as_deref(), Some("ar"));
                assert_eq!(
                    opts.engine_opts.archive_file,
                    Some(PathBuf::from("/tmp/archive.txt"))
                );
            }
            other => panic!("expected Download, got {other:?}"),
        }

        let audio = parse_args(&args(&["audio", "https://example.com/a", "opus"])).unwrap();
        assert!(matches!(
            audio,
            CliAction::Download {
                preset: QualityPreset::AudioOpus,
                ..
            }
        ));

        let batch = parse_args(&args(&["batch", "-", "-j", "3", "--audio-format", "flac"])).unwrap();
        assert!(matches!(
            batch,
            CliAction::Batch {
                ref source,
                preset: QualityPreset::AudioFlac,
                ..
            } if source == "-"
        ));

        let pl = parse_args(&args(&[
            "download-playlist",
            "PL123",
            "--limit",
            "5",
            "--subfolder",
            "-p",
            "720p",
        ]))
        .unwrap();
        assert!(matches!(
            pl,
            CliAction::DownloadPlaylist {
                ref target,
                preset: QualityPreset::Video720p,
                ..
            } if target == "PL123"
        ));

        let ch = parse_args(&args(&[
            "download-channel",
            "@rustlang",
            "--pages",
            "2",
            "--subfolder",
        ]))
        .unwrap();
        assert!(matches!(
            ch,
            CliAction::DownloadChannel { ref target, .. } if target == "@rustlang"
        ));

        let pr = parse_args(&args(&[
            "probe",
            "https://example.com/v",
            "--json",
            "--video",
            "--verbose",
            "--cookies-from-browser",
            "chrome",
        ]))
        .unwrap();
        assert!(matches!(
            pr,
            CliAction::Probe { ref url, ref opts }
                if url == "https://example.com/v"
                    && opts.json
                    && opts.video_only
                    && opts.verbose
                    && opts.download_opts.cookies_from_browser.as_deref() == Some("chrome")
        ));

        assert_eq!(parse_args(&args(&["presets"])).unwrap(), CliAction::Presets);
        assert_eq!(
            parse_args(&args(&["download", "--help"])).unwrap(),
            CliAction::HelpTopic(HelpTopic::Download)
        );
        assert_eq!(
            parse_args(&args(&["probe", "-h"])).unwrap(),
            CliAction::HelpTopic(HelpTopic::Probe)
        );
        assert!(parse_args(&args(&["probe", "https://example.com/v", "--video", "--audio"])).is_err());
        assert!(parse_args(&args(&["dl", "https://example.com/v", "-j", "9"])).is_err());
        assert!(parse_args(&args(&["dl", "https://example.com/v", "--fragments", "0"])).is_err());
    }

    #[test]
    fn doctor_formats_all_tool_statuses_with_path_and_source() {
        let ready = ToolInfo {
            kind: ToolKind::YtDlp,
            path: Some(PathBuf::from("/bin/yt-dlp")),
            version: Some("2026.12.12".to_string()),
            is_managed: true,
            status: ToolStatus::Ready,
        };
        let row_ready = format_tool_row(ToolKind::YtDlp, Some(&ready));
        assert!(row_ready.contains("OK"));
        assert!(row_ready.contains("managed"));
        assert!(row_ready.contains("/bin/yt-dlp"));

        let broken = ToolInfo {
            kind: ToolKind::Ffmpeg,
            path: Some(PathBuf::from("/usr/bin/ffmpeg")),
            version: None,
            is_managed: false,
            status: ToolStatus::Broken,
        };
        let row_broken = format_tool_row(ToolKind::Ffmpeg, Some(&broken));
        assert!(row_broken.contains("BROKEN"));
        assert!(row_broken.contains("system"));
        assert!(row_broken.contains("/usr/bin/ffmpeg"));

        let timed_out = ToolInfo {
            kind: ToolKind::Deno,
            path: Some(PathBuf::from("/home/user/.deno/bin/deno")),
            version: None,
            is_managed: false,
            status: ToolStatus::TimedOut,
        };
        let row_timeout = format_tool_row(ToolKind::Deno, Some(&timed_out));
        assert!(row_timeout.contains("TIMEOUT"));
        assert!(row_timeout.contains("system"));
        assert!(row_timeout.contains("/home/user/.deno/bin/deno"));

        let missing = format_tool_row(ToolKind::Deno, None);
        assert!(missing.contains("MISSING"));
    }

    #[test]
    fn status_transitions_treat_paused_and_cancelled_as_terminal() {
        let mut printed_merging = false;
        assert!(matches!(
            handle_status_transition(JobStatus::Queued, None, None, &mut printed_merging),
            LoopAction::Continue
        ));
        assert!(matches!(
            handle_status_transition(JobStatus::Merging, None, None, &mut printed_merging),
            LoopAction::Continue
        ));
        assert!(printed_merging);
        assert!(matches!(
            handle_status_transition(JobStatus::Merging, None, None, &mut printed_merging),
            LoopAction::Continue
        ));
        assert!(printed_merging);

        assert!(matches!(
            handle_status_transition(JobStatus::Paused, None, None, &mut printed_merging),
            LoopAction::Done(Ok(()))
        ));
        assert!(matches!(
            handle_status_transition(JobStatus::Cancelled, None, None, &mut printed_merging),
            LoopAction::Done(Err(_))
        ));
        assert!(matches!(
            handle_status_transition(
                JobStatus::Failed,
                None,
                Some("boom"),
                &mut printed_merging
            ),
            LoopAction::Done(Err(_))
        ));
        assert!(matches!(
            handle_status_transition(
                JobStatus::Completed,
                Some(Path::new("/tmp/video.mp4")),
                None,
                &mut printed_merging
            ),
            LoopAction::Done(Ok(()))
        ));
    }
}
