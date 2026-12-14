//! MediaHub CLI dispatcher supporting both:
//! 1. Headless CLI commands (no GUI window opened; shares SQLite DB & DownloadManager).
//! 2. Live GUI remote-control commands (forwarded to the running MediaHub window via localhost IPC).

use std::sync::Arc;

use anyhow::{Result, anyhow};
use core_downloader::DownloadManager;
use core_downloader::paths::resolve_output_path;
use core_router::classify_input;
use core_storage::{SqliteStorage, StorageService};
use core_types::{
    DoctorSeverity, DownloadStatus, DownloadTask, ManagedToolId, RouteAction, SearchFilter,
    SearchResultItem, format_bytes, format_speed,
};
use core_youtube::{RustyPipeService, YouTubeService};
use uuid::Uuid;

use crate::YouTubeUrlRefresher;
use crate::doctor::run_doctor_checks;
use crate::ipc::{IpcCommand, notify_gui_sync_downloads, send_ipc_command};

/// Checks `std::env::args()`. Returns `Some(exit_code)` if a CLI command ran,
/// or `None` when launched with no arguments (start the GPUI desktop window).
pub fn try_run_from_args() -> Option<i32> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        return None;
    }

    let code = match execute_args(&args) {
        Ok(()) => 0,
        Err(err) => {
            eprintln!("error: {err}");
            1
        }
    };
    Some(code)
}

fn execute_args(args: &[String]) -> Result<()> {
    let cmd = args[0].as_str();
    let rest = &args[1..];

    match cmd {
        "-h" | "--help" | "help" => {
            print_help();
            Ok(())
        }
        // --- Live GUI Remote Control (IPC) ---
        "open" => {
            if rest.is_empty() {
                return Err(anyhow!("usage: media-hub open <url-or-search-query>"));
            }
            let input = rest.join(" ");
            let resp = send_ipc_command(&IpcCommand::Open { input })?;
            println!("{}", resp.message);
            if !resp.ok {
                return Err(anyhow!(resp.message));
            }
            Ok(())
        }
        "navigate" | "nav" => {
            let route = rest
                .first()
                .ok_or_else(|| {
                    anyhow!(
                        "usage: media-hub navigate <home|subscriptions|watch-later|browser|downloads|library|settings>"
                    )
                })?
                .clone();
            let resp = send_ipc_command(&IpcCommand::Navigate { route })?;
            println!("{}", resp.message);
            if !resp.ok {
                return Err(anyhow!(resp.message));
            }
            Ok(())
        }
        "pause-all" => {
            let resp = send_ipc_command(&IpcCommand::PauseAll)?;
            println!("{}", resp.message);
            Ok(())
        }
        "resume-all" => {
            let resp = send_ipc_command(&IpcCommand::ResumeAll)?;
            println!("{}", resp.message);
            Ok(())
        }
        "theme" => {
            let mode = rest.first().map(String::as_str).unwrap_or("toggle").to_string();
            let resp = send_ipc_command(&IpcCommand::Theme { mode })?;
            println!("{}", resp.message);
            if !resp.ok {
                return Err(anyhow!(resp.message));
            }
            Ok(())
        }
        "status" => {
            let json = rest.iter().any(|a| a == "--json");
            let resp = send_ipc_command(&IpcCommand::Status)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&resp)?);
            } else {
                println!("{}", resp.message);
                if let Some(data) = resp.data {
                    println!("{}", serde_json::to_string_pretty(&data)?);
                }
            }
            Ok(())
        }
        // --- Headless CLI Commands ---
        "search" => run_headless(cmd_search(rest)),
        "download" | "dl" => run_headless(cmd_download(rest)),
        "list" | "ls" => run_headless(cmd_list(rest)),
        "clear-completed" => run_headless(cmd_clear_completed()),
        "doctor" => run_headless(cmd_doctor(rest)),
        "update-tools" => run_headless(cmd_update_tools()),
        other => Err(anyhow!(
            "unknown subcommand '{other}'. Run `media-hub --help` for usage."
        )),
    }
}

fn run_headless<F>(fut: F) -> Result<()>
where
    F: std::future::Future<Output = Result<()>>,
{
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    rt.block_on(fut)
}

