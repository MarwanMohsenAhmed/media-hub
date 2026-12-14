//! Background FFmpeg + Rodio playback engine with Windows console hiding and A/V sync.

use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use rodio::{OutputStream, OutputStreamHandle, Sink, Source};

use crate::{
    AUDIO_CHANNELS, AUDIO_SAMPLE_RATE, DecodedFrame, MediaSource, PlayerCommand, PlayerEvent,
    VIDEO_FPS, build_audio_ffmpeg_args, build_video_ffmpeg_args, clamp_seek_secs,
    compute_master_clock_secs, parse_ffmpeg_output_dimensions, position_event_interval,
};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Thread-safe handle to the background playback engine.
pub struct PlayerEngine {
    cmd_tx: async_channel::Sender<PlayerCommand>,
    event_rx: async_channel::Receiver<PlayerEvent>,
    frame_rx: async_channel::Receiver<DecodedFrame>,
}

impl Default for PlayerEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl PlayerEngine {
    pub fn new() -> Self {
        let (cmd_tx, cmd_rx) = async_channel::bounded::<PlayerCommand>(64);
        let (event_tx, event_rx) = async_channel::bounded::<PlayerEvent>(128);
        let (frame_tx, frame_rx) = async_channel::bounded::<DecodedFrame>(1);

        let frame_rx_thread = frame_rx.clone();
        thread::Builder::new()
            .name("mediahub-player".to_string())
            .spawn(move || run_player_thread(cmd_rx, event_tx, frame_tx, frame_rx_thread))
            .expect("failed spawning mediahub-player thread");

        Self {
            cmd_tx,
            event_rx,
            frame_rx,
        }
    }

    pub fn send(&self, cmd: PlayerCommand) {
        let _ = self.cmd_tx.try_send(cmd);
    }

    pub fn events(&self) -> async_channel::Receiver<PlayerEvent> {
        self.event_rx.clone()
    }

    pub fn frames(&self) -> async_channel::Receiver<DecodedFrame> {
        self.frame_rx.clone()
    }
}

impl Drop for PlayerEngine {
    fn drop(&mut self) {
        let _ = self.cmd_tx.try_send(PlayerCommand::Stop);
    }
}

/// Custom `rodio::Source` streaming 48kHz stereo f32le PCM from FFmpeg `pipe:1`
/// and counting consumed audio frames for master clock synchronization.
struct PcmStreamSource {
    rx: std::sync::mpsc::Receiver<Vec<f32>>,
    cur: Vec<f32>,
    idx: usize,
    frames_played: Arc<AtomicU64>,
    paused: Arc<AtomicBool>,
    stopped: Arc<AtomicBool>,
    sample_acc: u16,
}

impl Iterator for PcmStreamSource {
    type Item = f32;

    fn next(&mut self) -> Option<Self::Item> {
        if self.stopped.load(Ordering::Relaxed) {
            return None;
        }
        while self.idx >= self.cur.len() {
            if self.stopped.load(Ordering::Relaxed) {
                return None;
            }
            match self.rx.recv_timeout(Duration::from_millis(50)) {
                Ok(buf) if !buf.is_empty() => {
                    self.cur = buf;
                    self.idx = 0;
                }
                Ok(_) => continue,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    if self.stopped.load(Ordering::Relaxed) {
                        return None;
                    }
                    // Yield silence briefly if FFmpeg is still buffering rather than ending Sink early.
                    if !self.paused.load(Ordering::Relaxed) {
                        return Some(0.0);
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return None,
            }
        }

        let sample = self.cur[self.idx];
        self.idx += 1;
        self.sample_acc += 1;
        if self.sample_acc >= AUDIO_CHANNELS {
            self.sample_acc = 0;
            self.frames_played.fetch_add(1, Ordering::Relaxed);
        }
        Some(sample)
    }
}

impl Source for PcmStreamSource {
    fn current_frame_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> u16 {
        AUDIO_CHANNELS
    }

