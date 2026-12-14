//! Multi-threaded HTTP Range & HLS downloader with FFmpeg sidecar muxing (Phase 4).

pub mod hls;
pub mod manager;
pub mod muxer;
pub mod paths;
pub mod range;

use anyhow::Result;
use async_channel::Receiver;
use async_trait::async_trait;
use core_types::{CoreError, DownloadTask, StreamFormat};
use uuid::Uuid;

pub use manager::{DownloadManager, RefreshedStreams, StreamUrlRefresher};
pub use muxer::{
    FfmpegStatus, check_latest_ffmpeg_version, inspect_ffmpeg_status,
    install_or_update_ffmpeg_with_progress, parse_ffmpeg_version_output,
};

/// Request payload for enqueueing a new download job.
#[derive(Debug, Clone)]
pub struct DownloadRequest {
    pub title: String,
    pub source_url: String,
    pub format: StreamFormat,
    pub output_dir: String,
    pub max_threads: u8,
}

/// Async download manager contract.
#[async_trait]
pub trait DownloadService: Send + Sync {
    async fn enqueue(&self, request: DownloadRequest) -> Result<DownloadTask>;
    async fn pause(&self, task_id: Uuid) -> Result<()>;
    async fn resume(&self, task_id: Uuid) -> Result<()>;
    async fn cancel(&self, task_id: Uuid) -> Result<()>;
    fn subscribe_progress(&self) -> Receiver<DownloadTask>;
}

/// Legacy placeholder kept for testing stub harnesses.
#[derive(Debug, Default)]
pub struct StubDownloadService;

#[async_trait]
impl DownloadService for StubDownloadService {
    async fn enqueue(&self, _request: DownloadRequest) -> Result<DownloadTask> {
        Err(CoreError::NotImplemented("DownloadService::enqueue").into())
    }

    async fn pause(&self, _task_id: Uuid) -> Result<()> {
        Err(CoreError::NotImplemented("DownloadService::pause").into())
    }

    async fn resume(&self, _task_id: Uuid) -> Result<()> {
        Err(CoreError::NotImplemented("DownloadService::resume").into())
    }

    async fn cancel(&self, _task_id: Uuid) -> Result<()> {
        Err(CoreError::NotImplemented("DownloadService::cancel").into())
    }

