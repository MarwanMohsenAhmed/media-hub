//! Execute one yt-dlp download with exact machine-readable
//! progress, FFmpeg merging, Deno JS support, and clean
//! cancellation that leaves the `.part` file for resume.

use std::path::{Path, PathBuf};
use std::process::Stdio;

use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio_util::sync::CancellationToken;

use crate::types::{DownloadError, DownloadOptions, QualityPreset, SponsorBlockMode};

/// Process-tree isolation and cleanup so cancelling or timing out a
/// `yt-dlp` subprocess also terminates spawned children (`ffmpeg`,
/// `deno`, or PyInstaller's inner Python process) without leaking
/// orphans or file locks.
pub(crate) struct ProcessTreeGuard {
    #[cfg(unix)]
    pgid: Option<i32>,
    #[cfg(windows)]
    job_handle: *mut std::ffi::c_void,
}

#[cfg(windows)]
// SAFETY: A Windows Job Object kernel handle is thread-safe to move
// across threads and close/terminate from another thread.
unsafe impl Send for ProcessTreeGuard {}

impl ProcessTreeGuard {
    /// Configure `cmd` before spawning so the child can be managed
    /// as a process tree.
    pub(crate) fn configure(cmd: &mut Command) {
        #[cfg(unix)]
        cmd.process_group(0);
        #[cfg(not(unix))]
        let _ = cmd;
    }

    /// Attach an already-spawned child process to its tree guard.
    pub(crate) fn attach(child: &Child) -> Self {
        #[cfg(unix)]
        {
            let pgid = child
                .id()
                .and_then(|pid| i32::try_from(pid).ok())
                .filter(|&pid| pid > 0);
            Self { pgid }
        }
        #[cfg(windows)]
        {
            Self {
                job_handle: attach_windows_job_object(child),
            }
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = child;
            Self {}
        }
    }

    /// Terminate the entire process tree synchronously (also called
    /// on drop if the caller is cancelled or times out).
    pub(crate) fn terminate_tree(&mut self) {
        #[cfg(unix)]
        if let Some(pgid) = self.pgid.take() {
            kill_unix_process_group(pgid);
        }
        #[cfg(windows)]
        if !self.job_handle.is_null() {
            terminate_and_close_windows_job(self.job_handle);
            self.job_handle = std::ptr::null_mut();
        }
    }

    /// Disarm cleanup after the child has exited normally.
    pub(crate) fn disarm(&mut self) {
        #[cfg(unix)]
        {
            self.pgid = None;
        }
        #[cfg(windows)]
        if !self.job_handle.is_null() {
            close_windows_handle(self.job_handle);
            self.job_handle = std::ptr::null_mut();
        }
    }
}

impl Drop for ProcessTreeGuard {
    fn drop(&mut self) {
        self.terminate_tree();
    }
}

#[cfg(unix)]
fn kill_unix_process_group(pgid: i32) {
    const SIGKILL: i32 = 9;
    unsafe extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
    }
    if pgid > 0 {
        // SAFETY: Sending SIGKILL to a dedicated process group
        // created via `process_group(0)` only targets our spawned
        // child and its descendants.
        unsafe {
            let _ = kill(-pgid, SIGKILL);
        }
    }
}

