//! Multi-threaded HTTP Range downloader with `.state.json` chunk resume and single-stream fallback.

use std::fs::OpenOptions;
use std::io::{Seek, SeekFrom, Write};
use std::net::{Ipv4Addr, Ipv6Addr};
use std::path::Path;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use futures_util::StreamExt;
use reqwest::header::{ACCEPT_RANGES, CONTENT_LENGTH, CONTENT_RANGE, RANGE};
use reqwest::{Client, RequestBuilder, StatusCode};
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

use crate::paths;

const DEFAULT_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

/// Minimum file size to engage multi-range splitting (64 KB).
const MIN_MULTI_RANGE_BYTES: u64 = 64 * 1024;

/// Target IP address family inferred from YouTube `ip=` query parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreferredIpFamily {
    Any,
    V4,
    V6,
}

/// Typed error returned by the range engine so the manager can distinguish Pause & 403 URL expiry.
#[derive(Debug)]
pub enum RangeError {
    Paused,
    ExpiredUrl {
        status: u16,
        stage: &'static str,
        client: Option<String>,
    },
    Other(anyhow::Error),
}

impl std::fmt::Display for RangeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RangeError::Paused => write!(f, "download paused or cancelled"),
            RangeError::ExpiredUrl {
                status,
                stage,
                client: Some(c),
            } => write!(f, "HTTP {status} rejected at {stage} (client={c})"),
            RangeError::ExpiredUrl {
                status,
                stage,
                client: None,
            } => write!(f, "HTTP {status} rejected at {stage}"),
            RangeError::Other(err) => write!(f, "{}", sanitize_error_message(&err.to_string())),
        }
    }
}

/// Strips long query parameters and signed paths from any URL inside an error message so
/// user-facing `DownloadStatus::Failed(...)` strings stay concise and readable.
pub fn sanitize_error_message(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(200));
    let mut rest = raw;

    while let Some(pos) = rest.find("http://").or_else(|| rest.find("https://")) {
        out.push_str(&rest[..pos]);
        let url_start = &rest[pos..];
        let end = url_start
            .find(|c: char| c.is_whitespace() || matches!(c, ')' | ']' | '\"' | '\'' | ','))
            .unwrap_or(url_start.len());
        let token = &url_start[..end];

        if let Ok(parsed) = url::Url::parse(token) {
            if let Some(host) = parsed.host_str() {
                // Collapse verbose YouTube CDN subdomains (e.g. rr3---sn-xxx.googlevideo.com) cleanly.
                if host.ends_with(".googlevideo.com") || host == "googlevideo.com" {
                    out.push_str("googlevideo.com");
                } else {
                    out.push_str(host);
                }
            } else {
                out.push_str("remote host");
            }
        } else if let Some((before_q, _)) = token.split_once('?') {
            out.push_str(before_q);
        } else {
            out.push_str(token);
        }

        rest = &url_start[end..];
    }
    out.push_str(rest);

    let trimmed = out.trim();
    if trimmed.chars().count() > 160 {
        let mut short: String = trimmed.chars().take(157).collect();
        short.push_str("...");
        short
    } else {
        trimmed.to_string()
    }
}

impl std::error::Error for RangeError {}

impl From<anyhow::Error> for RangeError {
    fn from(value: anyhow::Error) -> Self {
        RangeError::Other(value)
    }
}

/// Persisted chunk range state saved in `<output>.state.json` for exact resume.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct ChunkState {
    start: u64,
    end: u64, // inclusive
    downloaded: u64,
}

impl ChunkState {
    fn total_len(&self) -> u64 {
        self.end.saturating_sub(self.start) + 1
    }

