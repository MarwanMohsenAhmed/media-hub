use core_storage::StorageService;
use core_types::{AppRoute, InspectorMode, MediaPlatform, VideoItem};
use gpui::{AnyElement, Context, MouseButton, SharedString, Window, div, prelude::*, px, rgb};

use crate::bridge::TokioBridge;
use crate::state::{LoadState, StorageGlobal, ToastKind, ViewMode};
use crate::theme::{RADIUS_LG, RADIUS_MD, RADIUS_SM, SP_LG, SP_MD, SP_SM, SP_XL, TEXT_BASE, TEXT_LG, TEXT_SM, TEXT_XL, TEXT_XS, Theme};
use crate::ui::shell::AppShell;
use crate::ui::views::browser::render_browser_view;
use crate::ui::views::channel::render_channel_view;
use crate::ui::views::downloads::render_downloads_view;
use crate::ui::views::home::render_home_view;
use crate::ui::views::library::render_library_view;
use crate::ui::views::playlist::render_playlist_view;
use crate::ui::views::search::render_search_view;
use crate::ui::views::settings::render_settings_view;
use crate::ui::views::watch::render_watch_view;
use crate::ui::views::{
    ThumbRounding, VideoGridLayout, download_status_for_video, render_cached_thumbnail,
    render_cached_thumbnail_rounded, render_error_card, render_video_card_sized,
    render_video_list_row, render_view_mode_toggle,
};

impl AppShell {
    pub(crate) fn render_main_stage(&mut self, theme: Theme, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let route = self.nav.read(cx).route.clone();
        let is_narrow = window.viewport_size().width < px(680.0);

        if window.is_fullscreen() {
            if let AppRoute::Watch(ref video_id) = route {
                return div()
                    .id("main-stage")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .size_full()
                    .overflow_hidden()
                    .bg(gpui::rgb(0x000000))
                    .child(render_watch_view(self, video_id, theme, window, cx));
            }
        }

        // Virtualized `uniform_list` routes own their viewport height directly (no outer scroll wrapper).
        match route {
            AppRoute::Home => div()
                .id("main-stage")
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .overflow_hidden()
                .bg(theme.canvas_bg)
                .child(render_home_view(self, window, cx)),
            AppRoute::Search(ref q) => div()
                .id("main-stage")
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .overflow_hidden()
                .bg(theme.canvas_bg)
                .child(render_search_view(self, q, window, cx)),
            AppRoute::Channel(ref cid) => div()
                .id("main-stage")
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .overflow_hidden()
                .bg(theme.canvas_bg)
                .child(render_channel_view(self, cid, window, cx)),
            AppRoute::Playlist(ref pid) => div()
                .id("main-stage")
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .overflow_hidden()
                .bg(theme.canvas_bg)
                .child(render_playlist_view(self, pid, window, cx)),
            AppRoute::Browser => div()
                .id("main-stage")
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .overflow_hidden()
                .bg(theme.canvas_bg)
                .child(render_browser_view(self, theme, window, cx)),
            other_route => div()
                .id("main-stage-shell")
                .flex()
                .flex_row()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .bg(theme.canvas_bg)
                .child(
                    div()
                        .id("main-stage")
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(&self.main_stage_scroll)
                        .p(px(if is_narrow { SP_MD } else { SP_XL }))
                        .gap(px(SP_LG))
                        .child(match other_route {
                            AppRoute::Subscriptions => {
                                self.render_subscriptions_view(theme, window, cx)
                                    .into_any_element()
                            }
                            AppRoute::WatchLater => {
                                self.render_watch_later_view(theme, window, cx)
                                    .into_any_element()
                            }
                            AppRoute::Browser => self.render_browser_view(theme, cx).into_any_element(),
                            AppRoute::Watch(video_id) => {
                                render_watch_view(self, &video_id, theme, window, cx)
                            }
                            AppRoute::Downloads => {
                                render_downloads_view(self, theme, window, cx)
                            }
                            AppRoute::Library => {
                                render_library_view(self, theme, window, cx)
                            }
                            AppRoute::Settings => {
                                render_settings_view(self, theme, window, cx).into_any_element()
                            }
                            other => self.render_generic_route_view(&other, theme).into_any_element(),
                        }),
                )
                .child(self.render_vertical_scrollbar(
                    "main-stage-scrollbar",
                    self.main_stage_scroll.clone(),
                    theme,
                    cx,
                )),
        }
    }