async fn open_backend(
    with_downloader: bool,
) -> Result<(
    Arc<SqliteStorage>,
    Arc<RustyPipeService>,
    Option<Arc<DownloadManager>>,
)> {
    let storage = Arc::new(SqliteStorage::open_default().await?);
    let settings = storage.load_settings().await.unwrap_or_default();
    let youtube = Arc::new(RustyPipeService::new(storage.rustypipe_cache_dir())?);
    youtube.set_ytdlp_fallback_enabled(settings.enable_ytdlp_fallback);

    let downloader = if with_downloader {
        let dl = Arc::new(DownloadManager::new(
            settings.max_concurrent_downloads,
            settings.max_threads_per_download,
            settings.auto_mux_ffmpeg,
        ));
        dl.set_url_refresher(Arc::new(YouTubeUrlRefresher {
            youtube: youtube.clone(),
        }));
        Some(dl)
    } else {
        None
    };

    Ok((storage, youtube, downloader))
}

async fn cmd_search(args: &[String]) -> Result<()> {
    let mut json = false;
    let mut filter = SearchFilter::All;
    let mut query_parts: Vec<String> = Vec::new();

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => json = true,
            "--filter" => {
                i += 1;
                let val = args
                    .get(i)
                    .ok_or_else(|| anyhow!("--filter requires all|videos|channels|playlists"))?;
                filter = match val.to_ascii_lowercase().as_str() {
                    "all" => SearchFilter::All,
                    "videos" | "video" => SearchFilter::Videos,
                    "channels" | "channel" => SearchFilter::Channels,
                    "playlists" | "playlist" => SearchFilter::Playlists,
                    other => return Err(anyhow!("unknown --filter value '{other}'")),
                };
            }
            other => query_parts.push(other.to_string()),
        }
        i += 1;
    }

    let query = query_parts.join(" ").trim().to_string();
    if query.is_empty() {
        return Err(anyhow!(
            "usage: media-hub search <query> [--filter all|videos|channels|playlists] [--json]"
        ));
    }

    let (_storage, youtube, _) = open_backend(false).await?;
    let items = YouTubeService::search(&*youtube, &query, filter).await?;

    if json {
        println!("{}", serde_json::to_string_pretty(&items)?);
        return Ok(());
    }

    println!("Search results for \"{query}\" ({}):", items.len());
    for (idx, item) in items.iter().enumerate() {
        match item {
            SearchResultItem::Video(v) => {
                println!(
                    "{:>2}. [VIDEO] {}  |  {}  |  {}  |  https://youtube.com/watch?v={}",
                    idx + 1,
                    v.title,
                    v.channel_name,
                    v.formatted_duration(),
                    v.id
                );
            }
            SearchResultItem::Channel {
                channel_id,
                name,
                subscriber_count,
                ..
            } => {
                println!(
                    "{:>2}. [CHAN ] {}  |  {}  |  https://youtube.com/channel/{}",
                    idx + 1,
                    name,
                    subscriber_count.as_deref().unwrap_or("YouTube Channel"),
                    channel_id
                );
            }
            SearchResultItem::Playlist {
                playlist_id,
                title,
                channel_name,
                video_count,
                ..
            } => {
                println!(
                    "{:>2}. [PLIST] {}  |  {} ({} videos)  |  https://youtube.com/playlist?list={}",
                    idx + 1,
                    title,
                    channel_name,
                    video_count.unwrap_or(0),
                    playlist_id
                );
            }
        }
    }
    Ok(())
}