    fn is_complete(&self) -> bool {
        self.downloaded >= self.total_len()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DownloadStateFile {
    total_bytes: u64,
    chunks: Vec<ChunkState>,
}

/// Probe result for a remote HTTP asset.
#[derive(Debug, Clone, Copy)]
pub struct ProbeInfo {
    pub total_bytes: Option<u64>,
    pub accepts_ranges: bool,
}

/// Parameters for downloading a single URL to `target_path`.
pub struct RangeDownloadParams<'a> {
    pub client: &'a Client,
    pub url: &'a str,
    pub target_path: &'a Path,
    pub headers: &'a [(String, String)],
    pub cookies: Option<&'a str>,
    pub max_threads: u8,
    /// Shared byte counter incremented as chunks arrive (may be shared across video+audio tracks).
    pub bytes_counter: Arc<AtomicU64>,
    /// Base byte offset already counted before this track started (0 for single track).
    pub base_bytes: u64,
    /// Optional total byte counter updated once `Content-Length` is known.
    pub total_counter: Arc<AtomicU64>,
    pub active_threads: Arc<AtomicU8>,
    pub cancel: CancellationToken,
}

/// Extracts a raw query parameter value from a URL (e.g., `c=TVHTML5`, `clen=12345`, `ip=1.2.3.4`).
pub fn extract_query_param(url: &str, key: &str) -> Option<String> {
    let query = url.split_once('?')?.1.split('#').next()?;
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == key && !v.is_empty() {
                return Some(v.replace("%3A", ":").replace("%3a", ":"));
            }
        }
    }
    None
}

/// Returns true if `url` points to a YouTube `googlevideo.com` media endpoint.
pub fn is_googlevideo_url(url: &str) -> bool {
    url.to_ascii_lowercase().contains("googlevideo.com")
}

/// Inspects the YouTube `ip=` query parameter to determine whether requests should bind to IPv4 or IPv6.
pub fn preferred_ip_family_for_url(url: &str) -> PreferredIpFamily {
    let Some(ip_str) = extract_query_param(url, "ip") else {
        return PreferredIpFamily::Any;
    };
    if ip_str.parse::<Ipv4Addr>().is_ok() {
        PreferredIpFamily::V4
    } else if ip_str.parse::<Ipv6Addr>().is_ok() {
        PreferredIpFamily::V6
    } else {
        PreferredIpFamily::Any
    }
}

fn is_forbidden_or_hop_by_hop_header(name: &str) -> bool {
    name.eq_ignore_ascii_case("connection")
        || name.eq_ignore_ascii_case("keep-alive")
        || name.eq_ignore_ascii_case("proxy-connection")
        || name.eq_ignore_ascii_case("transfer-encoding")
        || name.eq_ignore_ascii_case("upgrade")
        || name.eq_ignore_ascii_case("te")
        || name.eq_ignore_ascii_case("host")
}

/// Applies custom headers, cookies, and a fallback browser User-Agent only if not already set.
/// Never overwrites an explicit `User-Agent` provided in `headers`.
fn apply_headers(
    mut req: RequestBuilder,
    headers: &[(String, String)],
    cookies: Option<&str>,
) -> RequestBuilder {
    let mut has_ua = false;
    for (k, v) in headers {
        if is_forbidden_or_hop_by_hop_header(k) {
            continue;
        }
        if k.eq_ignore_ascii_case("user-agent") {
            has_ua = true;
        }
        req = req.header(k.as_str(), v.as_str());
    }
    if !has_ua {
        req = req.header("User-Agent", DEFAULT_USER_AGENT);
    }
    if let Some(cookie) = cookies {
        if !cookie.trim().is_empty() {
            req = req.header("Cookie", cookie);
        }
    }
    req
}