    fn subscribe_progress(&self) -> Receiver<DownloadTask> {
        let (_tx, rx) = async_channel::bounded(1);
        rx
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core_types::{AppSettings, DetectedMediaType, DownloadStatus};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    /// Spawns a local mock HTTP server supporting HEAD, GET, Range requests, and optional throttle.
    async fn spawn_mock_http_server(
        payload: Arc<Vec<u8>>,
        support_ranges: bool,
        delay_per_chunk_ms: u64,
        active_counter: Option<Arc<AtomicUsize>>,
        peak_counter: Option<Arc<AtomicUsize>>,
    ) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let payload = Arc::clone(&payload);
                let active_counter = active_counter.clone();
                let peak_counter = peak_counter.clone();

                tokio::spawn(async move {
                    let mut buf = vec![0_u8; 4096];
                    let Ok(n) = socket.read(&mut buf).await else {
                        return;
                    };
                    if n == 0 {
                        return;
                    }
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let first_line = req.lines().next().unwrap_or("");
                    let is_head = first_line.starts_with("HEAD ");

                    let range_req = req.lines().find_map(|l| {
                        let lower = l.to_ascii_lowercase();
                        if lower.starts_with("range:") {
                            let val = l.split_once(':')?.1.trim();
                            let bytes = val.strip_prefix("bytes=")?;
                            let (s, e) = bytes.split_once('-')?;
                            let start = s.parse::<usize>().ok()?;
                            let end = if e.is_empty() {
                                payload.len().saturating_sub(1)
                            } else {
                                e.parse::<usize>()
                                    .ok()?
                                    .min(payload.len().saturating_sub(1))
                            };
                            Some((start, end))
                        } else {
                            None
                        }
                    });

                    if !is_head {
                        if let Some(ref active) = active_counter {
                            let cur = active.fetch_add(1, Ordering::SeqCst) + 1;
                            if let Some(ref peak) = peak_counter {
                                peak.fetch_max(cur, Ordering::SeqCst);
                            }
                        }
                    }

                    if support_ranges && range_req.is_some() {
                        let (start, end) = range_req.unwrap();
                        let slice = &payload[start..=end];
                        let header = format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                            slice.len(),
                            start,
                            end,
                            payload.len()
                        );
                        let _ = socket.write_all(header.as_bytes()).await;
                        if !is_head {
                            for chunk in slice.chunks(16 * 1024) {
                                if delay_per_chunk_ms > 0 {
                                    tokio::time::sleep(Duration::from_millis(delay_per_chunk_ms))
                                        .await;
                                }
                                if socket.write_all(chunk).await.is_err() {
                                    break;
                                }
                            }
                        }
                    } else {
                        let accept_hdr = if support_ranges {
                            "Accept-Ranges: bytes\r\n"
                        } else {
                            ""
                        };
                        let header = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n{}Connection: close\r\n\r\n",
                            payload.len(),
                            accept_hdr
                        );
                        let _ = socket.write_all(header.as_bytes()).await;
                        if !is_head {
                            for chunk in payload.chunks(16 * 1024) {
                                if delay_per_chunk_ms > 0 {
                                    tokio::time::sleep(Duration::from_millis(delay_per_chunk_ms))
                                        .await;
                                }
                                if socket.write_all(chunk).await.is_err() {
                                    break;
                                }
                            }
                        }
                    }

                    if !is_head {
                        if let Some(ref active) = active_counter {
                            active.fetch_sub(1, Ordering::SeqCst);
                        }
                    }
                });
            }
        });

        format!("http://{addr}/video.mp4")
    }

    fn make_test_task(url: String, output_path: String) -> DownloadTask {
        DownloadTask {
            id: Uuid::new_v4(),
            title: "Test Asset".into(),
            source_url: url.clone(),
            output_path,
            format_label: "1080p · MP4".into(),
            status: DownloadStatus::Queued,
            bytes_downloaded: 0,
            total_bytes: None,
            speed_bytes_per_sec: 0,
            active_threads: 0,
            video_stream_url: Some(url),
            audio_stream_url: None,
            headers: Vec::new(),
            cookies: None,
            thumbnail_url: None,
            is_audio_only: false,
            needs_muxing: false,
            media_type: Some(DetectedMediaType::Mp4),
        }
    }

    #[tokio::test]
    async fn multi_threaded_range_download_integrity() {
        let payload: Vec<u8> = (0..(512 * 1024)).map(|i| ((i * 31) % 251) as u8).collect();
        let url = spawn_mock_http_server(Arc::new(payload.clone()), true, 0, None, None).await;

        let temp_dir = std::env::temp_dir().join(format!("mh_range_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let out_file = temp_dir.join("range_out.mp4");

        let manager = DownloadManager::new(2, 4, false);
        let rx = manager.subscribe();
        let task = manager
            .enqueue_task(make_test_task(url, out_file.to_string_lossy().into_owned()))
            .await
            .unwrap();

        loop {
            let ev = tokio::time::timeout(Duration::from_secs(10), rx.recv())
                .await
                .expect("timed out waiting for range download")
                .unwrap();
            if ev.task_id == task.id {
                match ev.status {
                    DownloadStatus::Completed => break,
                    DownloadStatus::Failed(err) => panic!("range download failed: {err}"),
                    _ => {}
                }
            }
        }

        let downloaded = tokio::fs::read(&out_file).await.unwrap();
        assert_eq!(downloaded.len(), payload.len());
        assert_eq!(downloaded, payload);
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[tokio::test]
    async fn single_stream_fallback_when_ranges_unsupported() {
        let payload: Vec<u8> = (0..(128 * 1024)).map(|i| ((i * 17) % 239) as u8).collect();
        let url = spawn_mock_http_server(Arc::new(payload.clone()), false, 0, None, None).await;

        let temp_dir = std::env::temp_dir().join(format!("mh_single_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let out_file = temp_dir.join("single_out.mp4");

        let manager = DownloadManager::new(2, 4, false);
        let rx = manager.subscribe();
        let task = manager
            .enqueue_task(make_test_task(url, out_file.to_string_lossy().into_owned()))
            .await
            .unwrap();

        loop {
            let ev = tokio::time::timeout(Duration::from_secs(10), rx.recv())
                .await
                .expect("timed out waiting for single-stream download")
                .unwrap();
            if ev.task_id == task.id {
                match ev.status {
                    DownloadStatus::Completed => break,
                    DownloadStatus::Failed(err) => panic!("single-stream download failed: {err}"),
                    _ => {}
                }
            }
        }

        let downloaded = tokio::fs::read(&out_file).await.unwrap();
        assert_eq!(downloaded, payload);
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[tokio::test]
    async fn pause_and_resume_preserves_integrity() {
        let payload: Vec<u8> = (0..(384 * 1024)).map(|i| ((i * 13) % 253) as u8).collect();
        // Small per-chunk delay so we can pause cleanly mid-transfer.
        let url = spawn_mock_http_server(Arc::new(payload.clone()), true, 15, None, None).await;

        let temp_dir = std::env::temp_dir().join(format!("mh_pause_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let out_file = temp_dir.join("pause_out.mp4");

        let manager = DownloadManager::new(2, 4, false);
        let rx = manager.subscribe();
        let task = manager
            .enqueue_task(make_test_task(url, out_file.to_string_lossy().into_owned()))
            .await
            .unwrap();

        // Wait briefly for partial transfer, then pause.
        tokio::time::sleep(Duration::from_millis(60)).await;
        manager.pause(task.id).await.unwrap();

        // Confirm Paused event arrives and `.part` exists.
        loop {
            let ev = tokio::time::timeout(Duration::from_secs(5), rx.recv())
                .await
                .unwrap()
                .unwrap();
            if ev.task_id == task.id && ev.status == DownloadStatus::Paused {
                break;
            }
        }
        assert!(paths::part_path(&out_file).exists());

        // Resume and wait for completion.
        manager.resume(task.id).await.unwrap();
        loop {
            let ev = tokio::time::timeout(Duration::from_secs(15), rx.recv())
                .await
                .expect("timed out waiting for resumed download")
                .unwrap();
            if ev.task_id == task.id {
                match ev.status {
                    DownloadStatus::Completed => break,
                    DownloadStatus::Failed(err) => panic!("resumed download failed: {err}"),
                    _ => {}
                }
            }
        }

        let downloaded = tokio::fs::read(&out_file).await.unwrap();
        assert_eq!(downloaded, payload);
        assert!(!paths::part_path(&out_file).exists());
        assert!(!paths::state_path(&out_file).exists());
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[tokio::test]
    async fn hls_master_and_media_playlist_download() {
        let seg0 = b"SEGMENT_ZERO_BYTES_0000".to_vec();
        let seg1 = b"SEGMENT_ONE_BYTES_1111".to_vec();
        let seg2 = b"SEGMENT_TWO_BYTES_2222".to_vec();
        let expected = [seg0.as_slice(), seg1.as_slice(), seg2.as_slice()].concat();

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let (s0, s1, s2) = (seg0.clone(), seg1.clone(), seg2.clone());
                tokio::spawn(async move {
                    let mut buf = vec![0_u8; 2048];
                    let Ok(n) = socket.read(&mut buf).await else {
                        return;
                    };
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let path = req
                        .lines()
                        .next()
                        .and_then(|l| l.split_whitespace().nth(1))
                        .unwrap_or("/");

                    let body: Vec<u8> = match path {
                        "/master.m3u8" => b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=640x360\nlow.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=4500000,RESOLUTION=1920x1080\nhigh.m3u8\n".to_vec(),
                        "/high.m3u8" => b"#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXTINF:4.0,\nseg0.ts\n#EXTINF:4.0,\nseg1.ts\n#EXTINF:4.0,\nseg2.ts\n#EXT-X-ENDLIST\n".to_vec(),
                        "/seg0.ts" => s0,
                        "/seg1.ts" => s1,
                        "/seg2.ts" => s2,
                        _ => Vec::new(),
                    };
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = socket.write_all(resp.as_bytes()).await;
                    let _ = socket.write_all(&body).await;
                });
            }
        });

        let temp_dir = std::env::temp_dir().join(format!("mh_hls_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let out_file = temp_dir.join("hls_out.ts");

        let url = format!("http://{addr}/master.m3u8");
        let mut task = make_test_task(url, out_file.to_string_lossy().into_owned());
        task.media_type = Some(DetectedMediaType::Hls);

        // Disable FFmpeg remux since segments are synthetic bytes, verifying concat integrity.
        let manager = DownloadManager::new(2, 3, false);
        let rx = manager.subscribe();
        let enqueued = manager.enqueue_task(task).await.unwrap();

        loop {
            let ev = tokio::time::timeout(Duration::from_secs(10), rx.recv())
                .await
                .unwrap()
                .unwrap();
            if ev.task_id == enqueued.id {
                match ev.status {
                    DownloadStatus::Completed => break,
                    DownloadStatus::Failed(err) => panic!("HLS download failed: {err}"),
                    _ => {}
                }
            }
        }

        let downloaded = tokio::fs::read(&out_file).await.unwrap();
        assert_eq!(downloaded, expected);
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[tokio::test]
    async fn concurrency_limiter_respects_max_concurrent() {
        let payload: Vec<u8> = vec![42_u8; 32 * 1024];
        let active = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let url = spawn_mock_http_server(
            Arc::new(payload),
            false,
            25,
            Some(Arc::clone(&active)),
            Some(Arc::clone(&peak)),
        )
        .await;

        let temp_dir = std::env::temp_dir().join(format!("mh_conc_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&temp_dir).unwrap();

        let manager = DownloadManager::new(2, 1, false);
        let rx = manager.subscribe();

        let mut ids = Vec::new();
        for i in 0..4 {
            let out_file = temp_dir.join(format!("job_{i}.mp4"));
            let task = manager
                .enqueue_task(make_test_task(
                    url.clone(),
                    out_file.to_string_lossy().into_owned(),
                ))
                .await
                .unwrap();
            ids.push(task.id);
        }

        let mut completed = 0usize;
        while completed < ids.len() {
            let ev = tokio::time::timeout(Duration::from_secs(15), rx.recv())
                .await
                .unwrap()
                .unwrap();
            if ids.contains(&ev.task_id) {
                match ev.status {
                    DownloadStatus::Completed => completed += 1,
                    DownloadStatus::Failed(e) => panic!("concurrent job failed: {e}"),
                    _ => {}
                }
            }
        }

        assert!(
            peak.load(Ordering::SeqCst) <= 2,
            "peak active downloads {} exceeded limit 2",
            peak.load(Ordering::SeqCst)
        );
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn filename_sanitization_and_collision_avoidance() {
        let temp_dir = std::env::temp_dir().join(format!("mh_paths_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&temp_dir).unwrap();

        let settings = AppSettings {
            download_dir: temp_dir.to_string_lossy().into_owned(),
            filename_template: "{title} [{quality}].{ext}".into(),
            ..AppSettings::default()
        };

        let p1 = paths::resolve_output_path(&settings, "Rust: A/B*C? <Demo>", "Ch", "1080p", "mp4");
        let name1 = p1.file_name().unwrap().to_string_lossy();
        assert!(!name1.contains(':'));
        assert!(!name1.contains('/'));
        assert!(!name1.contains('*'));
        assert!(!name1.contains('?'));
        assert!(name1.ends_with(".mp4"));

        // Create p1 on disk and verify next resolution avoids collision with ` (2)`.
        std::fs::write(&p1, b"existing").unwrap();
        let p2 = paths::resolve_output_path(&settings, "Rust: A/B*C? <Demo>", "Ch", "1080p", "mp4");
        assert_ne!(p1, p2);
        assert!(p2.file_name().unwrap().to_string_lossy().contains(" (2).mp4"));

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[tokio::test]
    async fn head_403_falls_back_to_get_range_and_preserves_custom_ua() {
        let payload: Vec<u8> = (0..(256 * 1024)).map(|i| ((i * 29) % 251) as u8).collect();
        let expected_ua = "Mozilla/5.0 (SMART-TV; Linux; Tizen 5.0) CustomTestUA/1.0";
        let payload_arc = Arc::new(payload.clone());

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let payload = Arc::clone(&payload_arc);
                tokio::spawn(async move {
                    let mut buf = vec![0_u8; 4096];
                    let Ok(n) = socket.read(&mut buf).await else {
                        return;
                    };
                    if n == 0 {
                        return;
                    }
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let first_line = req.lines().next().unwrap_or("");

                    // Simulate YouTube googlevideo rejecting HEAD with 403 Forbidden.
                    if first_line.starts_with("HEAD ") {
                        let resp = "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                        let _ = socket.write_all(resp.as_bytes()).await;
                        return;
                    }

                    // Verify custom User-Agent was preserved (not clobbered by default desktop UA).
                    let ua_ok = req.lines().any(|l| {
                        let lower = l.to_ascii_lowercase();
                        lower.starts_with("user-agent:") && l.contains(expected_ua)
                    });
                    if !ua_ok {
                        let resp = "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                        let _ = socket.write_all(resp.as_bytes()).await;
                        return;
                    }

                    let range_req = req.lines().find_map(|l| {
                        let lower = l.to_ascii_lowercase();
                        if lower.starts_with("range:") {
                            let val = l.split_once(':')?.1.trim();
                            let bytes = val.strip_prefix("bytes=")?;
                            let (s, e) = bytes.split_once('-')?;
                            let start = s.parse::<usize>().ok()?;
                            let end = if e.is_empty() {
                                payload.len().saturating_sub(1)
                            } else {
                                e.parse::<usize>()
                                    .ok()?
                                    .min(payload.len().saturating_sub(1))
                            };
                            Some((start, end))
                        } else {
                            None
                        }
                    });

                    if let Some((start, end)) = range_req {
                        let slice = &payload[start..=end];
                        let header = format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                            slice.len(),
                            start,
                            end,
                            payload.len()
                        );
                        let _ = socket.write_all(header.as_bytes()).await;
                        let _ = socket.write_all(slice).await;
                    } else {
                        let header = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                            payload.len()
                        );
                        let _ = socket.write_all(header.as_bytes()).await;
                        let _ = socket.write_all(&payload).await;
                    }
                });
            }
        });

        let temp_dir = std::env::temp_dir().join(format!("mh_head403_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let out_file = temp_dir.join("head403_out.mp4");

        let url = format!("http://{addr}/videoplayback?c=TVHTML5&clen={}", payload.len());
        let mut task = make_test_task(url, out_file.to_string_lossy().into_owned());
        task.headers = vec![("User-Agent".to_string(), expected_ua.to_string())];

        let manager = DownloadManager::new(2, 4, false);
        let rx = manager.subscribe();
        let enqueued = manager.enqueue_task(task).await.unwrap();

        loop {
            let ev = tokio::time::timeout(Duration::from_secs(10), rx.recv())
                .await
                .expect("timed out waiting for HEAD-403 fallback download")
                .unwrap();
            if ev.task_id == enqueued.id {
                match ev.status {
                    DownloadStatus::Completed => break,
                    DownloadStatus::Failed(err) => {
                        panic!("HEAD-403 fallback download failed: {err}")
                    }
                    _ => {}
                }
            }
        }

        let downloaded = tokio::fs::read(&out_file).await.unwrap();
        assert_eq!(downloaded, payload);
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[tokio::test]
    async fn concurrent_enqueue_avoids_filename_collision_and_long_title_keeps_quality() {
        let temp_dir = std::env::temp_dir().join(format!("mh_col_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&temp_dir).unwrap();

        let settings = AppSettings {
            download_dir: temp_dir.to_string_lossy().into_owned(),
            filename_template: "{title} [{quality}].{ext}".into(),
            ..AppSettings::default()
        };

        let long_title = "A Very Long YouTube Video Title That Exceeds One Hundred And Twenty Characters Easily When Combined With Channel And Quality Tags In Windows";
        let p_144 = paths::resolve_output_path(&settings, long_title, "Ch", "144p", "mp4");
        let p_1080 = paths::resolve_output_path(&settings, long_title, "Ch", "1080p", "mp4");
        let name_144 = p_144.file_name().unwrap().to_string_lossy();
        let name_1080 = p_1080.file_name().unwrap().to_string_lossy();
        assert!(name_144.contains("[144p]"), "144p quality tag was truncated: {name_144}");
        assert!(name_144.ends_with(".mp4"), "144p extension was truncated: {name_144}");
        assert!(name_1080.contains("[1080p]"), "1080p quality tag was truncated: {name_1080}");
        assert!(name_1080.ends_with(".mp4"), "1080p extension was truncated: {name_1080}");
        assert_ne!(p_144, p_1080);

        // Enqueue two tasks targeting the exact same path concurrently (neither written to disk yet).
        let payload = Arc::new(vec![7_u8; 16 * 1024]);
        let url = spawn_mock_http_server(payload, false, 20, None, None).await;
        let manager = DownloadManager::new(1, 1, false);
        let same_path = temp_dir.join("SameVideo [1080p].mp4");
        let t1 = manager
            .enqueue_task(make_test_task(url.clone(), same_path.to_string_lossy().into_owned()))
            .await
            .unwrap();
        let t2 = manager
            .enqueue_task(make_test_task(url, same_path.to_string_lossy().into_owned()))
            .await
            .unwrap();

        assert_ne!(
            t1.output_path, t2.output_path,
            "concurrently queued tasks collided on output_path"
        );
        assert!(t2.output_path.contains(" (2).mp4"));

        let _ = manager.cancel(t1.id, true).await;
        let _ = manager.cancel(t2.id, true).await;
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[tokio::test]
    async fn mid_transfer_chunk_403_falls_back_to_sequential_and_matches_sha256() {
        use sha2::{Digest, Sha256};

        let payload: Vec<u8> = (0..(256 * 1024)).map(|i| ((i * 37 + 11) % 251) as u8).collect();
        let expected_hash = Sha256::digest(&payload);
        let payload_arc = Arc::new(payload.clone());

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let payload = Arc::clone(&payload_arc);
                tokio::spawn(async move {
                    let mut buf = vec![0_u8; 4096];
                    let Ok(n) = socket.read(&mut buf).await else {
                        return;
                    };
                    if n == 0 {
                        return;
                    }
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let first_line = req.lines().next().unwrap_or("");
                    if first_line.starts_with("HEAD ") {
                        let resp = "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                        let _ = socket.write_all(resp.as_bytes()).await;
                        return;
                    }

                    let range_req = req.lines().find_map(|l| {
                        let lower = l.to_ascii_lowercase();
                        if lower.starts_with("range:") {
                            let val = l.split_once(':')?.1.trim();
                            let bytes = val.strip_prefix("bytes=")?;
                            let (s, e) = bytes.split_once('-')?;
                            let start = s.parse::<usize>().ok()?;
                            let end = if e.is_empty() {
                                payload.len().saturating_sub(1)
                            } else {
                                e.parse::<usize>()
                                    .ok()?
                                    .min(payload.len().saturating_sub(1))
                            };
                            Some((start, end))
                        } else {
                            None
                        }
                    });

                    if let Some((start, end)) = range_req {
                        // Allow initial 0-0 probe and first half chunks (chunk 0..1),
                        // but reject chunk >= 2 (start >= half) with HTTP 403 like YouTube c=IOS!
                        if start >= payload.len() / 2 {
                            let resp = "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                            let _ = socket.write_all(resp.as_bytes()).await;
                            return;
                        }
                        let slice = &payload[start..=end];
                        let header = format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                            slice.len(),
                            start,
                            end,
                            payload.len()
                        );
                        let _ = socket.write_all(header.as_bytes()).await;
                        let _ = socket.write_all(slice).await;
                    } else {
                        // Sequential GET without Range succeeds cleanly!
                        let header = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            payload.len()
                        );
                        let _ = socket.write_all(header.as_bytes()).await;
                        let _ = socket.write_all(&payload).await;
                    }
                });
            }
        });

        let temp_dir = std::env::temp_dir().join(format!("mh_seq_fb_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let out_file = temp_dir.join("seq_fallback.mp4");

        let url = format!("http://{addr}/videoplayback?c=IOS&clen={}", payload.len());
        let manager = DownloadManager::new(2, 4, false);
        let rx = manager.subscribe();
        let enqueued = manager
            .enqueue_task(make_test_task(url, out_file.to_string_lossy().into_owned()))
            .await
            .unwrap();

        loop {
            let ev = tokio::time::timeout(Duration::from_secs(10), rx.recv())
                .await
                .expect("timed out waiting for sequential fallback download")
                .unwrap();
            if ev.task_id == enqueued.id {
                match ev.status {
                    DownloadStatus::Completed => break,
                    DownloadStatus::Failed(err) => {
                        panic!("mid-transfer chunk 403 fallback failed: {err}")
                    }
                    _ => {}
                }
            }
        }

        let downloaded = tokio::fs::read(&out_file).await.unwrap();
        let actual_hash = Sha256::digest(&downloaded);
        assert_eq!(actual_hash, expected_hash);
        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn error_message_sanitizer_strips_signed_query_params() {
        let noisy = "HTTP 403 downloading https://rr3---sn-4g5ednsd.googlevideo.com/videoplayback?expire=1765550000&ei=abc123&ip=1.2.3.4&id=o-AF999&itag=137&sig=VERY_LONG_SIGNATURE_TOKEN_0123456789abcdef&c=IOS failed";
        let clean = range::sanitize_error_message(noisy);
        assert!(clean.contains("googlevideo.com"), "got: {clean}");
        assert!(!clean.contains("?expire="), "query params leaked: {clean}");
        assert!(!clean.contains("VERY_LONG_SIGNATURE_TOKEN"), "sig leaked: {clean}");
        assert!(clean.len() <= 160);
    }
}
