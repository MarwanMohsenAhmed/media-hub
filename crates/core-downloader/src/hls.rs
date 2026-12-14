//! Lightweight HLS (`.m3u8`) playlist parser and parallel segment downloader.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};

use anyhow::{Context, Result, anyhow, bail};
use reqwest::Client;
use tokio::io::AsyncWriteExt;
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::muxer;
use crate::paths;

/// Parsed variant entry from an HLS Master Playlist (`#EXT-X-STREAM-INF`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HlsVariant {
    pub url: String,
    pub bandwidth: u64,
    pub resolution: Option<(u32, u32)>,
}

/// Parsed HLS playlist (either a Master playlist with variants or a Media playlist with segments).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParsedM3u8 {
    Master(Vec<HlsVariant>),
    Media {
        init_segment: Option<String>,
        segments: Vec<String>,
        encrypted_method: Option<String>,
    },
}

/// Parses an `.m3u8` manifest relative to `base_url`.
pub fn parse_m3u8(content: &str, base_url: &str) -> Result<ParsedM3u8> {
    let base = Url::parse(base_url).with_context(|| format!("invalid playlist URL: {base_url}"))?;

    let mut variants = Vec::new();
    let mut segments = Vec::new();
    let mut init_segment: Option<String> = None;
    let mut encrypted_method: Option<String> = None;

    let mut pending_variant_meta: Option<(u64, Option<(u32, u32)>)> = None;
    let mut expect_segment = false;

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }

        if line.starts_with("#EXT-X-STREAM-INF:") {
            let attrs = &line["#EXT-X-STREAM-INF:".len()..];
            let bandwidth = extract_attr(attrs, "BANDWIDTH")
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(0);
            let resolution = extract_attr(attrs, "RESOLUTION").and_then(|res| {
                let mut parts = res.split('x');
                let w = parts.next()?.parse::<u32>().ok()?;
                let h = parts.next()?.parse::<u32>().ok()?;
                Some((w, h))
            });
            pending_variant_meta = Some((bandwidth, resolution));
        } else if line.starts_with("#EXT-X-MAP:") {
            let attrs = &line["#EXT-X-MAP:".len()..];
            if let Some(uri) = extract_attr(attrs, "URI") {
                if let Ok(resolved) = base.join(uri.trim_matches('"')) {
                    init_segment = Some(resolved.to_string());
                }
            }
        } else if line.starts_with("#EXT-X-KEY:") {
            let attrs = &line["#EXT-X-KEY:".len()..];
            if let Some(method) = extract_attr(attrs, "METHOD") {
                let method_upper = method.trim_matches('"').to_ascii_uppercase();
                if method_upper != "NONE" {
                    encrypted_method = Some(method_upper);
                }
            }
        } else if line.starts_with("#EXTINF:") {
            expect_segment = true;
        } else if line.starts_with('#') {
            continue;
        } else {
            let resolved = base
                .join(line)
                .with_context(|| format!("failed to resolve relative HLS URI `{line}`"))?
                .to_string();

            if let Some((bandwidth, resolution)) = pending_variant_meta.take() {
                variants.push(HlsVariant {
                    url: resolved,
                    bandwidth,
                    resolution,
                });
            } else if expect_segment || !variants.is_empty() {
                segments.push(resolved);
                expect_segment = false;
            } else {
                // Media playlist line without preceding #EXTINF (tolerant fallback).
                segments.push(resolved);
            }
        }
    }

    if !variants.is_empty() {
        variants.sort_by(|a, b| b.bandwidth.cmp(&a.bandwidth));
        Ok(ParsedM3u8::Master(variants))
    } else {
        Ok(ParsedM3u8::Media {
            init_segment,
            segments,
            encrypted_method,
        })
    }
}

fn extract_attr<'a>(attrs: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("{key}=");
    let start = attrs.find(&needle)? + needle.len();
    let rest = &attrs[start..];
    if let Some(stripped) = rest.strip_prefix('"') {
        let end = stripped.find('"')?;
        Some(&stripped[..end])
    } else {
        let end = rest.find(',').unwrap_or(rest.len());
        Some(rest[..end].trim())
    }
}

