//! Application shell: omni-bar routing, download event
//! listening with persistence, zero-idle-CPU loading slider &
//! spring animation tickers, and the 3-zone YouTube layout
//! (56px custom titlebar masthead, animated guide sidebar + stage, toast).

use std::time::{Duration, Instant};

use gpui::{Context, Entity, FocusHandle, Focusable, Window, actions, div, prelude::*, px};
use mh_downloader::types::{DownloadJob, DownloadRequest, QualityPreset};
use mh_router::RouteIntent;
use mh_storage::now_epoch;
use mh_storage::types::StoredDownload;
use mh_storage::types::{StoredHistoryItem, StoredSubscription};
use mh_youtube::{FeedCategory, SearchFilter, VideoCard};

use crate::bridge::TokioBridge;
use crate::engines::Engines;
use crate::state::{LoadState, Route, Toast, ToastKind, ToolActionFeedback, UiState};
use crate::strings::{Language, Strings};
use crate::theme::{
    CanvasTheme, FONT_UI, LogoStyle, RADIUS_SM, SP_LG, SP_MD, SP_SM, ShellThemePreset,
    SidebarStyle, TEXT_BASE, Theme, ThemeMode, TopbarTheme, WindowButtonsStyle,
};
use crate::thumb_cache::ThumbCacheEntity;
use crate::ui::components::ios_button::{
    HOVER_BOUNCE, HOVER_DURATION, PRESS_BOUNCE, PRESS_DURATION, RELEASE_BOUNCE, RELEASE_DURATION,
    Spring1D,
};
use crate::ui::components::sidebar::render_sidebar;
use crate::ui::components::topbar::render_topbar;
use crate::ui::icons::{Icon, icon};
use crate::ui::text_input::{TextInput, TextInputEvent};

actions!(mh_v3, [FocusOmniBar, ToggleSidebar, OpenDownloads]);

pub struct AppShell {
    pub state: UiState,
    pub focus_handle: FocusHandle,
    pub omnibar: Entity<TextInput>,
    pub folder_input: Entity<TextInput>,
    pub thumbs: ThumbCacheEntity,
    active_fetch: Option<tokio::task::AbortHandle>,
    pub pending_tool_approval: Option<mh_tools::ToolKind>,
    loading_ticker_running: bool,
    spring_ticker_running: bool,
}

impl Focusable for AppShell {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl AppShell {
    pub fn new(state: UiState, cx: &mut Context<Self>) -> Self {
        let omnibar = cx.new(|cx| {
            TextInput::new(Strings::global(cx).omnibar_placeholder, "", cx).with_split_left()
        });
        cx.subscribe(&omnibar, |shell, _input, event, cx| {
            if let TextInputEvent::Submit(raw) = event {
                shell.route_omnibar(raw.clone(), cx);
            }
        })
        .detach();
        let folder_input = {
            let initial = state.settings.download_dir.display().to_string();
            cx.new(|cx| TextInput::new("", &initial, cx))
        };
        let thumbs = {
            let engine = Engines::global(cx).thumbnails.clone();
            cx.new(|_| crate::thumb_cache::ThumbCache::new(engine))
        };
        let mut shell = Self {
            state,
            focus_handle: cx.focus_handle(),
            omnibar,
            folder_input,
            thumbs,
            active_fetch: None,
            pending_tool_approval: None,
            loading_ticker_running: false,
            spring_ticker_running: false,
        };
        shell.start_download_event_listener(cx);
        shell.load_feed(FeedCategory::Trending, false, cx);
        if shell.state.settings.check_tool_updates {
            shell.check_tool_updates(false, cx);
        }
        shell
    }