async fn cmd_download(args: &[String]) -> Result<()> {
    let mut url: Option<String> = None;
    let mut quality: Option<String> = None;
    let mut audio_only = false;
    let mut out_dir: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--audio" => audio_only = true,
            "--quality" | "-q" => {
                i += 1;
                quality = Some(
                    args.get(i)
                        .ok_or_else(|| anyhow!("--quality requires a value (e.g. 1080p, 720p)"))?
                        .clone(),
                );
            }
            "--out" | "-o" => {
                i += 1;
                out_dir = Some(
                    args.get(i)
                        .ok_or_else(|| anyhow!("--out requires a directory path"))?
                        .clone(),
                );
            }
            other if url.is_none() => url = Some(other.to_string()),
            other => return Err(anyhow!("unexpected argument '{other}'")),
        }
        i += 1;
    }

    let raw_url = url.ok_or_else(|| {
        anyhow!("usage: media-hub download <url> [--quality 1080p] [--audio] [--out <dir>]")
    })?;

    let (storage, youtube, downloader_opt) = open_backend(true).await?;
    let downloader = downloader_opt.expect("downloader initialized");
    let mut settings = storage.load_settings().await.unwrap_or_default();
    if let Some(dir) = out_dir {
        settings.download_dir = dir;
    }
    let pref_quality = quality.unwrap_or_else(|| settings.default_video_quality.clone());

    let task = match classify_input(&raw_url) {
        RouteAction::OpenYouTubeVideo(video_id) => {
            println!("Extracting formats for YouTube video {video_id}...");
            let details = YouTubeService::get_video_details(&*youtube, &video_id).await?;
            build_task_from_details(&details, &raw_url, &settings, &pref_quality, audio_only)?
        }
        RouteAction::OpenInBrowserSniffer(url) => {
            println!("Extracting universal formats via yt-dlp for {url}...");
            let details = youtube.extract_universal_url(&url).await?;
            build_task_from_details(&details, &url, &settings, &pref_quality, audio_only)?
        }
        RouteAction::DirectMediaDownload(url) => {
            let output_path = resolve_output_path(
                &settings,
                "Direct Download",
                "Direct",
                "direct",
                "mp4",
            )
            .to_string_lossy()
            .into_owned();
            DownloadTask {
                id: Uuid::new_v4(),
                title: "Direct Download".to_string(),
                source_url: url,
                output_path,
                format_label: "Direct · MP4".to_string(),
                status: DownloadStatus::Queued,
                bytes_downloaded: 0,
                total_bytes: None,
                speed_bytes_per_sec: 0,
                active_threads: 0,
                video_stream_url: None,
                audio_stream_url: None,
                headers: Vec::new(),
                cookies: None,
                thumbnail_url: None,
                is_audio_only: audio_only,
                needs_muxing: false,
                media_type: None,
            }
        }
        _ => {
            return Err(anyhow!(
                "CLI download supports YouTube video URLs/IDs or direct media URLs (.mp4/.m3u8/etc.)."
            ));
        }
    };

    println!("Queued: {} -> {}", task.title, task.output_path);
    storage.upsert_download(&task).await?;
    notify_gui_sync_downloads();
    let rx = downloader.subscribe();
    let enqueued = downloader.enqueue_task(task).await?;
    let task_id = enqueued.id;

    while let Ok(ev) = rx.recv().await {
        if ev.task_id != task_id {
            continue;
        }
        let total = ev.total_bytes.map(format_bytes).unwrap_or_else(|| "?".into());
        println!(
            "[{:?}] {} / {} ({}, {} threads){}",
            ev.status,
            format_bytes(ev.bytes_downloaded),
            total,
            format_speed(ev.speed_bytes_per_sec),
            ev.active_threads,
            ev.message
                .as_deref()
                .map(|m| format!(" - {m}"))
                .unwrap_or_default()
        );

        match ev.status {
            DownloadStatus::Completed => {
                let mut done_task = enqueued.clone();
                done_task.status = DownloadStatus::Completed;
                done_task.bytes_downloaded = ev.bytes_downloaded;
                done_task.total_bytes = ev.total_bytes.or(Some(ev.bytes_downloaded));
                let _ = storage.upsert_download(&done_task).await;
                notify_gui_sync_downloads();
                println!("Done: {}", done_task.output_path);
                return Ok(());
            }
            DownloadStatus::Failed(reason) => {
                let mut fail_task = enqueued.clone();
                fail_task.status = DownloadStatus::Failed(reason.clone());
                let _ = storage.upsert_download(&fail_task).await;
                notify_gui_sync_downloads();
                return Err(anyhow!("download failed: {reason}"));
            }
            _ => {}
        }
    }

    Ok(())
}

async fn cmd_list(args: &[String]) -> Result<()> {
    let mut json = false;
    let mut status_filter = "all".to_string();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => json = true,
            "--status" => {
                i += 1;
                status_filter = args
                    .get(i)
                    .ok_or_else(|| anyhow!("--status requires all|active|completed|failed"))?
                    .to_ascii_lowercase();
            }
            other => return Err(anyhow!("unexpected argument '{other}'")),
        }
        i += 1;
    }

    let (storage, _, _) = open_backend(false).await?;
    let tasks = storage.list_downloads().await?;
    let filtered: Vec<DownloadTask> = tasks
        .into_iter()
        .filter(|t| match status_filter.as_str() {
            "all" => true,
            "active" => matches!(
                t.status,
                DownloadStatus::Downloading | DownloadStatus::Queued | DownloadStatus::Paused
            ),
            "completed" => matches!(t.status, DownloadStatus::Completed),
            "failed" => matches!(t.status, DownloadStatus::Failed(_)),
            _ => true,
        })
        .collect();

    if json {
        println!("{}", serde_json::to_string_pretty(&filtered)?);
        return Ok(());
    }

    println!("Downloads ({}):", filtered.len());
    for t in filtered {
        println!(
            "- [{}] {} ({}) -> {}",
            t.status.label(),
            t.title,
            t.format_label,
            t.output_path
        );
    }
    Ok(())
}

async fn cmd_clear_completed() -> Result<()> {
    let (storage, _, _) = open_backend(false).await?;
    let removed = storage.clear_completed_downloads().await?;
    notify_gui_sync_downloads();
    println!("Cleared {removed} completed download entry(s).");
    Ok(())
}