/// Parameters for executing an HLS download.
pub struct HlsDownloadParams<'a> {
    pub client: &'a Client,
    pub playlist_url: &'a str,
    pub output_path: &'a Path,
    pub headers: &'a [(String, String)],
    pub cookies: Option<&'a str>,
    pub max_threads: u8,
    pub auto_mux_ffmpeg: bool,
    pub bytes_counter: Arc<AtomicU64>,
    pub total_counter: Arc<AtomicU64>,
    pub active_threads: Arc<AtomicU8>,
    pub cancel: CancellationToken,
}

/// Downloads an HLS `.m3u8` stream (resolving Master -> highest-bandwidth Media playlist),
/// fetching segments in parallel with resume support, then remuxing or concatenating to `output_path`.
pub async fn download_hls(params: HlsDownloadParams<'_>) -> Result<u64> {
    let manifest_text = fetch_text(
        params.client,
        params.playlist_url,
        params.headers,
        params.cookies,
    )
    .await
    .context("failed to fetch HLS playlist")?;

    let (init_segment, segments) = match parse_m3u8(&manifest_text, params.playlist_url)? {
        ParsedM3u8::Master(variants) => {
            let best = variants
                .first()
                .ok_or_else(|| anyhow!("HLS master playlist contained no stream variants"))?;
            let media_text =
                fetch_text(params.client, &best.url, params.headers, params.cookies)
                    .await
                    .context("failed to fetch selected HLS variant playlist")?;
            match parse_m3u8(&media_text, &best.url)? {
                ParsedM3u8::Media {
                    init_segment,
                    segments,
                    encrypted_method,
                } => {
                    if let Some(method) = encrypted_method {
                        bail!("Encrypted HLS streams ({method}) are not supported yet");
                    }
                    (init_segment, segments)
                }
                ParsedM3u8::Master(_) => {
                    bail!("Nested HLS master playlists are not supported");
                }
            }
        }
        ParsedM3u8::Media {
            init_segment,
            segments,
            encrypted_method,
        } => {
            if let Some(method) = encrypted_method {
                bail!("Encrypted HLS streams ({method}) are not supported yet");
            }
            (init_segment, segments)
        }
    };

    if segments.is_empty() {
        bail!("HLS playlist contains zero media segments");
    }

    let hls_dir = paths::hls_dir_path(params.output_path);
    tokio::fs::create_dir_all(&hls_dir)
        .await
        .with_context(|| format!("failed to create HLS temp dir {}", hls_dir.display()))?;

    let mut all_urls = Vec::with_capacity(segments.len() + usize::from(init_segment.is_some()));
    if let Some(init) = init_segment {
        all_urls.push(init);
    }
    all_urls.extend(segments);

    let concurrency = params.max_threads.clamp(1, 16) as usize;
    let sem = Arc::new(Semaphore::new(concurrency));
    let mut handles = Vec::with_capacity(all_urls.len());
    let mut seg_paths = Vec::with_capacity(all_urls.len());

    // Pre-account already-downloaded segments when resuming.
    let mut initial_bytes = 0_u64;
    for (idx, _) in all_urls.iter().enumerate() {
        let seg_path = hls_dir.join(format!("seg_{idx:06}.ts"));
        if let Ok(meta) = tokio::fs::metadata(&seg_path).await {
            if meta.len() > 0 {
                initial_bytes += meta.len();
            }
        }
        seg_paths.push(seg_path);
    }
    params.bytes_counter.store(initial_bytes, Ordering::Relaxed);

    for (idx, seg_url) in all_urls.into_iter().enumerate() {
        let seg_path = seg_paths[idx].clone();
        if let Ok(meta) = tokio::fs::metadata(&seg_path).await {
            if meta.len() > 0 {
                continue;
            }
        }

        let sem_clone = Arc::clone(&sem);
        let client = params.client.clone();
        let headers: Vec<(String, String)> = params.headers.to_vec();
        let cookies = params.cookies.map(str::to_string);
        let bytes_counter = Arc::clone(&params.bytes_counter);
        let active_threads = Arc::clone(&params.active_threads);
        let cancel = params.cancel.clone();

        handles.push(tokio::spawn(async move {
            let _permit = sem_clone
                .acquire_owned()
                .await
                .map_err(|_| anyhow!("HLS semaphore closed"))?;
            if cancel.is_cancelled() {
                bail!("paused_or_cancelled");
            }
            active_threads.fetch_add(1, Ordering::Relaxed);
            let res = download_segment_with_retry(
                &client,
                &seg_url,
                &seg_path,
                &headers,
                cookies.as_deref(),
                &bytes_counter,
                &cancel,
            )
            .await;
            active_threads.fetch_sub(1, Ordering::Relaxed);
            res
        }));
    }

    for handle in handles {
        let res = handle.await.context("HLS segment worker panicked")?;
        res?;
    }

    if params.cancel.is_cancelled() {
        bail!("paused_or_cancelled");
    }

    let total_downloaded = params.bytes_counter.load(Ordering::Relaxed);
    params.total_counter.store(total_downloaded, Ordering::Relaxed);

    if let Some(parent) = params.output_path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }

    // Attempt clean FFmpeg remux into MP4 if enabled; fall back to binary concatenation.
    let remux_ok = if params.auto_mux_ffmpeg {
        let concat_path = hls_dir.join("concat.txt");
        write_concat_list(&concat_path, &seg_paths).await?;
        muxer::remux_hls_concat(&concat_path, params.output_path)
            .await
            .is_ok()
    } else {
        false
    };

    if !remux_ok {
        concatenate_segments(&seg_paths, params.output_path).await?;
    }

    let _ = tokio::fs::remove_dir_all(&hls_dir).await;
    Ok(total_downloaded)
}