    /// Zero-idle-CPU ticker for the YouTube top loading slider and
    /// pulsing page skeletons. Runs at ~60ms only while loading,
    /// snaps cleanly to 1.0 on completion, holds 220ms, then exits.
    fn ensure_loading_ticker(&mut self, cx: &mut Context<Self>) {
        if self.state.loading_bar_progress <= 0.0 || self.state.loading_bar_progress >= 1.0 {
            self.state.loading_bar_progress = 0.08;
        }
        if self.loading_ticker_running {
            return;
        }
        self.loading_ticker_running = true;
        cx.spawn(async move |shell, cx| {
            let mut ticks: u32 = 0;
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(60))
                    .await;
                ticks = ticks.wrapping_add(1);
                let mut still_loading = false;
                let updated = shell.update(cx, |shell, cx| {
                    if shell.state.is_any_loading() {
                        still_loading = true;
                        // If a tool install/update is active, blend real engine progress
                        // into the top slider; otherwise ease asymptotically toward 0.88.
                        let tool_frac = shell
                            .state
                            .tool_installs
                            .values()
                            .map(|p| p.fraction.clamp(0.0, 1.0))
                            .fold(0.0_f32, f32::max);
                        if tool_frac > 0.0 {
                            let target = tool_frac.clamp(0.08, 0.96);
                            shell.state.loading_bar_progress +=
                                (target - shell.state.loading_bar_progress) * 0.35;
                        } else {
                            let remaining = 0.88 - shell.state.loading_bar_progress;
                            if remaining > 0.002 {
                                shell.state.loading_bar_progress += remaining * 0.09;
                            }
                        }
                        if ticks.is_multiple_of(8) {
                            shell.state.skeleton_pulse = !shell.state.skeleton_pulse;
                        }
                        cx.notify();
                    } else {
                        shell.state.loading_bar_progress = 1.0;
                        shell.state.skeleton_pulse = false;
                        cx.notify();
                    }
                });
                if updated.is_err() {
                    break;
                }
                if !still_loading {
                    cx.background_executor()
                        .timer(Duration::from_millis(220))
                        .await;
                    let _ = shell.update(cx, |shell, cx| {
                        shell.loading_ticker_running = false;
                        if !shell.state.is_any_loading() {
                            shell.state.loading_bar_progress = 0.0;
                            cx.notify();
                        } else {
                            shell.ensure_loading_ticker(cx);
                        }
                    });
                    break;
                }
            }
        })
        .detach();
    }

    /// Zero-idle-CPU 60fps spring ticker for smooth sidebar collapse/expand
    /// and iOS toggle switch thumb slides. Terminates immediately once all
    /// springs settle within epsilon.
    fn ensure_spring_ticker(&mut self, cx: &mut Context<Self>) {
        if self.spring_ticker_running {
            return;
        }
        self.spring_ticker_running = true;
        cx.spawn(async move |shell, cx| {
            let mut last = Instant::now();
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                let now = Instant::now();
                let dt = now.duration_since(last).as_secs_f32().clamp(0.001, 0.05);
                last = now;
                let mut keep_going = false;
                let updated = shell.update(cx, |shell, cx| {
                    shell.state.sidebar_spring.step(dt);
                    shell.state.sidebar_opacity_spring.step(dt);
                    shell.state.switch_check_updates_spring.step(dt);
                    shell.state.switch_auto_ytdlp_spring.step(dt);
                    shell.state.customize_spring.step(dt);
                    shell.state.seg_theme_spring.step(dt);
                    shell.state.seg_lang_spring.step(dt);
                    shell.state.seg_concurrent_spring.step(dt);
                    shell.state.button_springs.retain(|_, spring| {
                        spring.step(dt);
                        !(spring.is_settled() && spring.target == 0.0)
                    });
                    shell.state.hover_springs.retain(|_, spring| {
                        spring.step(dt);
                        !(spring.is_settled() && spring.target == 0.0)
                    });
                    keep_going = shell.state.has_active_spring_anims();
                    if !keep_going {
                        shell.spring_ticker_running = false;
                    }
                    cx.notify();
                });
                if updated.is_err() || !keep_going {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn navigate(&mut self, route: Route, cx: &mut Context<Self>) {
        let entering_settings = route == Route::Settings;
        self.state.route = route;
        if entering_settings {
            self.refresh_thumb_cache_size(cx);
            if self.state.settings.check_tool_updates {
                self.check_tool_updates(false, cx);
            }
        }
        cx.notify();
    }

    pub fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.state.sidebar_collapsed = !self.state.sidebar_collapsed;
        let target = if self.state.sidebar_collapsed {
            0.0
        } else {
            1.0
        };
        self.state.sidebar_spring.set_target(target);
        self.state.sidebar_opacity_spring.set_target(target);
        self.ensure_spring_ticker(cx);
        cx.notify();
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        match self.state.route.clone() {
            Route::Home => self.load_feed(self.state.feed_category, true, cx),
            Route::Search { query } => {
                let filter = self.state.search_filter;
                self.run_search(query, filter, cx);
            }
            Route::Channel { channel_ref } => self.open_channel(channel_ref, cx),
            Route::Playlist { playlist_id } => self.open_playlist(playlist_id, cx),
            Route::Watch { video_id } => self.open_watch(video_id, cx),
            Route::ExternalUrl { url } => self.open_external_url(url, cx),
            Route::Settings => self.refresh_toolchain(true, cx),
            _ => {
                self.state.toast = Some(Toast {
                    kind: ToastKind::Info,
                    message: Strings::global(cx).refresh_toast.to_string(),
                });
                cx.notify();
            }
        }
    }

    pub fn submit_omnibar(&mut self, cx: &mut Context<Self>) {
        let raw = self.omnibar.read(cx).value().to_string();
        self.route_omnibar(raw, cx);
    }

    fn route_omnibar(&mut self, raw: String, cx: &mut Context<Self>) {
        match mh_router::classify(&raw) {
            RouteIntent::YouTubeVideo { video_id, .. } => self.open_watch(video_id, cx),
            RouteIntent::YouTubePlaylist { playlist_id, .. } => self.open_playlist(playlist_id, cx),
            RouteIntent::YouTubeChannel { channel_ref, .. } => self.open_channel(channel_ref, cx),
            RouteIntent::ExternalMediaUrl { url, .. } => self.open_external_url(url, cx),
            RouteIntent::SearchQuery(query) => self.run_search(query, SearchFilter::All, cx),
            RouteIntent::Empty => {}
        }
    }

    fn cancel_active_fetch(&mut self) {
        if let Some(handle) = self.active_fetch.take() {
            handle.abort();
        }
    }

    fn toast_error(&mut self, cx: &mut Context<Self>) {
        self.state.toast = Some(Toast {
            kind: ToastKind::Error,
            message: Strings::global(cx).load_failed.to_string(),
        });
    }

    pub fn load_feed(
        &mut self,
        category: FeedCategory,
        force_refresh: bool,
        cx: &mut Context<Self>,
    ) {
        self.cancel_active_fetch();
        self.state.route = Route::Home;
        self.state.feed_category = category;
        self.state.feed = LoadState::Loading;
        self.state.feed_cursor = None;
        self.state.feed_loading_more = false;
        self.ensure_loading_ticker(cx);
        let youtube = Engines::global(cx).youtube.clone();
        self.active_fetch = Some(TokioBridge::spawn_abortable(
            cx,
            async move { youtube.fetch_feed(category, force_refresh).await },
            |shell, result, cx| {
                shell.active_fetch = None;
                match result {
                    Ok(page) => {
                        shell.state.feed_cursor = page.next_cursor.clone();
                        shell.state.feed = LoadState::Ready(page);
                    }
                    Err(error) => {
                        shell.state.feed = LoadState::Error(error.to_string());
                        shell.toast_error(cx);
                    }
                }
                cx.notify();
            },
        ));
        cx.notify();
    }

    pub fn load_more_feed(&mut self, cx: &mut Context<Self>) {
        if self.state.feed_loading_more {
            return;
        }
        let Some(cursor) = self.state.feed_cursor.clone() else {
            return;
        };
        self.state.feed_loading_more = true;
        self.ensure_loading_ticker(cx);
        let youtube = Engines::global(cx).youtube.clone();
        TokioBridge::spawn_for_entity(
            cx,
            async move { youtube.fetch_more_videos(&cursor).await },
            |shell, result, cx| {
                shell.state.feed_loading_more = false;
                match result {
                    Ok(page) => {
                        shell.state.feed_cursor = page.next_cursor.clone();
                        if let LoadState::Ready(current) = &mut shell.state.feed {
                            for video in page.items {
                                if !current.items.iter().any(|item| item.id == video.id) {
                                    current.items.push(video);
                                }
                            }
                            current.next_cursor = page.next_cursor;
                        }
                    }
                    Err(_) => shell.toast_error(cx),
                }
                cx.notify();
            },
        );
        cx.notify();
    }

    pub fn run_search(&mut self, query: String, filter: SearchFilter, cx: &mut Context<Self>) {
        self.cancel_active_fetch();
        self.state.route = Route::Search {
            query: query.clone(),
        };
        self.state.search_query = query.clone();
        self.state.search_filter = filter;
        self.state.search = LoadState::Loading;
        self.state.search_cursor = None;
        self.ensure_loading_ticker(cx);
        let engines = Engines::global(cx).clone();
        let recorded = query.clone();
        TokioBridge::spawn_detached(cx, async move {
            let _ = engines.storage.record_search(&recorded).await;
        });
        let youtube = Engines::global(cx).youtube.clone();
        self.active_fetch = Some(TokioBridge::spawn_abortable(
            cx,
            async move { youtube.search(&query, filter).await },
            |shell, result, cx| {
                shell.active_fetch = None;
                match result {
                    Ok(page) => {
                        shell.state.search_cursor = page.next_cursor.clone();
                        shell.state.search = LoadState::Ready(page);
                    }
                    Err(error) => {
                        shell.state.search = LoadState::Error(error.to_string());
                        shell.toast_error(cx);
                    }
                }
                cx.notify();
            },
        ));
        cx.notify();
    }

    pub fn open_channel(&mut self, channel_ref: String, cx: &mut Context<Self>) {
        self.cancel_active_fetch();
        self.state.route = Route::Channel {
            channel_ref: channel_ref.clone(),
        };
        self.state.channel = LoadState::Loading;
        self.state.channel_cursor = None;
        self.state.channel_loading_more = false;
        self.ensure_loading_ticker(cx);
        let youtube = Engines::global(cx).youtube.clone();
        self.active_fetch = Some(TokioBridge::spawn_abortable(
            cx,
            async move { youtube.get_channel(&channel_ref).await },
            |shell, result, cx| {
                shell.active_fetch = None;
                match result {
                    Ok((info, cursor)) => {
                        shell.state.channel_cursor = cursor;
                        shell.state.channel = LoadState::Ready(info);
                    }
                    Err(error) => {
                        shell.state.channel = LoadState::Error(error.to_string());
                        shell.toast_error(cx);
                    }
                }
                cx.notify();
            },
        ));
        cx.notify();
    }

    pub fn load_more_channel(&mut self, cx: &mut Context<Self>) {
        if self.state.channel_loading_more {
            return;
        }
        let Some(cursor) = self.state.channel_cursor.clone() else {
            return;
        };
        self.state.channel_loading_more = true;
        self.ensure_loading_ticker(cx);
        let youtube = Engines::global(cx).youtube.clone();
        TokioBridge::spawn_for_entity(
            cx,
            async move { youtube.fetch_more_videos(&cursor).await },
            |shell, result, cx| {
                shell.state.channel_loading_more = false;
                match result {
                    Ok(page) => {
                        shell.state.channel_cursor = page.next_cursor;
                        if let LoadState::Ready(info) = &mut shell.state.channel {
                            for video in page.items {
                                if !info.videos.iter().any(|item| item.id == video.id) {
                                    info.videos.push(video);
                                }
                            }
                        }
                    }
                    Err(_) => shell.toast_error(cx),
                }
                cx.notify();
            },
        );
        cx.notify();
    }

    pub fn open_playlist(&mut self, playlist_id: String, cx: &mut Context<Self>) {
        self.cancel_active_fetch();
        self.state.route = Route::Playlist {
            playlist_id: playlist_id.clone(),
        };
        self.state.playlist = LoadState::Loading;
        self.state.playlist_cursor = None;
        self.state.playlist_loading_more = false;
        self.ensure_loading_ticker(cx);
        let youtube = Engines::global(cx).youtube.clone();
        self.active_fetch = Some(TokioBridge::spawn_abortable(
            cx,
            async move { youtube.get_playlist(&playlist_id).await },
            |shell, result, cx| {
                shell.active_fetch = None;
                match result {
                    Ok((info, cursor)) => {
                        shell.state.playlist_cursor = cursor;
                        shell.state.playlist = LoadState::Ready(info);
                    }
                    Err(error) => {
                        shell.state.playlist = LoadState::Error(error.to_string());
                        shell.toast_error(cx);
                    }
                }
                cx.notify();
            },
        ));
        cx.notify();
    }

    pub fn load_more_playlist(&mut self, cx: &mut Context<Self>) {
        if self.state.playlist_loading_more {
            return;
        }
        let Some(cursor) = self.state.playlist_cursor.clone() else {
            return;
        };
        self.state.playlist_loading_more = true;
        self.ensure_loading_ticker(cx);
        let youtube = Engines::global(cx).youtube.clone();
        TokioBridge::spawn_for_entity(
            cx,
            async move { youtube.fetch_more_videos(&cursor).await },
            |shell, result, cx| {
                shell.state.playlist_loading_more = false;
                match result {
                    Ok(page) => {
                        shell.state.playlist_cursor = page.next_cursor;
                        if let LoadState::Ready(info) = &mut shell.state.playlist {
                            for video in page.items {
                                if !info.videos.iter().any(|item| item.id == video.id) {
                                    info.videos.push(video);
                                }
                            }
                        }
                    }
                    Err(_) => shell.toast_error(cx),
                }
                cx.notify();
            },
        );
        cx.notify();
    }

    pub fn open_watch(&mut self, video_id: String, cx: &mut Context<Self>) {
        self.cancel_active_fetch();
        self.state.route = Route::Watch {
            video_id: video_id.clone(),
        };
        self.state.watch = LoadState::Loading;
        self.state.probe = LoadState::Idle;
        self.state.watch_desc_expanded = false;
        self.ensure_loading_ticker(cx);
        let youtube = Engines::global(cx).youtube.clone();
        self.active_fetch = Some(TokioBridge::spawn_abortable(
            cx,
            async move { youtube.get_video_info(&video_id).await },
            |shell, result, cx| {
                shell.active_fetch = None;
                match result {
                    Ok(info) => {
                        let entry = StoredHistoryItem {
                            video_id: info.card.id.clone(),
                            title: info.card.title.clone(),
                            channel_name: info.card.channel_name.clone(),
                            channel_id: info.card.channel_id.clone(),
                            thumbnail_url: info.card.thumbnail_url.clone(),
                            duration_secs: info.card.duration_secs.unwrap_or(0),
                            source_url: info.card.watch_url.clone(),
                            watched_at: now_epoch(),
                        };
                        shell
                            .state
                            .history
                            .retain(|item| item.video_id != entry.video_id);
                        shell.state.history.insert(0, entry.clone());
                        let storage = Engines::global(cx).storage.clone();
                        TokioBridge::spawn_detached(cx, async move {
                            let _ = storage.record_history(&entry).await;
                        });
                        shell.state.watch = LoadState::Ready(info);
                    }
                    Err(error) => {
                        shell.state.watch = LoadState::Error(error.to_string());
                        shell.toast_error(cx);
                    }
                }
                cx.notify();
            },
        ));
        cx.notify();
    }

    pub fn open_external_url(&mut self, url: String, cx: &mut Context<Self>) {
        self.cancel_active_fetch();
        self.state.route = Route::ExternalUrl { url: url.clone() };
        self.probe_formats_for_url(url, cx);
    }

    pub fn probe_formats_for_url(&mut self, url: String, cx: &mut Context<Self>) {
        self.cancel_active_fetch();
        self.state.probe = LoadState::Loading;
        self.ensure_loading_ticker(cx);
        let downloader = Engines::global(cx).downloader.clone();
        self.active_fetch = Some(TokioBridge::spawn_abortable(
            cx,
            async move { downloader.probe(&url).await },
            |shell, result, cx| {
                shell.active_fetch = None;
                match result {
                    Ok(media) => shell.state.probe = LoadState::Ready(media),
                    Err(error) => {
                        shell.state.probe = LoadState::Error(error.to_string());
                        shell.toast_error(cx);
                    }
                }
                cx.notify();
            },
        ));
        cx.notify();
    }

    pub fn start_quick_download(
        &mut self,
        card: &VideoCard,
        preset: QualityPreset,
        cx: &mut Context<Self>,
    ) {
        let card_id = card.id.clone();
        self.state.recently_queued.insert(card_id.clone());
        cx.spawn(async move |shell, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(2400))
                .await;
            let _ = shell.update(cx, |shell, cx| {
                shell.state.recently_queued.remove(&card_id);
                cx.notify();
            });
        })
        .detach();
        self.enqueue_download(
            DownloadRequest {
                url: card.watch_url.clone(),
                title: card.title.clone(),
                channel_name: card.channel_name.clone(),
                thumbnail_url: card.thumbnail_url.clone(),
                preset,
                output_dir: None,
                options: Default::default(),
            },
            cx,
        );
    }

    pub fn enqueue_download(&mut self, req: DownloadRequest, cx: &mut Context<Self>) {
        let downloader = Engines::global(cx).downloader.clone();
        TokioBridge::spawn_for_entity(
            cx,
            async move { downloader.enqueue(req).await },
            |shell, result, cx| {
                let strings = *Strings::global(cx);
                shell.state.toast = Some(match result {
                    Ok(job) => {
                        shell.state.upsert_job(job);
                        Toast {
                            kind: ToastKind::Success,
                            message: strings.download_added.to_string(),
                        }
                    }
                    Err(_) => Toast {
                        kind: ToastKind::Error,
                        message: strings.download_failed.to_string(),
                    },
                });
                cx.notify();
            },
        );
    }

    pub fn pause_download(&mut self, id: String, cx: &mut Context<Self>) {
        let downloader = Engines::global(cx).downloader.clone();
        TokioBridge::spawn_detached(cx, async move {
            let _ = downloader.pause(&id).await;
        });
    }

    pub fn resume_download(&mut self, id: String, cx: &mut Context<Self>) {
        let downloader = Engines::global(cx).downloader.clone();
        TokioBridge::spawn_detached(cx, async move {
            let _ = downloader.resume(&id).await;
        });
    }

    pub fn cancel_download(&mut self, id: String, cx: &mut Context<Self>) {
        let downloader = Engines::global(cx).downloader.clone();
        TokioBridge::spawn_detached(cx, async move {
            let _ = downloader.cancel(&id).await;
        });
    }

    pub fn remove_download(&mut self, id: String, cx: &mut Context<Self>) {
        self.state.downloads.retain(|job| job.id != id);
        let engines = Engines::global(cx).clone();
        TokioBridge::spawn_detached(cx, async move {
            engines.downloader.remove(&id).await;
            let _ = engines.storage.delete_download(&id).await;
        });
        cx.notify();
    }

    pub fn clear_watch_history(&mut self, cx: &mut Context<Self>) {
        self.state.history.clear();
        let storage = Engines::global(cx).storage.clone();
        TokioBridge::spawn_detached(cx, async move {
            let _ = storage.clear_history().await;
        });
        self.state.toast = Some(Toast {
            kind: ToastKind::Success,
            message: Strings::global(cx).history_cleared.to_string(),
        });
        cx.notify();
    }

    pub fn unsubscribe_channel(&mut self, channel_id: String, cx: &mut Context<Self>) {
        self.state
            .subscriptions
            .retain(|sub| sub.channel_id != channel_id);
        let storage = Engines::global(cx).storage.clone();
        TokioBridge::spawn_detached(cx, async move {
            let _ = storage.remove_subscription(&channel_id).await;
        });
        self.state.toast = Some(Toast {
            kind: ToastKind::Success,
            message: Strings::global(cx).unsubscribed.to_string(),
        });
        cx.notify();
    }

    fn persist_settings(&mut self, cx: &mut Context<Self>) {
        let storage = Engines::global(cx).storage.clone();
        let settings = self.state.settings.clone();
        TokioBridge::spawn_detached(cx, async move {
            let _ = storage.save_settings(&settings).await;
        });
    }

    pub fn set_theme_dark(&mut self, dark: bool, cx: &mut Context<Self>) {
        self.state.settings.dark_mode = dark;
        self.state
            .seg_theme_spring
            .set_target(if dark { 0.0 } else { 1.0 });
        self.ensure_spring_ticker(cx);
        Theme::set_mode(
            if dark {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            },
            cx,
        );
        self.persist_settings(cx);
        cx.notify();
    }

    pub fn set_canvas_theme(&mut self, canvas: CanvasTheme, cx: &mut Context<Self>) {
        self.state.settings.canvas_theme = canvas.key().to_string();
        Theme::set_canvas_theme(canvas, cx);
        self.persist_settings(cx);
        cx.notify();
    }

    pub fn set_topbar_theme(&mut self, topbar: TopbarTheme, cx: &mut Context<Self>) {
        self.state.settings.topbar_theme = topbar.key().to_string();
        Theme::set_topbar_theme(topbar, cx);
        self.persist_settings(cx);
        cx.notify();
    }

    pub fn set_logo_style(&mut self, logo: LogoStyle, cx: &mut Context<Self>) {
        self.state.settings.logo_style = logo.key().to_string();
        Theme::set_logo_style(logo, cx);
        self.persist_settings(cx);
        cx.notify();
    }

    pub fn set_sidebar_style(&mut self, sidebar: SidebarStyle, cx: &mut Context<Self>) {
        self.state.settings.sidebar_style = sidebar.key().to_string();
        Theme::set_sidebar_style(sidebar, cx);
        self.persist_settings(cx);
        cx.notify();
    }

    pub fn set_window_buttons(&mut self, buttons: WindowButtonsStyle, cx: &mut Context<Self>) {
        self.state.settings.window_buttons_style = buttons.key().to_string();
        Theme::set_window_buttons(buttons, cx);
        self.persist_settings(cx);
        cx.notify();
    }

    pub fn apply_shell_preset(&mut self, preset: ShellThemePreset, cx: &mut Context<Self>) {
        let (canvas, topbar, logo, sidebar, buttons) = preset.parts();
        self.state.settings.canvas_theme = canvas.key().to_string();
        self.state.settings.topbar_theme = topbar.key().to_string();
        self.state.settings.logo_style = logo.key().to_string();
        self.state.settings.sidebar_style = sidebar.key().to_string();
        self.state.settings.window_buttons_style = buttons.key().to_string();
        Theme::apply_shell_preset(preset, cx);
        self.persist_settings(cx);
        cx.notify();
    }

    pub fn cycle_shell_preset(&mut self, cx: &mut Context<Self>) {
        let current = ShellThemePreset::detect(
            CanvasTheme::from_key(&self.state.settings.canvas_theme),
            TopbarTheme::from_key(&self.state.settings.topbar_theme),
            LogoStyle::from_key(&self.state.settings.logo_style),
            SidebarStyle::from_key(&self.state.settings.sidebar_style),
            WindowButtonsStyle::from_key(&self.state.settings.window_buttons_style),
        );
        let next = current
            .map(ShellThemePreset::next)
            .unwrap_or(ShellThemePreset::MacOS);
        self.apply_shell_preset(next, cx);
        let strings = *Strings::global(cx);
        let name = strings.preset_name(next);
        self.state.toast = Some(Toast {
            kind: ToastKind::Info,
            message: strings.theme_switched(name),
        });
        cx.notify();
    }

    pub fn reset_theme_defaults(&mut self, cx: &mut Context<Self>) {
        self.apply_shell_preset(ShellThemePreset::Default, cx);
    }

    pub fn toggle_appearance_customize(&mut self, cx: &mut Context<Self>) {
        self.state.appearance_customize_expanded = !self.state.appearance_customize_expanded;
        let target = if self.state.appearance_customize_expanded {
            1.0
        } else {
            0.0
        };
        self.state.customize_spring.set_target(target);
        self.ensure_spring_ticker(cx);
        cx.notify();
    }

    pub fn spring_press(&mut self, id: &str, cx: &mut Context<Self>) {
        let entry = self
            .state
            .button_springs
            .entry(id.to_string())
            .or_insert_with(|| Spring1D::new(0.0, PRESS_DURATION, PRESS_BOUNCE));
        entry.duration = PRESS_DURATION;
        entry.bounce = PRESS_BOUNCE;
        entry.set_target(1.0);
        self.ensure_spring_ticker(cx);
        cx.notify();
    }

    pub fn spring_release(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(entry) = self.state.button_springs.get_mut(id) {
            entry.duration = RELEASE_DURATION;
            entry.bounce = RELEASE_BOUNCE;
            entry.set_target(0.0);
            self.ensure_spring_ticker(cx);
            cx.notify();
        }
    }

    pub fn button_press_t(&self, id: &str) -> f32 {
        self.state
            .button_springs
            .get(id)
            .map(|s| s.value)
            .unwrap_or(0.0)
    }

    pub fn spring_hover(&mut self, id: &str, hovered: bool, cx: &mut Context<Self>) {
        let target = if hovered { 1.0 } else { 0.0 };
        let entry = self
            .state
            .hover_springs
            .entry(id.to_string())
            .or_insert_with(|| Spring1D::new(0.0, HOVER_DURATION, HOVER_BOUNCE));
        if (entry.target - target).abs() > 1e-4 {
            entry.set_target(target);
            self.ensure_spring_ticker(cx);
            cx.notify();
        }
    }

    pub fn button_hover_t(&self, id: &str) -> f32 {
        self.state
            .hover_springs
            .get(id)
            .map(|s| s.value)
            .unwrap_or(0.0)
    }

    pub fn set_language(&mut self, language: Language, cx: &mut Context<Self>) {
        self.state.settings.language_code = language.code().to_string();
        self.state
            .seg_lang_spring
            .set_target(if language == Language::Ar { 1.0 } else { 0.0 });
        self.ensure_spring_ticker(cx);
        let strings = Strings::for_language(language);
        let placeholder = strings.omnibar_placeholder;
        cx.set_global(strings);
        self.omnibar.update(cx, |input, cx| {
            input.set_placeholder(placeholder, cx);
        });
        self.persist_settings(cx);
        cx.notify();
    }

    pub fn set_default_preset(&mut self, preset: QualityPreset, cx: &mut Context<Self>) {
        self.state.settings.default_preset = preset.key();
        self.persist_settings(cx);
        cx.notify();
    }

    pub fn set_max_concurrent(&mut self, count: u8, cx: &mut Context<Self>) {
        self.state.settings.max_concurrent_downloads = count;
        let idx = count.saturating_sub(1).min(4) as f32;
        self.state.seg_concurrent_spring.set_target(idx);
        self.ensure_spring_ticker(cx);
        let downloader = Engines::global(cx).downloader.clone();
        let dir = self.state.settings.download_dir.clone();
        TokioBridge::spawn_detached(cx, async move {
            downloader.update_preferences(dir, usize::from(count)).await;
        });
        self.persist_settings(cx);
        cx.notify();
    }

    pub fn apply_download_folder(&mut self, dir: std::path::PathBuf, cx: &mut Context<Self>) {
        let display = dir.display().to_string();
        self.state.settings.download_dir = dir.clone();
        self.folder_input.update(cx, |input, cx| {
            input.set_value(display, cx);
        });
        let downloader = Engines::global(cx).downloader.clone();
        let count = usize::from(self.state.settings.max_concurrent_downloads);
        TokioBridge::spawn_detached(cx, async move {
            downloader.update_preferences(dir, count).await;
        });
        self.persist_settings(cx);
        self.state.toast = Some(Toast {
            kind: ToastKind::Success,
            message: Strings::global(cx).settings_saved.to_string(),
        });
        cx.notify();
    }

    pub fn refresh_toolchain(&mut self, show_toast: bool, cx: &mut Context<Self>) {
        if self.state.toolchain_checking {
            return;
        }
        self.state.toolchain_checking = true;
        self.ensure_loading_ticker(cx);
        let engines = Engines::global(cx).clone();
        TokioBridge::spawn_for_entity(
            cx,
            async move {
                let snapshot = engines.tools.inspect_all().await;
                engines
                    .downloader
                    .update_tool_paths(
                        snapshot.ytdlp_path().map(|path| path.to_path_buf()),
                        snapshot.ffmpeg_path().map(|path| path.to_path_buf()),
                        snapshot.deno_path().map(|path| path.to_path_buf()),
                    )
                    .await;
                snapshot
            },
            move |shell, snapshot, cx| {
                shell.state.toolchain = snapshot;
                shell.state.toolchain_checking = false;
                if show_toast {
                    shell.state.toast = Some(Toast {
                        kind: ToastKind::Info,
                        message: Strings::global(cx).toolchain_rechecked.to_string(),
                    });
                }
                cx.notify();
            },
        );
        cx.notify();
    }

    pub fn check_tool_updates(&mut self, user_initiated: bool, cx: &mut Context<Self>) {
        if self.state.updates_checking {
            return;
        }
        self.state.updates_checking = true;
        if user_initiated {
            self.state.updates_last_result = None;
        }
        self.ensure_loading_ticker(cx);
        let engines = Engines::global(cx).clone();
        TokioBridge::spawn_for_entity(
            cx,
            async move {
                let mut found = Vec::new();
                for kind in [
                    mh_tools::ToolKind::YtDlp,
                    mh_tools::ToolKind::Ffmpeg,
                    mh_tools::ToolKind::Deno,
                ] {
                    if let Some(latest) = engines.tools.check_update(kind).await {
                        found.push((kind, latest));
                    }
                }
                found
            },
            move |shell, found, cx| {
                shell.state.updates_checking = false;
                let has_updates = !found.is_empty();
                shell.state.tool_updates = found.into_iter().collect();
                let strings = *Strings::global(cx);
                if has_updates {
                    shell.state.updates_last_result =
                        Some(strings.updates_available_toast.to_string());
                    if shell.state.settings.auto_update_ytdlp
                        && shell
                            .state
                            .tool_updates
                            .contains_key(&mh_tools::ToolKind::YtDlp)
                    {
                        shell.pending_tool_approval = Some(mh_tools::ToolKind::YtDlp);
                        shell.install_tool(mh_tools::ToolKind::YtDlp, cx);
                    } else {
                        shell.state.toast = Some(Toast {
                            kind: ToastKind::Success,
                            message: strings.updates_available_toast.to_string(),
                        });
                    }
                } else {
                    shell.state.updates_last_result = Some(strings.all_up_to_date.to_string());
                    if user_initiated {
                        shell.state.toast = Some(Toast {
                            kind: ToastKind::Info,
                            message: strings.all_up_to_date.to_string(),
                        });
                    }
                }
                cx.notify();
            },
        );
        cx.notify();
    }

    pub fn set_check_tool_updates(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.state.settings.check_tool_updates = enabled;
        self.state
            .switch_check_updates_spring
            .set_target(if enabled { 1.0 } else { 0.0 });
        self.ensure_spring_ticker(cx);
        self.persist_settings(cx);
        cx.notify();
    }

    pub fn set_auto_update_ytdlp(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.state.settings.auto_update_ytdlp = enabled;
        self.state
            .switch_auto_ytdlp_spring
            .set_target(if enabled { 1.0 } else { 0.0 });
        self.ensure_spring_ticker(cx);
        self.persist_settings(cx);
        cx.notify();
    }

    pub fn install_tool(&mut self, kind: mh_tools::ToolKind, cx: &mut Context<Self>) {
        if self.state.tool_installs.contains_key(&kind) {
            return;
        }
        // yt-dlp is critical and updates freely; FFmpeg/Deno
        // downloads need a second confirming click.
        let approved = self.pending_tool_approval == Some(kind);
        if approved {
            self.pending_tool_approval = None;
        }
        self.state.tool_feedback.remove(&kind);
        // Immediate frame-0 visual feedback so the button never feels dead.
        self.state.tool_installs.insert(
            kind,
            mh_tools::InstallProgress {
                tool: kind,
                fraction: 0.06,
                message: Strings::global(cx).checking.to_string(),
                done: false,
            },
        );
        self.ensure_loading_ticker(cx);
        let engines = Engines::global(cx).clone();
        let (sender, receiver) = async_channel::bounded::<mh_tools::InstallProgress>(64);
        cx.spawn(async move |shell, cx| {
            while let Ok(progress) = receiver.recv().await {
                let done = progress.done;
                let _ = shell.update(cx, |shell, cx| {
                    shell.state.tool_installs.insert(kind, progress);
                    cx.notify();
                });
                if done {
                    break;
                }
            }
        })
        .detach();
        TokioBridge::spawn_for_entity(
            cx,
            async move {
                engines
                    .tools
                    .ensure_tool(kind, Some(sender), approved)
                    .await
            },
            move |shell, result, cx| {
                shell.state.tool_installs.remove(&kind);
                let strings = *Strings::global(cx);
                let (feedback, toast) = match result {
                    Ok(mh_tools::EnsureOutcome::AlreadyReady(_)) => {
                        shell.state.tool_updates.remove(&kind);
                        (
                            ToolActionFeedback::UpToDate,
                            Toast {
                                kind: ToastKind::Info,
                                message: strings.tool_up_to_date.to_string(),
                            },
                        )
                    }
                    Ok(mh_tools::EnsureOutcome::NeedsApproval(_)) => {
                        shell.pending_tool_approval = Some(kind);
                        (
                            ToolActionFeedback::NeedsApproval,
                            Toast {
                                kind: ToastKind::Info,
                                message: strings.tool_approval_needed.to_string(),
                            },
                        )
                    }
                    Ok(mh_tools::EnsureOutcome::Updated(_)) => {
                        shell.state.tool_updates.remove(&kind);
                        (
                            ToolActionFeedback::Updated,
                            Toast {
                                kind: ToastKind::Success,
                                message: strings.tool_updated.to_string(),
                            },
                        )
                    }
                    Ok(mh_tools::EnsureOutcome::Installed(_)) => {
                        shell.state.tool_updates.remove(&kind);
                        (
                            ToolActionFeedback::Installed,
                            Toast {
                                kind: ToastKind::Success,
                                message: strings.tool_installed.to_string(),
                            },
                        )
                    }
                    Err(_) => (
                        ToolActionFeedback::Failed,
                        Toast {
                            kind: ToastKind::Error,
                            message: strings.tool_install_failed.to_string(),
                        },
                    ),
                };
                shell.state.tool_feedback.insert(kind, feedback);
                shell.state.toast = Some(toast);
                shell.refresh_toolchain(false, cx);
                cx.notify();
            },
        );
        cx.notify();
    }

    pub fn refresh_thumb_cache_size(&mut self, cx: &mut Context<Self>) {
        let thumbnails = Engines::global(cx).thumbnails.clone();
        TokioBridge::spawn_for_entity(
            cx,
            async move { thumbnails.cache_size_bytes().await },
            |shell, bytes, cx| {
                shell.state.thumb_cache_bytes = bytes;
                cx.notify();
            },
        );
    }

    pub fn clear_thumb_cache(&mut self, cx: &mut Context<Self>) {
        let thumbnails = Engines::global(cx).thumbnails.clone();
        self.thumbs.update(cx, |cache, _| cache.reset());
        TokioBridge::spawn_for_entity(
            cx,
            async move {
                let _ = thumbnails.clear_cache().await;
                thumbnails.cache_size_bytes().await
            },
            |shell, bytes, cx| {
                shell.state.thumb_cache_bytes = bytes;
                shell.state.toast = Some(Toast {
                    kind: ToastKind::Success,
                    message: Strings::global(cx).cache_cleared.to_string(),
                });
                cx.notify();
            },
        );
    }

    pub fn clear_search_history(&mut self, cx: &mut Context<Self>) {
        let storage = Engines::global(cx).storage.clone();
        TokioBridge::spawn_detached(cx, async move {
            let _ = storage.clear_search_history().await;
        });
        self.state.toast = Some(Toast {
            kind: ToastKind::Success,
            message: Strings::global(cx).search_history_cleared.to_string(),
        });
        cx.notify();
    }

    pub fn toggle_subscription(
        &mut self,
        channel_id: String,
        name: String,
        avatar_url: String,
        cx: &mut Context<Self>,
    ) {
        let storage = Engines::global(cx).storage.clone();
        if self.state.is_subscribed(&channel_id) {
            self.state
                .subscriptions
                .retain(|sub| sub.channel_id != channel_id);
            TokioBridge::spawn_detached(cx, async move {
                let _ = storage.remove_subscription(&channel_id).await;
            });
        } else {
            let subscription = StoredSubscription {
                channel_id,
                name,
                avatar_url,
                subscribed_at: now_epoch(),
            };
            self.state.subscriptions.push(subscription.clone());
            TokioBridge::spawn_detached(cx, async move {
                let _ = storage.upsert_subscription(&subscription).await;
            });
        }
        cx.notify();
    }

    /// Background listener: engine download events persist to
    /// storage on Tokio and stream job snapshots to the shell.
    fn start_download_event_listener(&mut self, cx: &mut Context<Self>) {
        let engines = Engines::global(cx).clone();
        let (sender, receiver) = async_channel::unbounded::<DownloadJob>();
        TokioBridge::spawn_detached(cx, async move {
            let mut events = engines.downloader.subscribe();
            loop {
                match events.recv().await {
                    Ok(event) => {
                        let stored = job_to_stored(&event.job);
                        let _ = engines.storage.upsert_download(&stored).await;
                        if sender.send(event.job).await.is_err() {
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => break,
                }
            }
        });
        cx.spawn(async move |shell, cx| {
            while let Ok(job) = receiver.recv().await {
                let _ = shell.update(cx, |shell, cx| {
                    shell.state.upsert_job(job);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn render_stage(&mut self, _theme: Theme, cx: &mut Context<Self>) -> gpui::AnyElement {
        match self.state.route.clone() {
            Route::Home => crate::ui::views::home::render(self, cx),
            Route::Search { .. } => crate::ui::views::search::render(self, cx),
            Route::Channel { .. } => crate::ui::views::channel::render(self, cx),
            Route::Playlist { .. } => crate::ui::views::playlist::render(self, cx),
            Route::Watch { .. } => crate::ui::views::watch::render_watch(self, cx),
            Route::Downloads => crate::ui::views::downloads::render(self, cx),
            Route::Library => crate::ui::views::library::render(self, cx),
            Route::Settings => crate::ui::views::settings::render(self, cx),
            Route::ExternalUrl { url } => {
                let url = url.clone();
                crate::ui::views::watch::render_external(self, &url, cx)
            }
        }
    }
}

fn job_to_stored(job: &DownloadJob) -> StoredDownload {
    let now = now_epoch();
    StoredDownload {
        id: job.id.clone(),
        source_url: job.url.clone(),
        title: job.title.clone(),
        channel_name: job.channel_name.clone(),
        thumbnail_url: job.thumbnail_url.clone(),
        preset: job.preset.key(),
        status: job.status.as_str().to_string(),
        progress: job.progress,
        total_bytes: job.total_bytes,
        downloaded_bytes: job.downloaded_bytes,
        output_path: job
            .output_path
            .as_ref()
            .map(|path| path.display().to_string()),
        error_message: job.error.clone(),
        created_at: now,
        updated_at: now,
    }
}

impl Render for AppShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *Theme::global(cx);
        let is_maximized = window.is_maximized();
        let is_window_active = window.is_window_active();
        let mut root = div()
            .id("app-shell")
            .font_family(FONT_UI)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|shell, _: &ToggleSidebar, _window, cx| {
                shell.toggle_sidebar(cx);
            }))
            .on_action(cx.listener(|shell, _: &OpenDownloads, _window, cx| {
                shell.navigate(Route::Downloads, cx);
            }))
            .on_action(cx.listener(|shell, _: &FocusOmniBar, window, cx| {
                let handle = shell.omnibar.read(cx).focus_handle(cx);
                window.focus(&handle, cx);
            }))
            .flex()
            .flex_col()
            .size_full()
            .bg(theme.background)
            .text_color(theme.text_primary)
            .child(render_topbar(
                self.omnibar.clone(),
                is_maximized,
                is_window_active,
                self.state.loading_bar_progress,
                theme,
                cx,
            ));

        if !self.state.toolchain.all_ready() {
            root = root.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(SP_LG))
                    .py(px(SP_SM))
                    .bg(theme.elevated)
                    .border_b_1()
                    .border_color(theme.border)
                    .text_size(px(TEXT_BASE))
                    .text_color(theme.text_primary)
                    .child(Strings::global(cx).setup_banner)
                    .child(
                        div()
                            .id("setup-banner-button")
                            .px(px(SP_MD))
                            .py(px(SP_SM))
                            .rounded(px(999.))
                            .bg(theme.primary)
                            .text_color(theme.on_primary)
                            .cursor_pointer()
                            .hover(|el| el.bg(theme.primary_hover))
                            .active(|el| el.opacity(0.72))
                            .on_click(cx.listener(|shell, _event, _window, cx| {
                                shell.navigate(Route::Settings, cx);
                            }))
                            .child(Strings::global(cx).setup_now),
                    ),
            );
        }

        root = root.child(
            div()
                .flex()
                .flex_1()
                .overflow_hidden()
                .child(render_sidebar(
                    self.state.sidebar_spring.value,
                    self.state.sidebar_opacity_spring.value,
                    &self.state.route.clone(),
                    self.state.active_download_count(),
                    theme,
                    cx,
                ))
                .child(
                    div()
                        .id("main-stage")
                        .flex_1()
                        .overflow_y_scroll()
                        .px(px(24.))
                        .py(px(SP_MD))
                        .child(self.render_stage(theme, cx)),
                ),
        );

        if let Some(toast) = self.state.toast.clone() {
            let color = match toast.kind {
                ToastKind::Info => theme.primary,
                ToastKind::Success => theme.success,
                ToastKind::Error => theme.error,
            };
            root = root.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(SP_LG))
                    .py(px(SP_SM))
                    .bg(theme.elevated)
                    .border_t_1()
                    .border_color(color)
                    .text_size(px(TEXT_BASE))
                    .child(toast.message)
                    .child(
                        div()
                            .id("toast-dismiss")
                            .flex()
                            .items_center()
                            .justify_center()
                            .w(px(28.))
                            .h(px(28.))
                            .rounded(px(RADIUS_SM))
                            .cursor_pointer()
                            .hover(|el| el.bg(theme.card_hover))
                            .active(|el| el.opacity(0.72))
                            .on_click(cx.listener(|shell, _event, _window, cx| {
                                shell.state.toast = None;
                                cx.notify();
                            }))
                            .child(icon(Icon::Close, 14., theme.text_secondary)),
                    ),
            );
        }
        root
    }
}

/// Open a URL or file path with the operating system's default
/// handler (browser for links, player/file manager for paths).
pub fn open_external_in_os(target: &str) {
    let _ = open::that(target);
}

/// Open a file or folder with the operating system's default
/// handler (player for media, file manager for folders).
pub fn open_path_in_os(path: &std::path::Path) {
    let _ = open::that(path);
}