/// Probes `url` for total length and byte-range support.
///
/// - Skips `HEAD` for YouTube `googlevideo.com` URLs (which frequently return `403` on `HEAD`).
/// - Never treats a `HEAD` `403` or `405` as fatal; always falls back to `GET` with `Range: bytes=0-0`.
/// - Parses total length from `Content-Range: bytes 0-0/<total>`, `Content-Length`, or YouTube's `clen=` param.
pub async fn probe_url(
    client: &Client,
    url: &str,
    headers: &[(String, String)],
    cookies: Option<&str>,
) -> std::result::Result<ProbeInfo, RangeError> {
    let yt_client = extract_query_param(url, "c");
    let clen_hint = extract_query_param(url, "clen")
        .and_then(|s| s.parse::<u64>().ok())
        .filter(|&n| n > 0);

    // 1. Try HEAD only for non-googlevideo URLs; never treat HEAD 403/405 as fatal.
    if !is_googlevideo_url(url) {
        let head_resp = apply_headers(client.head(url), headers, cookies).send().await;
        if let Ok(resp) = head_resp {
            let status = resp.status();
            if status.is_success() {
                let total_bytes = resp
                    .headers()
                    .get(CONTENT_LENGTH)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|s| s.parse::<u64>().ok())
                    .filter(|&n| n > 0)
                    .or(clen_hint);
                let accepts_ranges = resp
                    .headers()
                    .get(ACCEPT_RANGES)
                    .and_then(|v| v.to_str().ok())
                    .map(|v| v.eq_ignore_ascii_case("bytes"))
                    .unwrap_or(false);
                if total_bytes.is_some() {
                    return Ok(ProbeInfo {
                        total_bytes,
                        accepts_ranges,
                    });
                }
            } else {
                eprintln!(
                    "[core-downloader] HEAD probe returned HTTP {} (falling back to GET Range=0-0, client={:?})",
                    status.as_u16(),
                    yt_client
                );
            }
        }
    }

    // 2. Primary probe for googlevideo.com & fallback for all other servers: GET Range: bytes=0-0
    let range_resp = apply_headers(client.get(url), headers, cookies)
        .header(RANGE, "bytes=0-0")
        .send()
        .await
        .map_err(|e| {
            eprintln!("[core-downloader] GET Range=0-0 probe transport error: {e:?}");
            RangeError::Other(anyhow!("HTTP GET Range probe failed: {e}"))
        })?;

    let status = range_resp.status();
    if status == StatusCode::FORBIDDEN || status == StatusCode::GONE {
        eprintln!(
            "[core-downloader] GET Range=0-0 probe rejected with HTTP {} (client={:?})",
            status.as_u16(),
            yt_client
        );
        return Err(RangeError::ExpiredUrl {
            status: status.as_u16(),
            stage: "probe",
            client: yt_client,
        });
    }
    if status == StatusCode::PARTIAL_CONTENT {
        let total_bytes = parse_content_range_total(
            range_resp
                .headers()
                .get(CONTENT_RANGE)
                .and_then(|v| v.to_str().ok()),
        )
        .or(clen_hint);
        return Ok(ProbeInfo {
            total_bytes,
            accepts_ranges: true,
        });
    }
    if status.is_success() {
        let total_bytes = range_resp
            .headers()
            .get(CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|&n| n > 0)
            .or(clen_hint);
        return Ok(ProbeInfo {
            total_bytes,
            accepts_ranges: false,
        });
    }

    eprintln!(
        "[core-downloader] GET Range=0-0 probe unexpected HTTP {} (client={:?})",
        status.as_u16(),
        yt_client
    );
    Err(RangeError::Other(anyhow!(
        "HTTP {} during probe (client={})",
        status,
        yt_client.as_deref().unwrap_or("none")
    )))
}

fn parse_content_range_total(header: Option<&str>) -> Option<u64> {
    let raw = header?;
    let slash = raw.rfind('/')?;
    let total_str = raw[slash + 1..].trim();
    if total_str == "*" {
        return None;
    }
    total_str.parse::<u64>().ok().filter(|&n| n > 0)
}