#[cfg(windows)]
fn attach_windows_job_object(child: &Child) -> *mut std::ffi::c_void {
    use std::ffi::c_void;

    const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS: u32 = 9;
    const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;

    #[repr(C)]
    #[derive(Default)]
    struct JobObjectBasicLimitInformation {
        per_process_user_time_limit: i64,
        per_job_user_time_limit: i64,
        limit_flags: u32,
        minimum_working_set_size: usize,
        maximum_working_set_size: usize,
        active_process_limit: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct IoCounters {
        read_operation_count: u64,
        write_operation_count: u64,
        other_operation_count: u64,
        read_transfer_count: u64,
        write_transfer_count: u64,
        other_transfer_count: u64,
    }

    #[repr(C)]
    #[derive(Default)]
    struct JobObjectExtendedLimitInformation {
        basic_limit_information: JobObjectBasicLimitInformation,
        io_info: IoCounters,
        process_memory_limit: usize,
        job_memory_limit: usize,
        peak_process_memory_used: usize,
        peak_job_memory_used: usize,
    }

    unsafe extern "system" {
        fn CreateJobObjectW(
            lp_job_attributes: *mut c_void,
            lp_name: *const u16,
        ) -> *mut c_void;
        fn SetInformationJobObject(
            h_job: *mut c_void,
            job_object_information_class: u32,
            lp_job_object_information: *const c_void,
            cb_job_object_information_length: u32,
        ) -> i32;
        fn AssignProcessToJobObject(h_job: *mut c_void, h_process: *mut c_void) -> i32;
    }

    let Some(process_handle) = child.raw_handle() else {
        return std::ptr::null_mut();
    };
    // SAFETY: Null attributes and null name create an anonymous job
    // object with default security descriptor.
    let job = unsafe { CreateJobObjectW(std::ptr::null_mut(), std::ptr::null()) };
    if job.is_null() {
        return std::ptr::null_mut();
    }
    let mut info = JobObjectExtendedLimitInformation::default();
    info.basic_limit_information.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    let info_len = std::mem::size_of::<JobObjectExtendedLimitInformation>() as u32;
    // SAFETY: `job` is a valid Job Object handle and `info` matches
    // `JOBOBJECT_EXTENDED_LIMIT_INFORMATION` in size and layout.
    let configured = unsafe {
        SetInformationJobObject(
            job,
            JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS,
            (&raw const info).cast::<c_void>(),
            info_len,
        )
    };
    if configured == 0 {
        close_windows_handle(job);
        return std::ptr::null_mut();
    }
    // SAFETY: Both `job` and `process_handle` are valid Win32 handles.
    let assigned = unsafe { AssignProcessToJobObject(job, process_handle) };
    if assigned == 0 {
        close_windows_handle(job);
        return std::ptr::null_mut();
    }
    job
}

#[cfg(windows)]
fn terminate_and_close_windows_job(job_handle: *mut std::ffi::c_void) {
    use std::ffi::c_void;
    unsafe extern "system" {
        fn TerminateJobObject(h_job: *mut c_void, u_exit_code: u32) -> i32;
    }
    // SAFETY: `job_handle` is a valid Job Object handle owned by this guard.
    unsafe {
        let _ = TerminateJobObject(job_handle, 1);
    }
    close_windows_handle(job_handle);
}

#[cfg(windows)]
fn close_windows_handle(handle: *mut std::ffi::c_void) {
    use std::ffi::c_void;
    unsafe extern "system" {
        fn CloseHandle(h_object: *mut c_void) -> i32;
    }
    // SAFETY: `handle` is owned by this guard and closed at most once.
    unsafe {
        let _ = CloseHandle(handle);
    }
}

/// Kill the child process and its descendants, then reap it.
pub(crate) async fn kill_and_reap(child: &mut Child, tree: &mut ProcessTreeGuard) {
    tree.terminate_tree();
    let _ = child.kill().await;
    let _ = child.wait().await;
}

/// One exact progress update from yt-dlp's progress template.
/// `progress` is `0.0..=1.0`, or `0.0` when the total size is
/// unknown.
#[derive(Debug, Clone, PartialEq)]
pub struct ProgressTick {
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub progress: f32,
    pub speed_bps: u64,
    pub eta_secs: Option<u64>,
    /// Stream identity from `%(progress.filename)s` or `%(info.format_id)s`
    /// for exact multi-stream transition detection.
    pub stream_key: Option<String>,
}

/// How a download run ended without an error.
#[derive(Debug, Clone)]
pub enum RunOutcome {
    Completed { output_path: Option<PathBuf> },
    Cancelled,
}

fn parse_number(field: &str) -> Option<f64> {
    let field = field.trim();
    if field.is_empty() || field.eq_ignore_ascii_case("na") || field.eq_ignore_ascii_case("none") {
        return None;
    }
    field.parse::<f64>().ok().filter(|value| value.is_finite())
}

fn parse_bytes(field: &str) -> Option<u64> {
    parse_number(field).map(|value| value.max(0.0) as u64)
}

fn parse_stream_field(field: &str) -> Option<String> {
    let field = field.trim();
    if field.is_empty() || field.eq_ignore_ascii_case("na") || field.eq_ignore_ascii_case("none") {
        None
    } else {
        Some(field.to_string())
    }
}

/// Parse one `MH_PROG|<downloaded>|<total>|<estimate>|<speed>|<eta>[|<format_id>[|<filename>]]`
/// line. Pure and offline-testable. Tolerates `NA`, `none`, empty
/// fields, and floating-point values; falls back to the size
/// estimate when the exact total is missing.
pub fn parse_progress_line(line: &str) -> Option<ProgressTick> {
    let rest = line.trim().strip_prefix("MH_PROG|")?;
    let fields: Vec<&str> = rest.splitn(7, '|').collect();
    if fields.len() < 5 {
        return None;
    }
    let downloaded_bytes = parse_bytes(fields[0]).unwrap_or(0);
    let total_bytes = parse_bytes(fields[1])
        .filter(|total| *total > 0)
        .or_else(|| parse_bytes(fields[2]).filter(|total| *total > 0));
    let progress = match total_bytes {
        Some(total) => (downloaded_bytes as f32 / total as f32).clamp(0.0, 1.0),
        None => 0.0,
    };
    // Prefer `progress.filename` (unique per temp stream file like
    // `.f137.mp4` vs `.f140.m4a`) over `info.format_id` (which can
    // stay `137+140` across both streams).
    let stream_key = fields
        .get(6)
        .and_then(|value| parse_stream_field(value))
        .or_else(|| fields.get(5).and_then(|value| parse_stream_field(value)));
    Some(ProgressTick {
        downloaded_bytes,
        total_bytes,
        progress,
        speed_bps: parse_bytes(fields[3]).unwrap_or(0),
        eta_secs: parse_number(fields[4]).map(|value| value.max(0.0) as u64),
        stream_key,
    })
}

/// Maps per-stream yt-dlp progress onto one monotonic job
/// progress: video 0-85%, audio 85-95%, merge 95-100%.
/// Audio-only presets map 0-95% plus post-processing.
///
/// Stream transitions are detected strictly from `stream_key`
/// (`filename` / `format_id`) so network retries that reset byte
/// counts on the same stream never cause false progress jumps.
#[derive(Debug, Clone)]
pub struct UnifiedProgress {
    multi_stream: bool,
    stream: u8,
    first_stream_key: Option<String>,
    peak: f32,
}

impl UnifiedProgress {
    pub fn new(preset: &QualityPreset) -> Self {
        Self {
            multi_stream: !preset.is_audio_only(),
            stream: 0,
            first_stream_key: None,
            peak: 0.0,
        }
    }

    pub fn map(&mut self, tick: &ProgressTick) -> f32 {
        if self.multi_stream
            && let Some(key) = tick.stream_key.as_deref()
        {
            match self.first_stream_key.as_deref() {
                None => self.first_stream_key = Some(key.to_string()),
                Some(first) if first != key => self.stream = 1,
                _ => {}
            }
        }
        let mapped = if !self.multi_stream {
            tick.progress * 0.95
        } else if self.stream == 0 {
            tick.progress * 0.85
        } else {
            0.85 + tick.progress * 0.10
        };
        self.peak = self.peak.max(mapped).clamp(0.0, 1.0);
        self.peak
    }

    pub fn merging(&mut self) -> f32 {
        self.peak = self.peak.max(0.95);
        self.peak
    }
}

/// Free-space gate: 100 MiB floor, or 2.1x the known total for
/// multi-stream downloads (video + audio + FFmpeg merged output
/// coexist on disk before temp cleanup) and 1.25x for audio-only.
pub fn check_disk_space(
    available: u64,
    total_bytes: Option<u64>,
    multi_stream: bool,
) -> Result<(), DownloadError> {
    const FLOOR: u64 = 100 * 1024 * 1024;
    let required = match total_bytes {
        Some(total) if multi_stream => (total.saturating_mul(21) / 10).max(FLOOR),
        Some(total) => (total.saturating_mul(5) / 4).max(FLOOR),
        None => FLOOR,
    };
    if available < required {
        return Err(DownloadError::InsufficientDiskSpace {
            available_bytes: available,
            required_bytes: required,
        });
    }
    Ok(())
}

fn preflight_disk(
    output_dir: &Path,
    total_bytes: Option<u64>,
    multi_stream: bool,
) -> Result<(), DownloadError> {
    if let Some(available) = available_space(output_dir) {
        check_disk_space(available, total_bytes, multi_stream)?;
    }
    Ok(())
}

/// Available bytes on the filesystem holding `path`, via the OS
/// directly (64-bit Linux `statvfs` or Windows `GetDiskFreeSpaceExW`)
/// so the engine needs no extra crate. Other Unix platforms return
/// `None` to avoid `struct statvfs` ABI mismatches.
#[cfg(all(target_os = "linux", target_pointer_width = "64"))]
fn available_space(path: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    #[repr(C)]
    struct StatVfs {
        f_bsize: u64,
        f_frsize: u64,
        f_blocks: u64,
        f_bfree: u64,
        f_bavail: u64,
        f_files: u64,
        f_ffree: u64,
        f_favail: u64,
        f_fsid: u64,
        f_flag: u64,
        f_namemax: u64,
        f_spare: [i32; 6],
    }
    unsafe extern "C" {
        fn statvfs(path: *const u8, buf: *mut StatVfs) -> i32;
    }
    let mut c_path = path.as_os_str().as_bytes().to_vec();
    c_path.push(0);
    let mut stat = StatVfs {
        f_bsize: 0,
        f_frsize: 0,
        f_blocks: 0,
        f_bfree: 0,
        f_bavail: 0,
        f_files: 0,
        f_ffree: 0,
        f_favail: 0,
        f_fsid: 0,
        f_flag: 0,
        f_namemax: 0,
        f_spare: [0; 6],
    };
    // SAFETY: c_path is NUL-terminated and stat matches 64-bit Linux statvfs.
    if unsafe { statvfs(c_path.as_ptr(), &mut stat) } != 0 {
        return None;
    }
    Some(stat.f_bavail.saturating_mul(stat.f_frsize))
}

#[cfg(windows)]
fn available_space(path: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(
            directory: *const u16,
            free_bytes_available: *mut u64,
            total_bytes: *mut u64,
            total_free_bytes: *mut u64,
        ) -> i32;
    }
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut available = 0u64;
    // SAFETY: wide is NUL-terminated; other out params may be null.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut available,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then_some(available)
}

