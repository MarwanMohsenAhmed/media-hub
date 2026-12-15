//! Application shell: omni-bar routing, download event
//! listening with persistence, and the 3-zone layout (top bar,
//! sidebar + stage, toast). Stage views are placeholders until
//! Phases 9-11 fill each one in.

use gpui::{Context, Entity, FocusHandle, Focusable, Window, actions, div, prelude::*, px};
use mh_downloader::types::DownloadJob;
use mh_router::RouteIntent;
use mh_storage::now_epoch;
use mh_storage::types::StoredDownload;

use crate::bridge::TokioBridge;
use crate::engines::Engines;
use crate::state::{Route, Toast, ToastKind, UiState};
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
    #[allow(dead_code)] // Consumed by feed/search cards in Phase 9.
    pub thumbs: ThumbCacheEntity,
    #[allow(dead_code)] // Superseded-fetch cancellation for Phases 9-11.
    active_fetch: Option<tokio::task::AbortHandle>,
}

impl Focusable for AppShell {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl AppShell {
    pub fn new(state: UiState, cx: &mut Context<Self>) -> Self {
        let omnibar = cx.new(|cx| TextInput::new("Search YouTube or paste any link...", "", cx));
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
        self.state.toast = Some(Toast {
            kind: ToastKind::Info,
            message: "Refresh arrives with the Home feed.".to_string(),
        });
        cx.notify();
    }

    pub fn submit_omnibar(&mut self, cx: &mut Context<Self>) {
        let raw = self.omnibar.read(cx).value().to_string();
        self.route_omnibar(raw, cx);
    }

    fn route_omnibar(&mut self, raw: String, cx: &mut Context<Self>) {
        let route = match mh_router::classify(&raw) {
            RouteIntent::YouTubeVideo { video_id, .. } => Route::Watch { video_id },
            RouteIntent::YouTubePlaylist { playlist_id, .. } => Route::Playlist { playlist_id },
            RouteIntent::YouTubeChannel { channel_ref, .. } => Route::Channel { channel_ref },
            RouteIntent::ExternalMediaUrl { url, .. } => Route::ExternalUrl { url },
            RouteIntent::SearchQuery(query) => Route::Search { query },
            RouteIntent::Empty => return,
        };
        self.navigate(route, cx);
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

    fn stage_label(&self) -> String {
        match &self.state.route {
            Route::Home => "Home feed arrives in Phase 9.".to_string(),
            Route::Search { query } => format!("Search results for “{query}” arrive in Phase 9."),
            Route::Watch { video_id } => format!("Watch {video_id} arrives in Phase 10."),
            Route::ExternalUrl { url } => format!("Download options for {url} arrive in Phase 10."),
            Route::Channel { channel_ref } => {
                format!("Channel {channel_ref} arrives in Phase 10.")
            }
            Route::Playlist { playlist_id } => {
                format!("Playlist {playlist_id} arrives in Phase 10.")
            }
            Route::Downloads => "Downloads arrive in Phase 11.".to_string(),
            Route::Library => "Library arrives in Phase 11.".to_string(),
            Route::Settings => "Settings arrive in Phase 11.".to_string(),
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
            .bg(theme.canvas_bg)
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
                    .bg(theme.badge_bg)
                    .text_size(px(TEXT_BASE))
                    .text_color(theme.text_primary)
                    .child(
                        "MediaHub needs yt-dlp and FFmpeg to download. Set them up in one click.",
                    )
                    .child(
                        div()
                            .id("setup-banner-button")
                            .px(px(SP_MD))
                            .py(px(SP_SM))
                            .rounded(px(RADIUS_SM))
                            .bg(theme.accent)
                            .text_color(theme.accent_text)
                            .cursor_pointer()
                            .hover(|el| el.bg(theme.accent_hover))
                            .on_click(cx.listener(|shell, _event, _window, cx| {
                                shell.navigate(Route::Settings, cx);
                            }))
                            .child("Set up now"),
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
                        .child(
                            div()
                                .text_size(px(TEXT_XL))
                                .child(self.stage_label()),
                        )
                        .child(
                            div()
                                .text_size(px(TEXT_LG))
                                .text_color(theme.text_muted)
                                .child("Phase 8 shell: navigation, omni-bar, and live download state are wired."),
                        ),
                ),
        );
        if let Some(toast) = self.state.toast.clone() {
            let color = match toast.kind {
                ToastKind::Info => theme.accent,
                ToastKind::Success => theme.status_active,
                ToastKind::Error => theme.status_error,
            };
            root = root.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(SP_LG))
                    .py(px(SP_SM))
                    .bg(theme.surface_bg)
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