/// Downloads `url` to `target_path` using multi-threaded HTTP Range requests when supported,
/// or clean single-stream fallback otherwise.
pub async fn download_file(params: RangeDownloadParams<'_>) -> std::result::Result<u64, RangeError> {
    if params.cancel.is_cancelled() {
        return Err(RangeError::Paused);
    }

    if let Some(parent) = params.target_path.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .with_context(|| format!("failed to create directory {}", parent.display()))?;
    }

    let probe = probe_url(params.client, params.url, params.headers, params.cookies).await?;
    let mut threads = params.max_threads.clamp(1, 16);

    if let Some(total) = probe.total_bytes {
        params.total_counter.fetch_add(total, Ordering::Relaxed);

        // For YouTube `googlevideo.com` URLs, use ~512 KB+ slices capped at 4 chunks
        // so both small and large videos get parallel Range throughput without triggering per-IP 403s.
        if is_googlevideo_url(params.url) {
            let yt_chunks = (total / (512 * 1024)).clamp(1, 4) as u8;
            threads = threads.min(yt_chunks);
        }

        if probe.accepts_ranges && threads > 1 && total >= MIN_MULTI_RANGE_BYTES {
            let multi_res = download_multi_range(
                RangeDownloadParams {
                    client: params.client,
                    url: params.url,
                    target_path: params.target_path,
                    headers: params.headers,
                    cookies: params.cookies,
                    max_threads: threads,
                    bytes_counter: Arc::clone(&params.bytes_counter),
                    base_bytes: params.base_bytes,
                    total_counter: Arc::clone(&params.total_counter),
                    active_threads: Arc::clone(&params.active_threads),
                    cancel: params.cancel.clone(),
                },
                total,
                threads,
            )
            .await;

            match multi_res {
                Ok(n) => return Ok(n),
                Err(RangeError::Paused) => return Err(RangeError::Paused),
                Err(err) => {
                    if params.cancel.is_cancelled() {
                        return Err(RangeError::Paused);
                    }
                    eprintln!(
                        "[core-downloader] parallel Range chunks failed ({err}); falling back to sequential single-stream GET"
                    );
                    let _ = tokio::fs::remove_file(paths::part_path(params.target_path)).await;
                    let _ = tokio::fs::remove_file(paths::state_path(params.target_path)).await;
                    params
                        .bytes_counter
                        .store(params.base_bytes, Ordering::Relaxed);
                    return download_single_stream(params, Some(total), false).await;
                }
            }
        }
    }

    download_single_stream(params, probe.total_bytes, probe.accepts_ranges).await
}

/// Multi-threaded byte-range download with `.part` pre-allocation and `.state.json` resume.
async fn download_multi_range(
    params: RangeDownloadParams<'_>,
    total_bytes: u64,
    threads: u8,
) -> std::result::Result<u64, RangeError> {
    let part_file_path = paths::part_path(params.target_path);
    let state_file_path = paths::state_path(params.target_path);

    // Load existing resume state if both `.part` and `.state.json` exist and match `total_bytes`.
    let mut state = load_state_if_valid(&part_file_path, &state_file_path, total_bytes)
        .unwrap_or_else(|| build_initial_state(total_bytes, threads as usize));

    // Pre-create / open `.part` file with exact target length.
    let file = OpenOptions::new()
        .create(true)
        .write(true)
        .read(true)
        .open(&part_file_path)
        .with_context(|| format!("failed to open partial file {}", part_file_path.display()))?;
    if file.metadata().map(|m| m.len()).unwrap_or(0) != total_bytes {
        file.set_len(total_bytes)
            .context("failed to pre-allocate partial file")?;
        state = build_initial_state(total_bytes, threads as usize);
    }

    // Account for already-downloaded bytes on resume.
    let already_done: u64 = state.chunks.iter().map(|c| c.downloaded).sum();
    params
        .bytes_counter
        .store(params.base_bytes + already_done, Ordering::Relaxed);
    let _ = save_state_sync(&state_file_path, &state);

    let shared_file = Arc::new(Mutex::new(file));
    let shared_state = Arc::new(Mutex::new(state));

    let mut handles = Vec::new();
    let chunk_count = shared_state.lock().unwrap().chunks.len();

    for idx in 0..chunk_count {
        let already_complete = shared_state.lock().unwrap().chunks[idx].is_complete();
        if already_complete {
            continue;
        }

        let client = params.client.clone();
        let url = params.url.to_string();
        let headers = params.headers.to_vec();
        let cookies = params.cookies.map(str::to_string);
        let shared_file = Arc::clone(&shared_file);
        let shared_state = Arc::clone(&shared_state);
        let state_path = state_file_path.clone();
        let bytes_counter = Arc::clone(&params.bytes_counter);
        let active_threads = Arc::clone(&params.active_threads);
        let cancel = params.cancel.clone();

        handles.push(tokio::spawn(async move {
            active_threads.fetch_add(1, Ordering::Relaxed);
            let res = download_single_chunk(
                &client,
                &url,
                &headers,
                cookies.as_deref(),
                idx,
                shared_file,
                shared_state,
                &state_path,
                bytes_counter,
                cancel,
            )
            .await;
            active_threads.fetch_sub(1, Ordering::Relaxed);
            res
        }));
    }

    let mut first_error: Option<RangeError> = None;
    for handle in handles {
        match handle.await {
            Ok(Ok(())) => {}
            Ok(Err(err)) => {
                if first_error.is_none() || matches!(err, RangeError::ExpiredUrl { .. }) {
                    first_error = Some(err);
                }
            }
            Err(join_err) => {
                if first_error.is_none() {
                    first_error = Some(RangeError::Other(anyhow!(
                        "range worker panicked: {join_err}"
                    )));
                }
            }
        }
    }

    // Flush state file and disk buffer.
    if let Ok(state_guard) = shared_state.lock() {
        let _ = save_state_sync(&state_file_path, &state_guard);
    }
    if let Ok(mut file_guard) = shared_file.lock() {
        let _ = file_guard.flush();
    }
    drop(shared_file);

    if params.cancel.is_cancelled() {
        return Err(RangeError::Paused);
    }
    if let Some(err) = first_error {
        return Err(err);
    }

    // Atomically move `.part` -> final destination and remove `.state.json`.
    tokio::fs::rename(&part_file_path, params.target_path)
        .await
        .with_context(|| {
            format!(
                "failed to finalize download {}",
                params.target_path.display()
            )
        })?;
    let _ = tokio::fs::remove_file(&state_file_path).await;

    Ok(total_bytes)
}

