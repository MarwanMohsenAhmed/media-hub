//! Application shell: omni-bar routing, download event
//! listening with persistence, and the 3-zone layout (top bar,
//! sidebar + stage, toast). Stage views are placeholders until
//! Phases 9-11 fill each one in.

use gpui::{Context, Entity, FocusHandle, Focusable, Window, actions, div, prelude::*, px};
use mh_downloader::types::{DownloadJob, DownloadRequest, QualityPreset};
use mh_router::RouteIntent;
use mh_storage::now_epoch;
use mh_storage::types::StoredDownload;
use mh_storage::types::StoredSubscription;
use mh_youtube::{FeedCategory, SearchFilter, VideoCard};

use crate::bridge::TokioBridge;
use crate::engines::Engines;
use crate::state::{LoadState, Route, Toast, ToastKind, UiState};
use crate::strings::Strings;
use crate::theme::{RADIUS_SM, SP_LG, SP_MD, SP_SM, TEXT_BASE, TEXT_LG, TEXT_XL, Theme};
use crate::thumb_cache::ThumbCacheEntity;
use crate::ui::components::sidebar::render_sidebar;
use crate::ui::components::topbar::render_topbar;
use crate::ui::text_input::{TextInput, TextInputEvent};

actions!(mh_v3, [FocusOmniBar, ToggleSidebar, OpenDownloads]);

pub struct AppShell {
    pub state: UiState,
    pub focus_handle: FocusHandle,
    pub omnibar: Entity<TextInput>,
    #[allow(dead_code)] // Read by video cards from Task 9.2.
    pub thumbs: ThumbCacheEntity,
    active_fetch: Option<tokio::task::AbortHandle>,
}

impl Focusable for AppShell {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl AppShell {
    pub fn new(state: UiState, cx: &mut Context<Self>) -> Self {
        let omnibar = cx.new(|cx| TextInput::new(Strings::global(cx).omnibar_placeholder, "", cx));
        cx.subscribe(&omnibar, |shell, _input, event, cx| {
            if let TextInputEvent::Submit(raw) = event {
                shell.route_omnibar(raw.clone(), cx);
            }
        })
        .detach();
        let thumbs = {
            let engine = Engines::global(cx).thumbnails.clone();
            cx.new(|_| crate::thumb_cache::ThumbCache::new(engine))
        };
        let mut shell = Self {
            state,
            focus_handle: cx.focus_handle(),
            omnibar,
            thumbs,
            active_fetch: None,
        };
        shell.start_download_event_listener(cx);
        shell.load_feed(FeedCategory::Trending, false, cx);
        shell
    }

    pub fn navigate(&mut self, route: Route, cx: &mut Context<Self>) {
        self.state.route = route;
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
            RouteIntent::ExternalMediaUrl { url, .. } => {
                self.navigate(Route::ExternalUrl { url }, cx)
            }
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

    #[allow(dead_code)] // Wired to views in Tasks 9.2+.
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

    pub fn open_playlist(&mut self, playlist_id: String, cx: &mut Context<Self>) {
        self.cancel_active_fetch();
        self.state.route = Route::Playlist {
            playlist_id: playlist_id.clone(),
        };
        self.state.playlist = LoadState::Loading;
        self.state.playlist_cursor = None;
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

    pub fn open_watch(&mut self, video_id: String, cx: &mut Context<Self>) {
        // Full watch metadata fetch is wired in Phase 10.
        self.navigate(Route::Watch { video_id }, cx);
    }

    #[allow(dead_code)] // Wired to views in Tasks 9.2+.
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

    #[allow(dead_code)] // Wired to views in Tasks 9.2+.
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

    #[allow(dead_code)] // Wired to views in Tasks 9.2+.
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

    fn render_stage(&self, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let strings = *Strings::global(cx);
        let categories = strings.categories;
        let mut chips = div().flex().flex_wrap().gap(px(SP_SM));
        for (index, label) in categories.iter().enumerate() {
            chips = chips.child(
                div()
                    .px(px(SP_MD))
                    .py(px(SP_SM))
                    .rounded(px(999.))
                    .text_size(px(TEXT_BASE))
                    .when(index == 0, |el| {
                        el.bg(crate::ui::components::topbar::brand_gradient(theme))
                            .text_color(theme.on_primary)
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                    })
                    .when(index != 0, |el| {
                        el.bg(theme.card)
                            .border_1()
                            .border_color(theme.border)
                            .text_color(theme.text_secondary)
                    })
                    .child(*label),
            );
        }
        let mut cards = div().flex().flex_wrap().gap(px(SP_LG));
        for _ in 0..6 {
            cards = cards.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(SP_SM))
                    .w(px(300.))
                    .child(
                        div()
                            .w_full()
                            .h(px(169.))
                            .rounded(px(crate::theme::RADIUS_MD))
                            .bg(theme.thumb)
                            .border_1()
                            .border_color(theme.border)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(crate::ui::icons::icon(
                                crate::ui::icons::Icon::Play,
                                36.,
                                theme.text_muted,
                            )),
                    )
                    .child(
                        div()
                            .h(px(14.))
                            .w(px(260.))
                            .rounded(px(7.))
                            .bg(theme.card_hover),
                    )
                    .child(div().h(px(12.)).w(px(160.)).rounded(px(6.)).bg(theme.card)),
            );
        }
        let _ = cx;
        div()
            .flex()
            .flex_col()
            .gap(px(SP_LG))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(SP_SM))
                    .child(
                        div()
                            .text_size(px(TEXT_XL))
                            .font_weight(gpui::FontWeight::BOLD)
                            .child(self.stage_label(&strings)),
                    )
                    .child(
                        div()
                            .text_size(px(TEXT_LG))
                            .text_color(theme.text_muted)
                            .child(strings.stage_coming),
                    ),
            )
            .child(chips)
            .child(cards)
    }

    fn stage_label(&self, strings: &Strings) -> String {
        match &self.state.route {
            Route::Home => strings.stage_home(),
            Route::Search { query } => strings.stage_search(query),
            Route::Watch { video_id } => strings.stage_watch(video_id),
            Route::ExternalUrl { url } => strings.stage_external(url),
            Route::Channel { channel_ref } => strings.stage_channel(channel_ref),
            Route::Playlist { playlist_id } => strings.stage_playlist(playlist_id),
            Route::Downloads => strings.stage_downloads(),
            Route::Library => strings.stage_library(),
            Route::Settings => strings.stage_settings(),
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
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *Theme::global(cx);
        let mut root = div()
            .id("app-shell")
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
            .child(render_topbar(self.omnibar.clone(), theme, cx));
        if !self.state.toolchain.all_ready() {
            root = root.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(SP_LG))
                    .py(px(SP_SM))
                    .bg(theme.badge)
                    .text_size(px(TEXT_BASE))
                    .text_color(theme.text_primary)
                    .child(Strings::global(cx).setup_banner)
                    .child(
                        div()
                            .id("setup-banner-button")
                            .px(px(SP_MD))
                            .py(px(SP_SM))
                            .rounded(px(RADIUS_SM))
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
                        .p(px(SP_LG))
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
                    .bg(theme.surface)
                    .border_t_1()
                    .border_color(color)
                    .text_size(px(TEXT_BASE))
                    .child(toast.message)
                    .child(
                        div()
                            .id("toast-dismiss")
                            .px(px(SP_MD))
                            .cursor_pointer()
                            .text_color(theme.text_secondary)
                            .on_click(cx.listener(|shell, _event, _window, cx| {
                                shell.state.toast = None;
                                cx.notify();
                            }))
                            .child("✕"),
                    ),
            );
        }
        root
    }
}
