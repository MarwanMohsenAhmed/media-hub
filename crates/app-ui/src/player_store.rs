//! Central GPUI `PlayerStore` entity managing FFmpeg+Rodio playback state,
//! `RenderImage` GPU texture lifecycle (explicit `drop_image`), 403 recovery, and Watch History.

use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use core_player::{MediaSource, PlaybackState, PlayerCommand, PlayerEngine, PlayerEvent};
use core_storage::StorageService;
use core_types::{
    DetectedMedia, DetectedMediaType, DownloadTask, HistoryEntry, MediaPlatform, StreamFormat,
    VideoDetails, VideoItem,
};
use gpui::{App, Context, Entity, Global, RenderImage};
use image::{Frame as ImageFrame, RgbaImage};
use smallvec::smallvec;

use crate::bridge::TokioBridge;
use crate::state::{StorageGlobal, YouTubeGlobal};

#[derive(Clone)]
pub struct PlayerGlobal(pub Arc<PlayerEngine>);

impl Global for PlayerGlobal {}

impl PlayerGlobal {
    pub fn init(engine: Arc<PlayerEngine>, cx: &mut App) {
        cx.set_global(Self(engine));
    }

    pub fn global(cx: &App) -> Arc<PlayerEngine> {
        cx.global::<Self>().0.clone()
    }
}

pub type PlayerStoreEntity = Entity<PlayerStore>;

pub struct PlayerStore {
    pub active_video: Option<VideoItem>,
    pub formats: Vec<StreamFormat>,
    pub active_format_id: String,
    pub active_quality: String,
    pub is_audio_only: bool,
    pub is_local_file: bool,
    pub local_path: Option<String>,
    pub playback_state: PlaybackState,
    pub current_secs: f64,
    pub duration_secs: Option<f64>,
    pub volume: f32,
    pub is_muted: bool,
    pub speed: f32,
    pub is_theater_mode: bool,
    pub is_pip_open: bool,
    pub quality_menu_open: bool,
    pub status_message: Option<String>,
    pub current_frame: Option<Arc<RenderImage>>,
    recovered_403_once: bool,
    last_history_flush: Instant,
}