#[allow(clippy::too_many_arguments)]
async fn download_single_chunk(
    client: &Client,
    url: &str,
    headers: &[(String, String)],
    cookies: Option<&str>,
    chunk_idx: usize,
    shared_file: Arc<Mutex<std::fs::File>>,
    shared_state: Arc<Mutex<DownloadStateFile>>,
    state_path: &Path,
    bytes_counter: Arc<AtomicU64>,
    cancel: CancellationToken,
) -> std::result::Result<(), RangeError> {
    let mut last_err: Option<RangeError> = None;
    let yt_client = extract_query_param(url, "c");

    for attempt in 0..3_u32 {
        if cancel.is_cancelled() {
            return Err(RangeError::Paused);
        }

        let (cur_offset, end_offset) = {
            let guard = shared_state.lock().unwrap();
            let c = &guard.chunks[chunk_idx];
            if c.is_complete() {
                return Ok(());
            }
            (c.start + c.downloaded, c.end)
        };

        let range_header = format!("bytes={cur_offset}-{end_offset}");
        let resp = match apply_headers(client.get(url), headers, cookies)
            .header(RANGE, range_header)
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => {
                last_err = Some(RangeError::Other(anyhow!("chunk request failed: {e}")));
                tokio::time::sleep(Duration::from_millis(300 * (attempt as u64 + 1))).await;
                continue;
            }
        };

        let status = resp.status();
        if status == StatusCode::FORBIDDEN || status == StatusCode::GONE {
            eprintln!(
                "[core-downloader] chunk {chunk_idx} rejected with HTTP {} (client={:?})",
                status.as_u16(),
                yt_client
            );
            return Err(RangeError::ExpiredUrl {
                status: status.as_u16(),
                stage: "chunk",
                client: yt_client,
            });
        }
        if status != StatusCode::PARTIAL_CONTENT && !status.is_success() {
            eprintln!(
                "[core-downloader] chunk {chunk_idx} HTTP {} for range {}-{} (client={:?})",
                status.as_u16(),
                cur_offset,
                end_offset,
                yt_client
            );
            last_err = Some(RangeError::Other(anyhow!(
                "chunk HTTP {} for range {}-{} (client={})",
                status,
                cur_offset,
                end_offset,
                yt_client.as_deref().unwrap_or("none")
            )));
            tokio::time::sleep(Duration::from_millis(300 * (attempt as u64 + 1))).await;
            continue;
        }

        let mut stream = resp.bytes_stream();
        let mut write_pos = cur_offset;
        let mut bytes_since_state_save = 0_u64;
        let mut chunk_failed = false;

        while let Some(item) = stream.next().await {
            if cancel.is_cancelled() {
                return Err(RangeError::Paused);
            }
            let bytes = match item {
                Ok(b) => b,
                Err(e) => {
                    last_err = Some(RangeError::Other(anyhow!("stream read error: {e}")));
                    chunk_failed = true;
                    break;
                }
            };
            if bytes.is_empty() {
                continue;
            }

            // Guard against servers sending slightly more bytes than the requested end offset.
            let remaining = (end_offset + 1).saturating_sub(write_pos) as usize;
            let slice = if bytes.len() > remaining {
                &bytes[..remaining]
            } else {
                &bytes[..]
            };
            if slice.is_empty() {
                break;
            }

            {
                let mut f = shared_file.lock().unwrap();
                f.seek(SeekFrom::Start(write_pos))
                    .context("failed seeking in partial file")?;
                f.write_all(slice)
                    .context("failed writing chunk bytes to partial file")?;
            }

            let written = slice.len() as u64;
            write_pos += written;
            bytes_since_state_save += written;
            bytes_counter.fetch_add(written, Ordering::Relaxed);

            {
                let mut guard = shared_state.lock().unwrap();
                guard.chunks[chunk_idx].downloaded += written;
                if bytes_since_state_save >= 512 * 1024 {
                    let _ = save_state_sync(state_path, &guard);
                    bytes_since_state_save = 0;
                }
            }

            if write_pos > end_offset {
                break;
            }
        }

        if !chunk_failed {
            let done = shared_state.lock().unwrap().chunks[chunk_idx].is_complete();
            if done {
                return Ok(());
            }
            last_err = Some(RangeError::Other(anyhow!(
                "chunk {chunk_idx} ended prematurely before reaching byte {end_offset}"
            )));
        }

        tokio::time::sleep(Duration::from_millis(300 * (attempt as u64 + 1))).await;
    }

    Err(last_err.unwrap_or_else(|| RangeError::Other(anyhow!("chunk {chunk_idx} failed"))))
}