async fn download_segment_with_retry(
    client: &Client,
    url: &str,
    dest: &Path,
    headers: &[(String, String)],
    cookies: Option<&str>,
    bytes_counter: &AtomicU64,
    cancel: &CancellationToken,
) -> Result<()> {
    let mut last_err = None;
    for attempt in 0..3_u32 {
        if cancel.is_cancelled() {
            bail!("paused_or_cancelled");
        }
        match fetch_bytes(client, url, headers, cookies).await {
            Ok(data) => {
                let tmp = paths::part_path(dest);
                tokio::fs::write(&tmp, &data)
                    .await
                    .with_context(|| format!("failed writing HLS segment {}", dest.display()))?;
                tokio::fs::rename(&tmp, dest).await?;
                bytes_counter.fetch_add(data.len() as u64, Ordering::Relaxed);
                return Ok(());
            }
            Err(err) => {
                last_err = Some(err);
                tokio::time::sleep(std::time::Duration::from_millis(250 * (attempt as u64 + 1)))
                    .await;
            }
        }
    }
    Err(last_err.unwrap_or_else(|| anyhow!("HLS segment download failed")))
}

async fn fetch_text(
    client: &Client,
    url: &str,
    headers: &[(String, String)],
    cookies: Option<&str>,
) -> Result<String> {
    let bytes = fetch_bytes(client, url, headers, cookies).await?;
    String::from_utf8(bytes).context("HLS playlist is not valid UTF-8")
}

async fn fetch_bytes(
    client: &Client,
    url: &str,
    headers: &[(String, String)],
    cookies: Option<&str>,
) -> Result<Vec<u8>> {
    let mut req = client.get(url);
    let mut has_ua = false;
    for (k, v) in headers {
        if k.eq_ignore_ascii_case("user-agent") {
            has_ua = true;
        }
        req = req.header(k.as_str(), v.as_str());
    }
    if !has_ua {
        req = req.header(
            "User-Agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
        );
    }
    if let Some(cookie) = cookies {
        if !cookie.trim().is_empty() {
            req = req.header("Cookie", cookie);
        }
    }

    let resp = req.send().await?;
    if !resp.status().is_success() {
        bail!("HTTP {} fetching {}", resp.status(), url);
    }
    Ok(resp.bytes().await?.to_vec())
}

async fn write_concat_list(concat_path: &Path, seg_paths: &[PathBuf]) -> Result<()> {
    let mut body = String::new();
    for p in seg_paths {
        let escaped = p.to_string_lossy().replace('\'', "'\\''");
        body.push_str(&format!("file '{escaped}'\n"));
    }
    tokio::fs::write(concat_path, body).await?;
    Ok(())
}

async fn concatenate_segments(seg_paths: &[PathBuf], output_path: &Path) -> Result<()> {
    let tmp = paths::part_path(output_path);
    let mut out = tokio::fs::File::create(&tmp).await?;
    for seg in seg_paths {
        let bytes = tokio::fs::read(seg).await?;
        out.write_all(&bytes).await?;
    }
    out.flush().await?;
    drop(out);
    tokio::fs::rename(&tmp, output_path).await?;
    Ok(())
}