    pub(crate) fn render_watch_later_view(
        &mut self,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let items = self.library.read(cx).watch_later.clone();
        let view_mode = self.watch_later_view_mode;

        div()
            .flex()
            .flex_col()
            .gap(px(SP_LG))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(SP_MD))
                    .child(
                        div()
                            .text_size(px(TEXT_XL))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(theme.text_primary)
                            .child(format!("Watch Later ({})", items.len())),
                    )
                    .child(render_view_mode_toggle(
                        "wl",
                        view_mode,
                        |this, next, cx| {
                            this.watch_later_view_mode = next;
                            cx.notify();
                        },
                        cx,
                    )),
            )
            .child(if items.is_empty() {
                self.render_empty_state(
                    "No videos saved to Watch Later",
                    "Click '+ Later' on any video card in Home to bookmark it into SQLite.",
                    theme,
                )
                .into_any_element()
            } else if view_mode == ViewMode::Grid {
                let (sidebar_collapsed, inspector_open) = {
                    let nav = self.nav.read(cx);
                    (nav.sidebar_collapsed, nav.inspector.is_open())
                };
                let layout =
                    VideoGridLayout::from_window(window, sidebar_collapsed, inspector_open, 72.0);
                let mut rows: Vec<AnyElement> = Vec::new();
                for chunk in items.chunks(layout.cols) {
                    let mut cols: Vec<AnyElement> = Vec::with_capacity(layout.cols);
                    for video in chunk {
                        let dl_status = download_status_for_video(self, video, cx);
                        cols.push(render_video_card_sized(
                            self,
                            video,
                            "wl-card",
                            layout.thumb_height,
                            dl_status,
                            theme,
                            cx,
                        ));
                    }
                    while cols.len() < layout.cols {
                        cols.push(div().flex_1().min_w_0().into_any_element());
                    }
                    rows.push(
                        div()
                            .w_full()
                            .flex()
                            .flex_row()
                            .gap(px(layout.gap))
                            .children(cols)
                            .into_any_element(),
                    );
                }
                div()
                    .flex()
                    .flex_col()
                    .gap(px(layout.gap))
                    .children(rows)
                    .into_any_element()
            } else {
                let mut rows = Vec::with_capacity(items.len());
                for (i, video) in items.iter().enumerate() {
                    rows.push(render_video_list_row(self, video, "wl-list", i, cx));
                }
                div()
                    .flex()
                    .flex_col()
                    .children(rows)
                    .into_any_element()
            })
    }

    pub(crate) fn render_subscriptions_view(
        &mut self,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let subs = self.library.read(cx).subscriptions.clone();
        let view_mode = self.subscriptions_view_mode;

        div()
            .flex()
            .flex_col()
            .gap(px(SP_LG))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(SP_MD))
                    .child(
                        div()
                            .text_size(px(TEXT_XL))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(theme.text_primary)
                            .child(format!("Subscriptions ({})", subs.len())),
                    )
                    .child(render_view_mode_toggle(
                        "subs",
                        view_mode,
                        |this, next, cx| {
                            this.subscriptions_view_mode = next;
                            cx.notify();
                        },
                        cx,
                    )),
            )
            .child(if subs.is_empty() {
                self.render_empty_state(
                    "No channel subscriptions yet",
                    "Open any video in Watch view and click 'Subscribe' to persist channels in SQLite.",
                    theme,
                )
                .into_any_element()
            } else if view_mode == ViewMode::Grid {
                let (sidebar_collapsed, inspector_open) = {
                    let nav = self.nav.read(cx);
                    (nav.sidebar_collapsed, nav.inspector.is_open())
                };
                let layout =
                    VideoGridLayout::from_window(window, sidebar_collapsed, inspector_open, 72.0);
                let mut rows: Vec<AnyElement> = Vec::new();
                for (row_idx, chunk) in subs.chunks(layout.cols).enumerate() {
                    let mut cols: Vec<AnyElement> = Vec::with_capacity(layout.cols);
                    for (offset, sub) in chunk.iter().enumerate() {
                        let i = row_idx * layout.cols + offset;
                        let cid = sub.channel_id.clone();
                        let open_cid = sub.channel_id.clone();
                        let cname = sub.channel_name.clone();
                        let avatar_el = if !sub.avatar_url.is_empty() {
                            div()
                                .w(px(64.0))
                                .h(px(64.0))
                                .rounded(px(999.0))
                                .overflow_hidden()
                                .child(render_cached_thumbnail_rounded(
                                    self,
                                    &sub.avatar_url,
                                    64.0,
                                    None,
                                    ThumbRounding::All(999.0),
                                    cx,
                                ))
                                .into_any_element()
                        } else {
                            let initial = sub
                                .channel_name
                                .chars()
                                .find(|c| !c.is_whitespace())
                                .map(|c| c.to_uppercase().to_string())
                                .unwrap_or_else(|| "C".to_string());
                            div()
                                .w(px(64.0))
                                .h(px(64.0))
                                .rounded(px(999.0))
                                .bg(theme.badge_bg)
                                .border_1()
                                .border_color(theme.border)
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(TEXT_LG))
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(theme.text_primary)
                                .child(initial)
                                .into_any_element()
                        };

                        cols.push(
                            div()
                                .flex_1()
                                .min_w_0()
                                .p(px(SP_MD))
                                .rounded(px(RADIUS_LG))
                                .bg(theme.card_bg)
                                .border_1()
                                .border_color(theme.border)
                                .hover(move |s| s.border_color(theme.accent).bg(theme.card_hover_bg))
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap(px(SP_SM))
                                .child(avatar_el)
                                .child(
                                    div()
                                        .w_full()
                                        .text_center()
                                        .overflow_hidden()
                                        .truncate()
                                        .text_size(px(TEXT_BASE))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(theme.text_primary)
                                        .child(sub.channel_name.clone()),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .text_center()
                                        .overflow_hidden()
                                        .truncate()
                                        .text_size(px(TEXT_XS))
                                        .text_color(theme.text_muted)
                                        .child(sub.channel_url.clone()),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .id(SharedString::from(format!("sub-grid-open-{i}")))
                                                .flex_1()
                                                .h(px(30.0))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .rounded(px(RADIUS_SM))
                                                .bg(theme.accent)
                                                .hover(move |s| s.bg(theme.accent_hover))
                                                .cursor_pointer()
                                                .text_size(px(TEXT_XS))
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(theme.accent_text)
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _, _, cx| {
                                                        this.open_channel(open_cid.clone(), cx);
                                                    }),
                                                )
                                                .child("Open"),
                                        )
                                        .child(
                                            div()
                                                .id(SharedString::from(format!("sub-grid-rm-{i}")))
                                                .px(px(10.0))
                                                .h(px(30.0))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .rounded(px(RADIUS_SM))
                                                .bg(theme.surface_bg)
                                                .border_1()
                                                .border_color(theme.border)
                                                .cursor_pointer()
                                                .text_size(px(TEXT_XS))
                                                .text_color(theme.status_error)
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _, _, cx| {
                                                        let cid_inner = cid.clone();
                                                        let cname_inner = cname.clone();
                                                        this.library.update(cx, |lib, cx| {
                                                            lib.remove_subscription(&cid_inner, cx);
                                                        });
                                                        let storage = StorageGlobal::global(cx);
                                                        TokioBridge::spawn_for_entity(
                                                            cx,
                                                            async move {
                                                                storage
                                                                    .remove_subscription(&cid_inner)
                                                                    .await
                                                            },
                                                            move |shell, _, cx| {
                                                                shell.push_auto_toast(
                                                                    format!(
                                                                        "Unsubscribed from {cname_inner}"
                                                                    ),
                                                                    ToastKind::Info,
                                                                    cx,
                                                                );
                                                            },
                                                        );
                                                    }),
                                                )
                                                .child("Unsub"),
                                        ),
                                )
                                .into_any_element(),
                        );
                    }
                    while cols.len() < layout.cols {
                        cols.push(div().flex_1().min_w_0().into_any_element());
                    }
                    rows.push(
                        div()
                            .w_full()
                            .flex()
                            .flex_row()
                            .gap(px(layout.gap))
                            .children(cols)
                            .into_any_element(),
                    );
                }
                div()
                    .flex()
                    .flex_col()
                    .gap(px(layout.gap))
                    .children(rows)
                    .into_any_element()
            } else {
                let mut rows = Vec::with_capacity(subs.len());
                for (i, sub) in subs.into_iter().enumerate() {
                    let cid = sub.channel_id.clone();
                    let cname = sub.channel_name.clone();
                    rows.push(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .p(px(SP_MD))
                            .rounded(px(RADIUS_MD))
                            .bg(theme.card_bg)
                            .border_1()
                            .border_color(theme.border)
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child({
                                        let open_cid = sub.channel_id.clone();
                                        div()
                                            .id(SharedString::from(format!("sub-open-{i}")))
                                            .text_size(px(TEXT_BASE))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(theme.accent)
                                            .hover(move |s| s.text_color(theme.accent_hover))
                                            .cursor_pointer()
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    this.open_channel(open_cid.clone(), cx);
                                                }),
                                            )
                                            .child(sub.channel_name)
                                    })
                                    .child(
                                        div()
                                            .text_size(px(TEXT_XS))
                                            .text_color(theme.text_secondary)
                                            .child(sub.channel_url),
                                    ),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("sub-rm-{i}")))
                                    .px(px(10.0))
                                    .h(px(30.0))
                                    .flex()
                                    .items_center()
                                    .rounded(px(RADIUS_SM))
                                    .bg(theme.surface_bg)
                                    .border_1()
                                    .border_color(theme.border)
                                    .cursor_pointer()
                                    .text_size(px(TEXT_XS))
                                    .text_color(theme.status_error)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            let cid_inner = cid.clone();
                                            let cname_inner = cname.clone();
                                            this.library.update(cx, |lib, cx| {
                                                lib.remove_subscription(&cid_inner, cx);
                                            });
                                            let storage = StorageGlobal::global(cx);
                                            TokioBridge::spawn_for_entity(
                                                cx,
                                                async move {
                                                    storage.remove_subscription(&cid_inner).await
                                                },
                                                move |shell, _, cx| {
                                                    shell.push_auto_toast(
                                                        format!("Unsubscribed from {cname_inner}"),
                                                        ToastKind::Info,
                                                        cx,
                                                    );
                                                },
                                            );
                                        }),
                                    )
                                    .child("Unsubscribe"),
                            ),
                    );
                }
                div()
                    .flex()
                    .flex_col()
                    .gap(px(SP_SM))
                    .children(rows)
                    .into_any_element()
            })
    }

    pub(crate) fn render_browser_view(&self, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let browser_url = self.nav.read(cx).browser_url.clone();
        let detected_count = self.detected_media.len();

        div()
            .flex()
            .flex_col()
            .flex_1()
            .gap(px(SP_LG))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .p(px(SP_MD))
                    .rounded(px(RADIUS_MD))
                    .bg(theme.surface_bg)
                    .border_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(SP_SM))
                            .child(
                                div()
                                    .px(px(8.0))
                                    .py(px(3.0))
                                    .rounded(px(RADIUS_SM))
                                    .bg(theme.badge_bg)
                                    .text_size(px(TEXT_XS))
                                    .text_color(theme.text_secondary)
                                    .child("WEBVIEW HOST"),
                            )
                            .child(
                                div()
                                    .text_size(px(TEXT_SM))
                                    .text_color(theme.text_primary)
                                    .child(browser_url),
                            ),
                    )
                    .child(
                        div()
                            .id("btn-detected-media-badge")
                            .px(px(SP_MD))
                            .h(px(32.0))
                            .flex()
                            .items_center()
                            .gap(px(SP_SM))
                            .rounded(px(RADIUS_SM))
                            .bg(theme.accent)
                            .hover(|s| s.bg(theme.accent_hover))
                            .cursor_pointer()
                            .text_size(px(TEXT_SM))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(theme.accent_text)
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.nav.update(cx, |nav, cx| {
                                        nav.set_inspector(InspectorMode::MediaSniffer, cx);
                                    });
                                }),
                            )
                            .child(format!("Detected Media ({detected_count})")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(360.0))
                    .items_center()
                    .justify_center()
                    .gap(px(SP_SM))
                    .rounded(px(RADIUS_LG))
                    .bg(theme.card_bg)
                    .border_1()
                    .border_color(theme.border)
                    .p(px(SP_XL))
                    .child(
                        div()
                            .text_size(px(TEXT_LG))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(theme.text_primary)
                            .child("Universal Browser Viewport (Phase 6 WebView Placeholder)"),
                    )
                    .child(
                        div()
                            .text_size(px(TEXT_SM))
                            .text_color(theme.text_secondary)
                            .child("Clicking 'Detected Media (2)' docks the Right Inspector Drawer as a flex sibling, preventing WebView2 airspace overlap."),
                    ),
            )
    }

    #[allow(dead_code)]
    pub(crate) fn render_watch_view(
        &mut self,
        video_id: &str,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (watch_state, details_opt) = {
            let feed = self.feed.read(cx);
            (feed.watch_state.clone(), feed.watch_details.clone())
        };

        let video = details_opt
            .as_ref()
            .filter(|d| d.item.id == video_id)
            .map(|d| d.item.clone())
            .or_else(|| {
                self.feed
                    .read(cx)
                    .home_videos
                    .iter()
                    .find(|v| v.id == video_id)
                    .cloned()
            })
            .or_else(|| self.nav.read(cx).mini_player_video.clone())
            .unwrap_or_else(|| VideoItem {
                id: video_id.to_string(),
                title: format!("YouTube Video ({video_id})"),
                channel_name: "YouTube".to_string(),
                channel_id: String::new(),
                thumbnail_url: format!("https://i.ytimg.com/vi/{video_id}/hqdefault.jpg"),
                duration_secs: 0,
                views_text: "Loading...".to_string(),
                published_text: String::new(),
                source_url: format!("https://www.youtube.com/watch?v={video_id}"),
                platform: MediaPlatform::YouTube,
            });

        let is_subbed = self.library.read(cx).is_subscribed(&video.channel_id);
        let video_for_sub = video.clone();
        let video_for_picker = video.clone();
        let chan_id = video.channel_id.clone();

        let thumb_preview = render_cached_thumbnail(
            self,
            &video.thumbnail_url,
            320.0,
            Some(video.formatted_duration()),
            cx,
        );

        let desc_text = details_opt
            .as_ref()
            .map(|d| d.description.chars().take(400).collect::<String>())
            .unwrap_or_default();
        let likes_meta = details_opt
            .as_ref()
            .and_then(|d| d.likes_text.clone())
            .unwrap_or_default();
        let related_items = details_opt
            .as_ref()
            .map(|d| d.related.iter().take(6).cloned().collect::<Vec<_>>())
            .unwrap_or_default();

        let mut root = div()
            .flex()
            .flex_col()
            .gap(px(SP_LG))
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(px(320.0))
                    .rounded(px(RADIUS_LG))
                    .overflow_hidden()
                    .border_1()
                    .border_color(theme.border)
                    .child(thumb_preview)
                    .child(
                        div()
                            .absolute()
                            .bottom(px(12.0))
                            .left(px(12.0))
                            .px(px(10.0))
                            .py(px(4.0))
                            .rounded(px(RADIUS_SM))
                            .bg(rgb(0x0B0D12))
                            .text_size(px(TEXT_XS))
                            .text_color(rgb(0xFFFFFF))
                            .child("Native Video Player arrives in Phase 5 · Live metadata & formats ready"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .p(px(SP_LG))
                    .rounded(px(RADIUS_MD))
                    .bg(theme.card_bg)
                    .border_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(px(TEXT_LG))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(theme.text_primary)
                                    .child(video.title),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .id("watch-chan-link")
                                            .text_size(px(TEXT_SM))
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(theme.accent)
                                            .cursor_pointer()
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    if !chan_id.is_empty() {
                                                        this.open_channel(chan_id.clone(), cx);
                                                    }
                                                }),
                                            )
                                            .child(video.channel_name),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(TEXT_SM))
                                            .text_color(theme.text_secondary)
                                            .child(if likes_meta.is_empty() {
                                                format!("· {} · {}", video.views_text, video.published_text)
                                            } else {
                                                format!(
                                                    "· {} · {} · {}",
                                                    video.views_text, likes_meta, video.published_text
                                                )
                                            }),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(SP_SM))
                            .child(
                                div()
                                    .id("btn-watch-subscribe")
                                    .px(px(SP_MD))
                                    .h(px(34.0))
                                    .flex()
                                    .items_center()
                                    .rounded(px(RADIUS_SM))
                                    .bg(if is_subbed {
                                        theme.status_active
                                    } else {
                                        theme.surface_bg
                                    })
                                    .border_1()
                                    .border_color(if is_subbed {
                                        theme.status_active
                                    } else {
                                        theme.border
                                    })
                                    .cursor_pointer()
                                    .text_size(px(TEXT_SM))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(if is_subbed {
                                        theme.accent_text
                                    } else {
                                        theme.text_primary
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            this.toggle_subscription(&video_for_sub, cx);
                                        }),
                                    )
                                    .child(if is_subbed { "✓ Subscribed" } else { "+ Subscribe" }),
                            )
                            .child(
                                div()
                                    .id("btn-watch-download")
                                    .px(px(SP_MD))
                                    .h(px(34.0))
                                    .flex()
                                    .items_center()
                                    .rounded(px(RADIUS_SM))
                                    .bg(theme.accent)
                                    .hover(|s| s.bg(theme.accent_hover))
                                    .cursor_pointer()
                                    .text_size(px(TEXT_SM))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(theme.accent_text)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            this.open_format_picker(video_for_picker.clone(), cx);
                                        }),
                                    )
                                    .child("↓ Download Formats"),
                            ),
                    ),
            );

        if let LoadState::Error(err) = watch_state {
            let vid_retry = video_id.to_string();
            root = root.child(render_error_card(
                "Could not load full video details",
                err,
                "watch-retry-btn",
                move |this, cx| this.load_watch_details(vid_retry.clone(), true, cx),
                cx,
            ));
        } else if !desc_text.is_empty() {
            root = root.child(
                div()
                    .p(px(SP_MD))
                    .rounded(px(RADIUS_MD))
                    .bg(theme.card_bg)
                    .border_1()
                    .border_color(theme.border)
                    .text_size(px(TEXT_SM))
                    .text_color(theme.text_secondary)
                    .child(desc_text),
            );
        }

        if !related_items.is_empty() {
            let mut rel_rows = Vec::with_capacity(related_items.len());
            for (idx, rel) in related_items.into_iter().enumerate() {
                let rel_watch = rel.clone();
                let rel_dl = rel.clone();
                let rel_dur = rel.formatted_duration();
                rel_rows.push(
                    div()
                        .id(("watch-rel", idx))
                        .p(px(SP_SM))
                        .rounded(px(RADIUS_SM))
                        .bg(theme.card_bg)
                        .border_1()
                        .border_color(theme.border)
                        .hover(move |s| s.border_color(theme.accent))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(SP_MD))
                        .child(
                            div()
                                .id(("watch-rel-open", idx))
                                .flex_1()
                                .min_w_0()
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        this.open_watch_video(rel_watch.clone(), cx);
                                    }),
                                )
                                .child(
                                    div()
                                        .text_size(px(TEXT_SM))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(theme.text_primary)
                                        .child(rel.title),
                                )
                                .child(
                                    div()
                                        .text_size(px(TEXT_XS))
                                        .text_color(theme.text_muted)
                                        .child(format!(
                                            "{} · {} · {}",
                                            rel.channel_name,
                                            rel.views_text,
                                            rel_dur
                                        )),
                                ),
                        )
                        .child(
                            div()
                                .id(("watch-rel-dl", idx))
                                .px(px(10.0))
                                .py(px(5.0))
                                .rounded(px(RADIUS_SM))
                                .bg(theme.accent)
                                .text_size(px(TEXT_XS))
                                .text_color(theme.accent_text)
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        this.handle_quick_download(rel_dl.clone(), cx);
                                    }),
                                )
                                .child("↓"),
                        ),
                );
            }

            root = root.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(SP_SM))
                    .child(
                        div()
                            .text_size(px(TEXT_BASE))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(theme.text_primary)
                            .child("Related Videos"),
                    )
                    .children(rel_rows),
            );
        }

        root
    }

    pub(crate) fn render_empty_state(
        &self,
        title: &'static str,
        subtitle: &'static str,
        theme: Theme,
    ) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(SP_SM))
            .p(px(SP_XL * 1.5))
            .rounded(px(RADIUS_LG))
            .bg(theme.card_bg)
            .border_1()
            .border_color(theme.border)
            .child(
                div()
                    .text_size(px(TEXT_LG))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child(title),
            )
            .child(
                div()
                    .text_size(px(TEXT_SM))
                    .text_color(theme.text_secondary)
                    .child(subtitle),
            )
    }

    pub(crate) fn render_generic_route_view(&self, route: &AppRoute, theme: Theme) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap(px(SP_MD))
            .p(px(SP_XL))
            .rounded(px(RADIUS_LG))
            .bg(theme.card_bg)
            .border_1()
            .border_color(theme.border)
            .child(
                div()
                    .text_size(px(TEXT_XL))
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(theme.text_primary)
                    .child(route.title()),
            )
            .child(
                div()
                    .text_size(px(TEXT_BASE))
                    .text_color(theme.text_secondary)
                    .child("Styled route placeholder — ready to connect to YouTube / local media services in upcoming phases."),
            )
    }

    // --- Zone 4: Docked Contextual Inspector Drawer (340px, flex sibling) ---

}
