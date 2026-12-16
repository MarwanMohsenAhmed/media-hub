//! MediaHub headless CLI: a thin composition root over the
//! standalone engines. No business logic lives here; this binary
//! only parses arguments, wires engine inputs together, and
//! prints results.

use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use mh_downloader::DownloadEngine;
use mh_downloader::types::{
    DownloadJob, DownloadRequest, DownloaderConfig, JobStatus, QualityPreset, format_bytes,
    format_speed,
};
use mh_router::RouteIntent;
use mh_tools::{
    InstallProgress, ToolInfo, ToolKind, ToolManager, ToolStatus, ToolchainSnapshot,
};
use mh_youtube::{
    FeedCategory, SearchFilter, SearchItem, VideoCard, YouTubeConfig, YouTubeEngine,
    format_duration,
};

const VALID_PRESETS: &str = "1080p, best, 720p, 480p, mp3, m4a";
const VALID_CATEGORIES: &str = "trending, music, gaming, tech, news, sports, education";
const VALID_TOOLS: &str = "yt-dlp, ffmpeg, deno, all";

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
    Feed(FeedCategory),
    Search(String),
    Probe(String),
    Download {
        url: String,
        preset: QualityPreset,
        output_dir: Option<PathBuf>,
    },
    Version,
    Help,
}

fn parse_preset(alias: &str) -> Result<QualityPreset> {
    match alias.to_ascii_lowercase().as_str() {
        "1080p" => Ok(QualityPreset::Video1080p),
        "best" => Ok(QualityPreset::BestMp4),
        "720p" => Ok(QualityPreset::Video720p),
        "480p" => Ok(QualityPreset::Video480p),
        "mp3" => Ok(QualityPreset::AudioMp3),
        "m4a" => Ok(QualityPreset::AudioM4a),
        other => bail!("unknown preset '{other}'. Valid presets: {VALID_PRESETS}"),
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

/// Extract `-o`/`--output <dir>` options and remaining positional
/// tokens from a slice of download arguments.
fn extract_download_options(args: &[String]) -> Result<(Vec<String>, Option<PathBuf>)> {
    let mut positional = Vec::new();
    let mut output_dir: Option<PathBuf> = None;
    let mut index = 0;

    while index < args.len() {
        let arg = &args[index];
        if arg == "-o" || arg == "--output" {
            let Some(dir) = args.get(index + 1) else {
                bail!("missing directory after {arg}");
            };
            if dir.trim().is_empty() {
                bail!("missing directory after {arg}");
            }
            output_dir = Some(PathBuf::from(dir));
            index += 2;
        } else if let Some(dir) = arg.strip_prefix("--output=") {
            if dir.trim().is_empty() {
                bail!("missing directory after --output=");
            }
            output_dir = Some(PathBuf::from(dir));
            index += 1;
        } else {
            positional.push(arg.clone());
            index += 1;
        }
    }

    Ok((positional, output_dir))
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
                bail!("missing tool target for tools remove. Usage: mh-cli tools remove <{VALID_TOOLS}> [-y]");
            };
            Ok(CliAction::Tools(ToolsAction::Remove { target, yes }))
        }
        "help" | "--help" | "-h" => Ok(CliAction::Help),
        other => bail!(
            "unknown tools subcommand '{other}'. Valid subcommands: status, check, install, update, path, remove"
        ),
    }
}