async fn cmd_doctor(args: &[String]) -> Result<()> {
    let json = args.iter().any(|a| a == "--json");
    let (storage, youtube, _) = open_backend(false).await?;
    let settings = storage.load_settings().await.unwrap_or_default();
    let report = run_doctor_checks(storage, youtube, settings).await;

    if json {
        let checks_json: Vec<serde_json::Value> = report
            .checks
            .iter()
            .map(|c| {
                serde_json::json!({
                    "id": c.id,
                    "title": c.title,
                    "status": format!("{:?}", c.status),
                    "summary": c.summary,
                    "detail": c.detail,
                })
            })
            .collect();
        let out = serde_json::json!({
            "pass_count": report.pass_count,
            "warn_count": report.warn_count,
            "fail_count": report.fail_count,
            "checks": checks_json,
        });
        println!("{}", serde_json::to_string_pretty(&out)?);
        return Ok(());
    }

    println!(
        "MediaHub Doctor ({} pass, {} warn, {} fail):",
        report.pass_count, report.warn_count, report.fail_count
    );
    for chk in report.checks {
        let tag = match chk.status {
            DoctorSeverity::Pass => "PASS ",
            DoctorSeverity::Warn => "WARN ",
            DoctorSeverity::Fail => "FAIL ",
        };
        println!("[{tag}] {}: {}", chk.title, chk.summary);
    }
    Ok(())
}

async fn cmd_update_tools() -> Result<()> {
    let (_storage, youtube, _) = open_backend(false).await?;
    for tool in ManagedToolId::ALL {
        println!("Updating {}...", tool.display_name());
        match tool {
            ManagedToolId::Ffmpeg => {
                core_downloader::install_or_update_ffmpeg_with_progress(None).await?;
            }
            _ => {
                youtube.install_or_update_tool(tool, None).await?;
            }
        }
        println!("{} updated.", tool.display_name());
    }
    Ok(())
}

fn build_task_from_details(
    details: &core_types::VideoDetails,
    source_url: &str,
    settings: &core_types::AppSettings,
    pref_quality: &str,
    audio_only: bool,
) -> Result<DownloadTask> {
    let fmt = if audio_only {
        details
            .formats
            .iter()
            .find(|f| f.is_audio_only)
            .ok_or_else(|| anyhow!("no audio-only format found"))?
    } else {
        let q = pref_quality.to_ascii_lowercase();
        details
            .formats
            .iter()
            .find(|f| !f.is_audio_only && f.label.to_ascii_lowercase().contains(&q))
            .or_else(|| details.formats.iter().find(|f| !f.is_audio_only))
            .ok_or_else(|| anyhow!("no video format found"))?
    };

    let ext = fmt.container.to_ascii_lowercase();
    let output_path = resolve_output_path(
        settings,
        &details.item.title,
        &details.item.channel_name,
        &fmt.label,
        &ext,
    )
    .to_string_lossy()
    .into_owned();

    Ok(DownloadTask {
        id: Uuid::new_v4(),
        title: details.item.title.clone(),
        source_url: source_url.to_string(),
        output_path,
        format_label: fmt.label.clone(),
        status: DownloadStatus::Queued,
        bytes_downloaded: 0,
        total_bytes: fmt.filesize_bytes,
        speed_bytes_per_sec: 0,
        active_threads: 0,
        video_stream_url: fmt.video_url.clone(),
        audio_stream_url: fmt.audio_url.clone(),
        headers: fmt.headers.clone(),
        cookies: None,
        thumbnail_url: Some(details.item.thumbnail_url.clone()),
        is_audio_only: fmt.is_audio_only,
        needs_muxing: fmt.needs_muxing,
        media_type: fmt.media_type,
    })
}

fn print_help() {
    println!(
        r#"MediaHub CLI & Remote Control

USAGE:
  media-hub.exe                       Launch the desktop GUI window
  media-hub.exe <COMMAND> [OPTIONS]   Run a headless CLI or live GUI command

HEADLESS COMMANDS (no GUI window required):
  search <query> [--filter all|videos|channels|playlists] [--json]
  download <url> [--quality 1080p] [--audio] [--out <dir>]
  list [--status all|active|completed|failed] [--json]
  clear-completed
  doctor [--json]
  update-tools

LIVE GUI REMOTE COMMANDS (requires MediaHub GUI running):
  open <url-or-search-query>
  navigate <home|subscriptions|watch-later|browser|downloads|library|settings>
  pause-all
  resume-all
  theme <dark|light|toggle>
  status [--json]"#
    );
}