/// Single-stream fallback download (also supports single-offset resume + transient retries when server allows Range).
async fn download_single_stream(
    params: RangeDownloadParams<'_>,
    known_total: Option<u64>,
    accepts_ranges: bool,
) -> std::result::Result<u64, RangeError> {
    let part_file_path = paths::part_path(params.target_path);
    let yt_client = extract_query_param(params.url, "c");

    params.active_threads.fetch_add(1, Ordering::Relaxed);
    let mut last_err: Option<RangeError> = None;

    for attempt in 0..3_u8 {
        if params.cancel.is_cancelled() {
            params.active_threads.fetch_sub(1, Ordering::Relaxed);
            return Err(RangeError::Paused);
        }

        let existing_len = tokio::fs::metadata(&part_file_path)
            .await
            .map(|m| m.len())
            .unwrap_or(0);

        let can_resume = accepts_ranges
            && existing_len > 0
            && known_total.map(|t| existing_len < t).unwrap_or(true);

        let mut req = apply_headers(params.client.get(params.url), params.headers, params.cookies);
        if accepts_ranges {
            let offset = if can_resume { existing_len } else { 0 };
            req = req.header(RANGE, format!("bytes={offset}-"));
        }

        let attempt_res: std::result::Result<u64, RangeError> = async {
            let resp = req
                .send()
                .await
                .map_err(|e| RangeError::Other(anyhow!("HTTP download failed: {e}")))?;

            let status = resp.status();
            if status == StatusCode::FORBIDDEN || status == StatusCode::GONE {
                eprintln!(
                    "[core-downloader] single-stream rejected with HTTP {} (client={:?})",
                    status.as_u16(),
                    yt_client
                );
                return Err(RangeError::ExpiredUrl {
                    status: status.as_u16(),
                    stage: "stream",
                    client: yt_client.clone(),
                });
            }
            if !status.is_success() {
                eprintln!(
                    "[core-downloader] single-stream HTTP {} (client={:?})",
                    status.as_u16(),
                    yt_client
                );
                return Err(RangeError::Other(anyhow!(
                    "HTTP {} during single-stream download (client={})",
                    status,
                    yt_client.as_deref().unwrap_or("none")
                )));
            }

            let resuming = can_resume && status == StatusCode::PARTIAL_CONTENT;
            let mut file = if resuming {
                params
                    .bytes_counter
                    .store(params.base_bytes + existing_len, Ordering::Relaxed);
                tokio::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&part_file_path)
                    .await
                    .context("failed to open partial file for append")?
            } else {
                params
                    .bytes_counter
                    .store(params.base_bytes, Ordering::Relaxed);
                tokio::fs::File::create(&part_file_path)
                    .await
                    .context("failed to create partial file")?
            };

            let mut total_written = if resuming { existing_len } else { 0 };
            let mut stream = resp.bytes_stream();

            while let Some(item) = stream.next().await {
                if params.cancel.is_cancelled() {
                    file.flush().await.ok();
                    return Err(RangeError::Paused);
                }
                let chunk = item.map_err(|e| RangeError::Other(anyhow!("stream error: {e}")))?;
                if chunk.is_empty() {
                    continue;
                }
                file.write_all(&chunk)
                    .await
                    .context("failed writing stream bytes")?;
                let len = chunk.len() as u64;
                total_written += len;
                params.bytes_counter.fetch_add(len, Ordering::Relaxed);
            }

            file.flush().await.context("failed flushing partial file")?;
            drop(file);

            if params.cancel.is_cancelled() {
                return Err(RangeError::Paused);
            }

            tokio::fs::rename(&part_file_path, params.target_path)
                .await
                .context("failed finalizing downloaded file")?;

            Ok(total_written)
        }
        .await;

        match attempt_res {
            Ok(n) => {
                params.active_threads.fetch_sub(1, Ordering::Relaxed);
                return Ok(n);
            }
            Err(RangeError::Paused) => {
                params.active_threads.fetch_sub(1, Ordering::Relaxed);
                return Err(RangeError::Paused);
            }
            Err(err @ RangeError::ExpiredUrl { .. }) => {
                params.active_threads.fetch_sub(1, Ordering::Relaxed);
                return Err(err);
            }
            Err(err) => {
                last_err = Some(err);
                if !accepts_ranges || attempt == 2 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(400 * u64::from(attempt + 1))).await;
            }
        }
    }

    params.active_threads.fetch_sub(1, Ordering::Relaxed);
    Err(last_err.unwrap_or_else(|| RangeError::Other(anyhow!("single-stream download failed"))))
}