#[cfg(not(any(
    all(target_os = "linux", target_pointer_width = "64"),
    windows
)))]
fn available_space(_path: &Path) -> Option<u64> {
    None
}

/// Strip noisy URL query strings and sensitive auth/cookie headers
/// from an error message so signed URLs or credentials never leak.
fn clean_error_message(message: &str) -> String {
    let mut redact_next = false;
    message
        .split_whitespace()
        .map(|token| {
            let lower = token.to_ascii_lowercase();
            if redact_next {
                if lower == "bearer" || lower == "basic" {
                    return "[redacted]";
                }
                redact_next = false;
                return "[redacted]";
            }
            if lower == "cookie:" || lower == "authorization:" {
                redact_next = true;
                return token;
            }
            if lower.starts_with("cookie=") || lower.starts_with("authorization=") {
                return "[redacted]";
            }
            match token.find('?') {
                Some(index) if token.contains("://") => &token[..index],
                _ => token,
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn sanitize_lang_tag(lang: &str) -> Option<String> {
    let clean: String = lang
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    (!clean.is_empty()).then_some(clean)
}

/// Resolve the `yt-dlp -f` selector for a preset, optionally
/// preferring a specific audio language track (e.g. `en`, `ar`,
/// `orig`) over auto-dubs while keeping full fallbacks.
pub fn resolve_format_selector(preset: &QualityPreset, audio_lang: Option<&str>) -> String {
    let base = preset.ytdlp_format_selector();
    let Some(lang) = audio_lang.and_then(sanitize_lang_tag) else {
        return base;
    };
    match preset {
        QualityPreset::BestMp4 => {
            format!("bv*[ext=mp4]+ba[ext=m4a][language^={lang}]/bv*+ba[language^={lang}]/{base}")
        }
        QualityPreset::Video1080p => format!(
            "bv*[height<=1080][vcodec^=avc1]+ba[ext=m4a][language^={lang}]/             bv*[height<=1080][vcodec^=avc1]+ba[language^={lang}]/{base}"
        ),
        QualityPreset::Video720p => format!(
            "bv*[height<=720][vcodec^=avc1]+ba[ext=m4a][language^={lang}]/             bv*[height<=720][vcodec^=avc1]+ba[language^={lang}]/{base}"
        ),
        QualityPreset::Video480p => format!(
            "bv*[height<=480][vcodec^=avc1]+ba[ext=m4a][language^={lang}]/             bv*[height<=480][vcodec^=avc1]+ba[language^={lang}]/{base}"
        ),
        QualityPreset::AudioMp3 | QualityPreset::AudioM4a => {
            format!("ba[ext=m4a][language^={lang}]/ba[language^={lang}]/{base}")
        }
        QualityPreset::AudioOpus | QualityPreset::AudioFlac | QualityPreset::AudioWav => {
            format!("ba[language^={lang}]/{base}")
        }
        QualityPreset::CustomFormat(_) => base,
    }
}

/// Build the preset + [`DownloadOptions`] arguments for `yt-dlp`.
/// Pure and offline-testable; never reads or logs cookie contents.
pub fn build_option_args(preset: &QualityPreset, options: &DownloadOptions) -> Vec<String> {
    let mut args = Vec::new();
    args.push("-f".to_string());
    args.push(resolve_format_selector(preset, options.audio_lang.as_deref()));

    match preset {
        QualityPreset::AudioMp3 => {
            args.extend(["-x", "--audio-format", "mp3", "--audio-quality", "0"].map(str::to_string));
        }
        QualityPreset::AudioM4a => {
            args.extend(["-x", "--audio-format", "m4a", "--audio-quality", "0"].map(str::to_string));
        }
        QualityPreset::AudioOpus => {
            args.extend(["-x", "--audio-format", "opus", "--audio-quality", "0"].map(str::to_string));
        }
        QualityPreset::AudioFlac => {
            args.extend(["-x", "--audio-format", "flac", "--audio-quality", "0"].map(str::to_string));
        }
        QualityPreset::AudioWav => {
            args.extend(["-x", "--audio-format", "wav", "--audio-quality", "0"].map(str::to_string));
        }
        _ => {
            args.extend(["--merge-output-format", "mp4"].map(str::to_string));
        }
    }

    if let Some(cookies_file) = &options.cookies_file {
        args.push("--cookies".to_string());
        args.push(cookies_file.to_string_lossy().into_owned());
    } else if let Some(browser) = options
        .cookies_from_browser
        .as_deref()
        .map(str::trim)
        .filter(|b| !b.is_empty())
    {
        args.push("--cookies-from-browser".to_string());
        args.push(browser.to_string());
    }

    if let Some(section) = options
        .clip_section
        .as_deref()
        .map(str::trim)
        .filter(|sec| !sec.is_empty())
    {
        let normalized = if section.starts_with('*') {
            section.to_string()
        } else {
            format!("*{section}")
        };
        args.push("--download-sections".to_string());
        args.push(normalized);
        args.push("--force-keyframes-at-cuts".to_string());
    }

    if options.embed_subs || options.sub_langs.as_deref().is_some_and(|l| !l.trim().is_empty()) {
        args.push("--embed-subs".to_string());
        if let Some(langs) = options
            .sub_langs
            .as_deref()
            .map(str::trim)
            .filter(|l| !l.is_empty())
        {
            args.push("--sub-langs".to_string());
            args.push(langs.to_string());
        }
    }

    if options.embed_metadata {
        args.push("--embed-metadata".to_string());
    }
    if options.embed_thumbnail {
        args.push("--embed-thumbnail".to_string());
    }
    if options.embed_chapters {
        args.push("--embed-chapters".to_string());
    }

    if let Some(mode) = options.sponsorblock {
        match mode {
            SponsorBlockMode::Mark => {
                args.push("--sponsorblock-mark".to_string());
                args.push("all".to_string());
            }
            SponsorBlockMode::Remove => {
                args.push("--sponsorblock-remove".to_string());
                args.push("all".to_string());
            }
        }
    }

    if let Some(rate) = options
        .limit_rate
        .as_deref()
        .map(str::trim)
        .filter(|r| !r.is_empty())
    {
        args.push("--limit-rate".to_string());
        args.push(rate.to_string());
    }

    if let Some(proxy) = options
        .proxy
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty())
    {
        args.push("--proxy".to_string());
        args.push(proxy.to_string());
    }

    if let Some(archive) = &options.archive_file {
        args.push("--download-archive".to_string());
        args.push(archive.to_string_lossy().into_owned());
    }

    args
}

/// Extract the clean `ERROR:` line from drained stderr.
fn extract_error(stderr: &str) -> String {
    for line in stderr.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("ERROR:") {
            return clean_error_message(rest.trim());
        }
    }
    // WARNING lines are not failures; surfacing one as the error
    // (seen live when Ctrl+C interrupted a download whose only
    // stderr was an unknown-codec warning) misleads the user.
    let fallback = stderr
        .lines()
        .map(str::trim)
        .rfind(|line| !line.is_empty() && !line.starts_with("WARNING:"))
        .unwrap_or("download interrupted or yt-dlp failed without an error message");
    clean_error_message(fallback)
}

/// Run one download to completion, cancellation, or failure.
///
/// Progress arrives through `on_progress` as exact ticks;
/// `on_merging` fires once when FFmpeg merging or audio
/// extraction starts. Cancelling kills the process tree and returns
/// [`RunOutcome::Cancelled`], leaving the `.part` file intact so
/// a later run resumes with `--continue`.
/// Run one download with default [`DownloadOptions`].
#[allow(clippy::too_many_arguments)]
pub async fn run_ytdlp_download<FMerging, FutMerging>(
    ytdlp_path: &Path,
    ffmpeg_path: Option<&Path>,
    deno_path: Option<&Path>,
    url: &str,
    preset: &QualityPreset,
    output_dir: &Path,
    concurrent_fragments: u8,
    cancel: CancellationToken,
    on_progress: impl FnMut(ProgressTick) + Send,
    on_merging: FMerging,
) -> Result<RunOutcome, DownloadError>
where
    FMerging: FnMut(f32) -> FutMerging + Send,
    FutMerging: std::future::Future<Output = ()> + Send,
{
    run_ytdlp_download_with_options(
        ytdlp_path,
        ffmpeg_path,
        deno_path,
        url,
        preset,
        &DownloadOptions::default(),
        output_dir,
        concurrent_fragments,
        cancel,
        on_progress,
        on_merging,
    )
    .await
}

/// Run one download with explicit [`DownloadOptions`].
#[allow(clippy::too_many_arguments)]
pub async fn run_ytdlp_download_with_options<FMerging, FutMerging>(
    ytdlp_path: &Path,
    ffmpeg_path: Option<&Path>,
    deno_path: Option<&Path>,
    url: &str,
    preset: &QualityPreset,
    options: &DownloadOptions,
    output_dir: &Path,
    concurrent_fragments: u8,
    cancel: CancellationToken,
    mut on_progress: impl FnMut(ProgressTick) + Send,
    mut on_merging: FMerging,
) -> Result<RunOutcome, DownloadError>
where
    FMerging: FnMut(f32) -> FutMerging + Send,
    FutMerging: std::future::Future<Output = ()> + Send,
{
    let trimmed = url.trim();
    if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
        return Err(DownloadError::InvalidUrl(url.to_string()));
    }
    let multi_stream = !preset.is_audio_only();
    tokio::fs::create_dir_all(output_dir).await?;
    preflight_disk(output_dir, None, multi_stream)?;

    let mut cmd = Command::new(ytdlp_path);
    cmd.args([
        "--no-playlist",
        "--continue",
        "--newline",
        // --print implies --quiet; without this, progress and
        // merger lines never reach stdout.
        "--no-quiet",
        "--no-colors",
        "--windows-filenames",
        "--retries",
        "5",
        "--fragment-retries",
        "5",
        "--retry-sleep",
        "linear=1::2",
        "--socket-timeout",
        "20",
        "--concurrent-fragments",
        &concurrent_fragments.clamp(1, 16).to_string(),
        "--progress-template",
        "download:MH_PROG|%(progress.downloaded_bytes)s|%(progress.total_bytes)s|%(progress.total_bytes_estimate)s|%(progress.speed)s|%(progress.eta)s|%(info.format_id)s|%(progress.filename)s",
        "--print",
        "after_move:MH_FILE|%(filepath)s",
        "-o",
    ]);
    cmd.arg(output_dir.join("%(title).120B [%(id)s].%(ext)s"));
    cmd.args(build_option_args(preset, options));
    if let Some(parent) = ffmpeg_path
        .and_then(|ffmpeg| ffmpeg.parent())
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        cmd.arg("--ffmpeg-location").arg(parent);
    }
    if let Some(deno) = deno_path {
        cmd.arg("--js-runtimes")
            .arg(format!("deno:{}", deno.display()));
    }
    cmd.arg("--").arg(url);
    cmd.env("PYTHONUTF8", "1")
        .env("PYTHONIOENCODING", "utf-8")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    ProcessTreeGuard::configure(&mut cmd);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW

    let mut child = cmd.spawn().map_err(|error| {
        DownloadError::MissingYtDlp(format!("could not run {}: {error}", ytdlp_path.display()))
    })?;
    let mut tree = ProcessTreeGuard::attach(&child);

    // Drain stderr concurrently so its pipe can never deadlock the
    // download; keep only the tail for error extraction.
    let mut stderr_pipe = child.stderr.take().expect("stderr piped");
    let stderr_task = tokio::spawn(async move {
        let mut buffer = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            match stderr_pipe.read(&mut chunk).await {
                Ok(0) | Err(_) => break,
                Ok(read) => {
                    buffer.extend_from_slice(&chunk[..read]);
                    if buffer.len() > 64 * 1024 {
                        let excess = buffer.len() - 64 * 1024;
                        buffer.drain(..excess);
                    }
                }
            }
        }
        String::from_utf8_lossy(&buffer).into_owned()
    });

    let stdout_pipe = child.stdout.take().expect("stdout piped");
    let mut reader = BufReader::new(stdout_pipe);
    let mut line_buf = Vec::new();
    let mut output_path: Option<PathBuf> = None;
    let mut merging_notified = false;
    let mut unified = UnifiedProgress::new(preset);
    let mut disk_checked_total = false;
    let mut last_activity = tokio::time::Instant::now();

    loop {
        line_buf.clear();
        tokio::select! {
            _ = cancel.cancelled() => {
                kill_and_reap(&mut child, &mut tree).await;
                let _ = stderr_task.await;
                return Ok(RunOutcome::Cancelled);
            }
            // Merging a multi-GB file with FFmpeg emits no stdout
            // for minutes; the 90s stall watchdog must not kill it
            // (found live: a completed 2.5 GiB best download was
            // reported stalled during merge). Downloads keep 90s.
            _ = tokio::time::sleep_until(
                last_activity
                    + std::time::Duration::from_secs(if merging_notified {
                        30 * 60
                    } else {
                        90
                    }),
            ) => {
                let timeout_secs = if merging_notified { 30 * 60 } else { 90 };
                kill_and_reap(&mut child, &mut tree).await;
                let _ = stderr_task.await;
                return Err(DownloadError::Stalled { timeout_secs });
            }
            read = reader.read_until(b'\n', &mut line_buf) => {
                last_activity = tokio::time::Instant::now();
                match read {
                    Ok(0) => break,
                    Ok(_) => {
                        let line_cow = String::from_utf8_lossy(&line_buf);
                        let line = line_cow.trim();
                        if let Some(mut tick) = parse_progress_line(line) {
                            if !disk_checked_total
                                && let Some(total) = tick.total_bytes
                            {
                                disk_checked_total = true;
                                if let Err(error) =
                                    preflight_disk(output_dir, Some(total), multi_stream)
                                {
                                    kill_and_reap(&mut child, &mut tree).await;
                                    let _ = stderr_task.await;
                                    return Err(error);
                                }
                            }
                            tick.progress = unified.map(&tick);
                            on_progress(tick);
                        } else if let Some(path) = line.strip_prefix("MH_FILE|") {
                            output_path = Some(PathBuf::from(path.trim()));
                        } else if (line.contains("[Merger]")
                            || line.contains("[ExtractAudio]"))
                            && !merging_notified
                        {
                            merging_notified = true;
                            let merge_progress = unified.merging();
                            on_merging(merge_progress).await;
                        }
                    }
                    Err(error) => {
                        kill_and_reap(&mut child, &mut tree).await;
                        let _ = stderr_task.await;
                        return Err(DownloadError::Io(error));
                    }
                }
            }
        }
    }

    let status = child.wait().await?;
    tree.disarm();
    let stderr = stderr_task.await.unwrap_or_default();
    if status.success() {
        Ok(RunOutcome::Completed { output_path })
    } else {
        Err(DownloadError::ProcessFailed(extract_error(&stderr)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_exact_progress() {
        let tick =
            parse_progress_line("MH_PROG|524288|1048576|1048576|262144|2").expect("valid line");
        assert_eq!(tick.downloaded_bytes, 524_288);
        assert_eq!(tick.total_bytes, Some(1_048_576));
        assert!((tick.progress - 0.5).abs() < f32::EPSILON);
        assert_eq!(tick.speed_bps, 262_144);
        assert_eq!(tick.eta_secs, Some(2));
    }

    #[test]
    fn tolerates_missing_and_float_fields() {
        let tick =
            parse_progress_line("MH_PROG|1000.9|NA|4000.5|500.7|none").expect("estimate fallback");
        assert_eq!(tick.downloaded_bytes, 1000);
        assert_eq!(tick.total_bytes, Some(4000));
        assert!((tick.progress - 0.25).abs() < 0.001);
        assert_eq!(tick.speed_bps, 500);
        assert_eq!(tick.eta_secs, None);

        let tick = parse_progress_line("MH_PROG||none|||").expect("empty fields");
        assert_eq!(tick.downloaded_bytes, 0);
        assert_eq!(tick.total_bytes, None);
        assert_eq!(tick.progress, 0.0);

        assert!(parse_progress_line("[download] 50%").is_none());
        assert!(parse_progress_line("MH_PROG|1|2").is_none());
    }

    #[test]
    fn clamps_progress_and_cleans_errors() {
        let tick = parse_progress_line("MH_PROG|2000|1000|1000|10|0").expect("over-complete");
        assert_eq!(tick.progress, 1.0);
        let stderr = "ERROR: Unable to download https://example.com/v?sig=secret&x=1 failed";
        assert_eq!(
            extract_error(stderr),
            "Unable to download https://example.com/v failed"
        );
    }

    #[test]
    fn unified_progress_switches_streams_by_filename_not_byte_drop() {
        let mut up = UnifiedProgress::new(&QualityPreset::Video1080p);
        let t1 = parse_progress_line(
            "MH_PROG|500|1000|1000|100|5|137+140|/tmp/vid.f137.mp4",
        )
        .expect("stream 0 tick 1");
        assert_eq!(t1.stream_key.as_deref(), Some("/tmp/vid.f137.mp4"));
        assert!((up.map(&t1) - 0.425).abs() < 0.001);

        // Retry resets downloaded_bytes on the SAME filename: must NOT jump to stream 1 (0.85+).
        let retry = parse_progress_line(
            "MH_PROG|50|1000|1000|100|9|137+140|/tmp/vid.f137.mp4",
        )
        .expect("retry tick");
        assert!((up.map(&retry) - 0.425).abs() < 0.001);

        // Switching to audio filename transitions cleanly to stream 1 (0.85..=0.95).
        let audio = parse_progress_line(
            "MH_PROG|500|1000|1000|100|1|137+140|/tmp/vid.f140.m4a",
        )
        .expect("audio tick");
        assert!((up.map(&audio) - 0.90).abs() < 0.001);

        // Merging advances to 0.95.
        assert!((up.merging() - 0.95).abs() < 0.001);
    }

    #[test]
    fn disk_space_preflight_uses_2_1x_for_multi_stream_and_1_25x_for_audio() {
        let one_gib = 1024 * 1024 * 1024;
        // 1.5 GiB is enough for 1 GiB audio-only (1.25 GiB needed) but not multi-stream (2.1 GiB).
        let available = 1536 * 1024 * 1024;
        assert!(check_disk_space(available, Some(one_gib), false).is_ok());
        assert!(matches!(
            check_disk_space(available, Some(one_gib), true),
            Err(DownloadError::InsufficientDiskSpace { .. })
        ));
        // 100 MiB floor still enforced for tiny or unknown totals.
        assert!(matches!(
            check_disk_space(50 * 1024 * 1024, None, false),
            Err(DownloadError::InsufficientDiskSpace { .. })
        ));
    }

    #[test]
    fn parse_progress_line_preserves_pipes_in_filename() {
        let tick = parse_progress_line(
            "MH_PROG|500|1000|1000|100|5|137+140|/tmp/dir|with|pipes/video.f137.mp4",
        )
        .expect("line with pipe in path parses");
        assert_eq!(
            tick.stream_key.as_deref(),
            Some("/tmp/dir|with|pipes/video.f137.mp4")
        );
    }

    #[tokio::test]
    async fn run_ytdlp_download_rejects_non_http_schemes() {
        let err = run_ytdlp_download(
            Path::new("/nonexistent/yt-dlp"),
            None,
            None,
            "file:///etc/passwd",
            &QualityPreset::Video720p,
            &std::env::temp_dir(),
            4,
            CancellationToken::new(),
            |_| {},
            |_| async {},
        )
        .await
        .expect_err("non-http scheme must fail");
        assert!(matches!(err, DownloadError::InvalidUrl(_)));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn run_ytdlp_download_tolerates_non_utf8_stdout_lines() {
        use std::os::unix::fs::PermissionsExt;

        let dir =
            std::env::temp_dir().join(format!("mh-downloader-utf8-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let script = dir.join("non-utf8-yt-dlp.sh");
        std::fs::write(
            &script,
            concat!(
                "#!/bin/sh\n",
                r"printf 'MH_PROG|500|1000|1000|100|5|137|/tmp/\377\376bad.f137.mp4\n'",
                "\n",
                r"printf '[download] raw non-utf8: \200\201\377\n'",
                "\n",
                r"printf 'MH_FILE|/tmp/ok.mp4\n'",
                "\n",
            ),
        )
        .expect("write script");
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))
            .expect("chmod script");

        let mut ticks = 0usize;
        let outcome = run_ytdlp_download(
            &script,
            None,
            None,
            "https://example.com/utf8",
            &QualityPreset::Video720p,
            &dir,
            4,
            CancellationToken::new(),
            |_| {
                ticks += 1;
            },
            |_| async {},
        )
        .await
        .expect("non-utf8 stdout must not fail download");

        assert_eq!(ticks, 1);
        match outcome {
            RunOutcome::Completed { output_path } => {
                assert_eq!(output_path, Some(PathBuf::from("/tmp/ok.mp4")));
            }
            RunOutcome::Cancelled => panic!("unexpected cancellation"),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn build_option_args_wires_all_advanced_options_and_audio_formats() {
        let opts = DownloadOptions {
            cookies_file: Some(PathBuf::from("/tmp/cookies.txt")),
            cookies_from_browser: Some("chrome".into()),
            clip_section: Some("01:15-02:30".into()),
            embed_subs: true,
            sub_langs: Some("en,ar".into()),
            embed_metadata: true,
            embed_thumbnail: true,
            embed_chapters: true,
            sponsorblock: Some(SponsorBlockMode::Remove),
            limit_rate: Some("5M".into()),
            proxy: Some("socks5://127.0.0.1:1080".into()),
            audio_lang: Some("ar".into()),
            archive_file: Some(PathBuf::from("/tmp/archive.txt")),
        };
        let args = build_option_args(&QualityPreset::Video1080p, &opts);
        assert!(args.windows(2).any(|w| w[0] == "-f" && w[1].contains("[language^=ar]")));
        // cookies_file takes precedence over cookies_from_browser
        assert!(args.windows(2).any(|w| w == ["--cookies", "/tmp/cookies.txt"]));
        assert!(!args.iter().any(|a| a == "--cookies-from-browser"));
        assert!(args.windows(2).any(|w| w == ["--download-sections", "*01:15-02:30"]));
        assert!(args.iter().any(|a| a == "--force-keyframes-at-cuts"));
        assert!(args.iter().any(|a| a == "--embed-subs"));
        assert!(args.windows(2).any(|w| w == ["--sub-langs", "en,ar"]));
        assert!(args.iter().any(|a| a == "--embed-metadata"));
        assert!(args.iter().any(|a| a == "--embed-thumbnail"));
        assert!(args.iter().any(|a| a == "--embed-chapters"));
        assert!(args.windows(2).any(|w| w == ["--sponsorblock-remove", "all"]));
        assert!(args.windows(2).any(|w| w == ["--limit-rate", "5M"]));
        assert!(args.windows(2).any(|w| w == ["--proxy", "socks5://127.0.0.1:1080"]));
        assert!(args.windows(2).any(|w| w == ["--download-archive", "/tmp/archive.txt"]));

        // Browser cookies + SponsorBlock Mark + Opus/FLAC/WAV audio presets
        let browser_opts = DownloadOptions {
            cookies_from_browser: Some("firefox".into()),
            sponsorblock: Some(SponsorBlockMode::Mark),
            ..DownloadOptions::default()
        };
        for (preset, fmt) in [
            (QualityPreset::AudioOpus, "opus"),
            (QualityPreset::AudioFlac, "flac"),
            (QualityPreset::AudioWav, "wav"),
        ] {
            let a = build_option_args(&preset, &browser_opts);
            assert!(a.windows(2).any(|w| w == ["--audio-format", fmt]));
            assert!(a.windows(2).any(|w| w == ["--cookies-from-browser", "firefox"]));
            assert!(a.windows(2).any(|w| w == ["--sponsorblock-mark", "all"]));
        }
    }

    #[test]
    fn clean_error_message_redacts_cookie_and_auth_headers() {
        let raw = "ERROR: HTTP 403 Cookie: SESSION=supersecret Authorization: Bearer tok123 https://x.com/v?sig=1";
        let cleaned = extract_error(raw);
        assert!(!cleaned.contains("supersecret"));
        assert!(!cleaned.contains("tok123"));
        assert!(!cleaned.contains("sig=1"));
    }
}