impl PlayerStore {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut store = Self {
            active_video: None,
            formats: Vec::new(),
            active_format_id: String::new(),
            active_quality: String::new(),
            is_audio_only: false,
            is_local_file: false,
            local_path: None,
            playback_state: PlaybackState::Idle,
            current_secs: 0.0,
            duration_secs: None,
            volume: 1.0,
            is_muted: false,
            speed: 1.0,
            is_theater_mode: false,
            is_pip_open: false,
            quality_menu_open: false,
            status_message: None,
            current_frame: None,
            recovered_403_once: false,
            last_history_flush: Instant::now(),
        };
        store.start_loops(cx);
        store
    }

    fn start_loops(&mut self, cx: &mut Context<Self>) {
        let engine = PlayerGlobal::global(cx);
        let event_rx = engine.events();
        let frame_rx = engine.frames();

        // 1. Telemetry & state event consumer
        cx.spawn(async move |weak, cx| {
            while let Ok(ev) = event_rx.recv().await {
                let res = weak.update(cx, |store, cx| {
                    store.handle_player_event(ev, cx);
                });
                if res.is_err() {
                    break;
                }
            }
        })
        .detach();

        // 2. Latest-frame GPU texture swapper with explicit `cx.drop_image` VRAM cleanup
        cx.spawn(async move |weak, cx| {
            while let Ok(mut frame) = frame_rx.recv().await {
                // Convert RGBA -> BGRA in-place for `gpui::RenderImage`
                for pixel in frame.rgba.chunks_exact_mut(4) {
                    pixel.swap(0, 2);
                }
                let Some(rgba_img) = RgbaImage::from_raw(frame.width, frame.height, frame.rgba)
                else {
                    continue;
                };
                let next_img = Arc::new(RenderImage::new(smallvec![ImageFrame::new(rgba_img)]));

                let res = weak.update(cx, |store, cx| {
                    if let Some(old) = store.current_frame.replace(next_img) {
                        cx.drop_image(old, None);
                    }
                    cx.notify();
                });
                if res.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn handle_player_event(&mut self, ev: PlayerEvent, cx: &mut Context<Self>) {
        match ev {
            PlayerEvent::Buffering => {
                self.playback_state = PlaybackState::Buffering;
                cx.notify();
            }
            PlayerEvent::Playing => {
                self.playback_state = PlaybackState::Playing;
                self.status_message = None;
                cx.notify();
            }
            PlayerEvent::Paused => {
                self.playback_state = PlaybackState::Paused;
                self.flush_watch_history(cx);
                cx.notify();
            }
            PlayerEvent::Position {
                current_secs,
                duration_secs,
            } => {
                self.current_secs = current_secs;
                if duration_secs.is_some() {
                    self.duration_secs = duration_secs;
                }
                if self.last_history_flush.elapsed() >= Duration::from_secs(15) {
                    self.flush_watch_history(cx);
                }
                cx.notify();
            }
            PlayerEvent::Ended => {
                self.playback_state = PlaybackState::Ended;
                if let Some(dur) = self.duration_secs {
                    self.current_secs = dur;
                }
                self.flush_watch_history(cx);
                cx.notify();
            }
            PlayerEvent::Error(err) => {
                if !self.recovered_403_once
                    && !self.is_local_file
                    && (err.contains("403") || err.contains("410"))
                {
                    if let Some(video) = self.active_video.clone() {
                        self.recovered_403_once = true;
                        self.playback_state = PlaybackState::Buffering;
                        cx.notify();
                        let yt = YouTubeGlobal::global(cx);
                        let vid = video.id.clone();
                        let resume_at = self.current_secs;
                        let pref_q = self.active_quality.clone();
                        TokioBridge::spawn_for_entity(
                            cx,
                            async move { yt.extract_stream_formats_for_recovery(&vid).await },
                            move |store, res, cx| {
                                match res {
                                    Ok(formats) if !formats.is_empty() => {
                                        store.formats = formats;
                                        store.start_selected_youtube_format(
                                            &pref_q,
                                            resume_at,
                                            cx,
                                        );
                                    }
                                    Ok(_) => {
                                        store.playback_state = PlaybackState::Error(
                                            "403 recovery returned no streams".to_string(),
                                        );
                                        cx.notify();
                                    }
                                    Err(e) => {
                                        store.playback_state =
                                            PlaybackState::Error(format!("403 recovery failed: {e}"));
                                        cx.notify();
                                    }
                                }
                            },
                        );
                        return;
                    }
                }
                self.playback_state = PlaybackState::Error(err);
                cx.notify();
            }
        }
    }

    pub fn is_loaded(&self) -> bool {
        self.active_video.is_some() && !matches!(self.playback_state, PlaybackState::Idle)
    }

    pub fn play_youtube_details(
        &mut self,
        details: &VideoDetails,
        preferred_quality: &str,
        cx: &mut Context<Self>,
    ) {
        self.flush_watch_history(cx);
        self.clear_frame(cx);
        self.active_video = Some(details.item.clone());
        self.formats = details.formats.clone();
        self.is_local_file = false;
        self.local_path = None;
        self.recovered_403_once = false;
        self.current_secs = 0.0;
        self.duration_secs = if details.item.duration_secs > 0 {
            Some(details.item.duration_secs as f64)
        } else {
            None
        };
        self.start_selected_youtube_format(preferred_quality, 0.0, cx);
        self.flush_watch_history(cx);
    }

    fn start_selected_youtube_format(
        &mut self,
        preferred_quality: &str,
        start_secs: f64,
        cx: &mut Context<Self>,
    ) {
        let Some(fmt) = pick_best_playback_format(&self.formats, preferred_quality).cloned() else {
            self.playback_state = PlaybackState::Error("No playable stream formats available".into());
            cx.notify();
            return;
        };
        self.start_youtube_format(&fmt, start_secs, cx);
    }

    fn start_youtube_format(
        &mut self,
        fmt: &StreamFormat,
        start_secs: f64,
        cx: &mut Context<Self>,
    ) {
        self.active_format_id = fmt.format_id.clone();
        self.active_quality = fmt.label.clone();
        self.is_audio_only = fmt.is_audio_only;
        self.quality_menu_open = false;
        if self.status_message.is_none() {
            self.status_message = Some(format!("Preparing {} stream…", fmt.label));
        }

        let max_width = if fmt.label.contains("1080")
            || fmt.label.contains("1440")
            || fmt.label.contains("2160")
            || fmt.label.to_ascii_lowercase().contains("4k")
        {
            Some(1920)
        } else {
            Some(1280)
        };

        let source = match (&fmt.video_url, &fmt.audio_url) {
            (Some(v), Some(a)) if !fmt.is_audio_only => MediaSource::YouTubeAdaptive {
                video_url: v.clone(),
                audio_url: a.clone(),
                headers: fmt.headers.clone(),
                duration_secs: self.duration_secs,
                max_width,
            },
            (Some(v), None) => MediaSource::SingleStream {
                url: v.clone(),
                headers: fmt.headers.clone(),
                is_audio_only: false,
                duration_secs: self.duration_secs,
                max_width,
            },
            (_, Some(a)) => MediaSource::SingleStream {
                url: a.clone(),
                headers: fmt.headers.clone(),
                is_audio_only: true,
                duration_secs: self.duration_secs,
                max_width: None,
            },
            _ => {
                self.playback_state = PlaybackState::Error("Selected format has no stream URL".into());
                cx.notify();
                return;
            }
        };

        self.playback_state = PlaybackState::Buffering;
        PlayerGlobal::global(cx).send(PlayerCommand::Load(source, start_secs));
        cx.notify();
    }

    pub fn switch_quality(&mut self, format_id: &str, cx: &mut Context<Self>) {
        let Some(fmt) = self.formats.iter().find(|f| f.format_id == format_id).cloned() else {
            return;
        };
        let resume_at = self.current_secs;
        self.quality_menu_open = false;
        self.status_message = Some(format!("Switching to {}…", fmt.label));
        // Keep the last frame visible during quality switch to avoid jarring flashes.
        self.start_youtube_format(&fmt, resume_at, cx);
    }

    pub fn toggle_quality_menu(&mut self, cx: &mut Context<Self>) {
        self.quality_menu_open = !self.quality_menu_open;
        cx.notify();
    }

    pub fn close_quality_menu(&mut self, cx: &mut Context<Self>) {
        if self.quality_menu_open {
            self.quality_menu_open = false;
            cx.notify();
        }
    }

    pub fn play_local_file(&mut self, task: &DownloadTask, cx: &mut Context<Self>) {
        self.flush_watch_history(cx);
        self.clear_frame(cx);

        let video = VideoItem {
            id: task.id.to_string(),
            title: task.title.clone(),
            channel_name: "Local Library".to_string(),
            channel_id: String::new(),
            thumbnail_url: task.thumbnail_url.clone().unwrap_or_default(),
            duration_secs: 0,
            views_text: task.format_label.clone(),
            published_text: "On Disk".to_string(),
            source_url: task.source_url.clone(),
            platform: MediaPlatform::Generic,
        };

        self.active_video = Some(video);
        self.formats.clear();
        self.active_format_id.clear();
        self.active_quality = task.format_label.clone();
        self.is_audio_only = task.is_audio_only;
        self.is_local_file = true;
        self.local_path = Some(task.output_path.clone());
        self.recovered_403_once = false;
        self.current_secs = 0.0;
        self.duration_secs = None;
        self.playback_state = PlaybackState::Buffering;

        let source = MediaSource::SingleStream {
            url: task.output_path.clone(),
            headers: Vec::new(),
            is_audio_only: task.is_audio_only,
            duration_secs: None,
            max_width: Some(1920),
        };
        PlayerGlobal::global(cx).send(PlayerCommand::Load(source, 0.0));
        cx.notify();
    }

    pub fn play_detected_media(&mut self, media: &DetectedMedia, cx: &mut Context<Self>) {
        self.flush_watch_history(cx);
        self.clear_frame(cx);

        let is_audio_only = matches!(media.media_type, DetectedMediaType::Audio);
        let quality = media
            .quality_hint
            .clone()
            .unwrap_or_else(|| media.media_type.badge().to_string());

        let video = VideoItem {
            id: "direct-media".to_string(),
            title: media.title_hint.clone(),
            channel_name: "Browser Sniffer".to_string(),
            channel_id: String::new(),
            thumbnail_url: String::new(),
            duration_secs: 0,
            views_text: media.media_type.badge().to_string(),
            published_text: "Sniffed Stream".to_string(),
            source_url: media.url.clone(),
            platform: MediaPlatform::Generic,
        };

        self.active_video = Some(video);
        self.formats.clear();
        self.active_format_id.clear();
        self.active_quality = quality;
        self.is_audio_only = is_audio_only;
        self.is_local_file = false;
        self.local_path = None;
        self.recovered_403_once = false;
        self.current_secs = 0.0;
        self.duration_secs = None;
        self.status_message = Some("Preparing sniffed stream…".to_string());
        self.playback_state = PlaybackState::Buffering;

        let mut headers = media.headers.clone();
        if let Some(ref c) = media.cookies {
            if !c.trim().is_empty() {
                headers.push(("Cookie".to_string(), c.clone()));
            }
        }

        let source = MediaSource::SingleStream {
            url: media.url.clone(),
            headers,
            is_audio_only,
            duration_secs: None,
            max_width: Some(1280),
        };
        PlayerGlobal::global(cx).send(PlayerCommand::Load(source, 0.0));
        cx.notify();
    }

    pub fn toggle_play_pause(&mut self, cx: &mut Context<Self>) {
        if matches!(self.playback_state, PlaybackState::Ended) {
            if let Some(local) = self.local_path.clone() {
                let source = MediaSource::SingleStream {
                    url: local,
                    headers: Vec::new(),
                    is_audio_only: self.is_audio_only,
                    duration_secs: self.duration_secs,
                    max_width: Some(1920),
                };
                PlayerGlobal::global(cx).send(PlayerCommand::Load(source, 0.0));
                return;
            } else if !self.formats.is_empty() {
                let q = self.active_quality.clone();
                self.start_selected_youtube_format(&q, 0.0, cx);
                return;
            }
        }
        PlayerGlobal::global(cx).send(PlayerCommand::TogglePlayPause);
    }

    pub fn seek(&mut self, target_secs: f64, cx: &mut Context<Self>) {
        let clamped = core_player::clamp_seek_secs(target_secs, self.duration_secs);
        self.current_secs = clamped;
        PlayerGlobal::global(cx).send(PlayerCommand::Seek(clamped));
        cx.notify();
    }

    pub fn seek_relative(&mut self, delta_secs: f64, cx: &mut Context<Self>) {
        self.seek(self.current_secs + delta_secs, cx);
    }

    pub fn set_volume(&mut self, volume: f32, cx: &mut Context<Self>) {
        self.volume = volume.clamp(0.0, 1.0);
        if self.volume > 0.0 {
            self.is_muted = false;
        }
        PlayerGlobal::global(cx).send(PlayerCommand::SetVolume(self.volume));
        cx.notify();
    }

    pub fn toggle_mute(&mut self, cx: &mut Context<Self>) {
        self.is_muted = !self.is_muted;
        PlayerGlobal::global(cx).send(PlayerCommand::ToggleMute);
        cx.notify();
    }

    pub fn set_speed(&mut self, speed: f32, cx: &mut Context<Self>) {
        self.speed = speed.clamp(0.5, 2.0);
        PlayerGlobal::global(cx).send(PlayerCommand::SetSpeed(self.speed));
        cx.notify();
    }

    pub fn toggle_theater_mode(&mut self, cx: &mut Context<Self>) {
        self.is_theater_mode = !self.is_theater_mode;
        cx.notify();
    }

    pub fn set_pip_open(&mut self, open: bool, cx: &mut Context<Self>) {
        self.is_pip_open = open;
        cx.notify();
    }

    pub fn stop(&mut self, cx: &mut Context<Self>) {
        self.flush_watch_history(cx);
        PlayerGlobal::global(cx).send(PlayerCommand::Stop);
        self.clear_frame(cx);
        self.active_video = None;
        self.formats.clear();
        self.active_format_id.clear();
        self.active_quality.clear();
        self.local_path = None;
        self.playback_state = PlaybackState::Idle;
        self.current_secs = 0.0;
        self.duration_secs = None;
        cx.notify();
    }

    fn clear_frame(&mut self, cx: &mut Context<Self>) {
        if let Some(old) = self.current_frame.take() {
            cx.drop_image(old, None);
        }
    }

    fn flush_watch_history(&mut self, cx: &mut Context<Self>) {
        let Some(video) = self.active_video.clone() else {
            return;
        };
        if self.is_local_file {
            return;
        }
        self.last_history_flush = Instant::now();
        let pos = self.current_secs.max(0.0) as u64;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let entry = HistoryEntry {
            video,
            last_position_secs: pos,
            watched_at: now,
        };
        let storage = StorageGlobal::global(cx);
        TokioBridge::spawn_detached(cx, async move {
            let _ = storage.record_history(&entry).await;
        });
    }
}

fn pick_best_playback_format<'a>(
    formats: &'a [StreamFormat],
    preferred_quality: &str,
) -> Option<&'a StreamFormat> {
    let pref = preferred_quality.to_ascii_lowercase();
    let target_h: Option<u32> = if pref.contains("4k") || pref.contains("2160") {
        Some(2160)
    } else if pref.contains("1440") {
        Some(1440)
    } else if pref.contains("1080") {
        Some(1080)
    } else if pref.contains("720") {
        Some(720)
    } else if pref.contains("480") {
        Some(480)
    } else if pref.contains("360") {
        Some(360)
    } else {
        None
    };

    let video_formats: Vec<&StreamFormat> = formats
        .iter()
        .filter(|f| !f.is_audio_only && f.video_url.is_some())
        .collect();

    // Exact label match first
    if let Some(exact) = video_formats
        .iter()
        .copied()
        .find(|f| f.label.to_ascii_lowercase() == pref)
    {
        return Some(exact);
    }

    // Closest resolution match (preferring <= target_h, then highest available)
    if let Some(h) = target_h {
        if let Some(best) = video_formats
            .iter()
            .copied()
            .filter(|f| f.height.unwrap_or(0) <= h)
            .max_by_key(|f| f.height.unwrap_or(0))
        {
            return Some(best);
        }
    }

    video_formats
        .into_iter()
        .max_by_key(|f| f.height.unwrap_or(0))
        .or_else(|| formats.iter().find(|f| f.audio_url.is_some()))
}