fn build_initial_state(total_bytes: u64, num_chunks: usize) -> DownloadStateFile {
    let n = num_chunks.max(1) as u64;
    let base_size = total_bytes / n;
    let remainder = total_bytes % n;
    let mut chunks = Vec::with_capacity(num_chunks);
    let mut offset = 0_u64;

    for i in 0..n {
        let len = base_size + u64::from(i < remainder);
        if len == 0 {
            continue;
        }
        chunks.push(ChunkState {
            start: offset,
            end: offset + len - 1,
            downloaded: 0,
        });
        offset += len;
    }

    DownloadStateFile {
        total_bytes,
        chunks,
    }
}

fn load_state_if_valid(
    part_path: &Path,
    state_path: &Path,
    expected_total: u64,
) -> Option<DownloadStateFile> {
    if !part_path.exists() || !state_path.exists() {
        return None;
    }
    let text = std::fs::read_to_string(state_path).ok()?;
    let state: DownloadStateFile = serde_json::from_str(&text).ok()?;
    if state.total_bytes != expected_total || state.chunks.is_empty() {
        return None;
    }
    Some(state)
}

fn save_state_sync(state_path: &Path, state: &DownloadStateFile) -> Result<()> {
    let json = serde_json::to_string(state)?;
    std::fs::write(state_path, json)?;
    Ok(())
}