/// Parse arguments (without the program name) into an action.
/// Unknown first arguments are smart-routed through `mh-router`:
/// media URLs download (with optional trailing preset and `-o`/`--output`),
/// plain text searches.
fn parse_args(args: &[String]) -> Result<CliAction> {
    let Some(first) = args.first() else {
        return Ok(CliAction::Help);
    };
    match first.to_ascii_lowercase().as_str() {
        "doctor" => Ok(CliAction::Doctor),
        "setup" => parse_setup_args(&args[1..]),
        "tools" => parse_tools_args(&args[1..]),
        "feed" => match args.get(1) {
            None => Ok(CliAction::Feed(FeedCategory::Trending)),
            Some(name) => match parse_feed_category(name) {
                Some(category) => Ok(CliAction::Feed(category)),
                None => bail!(
                    "unknown feed category '{name}'. Valid categories: {VALID_CATEGORIES}"
                ),
            },
        },
        "search" => {
            let query = args[1..].join(" ");
            if query.trim().is_empty() {
                Ok(CliAction::Help)
            } else {
                Ok(CliAction::Search(query))
            }
        }
        "probe" => match args.get(1) {
            Some(url) => Ok(CliAction::Probe(url.clone())),
            None => Ok(CliAction::Help),
        },
        "download" => {
            let (positional, output_dir) = extract_download_options(&args[1..])?;
            let Some(url) = positional.first() else {
                return Ok(CliAction::Help);
            };
            let preset = match positional.get(1) {
                Some(alias) => parse_preset(alias)?,
                None => QualityPreset::Video1080p,
            };
            if positional.len() > 2 {
                bail!(
                    "unexpected extra argument '{}'. Usage: mh-cli download <url> [preset] [-o <dir>]",
                    positional[2]
                );
            }
            Ok(CliAction::Download {
                url: url.clone(),
                preset,
                output_dir,
            })
        }
        "--version" | "-v" => Ok(CliAction::Version),
        "help" | "--help" | "-h" => Ok(CliAction::Help),
        _ => {
            // Smart-route a direct media URL first so trailing `<preset>` and
            // `-o`/`--output <dir>` tokens are preserved instead of turning
            // `<url> <preset>` into a search query.
            match mh_router::classify(first) {
                RouteIntent::YouTubeVideo { url, .. }
                | RouteIntent::ExternalMediaUrl { url, .. } => {
                    let (positional, output_dir) = extract_download_options(&args[1..])?;
                    let preset = match positional.first() {
                        Some(alias) => parse_preset(alias)?,
                        None => QualityPreset::Video1080p,
                    };
                    if positional.len() > 1 {
                        bail!(
                            "unexpected extra argument '{}'. Usage: mh-cli <url> [preset] [-o <dir>]",
                            positional[1]
                        );
                    }
                    Ok(CliAction::Download {
                        url,
                        preset,
                        output_dir,
                    })
                }
                _ => match mh_router::classify(&args.join(" ")) {
                    RouteIntent::YouTubeVideo { url, .. }
                    | RouteIntent::ExternalMediaUrl { url, .. } => Ok(CliAction::Download {
                        url,
                        preset: QualityPreset::Video1080p,
                        output_dir: None,
                    }),
                    RouteIntent::SearchQuery(query) => Ok(CliAction::Search(query)),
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
         mh-cli tools status                                   Show tool health and managed bin_dir\n  \
         mh-cli tools check [yt-dlp|ffmpeg|deno|all]           Check for updates (read-only)\n  \
         mh-cli tools install [tool|all] [--force] [--dry-run] [-y]\n  \
         mh-cli tools update [tool|all] [--dry-run] [-y]       Update outdated tools\n  \
         mh-cli tools path [yt-dlp|ffmpeg|deno]                Print bin_dir or resolved tool path\n  \
         mh-cli tools remove <yt-dlp|ffmpeg|deno|all> [-y]     Remove managed binaries only\n  \
         mh-cli feed [category]                                trending|music|gaming|tech|news|sports|education\n  \
         mh-cli search <query...>                              Search YouTube\n  \
         mh-cli probe <url>                                    Show downloadable formats\n  \
         mh-cli download <url> [preset] [-o <dir>]             1080p|best|720p|480p|mp3|m4a\n  \
         mh-cli --version | -v                                 Print CLI version\n\n\
         Smart routing: paste a media URL [preset] [-o <dir>] to download, or plain text to search."
    );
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

fn print_videos(videos: &[VideoCard]) {
    if videos.is_empty() {
        println!("No videos found.");
        return;
    }
    for (index, video) in videos.iter().take(15).enumerate() {
        let duration = format_duration(video.duration_secs, video.is_live);
        let badge = if duration.is_empty() {
            String::new()
        } else {
            format!("[{duration}] ")
        };
        println!(
            "{:>2}. {badge}{}\n    {} · {}\n    {}",
            index + 1,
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
/// verifying upfront that `yt-dlp` is ready.
async fn download_engine(output_dir: PathBuf) -> Result<DownloadEngine> {
    let snapshot = ToolManager::new_default().inspect_all().await;
    if snapshot.ytdlp_path().is_none() {
        bail!("yt-dlp is not ready. Run `mh-cli setup` to install required tools.");
    }
    Ok(DownloadEngine::new(DownloaderConfig {
        ytdlp_path: snapshot.ytdlp_path().map(Path::to_path_buf),
        ffmpeg_path: snapshot.ffmpeg_path().map(Path::to_path_buf),
        deno_path: snapshot.deno_path().map(Path::to_path_buf),
        default_output_dir: output_dir,
        ..DownloaderConfig::default()
    }))
}

fn resolve_output_dir(output_dir: Option<PathBuf>) -> PathBuf {
    output_dir.unwrap_or_else(|| {
        std::env::current_dir().unwrap_or_else(|_| DownloaderConfig::default().default_output_dir)
    })
}

async fn probe(url: &str) -> Result<()> {
    let engine = download_engine(resolve_output_dir(None)).await?;
    let media = engine.probe(url).await?;
    println!("{}", media.title);
    let duration = format_duration((media.duration_secs > 0).then_some(media.duration_secs), false);
    if duration.is_empty() {
        println!("{}", media.uploader);
    } else {
        println!("{} · {}", media.uploader, duration);
    }
    for format in &media.formats {
        println!("[{}] {}", format.format_id, format.label);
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

fn handle_job_update(job: DownloadJob, printed_merging: &mut bool) -> LoopAction {
    if matches!(job.status, JobStatus::Downloading) {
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
        return LoopAction::Continue;
    }
    handle_status_transition(
        job.status,
        job.output_path.as_deref(),
        job.error.as_deref(),
        printed_merging,
    )
}

async fn download(url: String, preset: QualityPreset, output_dir: Option<PathBuf>) -> Result<()> {
    let target_dir = resolve_output_dir(output_dir);
    let engine = download_engine(target_dir.clone()).await?;
    let mut events = engine.subscribe();
    let job = engine
        .enqueue(DownloadRequest {
            url,
            title: String::new(),
            channel_name: String::new(),
            thumbnail_url: String::new(),
            preset,
            output_dir: Some(target_dir),
        })
        .await?;
    println!("Downloading {} ...", job.url);
    let mut printed_merging = false;

    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {
                engine.pause(&job.id).await?;
                println!("\nPaused. The partial file is kept; run the same command to resume.");
                return Ok(());
            }
            event = events.recv() => {
                match event {
                    Ok(event) => {
                        if event.job.id != job.id {
                            continue;
                        }
                        if let LoopAction::Done(result) =
                            handle_job_update(event.job, &mut printed_merging)
                        {
                            return result;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        // Re-check job state from the engine so a dropped
                        // terminal event can never hang the CLI.
                        let current = engine
                            .list_jobs()
                            .await
                            .into_iter()
                            .find(|candidate| candidate.id == job.id);
                        match current {
                            Some(current_job) => {
                                if let LoopAction::Done(result) =
                                    handle_job_update(current_job, &mut printed_merging)
                                {
                                    return result;
                                }
                            }
                            None => {
                                println!();
                                bail!("download job {} is no longer tracked by the engine", job.id);
                            }
                        }
                    }
                    Err(error) => {
                        println!();
                        bail!("event channel closed: {error}");
                    }
                }
            }
        }
    }
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match parse_args(&args) {
        Ok(CliAction::Doctor) => doctor().await,
        Ok(CliAction::Setup { dry_run, yes }) => setup(dry_run, yes).await,
        Ok(CliAction::Tools(action)) => run_tools(action).await,
        Ok(CliAction::Feed(category)) => feed(category).await,
        Ok(CliAction::Search(query)) => search(&query).await,
        Ok(CliAction::Probe(url)) => probe(&url).await,
        Ok(CliAction::Download {
            url,
            preset,
            output_dir,
        }) => download(url, preset, output_dir).await,
        Ok(CliAction::Version) => {
            println!("mh-cli {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Ok(CliAction::Help) => {
            print_help();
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
            CliAction::Feed(FeedCategory::Trending)
        );
        assert_eq!(
            parse_args(&args(&["feed", "tech"])).unwrap(),
            CliAction::Feed(FeedCategory::Tech)
        );
        assert_eq!(
            parse_args(&args(&["feed", "MUSIC"])).unwrap(),
            CliAction::Feed(FeedCategory::Music)
        );
        assert_eq!(
            parse_args(&args(&["search", "rust", "gpui"])).unwrap(),
            CliAction::Search("rust gpui".to_string())
        );
        assert_eq!(
            parse_args(&args(&["probe", "https://youtu.be/dQw4w9WgXcQ"])).unwrap(),
            CliAction::Probe("https://youtu.be/dQw4w9WgXcQ".to_string())
        );
        assert_eq!(
            parse_args(&args(&["download", "https://youtu.be/dQw4w9WgXcQ", "mp3"])).unwrap(),
            CliAction::Download {
                url: "https://youtu.be/dQw4w9WgXcQ".to_string(),
                preset: QualityPreset::AudioMp3,
                output_dir: None,
            }
        );
        assert_eq!(
            parse_args(&args(&["download", "https://youtu.be/dQw4w9WgXcQ"])).unwrap(),
            CliAction::Download {
                url: "https://youtu.be/dQw4w9WgXcQ".to_string(),
                preset: QualityPreset::Video1080p,
                output_dir: None,
            }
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
                url: "https://youtu.be/dQw4w9WgXcQ".to_string(),
                preset: QualityPreset::Video720p,
                output_dir: Some(PathBuf::from("/tmp/media")),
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
                url: "https://youtu.be/dQw4w9WgXcQ".to_string(),
                preset: QualityPreset::AudioM4a,
                output_dir: Some(PathBuf::from("/tmp/out")),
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
                url: "https://www.youtube.com/watch?v=dQw4w9WgXcQ".to_string(),
                preset: QualityPreset::AudioMp3,
                output_dir: Some(PathBuf::from("/tmp/smart")),
            }
        );
        assert!(parse_args(&args(&["download", "https://youtu.be/dQw4w9WgXcQ", "-o"])).is_err());
    }

    #[test]
    fn rejects_invalid_preset_and_feed_category() {
        let err = parse_preset("flac").unwrap_err().to_string();
        assert!(err.contains("flac"));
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
                url: "https://www.youtube.com/watch?v=dQw4w9WgXcQ".to_string(),
                preset: QualityPreset::Video1080p,
                output_dir: None,
            }
        );
        assert_eq!(
            parse_args(&args(&["https://youtu.be/dQw4w9WgXcQ", "mp3"])).unwrap(),
            CliAction::Download {
                url: "https://www.youtube.com/watch?v=dQw4w9WgXcQ".to_string(),
                preset: QualityPreset::AudioMp3,
                output_dir: None,
            }
        );
        assert_eq!(
            parse_args(&args(&["https://www.tiktok.com/@user/video/123"])).unwrap(),
            CliAction::Download {
                url: "https://www.tiktok.com/@user/video/123".to_string(),
                preset: QualityPreset::Video1080p,
                output_dir: None,
            }
        );
        assert_eq!(
            parse_args(&args(&["rust", "tutorial"])).unwrap(),
            CliAction::Search("rust tutorial".to_string())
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
        assert!(parse_preset("unknown").is_err());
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