    fn sample_rate(&self) -> u32 {
        AUDIO_SAMPLE_RATE
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

struct ActiveSession {
    stop_flag: Arc<AtomicBool>,
    paused_flag: Arc<AtomicBool>,
    frames_played: Arc<AtomicU64>,
    audio_ended: Arc<AtomicBool>,
    video_ended: Arc<AtomicBool>,
    audio_child: Arc<Mutex<Option<Child>>>,
    video_child: Arc<Mutex<Option<Child>>>,
    sink: Option<Sink>,
    _audio_thread: Option<JoinHandle<()>>,
    _video_thread: Option<JoinHandle<()>>,
}

impl ActiveSession {
    fn teardown(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        self.paused_flag.store(false, Ordering::Relaxed);
        if let Some(sink) = self.sink.take() {
            sink.stop();
        }
        kill_child(&self.audio_child);
        kill_child(&self.video_child);
    }
}

impl Drop for ActiveSession {
    fn drop(&mut self) {
        self.teardown();
    }
}

fn kill_child(slot: &Arc<Mutex<Option<Child>>>) {
    if let Ok(mut guard) = slot.lock() {
        if let Some(mut child) = guard.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn spawn_hidden_ffmpeg(ffmpeg_bin: &PathBuf, args: &[String]) -> std::io::Result<Child> {
    let mut cmd = Command::new(ffmpeg_bin);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.spawn()
}

fn resolve_ffmpeg_sync() -> Option<PathBuf> {
    if let Ok(rt) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        if let Ok(path) = rt.block_on(core_downloader::muxer::resolve_ffmpeg_binary()) {
            return Some(path);
        }
    }
    None
}

fn run_player_thread(
    cmd_rx: async_channel::Receiver<PlayerCommand>,
    event_tx: async_channel::Sender<PlayerEvent>,
    frame_tx: async_channel::Sender<DecodedFrame>,
    frame_rx: async_channel::Receiver<DecodedFrame>,
) {
    let mut audio_out: Option<(OutputStream, OutputStreamHandle)> = OutputStream::try_default().ok();
    let mut ffmpeg_bin: Option<PathBuf> = resolve_ffmpeg_sync();

    let mut current_source: Option<MediaSource> = None;
    let mut start_offset_secs: f64 = 0.0;
    let mut is_paused: bool = false;
    let mut volume: f32 = 1.0;
    let mut is_muted: bool = false;
    let mut speed: f32 = 1.0;
    let mut wall_started: Instant = Instant::now();
    let mut wall_accum_secs: f64 = 0.0;
    let mut session: Option<ActiveSession> = None;
    let mut last_pos_emit = Instant::now();

    loop {
        while let Ok(cmd) = cmd_rx.try_recv() {
            match cmd {
                PlayerCommand::Load(source, start_secs) => {
                    if let Some(mut prev) = session.take() {
                        prev.teardown();
                    }
                    if ffmpeg_bin.is_none() {
                        ffmpeg_bin = resolve_ffmpeg_sync();
                    }
                    let Some(ref bin) = ffmpeg_bin else {
                        let _ = event_tx.try_send(PlayerEvent::Error(
                            "FFmpeg binary not found. Install FFmpeg in Settings -> Libraries."
                                .to_string(),
                        ));
                        continue;
                    };

                    let clamped_start = clamp_seek_secs(start_secs, source.duration_secs());
                    current_source = Some(source.clone());
                    start_offset_secs = clamped_start;
                    is_paused = false;
                    wall_accum_secs = 0.0;
                    wall_started = Instant::now();
                    let _ = event_tx.try_send(PlayerEvent::Buffering);

                    if audio_out.is_none() {
                        audio_out = OutputStream::try_default().ok();
                    }

                    session = Some(start_session(
                        bin,
                        &source,
                        clamped_start,
                        volume,
                        is_muted,
                        speed,
                        audio_out.as_ref().map(|(_, h)| h),
                        &frame_tx,
                        &frame_rx,
                    ));
                    let _ = event_tx.try_send(PlayerEvent::Playing);
                }
                PlayerCommand::Play => {
                    if is_paused {
                        is_paused = false;
                        wall_started = Instant::now();
                        if let Some(ref s) = session {
                            s.paused_flag.store(false, Ordering::Relaxed);
                            if let Some(ref sink) = s.sink {
                                sink.play();
                            }
                        }
                        let _ = event_tx.try_send(PlayerEvent::Playing);
                    }
                }
                PlayerCommand::Pause => {
                    if !is_paused && session.is_some() {
                        is_paused = true;
                        wall_accum_secs += wall_started.elapsed().as_secs_f64() * (speed as f64);
                        if let Some(ref s) = session {
                            s.paused_flag.store(true, Ordering::Relaxed);
                            if let Some(ref sink) = s.sink {
                                sink.pause();
                            }
                        }
                        let _ = event_tx.try_send(PlayerEvent::Paused);
                    }
                }
                PlayerCommand::TogglePlayPause => {
                    if is_paused {
                        is_paused = false;
                        wall_started = Instant::now();
                        if let Some(ref s) = session {
                            s.paused_flag.store(false, Ordering::Relaxed);
                            if let Some(ref sink) = s.sink {
                                sink.play();
                            }
                        }
                        let _ = event_tx.try_send(PlayerEvent::Playing);
                    } else if session.is_some() {
                        is_paused = true;
                        wall_accum_secs += wall_started.elapsed().as_secs_f64() * (speed as f64);
                        if let Some(ref s) = session {
                            s.paused_flag.store(true, Ordering::Relaxed);
                            if let Some(ref sink) = s.sink {
                                sink.pause();
                            }
                        }
                        let _ = event_tx.try_send(PlayerEvent::Paused);
                    }
                }
                PlayerCommand::Seek(target_secs) => {
                    if let (Some(src), Some(bin)) = (current_source.clone(), ffmpeg_bin.as_ref()) {
                        if let Some(mut prev) = session.take() {
                            prev.teardown();
                        }
                        let clamped = clamp_seek_secs(target_secs, src.duration_secs());
                        start_offset_secs = clamped;
                        wall_accum_secs = 0.0;
                        wall_started = Instant::now();
                        let _ = event_tx.try_send(PlayerEvent::Buffering);

                        let next = start_session(
                            bin,
                            &src,
                            clamped,
                            volume,
                            is_muted,
                            speed,
                            audio_out.as_ref().map(|(_, h)| h),
                            &frame_tx,
                            &frame_rx,
                        );
                        if is_paused {
                            next.paused_flag.store(true, Ordering::Relaxed);
                            if let Some(ref sink) = next.sink {
                                sink.pause();
                            }
                            let _ = event_tx.try_send(PlayerEvent::Paused);
                        } else {
                            let _ = event_tx.try_send(PlayerEvent::Playing);
                        }
                        session = Some(next);
                    }
                }
                PlayerCommand::SetVolume(v) => {
                    volume = v.clamp(0.0, 1.0);
                    if let Some(ref s) = session {
                        if let Some(ref sink) = s.sink {
                            sink.set_volume(if is_muted { 0.0 } else { volume });
                        }
                    }
                }
                PlayerCommand::ToggleMute => {
                    is_muted = !is_muted;
                    if let Some(ref s) = session {
                        if let Some(ref sink) = s.sink {
                            sink.set_volume(if is_muted { 0.0 } else { volume });
                        }
                    }
                }
                PlayerCommand::SetSpeed(sp) => {
                    let prev_pos = current_position(
                        session.as_ref(),
                        start_offset_secs,
                        is_paused,
                        wall_started,
                        wall_accum_secs,
                        speed,
                    );
                    speed = sp.clamp(0.5, 2.0);
                    start_offset_secs = prev_pos;
                    wall_accum_secs = 0.0;
                    wall_started = Instant::now();
                    if let Some(ref s) = session {
                        s.frames_played.store(0, Ordering::Relaxed);
                        if let Some(ref sink) = s.sink {
                            sink.set_speed(speed);
                        }
                    }
                }
                PlayerCommand::Stop => {
                    if let Some(mut prev) = session.take() {
                        prev.teardown();
                    }
                    current_source = None;
                    is_paused = false;
                    start_offset_secs = 0.0;
                    wall_accum_secs = 0.0;
                }
            }
        }

        if let Some(ref s) = session {
            let ended = s.audio_ended.load(Ordering::Relaxed)
                && s.video_ended.load(Ordering::Relaxed);
            if ended {
                if let Some(mut prev) = session.take() {
                    prev.teardown();
                }
                let _ = event_tx.try_send(PlayerEvent::Ended);
            } else if !is_paused && last_pos_emit.elapsed() >= position_event_interval() {
                last_pos_emit = Instant::now();
                let pos = current_position(
                    Some(s),
                    start_offset_secs,
                    is_paused,
                    wall_started,
                    wall_accum_secs,
                    speed,
                );
                let dur = current_source.as_ref().and_then(MediaSource::duration_secs);
                let _ = event_tx.try_send(PlayerEvent::Position {
                    current_secs: pos,
                    duration_secs: dur,
                });
            }
        }

        thread::sleep(Duration::from_millis(15));
    }
}

fn current_position(
    session: Option<&ActiveSession>,
    start_offset_secs: f64,
    is_paused: bool,
    wall_started: Instant,
    wall_accum_secs: f64,
    speed: f32,
) -> f64 {
    if let Some(s) = session {
        if s.sink.is_some() {
            let played_frames = s.frames_played.load(Ordering::Relaxed);
            let audio_secs = played_frames as f64 / (AUDIO_SAMPLE_RATE as f64);
            return compute_master_clock_secs(start_offset_secs, audio_secs, speed);
        }
    }
    let elapsed = if is_paused {
        wall_accum_secs
    } else {
        wall_accum_secs + wall_started.elapsed().as_secs_f64() * (speed as f64)
    };
    (start_offset_secs + elapsed).max(0.0)
}

#[allow(clippy::too_many_arguments)]
fn start_session(
    ffmpeg_bin: &PathBuf,
    source: &MediaSource,
    start_secs: f64,
    volume: f32,
    is_muted: bool,
    speed: f32,
    audio_handle: Option<&OutputStreamHandle>,
    frame_tx: &async_channel::Sender<DecodedFrame>,
    frame_rx: &async_channel::Receiver<DecodedFrame>,
) -> ActiveSession {
    let stop_flag = Arc::new(AtomicBool::new(false));
    let paused_flag = Arc::new(AtomicBool::new(false));
    let frames_played = Arc::new(AtomicU64::new(0));
    let audio_ended = Arc::new(AtomicBool::new(false));
    let video_ended = Arc::new(AtomicBool::new(source.is_audio_only()));
    let audio_child = Arc::new(Mutex::new(None));
    let video_child = Arc::new(Mutex::new(None));

    let (audio_url, video_url_opt, headers) = match source {
        MediaSource::YouTubeAdaptive {
            video_url,
            audio_url,
            headers,
            ..
        } => (audio_url.clone(), Some(video_url.clone()), headers.clone()),
        MediaSource::SingleStream {
            url,
            headers,
            is_audio_only,
            ..
        } => (
            url.clone(),
            if *is_audio_only {
                None
            } else {
                Some(url.clone())
            },
            headers.clone(),
        ),
    };

    // 1. Audio decoding thread -> bounded PCM queue -> Rodio Sink
    let mut sink_opt: Option<Sink> = None;
    let audio_thread = if let Some(handle) = audio_handle {
        if let Ok(sink) = Sink::try_new(handle) {
            sink.set_volume(if is_muted { 0.0 } else { volume });
            sink.set_speed(speed);
            let (pcm_tx, pcm_rx) = std::sync::mpsc::sync_channel::<Vec<f32>>(24);
            let src = PcmStreamSource {
                rx: pcm_rx,
                cur: Vec::new(),
                idx: 0,
                frames_played: Arc::clone(&frames_played),
                paused: Arc::clone(&paused_flag),
                stopped: Arc::clone(&stop_flag),
                sample_acc: 0,
            };
            sink.append(src);
            sink_opt = Some(sink);

            let bin = ffmpeg_bin.clone();
            let args = build_audio_ffmpeg_args(&audio_url, &headers, start_secs);
            let stop_a = Arc::clone(&stop_flag);
            let ended_a = Arc::clone(&audio_ended);
            let child_slot_a = Arc::clone(&audio_child);
            Some(thread::spawn(move || {
                if let Ok(mut child) = spawn_hidden_ffmpeg(&bin, &args) {
                    let stdout_opt = child.stdout.take();
                    if let Ok(mut guard) = child_slot_a.lock() {
                        *guard = Some(child);
                    }
                    if let Some(mut stdout) = stdout_opt {
                        let mut buf = vec![0u8; 4096 * 4];
                        while !stop_a.load(Ordering::Relaxed) {
                            match stdout.read(&mut buf) {
                                Ok(0) | Err(_) => break,
                                Ok(n) => {
                                    let samples_count = n / 4;
                                    if samples_count == 0 {
                                        continue;
                                    }
                                    let mut floats = Vec::with_capacity(samples_count);
                                    for chunk in buf[..samples_count * 4].chunks_exact(4) {
                                        floats.push(f32::from_le_bytes([
                                            chunk[0], chunk[1], chunk[2], chunk[3],
                                        ]));
                                    }
                                    if pcm_tx.send(floats).is_err() {
                                        break;
                                    }
                                }
                            }
                        }
                    }
                }
                ended_a.store(true, Ordering::Relaxed);
                kill_child(&child_slot_a);
            }))
        } else {
            audio_ended.store(true, Ordering::Relaxed);
            None
        }
    } else {
        audio_ended.store(true, Ordering::Relaxed);
        None
    };

    // 2. Video decoding thread -> master-clock paced RGBA frames -> bounded(1) channel
    let video_thread = if let Some(v_url) = video_url_opt {
        let bin = ffmpeg_bin.clone();
        let args = build_video_ffmpeg_args(&v_url, &headers, start_secs, source.max_width());
        let stop_v = Arc::clone(&stop_flag);
        let paused_v = Arc::clone(&paused_flag);
        let ended_v = Arc::clone(&video_ended);
        let child_slot_v = Arc::clone(&video_child);
        let frames_v = Arc::clone(&frames_played);
        let frame_tx_v = frame_tx.clone();
        let frame_rx_v = frame_rx.clone();
        let has_audio = sink_opt.is_some();

        Some(thread::spawn(move || {
            if let Ok(mut child) = spawn_hidden_ffmpeg(&bin, &args) {
                let stdout_opt = child.stdout.take();
                let stderr_opt = child.stderr.take();
                if let Ok(mut guard) = child_slot_v.lock() {
                    *guard = Some(child);
                }

                let dims = Arc::new(Mutex::new(None::<(u32, u32)>));
                let dims_reader = Arc::clone(&dims);
                let stop_err = Arc::clone(&stop_v);
                if let Some(stderr) = stderr_opt {
                    thread::spawn(move || {
                        let reader = BufReader::new(stderr);
                        for line in reader.lines().map_while(Result::ok) {
                            if stop_err.load(Ordering::Relaxed) {
                                break;
                            }
                            if let Some((w, h)) = parse_ffmpeg_output_dimensions(&line) {
                                if let Ok(mut g) = dims_reader.lock() {
                                    *g = Some((w, h));
                                }
                            }
                        }
                    });
                }

                // Wait briefly for FFmpeg to report output dimensions on stderr.
                let mut resolved_dims = None;
                for _ in 0..200 {
                    if stop_v.load(Ordering::Relaxed) {
                        break;
                    }
                    if let Ok(g) = dims.lock() {
                        if let Some(d) = *g {
                            resolved_dims = Some(d);
                            break;
                        }
                    }
                    thread::sleep(Duration::from_millis(25));
                }

                if let (Some((w, h)), Some(mut stdout)) = (resolved_dims, stdout_opt) {
                    let frame_byte_len = (w as usize) * (h as usize) * 4;
                    let mut frame_idx: u64 = 0;
                    let wall_v_start = Instant::now();

                    while !stop_v.load(Ordering::Relaxed) {
                        while paused_v.load(Ordering::Relaxed) && !stop_v.load(Ordering::Relaxed) {
                            thread::sleep(Duration::from_millis(25));
                        }
                        if stop_v.load(Ordering::Relaxed) {
                            break;
                        }

                        let mut rgba = vec![0u8; frame_byte_len];
                        if stdout.read_exact(&mut rgba).is_err() {
                            break;
                        }

                        let frame_rel_secs = frame_idx as f64 / VIDEO_FPS as f64;
                        frame_idx += 1;

                        let master_rel_secs = if has_audio {
                            frames_v.load(Ordering::Relaxed) as f64 / AUDIO_SAMPLE_RATE as f64
                        } else {
                            wall_v_start.elapsed().as_secs_f64()
                        };

                        let delta = frame_rel_secs - master_rel_secs;
                        if delta < -0.100 {
                            // Drop stale frame if >100ms behind master clock.
                            continue;
                        }
                        if delta > 0.005 {
                            thread::sleep(Duration::from_secs_f64(delta.min(0.050)));
                        }

                        // Evict unread stale frame so UI always gets the freshest frame.
                        while frame_rx_v.try_recv().is_ok() {}
                        let _ = frame_tx_v.try_send(DecodedFrame {
                            width: w,
                            height: h,
                            rgba,
                            pts_secs: start_secs + frame_rel_secs,
                        });
                    }
                }
            }
            ended_v.store(true, Ordering::Relaxed);
            kill_child(&child_slot_v);
        }))
    } else {
        None
    };

    ActiveSession {
        stop_flag,
        paused_flag,
        frames_played,
        audio_ended,
        video_ended,
        audio_child,
        video_child,
        sink: sink_opt,
        _audio_thread: audio_thread,
        _video_thread: video_thread,
    }
}
