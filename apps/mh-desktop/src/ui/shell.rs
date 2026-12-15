//! Application shell: omni-bar routing, download event
//! listening with persistence, and the 3-zone YouTube layout
//! (56px custom titlebar masthead, guide sidebar + stage, toast).

use gpui::{Context, Entity, FocusHandle, Focusable, Window, actions, div, prelude::*, px};
use mh_downloader::types::{DownloadJob, DownloadRequest, QualityPreset};
use mh_router::RouteIntent;
use mh_storage::now_epoch;
use mh_storage::types::StoredDownload;
use mh_storage::types::{StoredHistoryItem, StoredSubscription};
use mh_youtube::{FeedCategory, SearchFilter, VideoCard};

use crate::bridge::TokioBridge;
use crate::engines::Engines;
use crate::state::{LoadState, Route, Toast, ToastKind, UiState};
use crate::strings::{Language, Strings};
use crate::theme::{FONT_UI, RADIUS_SM, SP_LG, SP_MD, SP_SM, TEXT_BASE, Theme, ThemeMode};
use crate::thumb_cache::ThumbCacheEntity;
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
        };
        shell.start_download_event_listener(cx);
        shell.load_feed(FeedCategory::Trending, false, cx);
        if shell.state.settings.check_tool_updates {
            shell.check_tool_updates(cx);
        }
        shell
    }

    pub fn navigate(&mut self, route: Route, cx: &mut Context<Self>) {
        let entering_settings = route == Route::Settings;
        self.state.route = route;
        if entering_settings {
            self.refresh_thumb_cache_size(cx);
            if self.state.settings.check_tool_updates {
                self.check_tool_updates(cx);
            }
        }
        cx.notify();
    }

    pub fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.state.sidebar_collapsed = !self.state.sidebar_collapsed;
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
                            duration_secs: info.card.duration_secs,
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
        self.enqueue_download(
            DownloadRequest {
                url: card.watch_url.clone(),
                title: card.title.clone(),
                channel_name: card.channel_name.clone(),
                thumbnail_url: card.thumbnail_url.clone(),
                preset,
                output_dir: None,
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

    pub fn set_language(&mut self, language: Language, cx: &mut Context<Self>) {
        self.state.settings.language_code = language.code().to_string();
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

    pub fn refresh_toolchain(&mut self, cx: &mut Context<Self>) {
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
            |shell, snapshot, cx| {
                shell.state.toolchain = snapshot;
                cx.notify();
            },
        );
    }

    pub fn check_tool_updates(&mut self, cx: &mut Context<Self>) {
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
            |shell, found, cx| {
                let has_updates = !found.is_empty();
                shell.state.tool_updates = found.into_iter().collect();
                if has_updates {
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
                            message: Strings::global(cx).updates_available_toast.to_string(),
                        });
                    }
                }
                cx.notify();
            },
        );
    }

    pub fn set_check_tool_updates(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.state.settings.check_tool_updates = enabled;
        self.persist_settings(cx);
        cx.notify();
    }

    pub fn set_auto_update_ytdlp(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.state.settings.auto_update_ytdlp = enabled;
        self.persist_settings(cx);
        cx.notify();
    }

    pub fn install_tool(&mut self, kind: mh_tools::ToolKind, cx: &mut Context<Self>) {
        // yt-dlp is critical and updates freely; FFmpeg/Deno
        // downloads need a second confirming click.
        let approved = self.pending_tool_approval == Some(kind);
        if approved {
            self.pending_tool_approval = None;
        }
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
                shell.state.toast = Some(match result {
                    Ok(mh_tools::EnsureOutcome::AlreadyReady(_)) => Toast {
                        kind: ToastKind::Success,
                        message: strings.tool_up_to_date.to_string(),
                    },
                    Ok(mh_tools::EnsureOutcome::NeedsApproval(_)) => {
                        shell.pending_tool_approval = Some(kind);
                        Toast {
                            kind: ToastKind::Success,
                            message: strings.tool_approval_needed.to_string(),
                        }
                    }
                    Ok(_) => Toast {
                        kind: ToastKind::Success,
                        message: strings.tool_installed.to_string(),
                    },
                    Err(_) => Toast {
                        kind: ToastKind::Error,
                        message: strings.tool_install_failed.to_string(),
                    },
                });
                shell.refresh_toolchain(cx);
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
            .child(render_topbar(self.omnibar.clone(), is_maximized, theme, cx));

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
                    self.state.sidebar_collapsed,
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
