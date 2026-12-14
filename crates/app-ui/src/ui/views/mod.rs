pub mod browser;
pub mod channel;
pub mod downloads;
pub mod home;
pub mod library;
pub mod playlist;
pub mod search;
pub mod settings;
pub mod watch;

use std::sync::Arc;
use std::time::Duration;

use core_types::{AppRoute, DownloadStatus, VideoItem};
use gpui::{
    Animation, AnimationExt, AnyElement, App, Context, FontWeight, MouseButton, ObjectFit,
    SharedString, Window, div, img, prelude::*, pulsating_between, px, rgba,
};

use crate::state::ViewMode;
use crate::theme::{
    RADIUS_LG, RADIUS_MD, RADIUS_SM, SP_MD, SP_SM, SP_XS, TEXT_BASE, TEXT_SM, TEXT_XS, Theme,
};
use crate::thumbnails::ThumbnailState;
use crate::ui::icons::{Icon, svg_icon};
use crate::ui::shell::AppShell;

/// Computed responsive grid geometry targeting ~290–360px wide cards with true 16:9 thumbnails.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VideoGridLayout {
    pub cols: usize,
    pub col_w: f32,
    pub thumb_height: f32,
    pub gap: f32,
}

impl VideoGridLayout {
    pub fn from_available_width(available_w: f32) -> Self {
        let cols: usize = if available_w < 520.0 {
            1
        } else if available_w < 840.0 {
            2
        } else if available_w < 1200.0 {
            3
        } else if available_w < 1560.0 {
            4
        } else {
            5
        };
        let gap = 16.0;
        let total_gaps = gap * (cols.saturating_sub(1) as f32);
        let col_w = ((available_w - total_gaps) / (cols as f32)).max(220.0);
        let thumb_height = (col_w * 9.0 / 16.0).round().clamp(136.0, 224.0);
        Self {
            cols,
            col_w,
            thumb_height,
            gap,
        }
    }

    pub fn from_window(
        window: &Window,
        sidebar_collapsed: bool,
        inspector_open: bool,
        horizontal_pad: f32,
    ) -> Self {
        let viewport_w: f32 = window.viewport_size().width.into();
        let sidebar_w = if sidebar_collapsed { 64.0 } else { 228.0 };
        let inspector_w = if inspector_open { 340.0 } else { 0.0 };
        let available_w = (viewport_w - sidebar_w - inspector_w - horizontal_pad).max(260.0);
        Self::from_available_width(available_w)
    }
}

/// Corner-rounding mode applied directly to `gpui::img` and its container/skeleton.
#[derive(Debug, Clone, Copy, PartialEq)]
#[allow(dead_code)]
pub enum ThumbRounding {
    None,
    All(f32),
    Top(f32),
}

/// Renders a non-blocking cached thumbnail with `gpui::img(path)` rounded to `RADIUS_SM`.
pub fn render_cached_thumbnail(
    shell: &mut AppShell,
    url: &str,
    height_px: f32,
    duration_badge: Option<String>,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    render_cached_thumbnail_rounded(
        shell,
        url,
        height_px,
        duration_badge,
        ThumbRounding::All(RADIUS_SM),
        cx,
    )
}

/// Renders a non-blocking cached thumbnail with explicit corner rounding on `gpui::img`.
pub fn render_cached_thumbnail_rounded(
    shell: &mut AppShell,
    url: &str,
    height_px: f32,
    duration_badge: Option<String>,
    rounding: ThumbRounding,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let t = *Theme::global(cx);
    let state = shell
        .thumbs
        .update(cx, |cache, cx| cache.get_or_request(url, cx));

    let apply_rounding = |el: gpui::Div| -> gpui::Div {
        match rounding {
            ThumbRounding::None => el,
            ThumbRounding::All(r) => el.rounded(px(r)),
            ThumbRounding::Top(r) => el.rounded_t(px(r)),
        }
    };

    let mut container = apply_rounding(
        div()
            .relative()
            .w_full()
            .h(px(height_px))
            .bg(t.thumb_bg)
            .overflow_hidden()
            .flex()
            .items_center()
            .justify_center(),
    );

    match state {
        ThumbnailState::Ready(path) => {
            let mut image = img(path).size_full().object_fit(ObjectFit::Cover);
            image = match rounding {
                ThumbRounding::None => image,
                ThumbRounding::All(r) => image.rounded(px(r)),
                ThumbRounding::Top(r) => image.rounded_t(px(r)),
            };
            container = container.child(image);
        }
        ThumbnailState::Loading => {
            let pulse_id: SharedString = format!("thumb-skel-{url}").into();
            let skel = apply_rounding(
                div()
                    .size_full()
                    .bg(t.badge_bg)
                    .flex()
                    .items_center()
                    .justify_center(),
            );
            container = container.child(
                skel.with_animation(
                    pulse_id,
                    Animation::new(Duration::from_millis(1100))
                        .repeat()
                        .with_easing(pulsating_between(0.35, 0.80)),
                    |el, delta| el.opacity(delta),
                )
                .child(svg_icon(Icon::Play, 22.0, t.text_muted)),
            );
        }
        ThumbnailState::Failed => {
            container = container.child(svg_icon(Icon::Play, 22.0, t.text_muted));
        }
    }

    if let Some(badge) = duration_badge {
        if !badge.is_empty() {
            container = container.child(
                div()
                    .absolute()
                    .bottom(px(8.0))
                    .right(px(8.0))
                    .px(px(6.0))
                    .py(px(2.0))
                    .rounded(px(4.0))
                    .bg(rgba(0x0B0E14D9))
                    .text_size(px(11.0))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgba(0xFFFFFFFF))
                    .child(badge),
            );
        }
    }

    container.into_any_element()
}

/// Shared Grid / List toggle pill used across all collection pages.
pub fn render_view_mode_toggle(
    id_prefix: &'static str,
    mode: ViewMode,
    on_change: impl Fn(&mut AppShell, ViewMode, &mut Context<AppShell>) + Clone + 'static,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let t = *Theme::global(cx);
    let on_grid = on_change.clone();
    let on_list = on_change;

    div()
        .flex()
        .flex_row()
        .items_center()
        .p(px(2.0))
        .rounded(px(RADIUS_SM))
        .bg(t.surface_bg)
        .border_1()
        .border_color(t.border)
        .gap(px(2.0))
        .child(
            div()
                .id(SharedString::from(format!("{id_prefix}-view-grid")))
                .px(px(10.0))
                .py(px(4.0))
                .rounded(px(4.0))
                .bg(if mode == ViewMode::Grid {
                    t.accent
                } else {
                    gpui::transparent_black()
                })
                .cursor_pointer()
                .text_size(px(TEXT_XS))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(if mode == ViewMode::Grid {
                    t.accent_text
                } else {
                    t.text_secondary
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| on_grid(this, ViewMode::Grid, cx)),
                )
                .child("Grid"),
        )
        .child(
            div()
                .id(SharedString::from(format!("{id_prefix}-view-list")))
                .px(px(10.0))
                .py(px(4.0))
                .rounded(px(4.0))
                .bg(if mode == ViewMode::List {
                    t.accent
                } else {
                    gpui::transparent_black()
                })
                .cursor_pointer()
                .text_size(px(TEXT_XS))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(if mode == ViewMode::List {
                    t.accent_text
                } else {
                    t.text_secondary
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| on_list(this, ViewMode::List, cx)),
                )
                .child("List"),
        )
        .into_any_element()
}

/// Renders a standard non-blocking network error banner with an interactive Retry button.
pub fn render_error_card(
    title: impl Into<SharedString>,
    message: impl Into<SharedString>,
    retry_id: &'static str,
    on_retry: impl Fn(&mut AppShell, &mut Context<AppShell>) + 'static,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let t = *Theme::global(cx);
    let title: SharedString = title.into();
    let message: SharedString = message.into();

    div()
        .w_full()
        .p(px(18.0))
        .rounded(px(RADIUS_LG))
        .bg(t.card_bg)
        .border_1()
        .border_color(t.status_error)
        .flex()
        .flex_col()
        .gap(px(SP_SM))
        .child(
            div()
                .text_size(px(TEXT_BASE))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(t.status_error)
                .child(title),
        )
        .child(
            div()
                .text_size(px(TEXT_SM))
                .text_color(t.text_secondary)
                .child(message),
        )
        .child(
            div().pt(px(SP_XS)).flex().child(
                div()
                    .id(retry_id)
                    .px(px(14.0))
                    .py(px(7.0))
                    .rounded(px(RADIUS_MD))
                    .bg(t.accent)
                    .hover(move |s| s.bg(t.accent_hover))
                    .text_size(px(TEXT_SM))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(t.accent_text)
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            on_retry(this, cx);
                        }),
                    )
                    .child("Retry"),
            ),
        )
        .into_any_element()
}

/// Renders an animated 16:9 loading skeleton grid matching `VideoGridLayout`.
pub fn render_loading_skeleton_grid_for(
    label: &str,
    grid: VideoGridLayout,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let t = *Theme::global(cx);
    let mut rows: Vec<AnyElement> = Vec::new();

    for row_idx in 0..3 {
        let mut cards: Vec<AnyElement> = Vec::new();
        for col_idx in 0..grid.cols {
            let shimmer_id = SharedString::from(format!("skel-{row_idx}-{col_idx}"));
            cards.push(
                div()
                    .flex_1()
                    .min_w_0()
                    .rounded(px(RADIUS_LG))
                    .bg(t.card_bg)
                    .border_1()
                    .border_color(t.border)
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(div().w_full().h(px(grid.thumb_height)).bg(t.thumb_bg))
                    .child(
                        div()
                            .p(px(SP_MD))
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .child(div().w_full().h(px(14.0)).rounded(px(4.0)).bg(t.badge_bg))
                            .child(div().w(px(160.0)).h(px(14.0)).rounded(px(4.0)).bg(t.badge_bg))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(SP_SM))
                                    .pt(px(2.0))
                                    .child(
                                        div()
                                            .w(px(28.0))
                                            .h(px(28.0))
                                            .rounded_full()
                                            .bg(t.badge_bg),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .flex()
                                            .flex_col()
                                            .gap(px(5.0))
                                            .child(div().w(px(110.0)).h(px(11.0)).rounded(px(4.0)).bg(t.badge_bg))
                                            .child(div().w(px(80.0)).h(px(10.0)).rounded(px(4.0)).bg(t.badge_bg)),
                                    ),
                            )
                            .child(
                                div()
                                    .pt(px(2.0))
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(div().w(px(68.0)).h(px(28.0)).rounded(px(RADIUS_SM)).bg(t.surface_bg))
                                    .child(div().w(px(86.0)).h(px(28.0)).rounded(px(RADIUS_SM)).bg(t.badge_bg))
                                    .child(div().ml_auto().w(px(28.0)).h(px(28.0)).rounded(px(RADIUS_SM)).bg(t.surface_bg)),
                            ),
                    )
                    .with_animation(
                        shimmer_id,
                        Animation::new(Duration::from_millis(1200))
                            .repeat()
                            .with_easing(pulsating_between(0.45, 0.92)),
                        |el, delta| el.opacity(delta),
                    )
                    .into_any_element(),
            );
        }
        rows.push(
            div()
                .flex()
                .flex_row()
                .gap(px(grid.gap))
                .children(cards)
                .into_any_element(),
        );
    }

    div()
        .flex()
        .flex_col()
        .flex_1()
        .w_full()
        .min_h_0()
        .overflow_hidden()
        .gap(px(grid.gap))
        .child(
            div()
                .text_size(px(TEXT_SM))
                .text_color(t.text_muted)
                .child(label.to_string()),
        )
        .children(rows)
        .into_any_element()
}

/// Renders animated horizontal row skeletons for Search and Playlist loading states.
pub fn render_loading_list_skeletons(
    label: &str,
    row_count: usize,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let t = *Theme::global(cx);
    let mut rows = Vec::with_capacity(row_count);
    for idx in 0..row_count {
        let shimmer_id = SharedString::from(format!("list-skel-{idx}"));
        rows.push(
            div()
                .w_full()
                .p(px(SP_MD))
                .rounded(px(RADIUS_LG))
                .bg(t.card_bg)
                .border_1()
                .border_color(t.border)
                .flex()
                .items_center()
                .gap(px(SP_MD))
                .child(
                    div()
                        .flex_shrink_0()
                        .w(px(168.0))
                        .h(px(94.0))
                        .rounded(px(RADIUS_SM))
                        .bg(t.thumb_bg),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(div().w(px(280.0)).max_w_full().h(px(15.0)).rounded(px(4.0)).bg(t.badge_bg))
                        .child(div().w(px(160.0)).h(px(12.0)).rounded(px(4.0)).bg(t.badge_bg))
                        .child(div().w(px(110.0)).h(px(11.0)).rounded(px(4.0)).bg(t.badge_bg)),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(div().w(px(74.0)).h(px(30.0)).rounded(px(RADIUS_SM)).bg(t.surface_bg))
                        .child(div().w(px(92.0)).h(px(30.0)).rounded(px(RADIUS_SM)).bg(t.badge_bg)),
                )
                .with_animation(
                    shimmer_id,
                    Animation::new(Duration::from_millis(1200))
                        .repeat()
                        .with_easing(pulsating_between(0.45, 0.92)),
                    |el, delta| el.opacity(delta),
                )
                .into_any_element(),
        );
    }

    div()
        .flex()
        .flex_col()
        .flex_1()
        .w_full()
        .min_h_0()
        .overflow_hidden()
        .gap(px(SP_MD))
        .child(
            div()
                .text_size(px(TEXT_SM))
                .text_color(t.text_muted)
                .child(label.to_string()),
        )
        .children(rows)
        .into_any_element()
}

/// Shared compact footer rendered below `uniform_list` views to trigger or show pagination status.
pub fn render_load_more_footer(
    id: &'static str,
    item_count: usize,
    has_more: bool,
    loading_more: bool,
    on_load_more: impl Fn(&mut AppShell, &mut Context<AppShell>) + 'static,
    cx: &mut Context<AppShell>,
) -> Option<AnyElement> {
    if !has_more && !loading_more {
        return None;
    }
    let t = *Theme::global(cx);
    Some(
        div()
            .pt(px(SP_SM))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(SP_MD))
            .child(
                div()
                    .text_size(px(TEXT_XS))
                    .text_color(t.text_muted)
                    .child(if loading_more {
                        format!("Loading more items ({item_count} loaded)...")
                    } else {
                        format!("{item_count} loaded · Scroll down or click Load More")
                    }),
            )
            .child(
                div()
                    .id(id)
                    .h(px(30.0))
                    .px(px(14.0))
                    .rounded(px(RADIUS_SM))
                    .bg(if loading_more { t.surface_bg } else { t.card_bg })
                    .border_1()
                    .border_color(t.border)
                    .hover(move |s| {
                        if loading_more {
                            s.bg(t.surface_bg)
                        } else {
                            s.bg(t.card_hover_bg)
                        }
                    })
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .text_size(px(TEXT_XS))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(if loading_more {
                        t.text_muted
                    } else {
                        t.text_primary
                    })
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            if !loading_more {
                                on_load_more(this, cx);
                            }
                        }),
                    )
                    .child(svg_icon(
                        Icon::Refresh,
                        12.0,
                        if loading_more {
                            t.text_muted
                        } else {
                            t.text_primary
                        },
                    ))
                    .child(if loading_more {
                        "Loading..."
                    } else {
                        "Load More"
                    }),
            )
            .into_any_element(),
    )
}

/// Responsive 16:9 video card with hover play overlay, channel monogram, and SVG action bar.
/// Deterministic FNV-1a key so element state stays stable across list reorders without heap formatting.
fn stable_element_key(prefix: &'static str, item_id: &str) -> usize {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in prefix.bytes().chain([0xff]).chain(item_id.bytes()) {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash as usize
}

/// Looks up the latest `DownloadStatus` for a `VideoItem` (by video ID in `source_url` or title).
pub fn download_status_for_video(
    shell: &AppShell,
    video: &VideoItem,
    cx: &App,
) -> Option<DownloadStatus> {
    let tasks = &shell.downloads.read(cx).tasks;
    tasks
        .iter()
        .find(|t| {
            (!video.id.is_empty() && t.source_url.contains(&video.id))
                || (!video.title.is_empty() && t.title == video.title)
        })
        .map(|t| t.status.clone())
}

pub fn render_video_card_sized(
    shell: &mut AppShell,
    video: &VideoItem,
    id_prefix: &'static str,
    thumb_height: f32,
    download_status: Option<DownloadStatus>,
    theme: Theme,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let key = stable_element_key(id_prefix, &video.id);
    let in_watch_later = shell.library.read(cx).is_in_watch_later(&video.id);
    let one_click_dl = shell.settings.read(cx).settings.one_click_download;

    let video = Arc::new(video.clone());

    let channel_initial = video
        .channel_name
        .chars()
        .find(|c| !c.is_whitespace())
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_else(|| "?".to_string());

    let thumb_el = render_cached_thumbnail_rounded(
        shell,
        &video.thumbnail_url,
        thumb_height,
        Some(video.formatted_duration()),
        ThumbRounding::Top(RADIUS_LG - 1.0),
        cx,
    );

    let thumb_group: SharedString = format!("{id_prefix}-thumb-{key}").into();

    let v_thumb = Arc::clone(&video);
    let thumb_section = div()
        .id(("vc-thumb", key))
        .group(thumb_group.clone())
        .relative()
        .cursor_pointer()
        .on_click(cx.listener(move |this, _, _, cx| {
            this.open_watch_video((*v_thumb).clone(), cx);
        }))
        .child(thumb_el)
        .child(
            div()
                .absolute()
                .inset_0()
                .bg(rgba(0x0B0E1455))
                .flex()
                .items_center()
                .justify_center()
                .opacity(0.0)
                .group_hover(thumb_group, |s| s.opacity(1.0))
                .child(
                    div()
                        .w(px(42.0))
                        .h(px(42.0))
                        .rounded_full()
                        .bg(rgba(0x0B0E14CC))
                        .border_1()
                        .border_color(rgba(0xFFFFFF40))
                        .flex()
                        .items_center()
                        .justify_center()
                        .pl(px(2.0))
                        .child(svg_icon(Icon::Play, 16.0, rgba(0xFFFFFFFF))),
                ),
        );

    let v_title = Arc::clone(&video);
    let title_el = div()
        .id(("vc-title", key))
        .h(px(38.0))
        .overflow_hidden()
        .text_size(px(TEXT_SM + 1.0))
        .line_height(px(19.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.text_primary)
        .hover(move |s| s.text_color(theme.accent))
        .cursor_pointer()
        .on_click(cx.listener(move |this, _, _, cx| {
            this.open_watch_video((*v_title).clone(), cx);
        }))
        .child(video.title.clone());

    let avatar_el = div()
        .flex_shrink_0()
        .w(px(28.0))
        .h(px(28.0))
        .rounded_full()
        .bg(theme.badge_bg)
        .border_1()
        .border_color(theme.border)
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(TEXT_XS))
        .font_weight(FontWeight::BOLD)
        .text_color(theme.text_primary)
        .child(channel_initial);

    let meta_sub = match (
        video.views_text.trim().is_empty(),
        video.published_text.trim().is_empty(),
    ) {
        (false, false) => Some(format!("{} · {}", video.views_text, video.published_text)),
        (false, true) => Some(video.views_text.clone()),
        (true, false) => Some(video.published_text.clone()),
        (true, true) => None,
    };

    let channel_id = video.channel_id.clone();
    let has_channel = !channel_id.is_empty();

    let channel_row = div()
        .id(("vc-chan", key))
        .flex()
        .items_center()
        .gap(px(SP_SM))
        .min_w_0()
        .when(has_channel, |el| {
            el.cursor_pointer()
                .hover(move |s| s.text_color(theme.accent))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_channel(channel_id.clone(), cx);
                }))
        })
        .child(avatar_el)
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(px(1.0))
                .child(
                    div()
                        .truncate()
                        .text_size(px(TEXT_XS))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.text_secondary)
                        .child(video.channel_name.clone()),
                )
                .when_some(meta_sub, |el, sub| {
                    el.child(
                        div()
                            .truncate()
                            .text_size(px(11.0))
                            .text_color(theme.text_muted)
                            .child(sub),
                    )
                }),
        );

    let is_tracked = matches!(
        download_status,
        Some(
            DownloadStatus::Queued
                | DownloadStatus::Downloading
                | DownloadStatus::Muxing
                | DownloadStatus::Paused
                | DownloadStatus::Completed
        )
    );

    let (dl_label, dl_bg, dl_hover_bg, dl_border, dl_fg, dl_icon) = match download_status {
        Some(DownloadStatus::Completed) => (
            "Downloaded",
            theme.badge_bg,
            theme.surface_bg,
            theme.status_active,
            theme.status_active,
            Icon::Play,
        ),
        Some(DownloadStatus::Downloading) => (
            "Downloading",
            theme.badge_bg,
            theme.surface_bg,
            theme.accent,
            theme.accent,
            Icon::Download,
        ),
        Some(DownloadStatus::Muxing) => (
            "Muxing",
            theme.badge_bg,
            theme.surface_bg,
            theme.status_warning,
            theme.status_warning,
            Icon::Download,
        ),
        Some(DownloadStatus::Queued) => (
            "Queued",
            theme.badge_bg,
            theme.surface_bg,
            theme.border,
            theme.text_secondary,
            Icon::Download,
        ),
        Some(DownloadStatus::Paused) => (
            "Paused",
            theme.badge_bg,
            theme.surface_bg,
            theme.border,
            theme.text_secondary,
            Icon::Pause,
        ),
        Some(DownloadStatus::Failed(_)) => (
            "Retry",
            theme.accent,
            theme.accent_hover,
            theme.accent,
            theme.accent_text,
            Icon::Refresh,
        ),
        None => (
            if one_click_dl { "Queue" } else { "Download" },
            theme.accent,
            theme.accent_hover,
            theme.accent,
            theme.accent_text,
            Icon::Download,
        ),
    };

    let v_dl = Arc::clone(&video);
    let v_wl = Arc::clone(&video);

    let actions = div()
        .pt(px(2.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .child(
            div()
                .id(("vc-dl", key))
                .flex_1()
                .min_w_0()
                .h(px(28.0))
                .px(px(10.0))
                .rounded(px(RADIUS_SM))
                .bg(dl_bg)
                .border_1()
                .border_color(dl_border)
                .hover(move |s| s.bg(dl_hover_bg))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(5.0))
                .text_size(px(11.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(dl_fg)
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    if is_tracked {
                        this.nav
                            .update(cx, |nav, cx| nav.navigate(AppRoute::Downloads, cx));
                    } else {
                        this.handle_quick_download((*v_dl).clone(), cx);
                    }
                }))
                .child(svg_icon(dl_icon, 11.0, dl_fg))
                .child(dl_label),
        )
        .child(
            div()
                .id(("vc-wl", key))
                .flex_shrink_0()
                .h(px(28.0))
                .px(px(8.0))
                .rounded(px(RADIUS_SM))
                .bg(if in_watch_later {
                    theme.badge_bg
                } else {
                    theme.surface_bg
                })
                .border_1()
                .border_color(if in_watch_later {
                    theme.accent
                } else {
                    theme.border
                })
                .hover(move |s| s.bg(theme.badge_bg))
                .flex()
                .items_center()
                .gap(px(4.0))
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if in_watch_later {
                    theme.accent
                } else {
                    theme.text_secondary
                })
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.toggle_watch_later((*v_wl).clone(), cx);
                }))
                .child(svg_icon(
                    Icon::Bookmark,
                    11.0,
                    if in_watch_later {
                        theme.accent
                    } else {
                        theme.text_secondary
                    },
                ))
                .when(in_watch_later, |el| el.child("Saved")),
        );

    div()
        .id(("vc-card", key))
        .flex_1()
        .min_w_0()
        .rounded(px(RADIUS_LG))
        .bg(theme.card_bg)
        .border_1()
        .border_color(theme.border)
        .hover(move |s| s.border_color(theme.accent).bg(theme.card_hover_bg))
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(thumb_section)
        .child(
            div()
                .p(px(SP_MD))
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(title_el)
                .child(channel_row)
                .child(actions),
        )
        .into_any_element()
}

/// Shared compact horizontal list row for `VideoItem` used when a page is in `ViewMode::List`.
pub fn render_video_list_row(
    shell: &mut AppShell,
    video: &VideoItem,
    id_prefix: &'static str,
    idx: usize,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let t = *Theme::global(cx);
    let in_watch_later = shell.library.read(cx).is_in_watch_later(&video.id);
    let one_click_dl = shell.settings.read(cx).settings.one_click_download;

    let v_watch = video.clone();
    let v_thumb = video.clone();
    let v_dl = video.clone();
    let v_wl = video.clone();
    let cid = video.channel_id.clone();

    let thumb = render_cached_thumbnail_rounded(
        shell,
        &video.thumbnail_url,
        96.0,
        Some(video.formatted_duration()),
        ThumbRounding::All(RADIUS_SM),
        cx,
    );

    let mut meta_parts: Vec<String> = Vec::new();
    if !video.views_text.trim().is_empty() {
        meta_parts.push(video.views_text.clone());
    }
    if !video.published_text.trim().is_empty() {
        meta_parts.push(video.published_text.clone());
    }

    div()
        .w_full()
        .pb(px(10.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(SP_MD))
                .p(px(12.0))
                .rounded(px(RADIUS_MD))
                .bg(t.card_bg)
                .border_1()
                .border_color(t.border)
                .hover(move |s| s.border_color(t.accent).bg(t.card_hover_bg))
                .child(
                    div()
                        .id((id_prefix, idx + 300_000))
                        .w(px(170.0))
                        .h(px(96.0))
                        .flex_shrink_0()
                        .rounded(px(RADIUS_SM))
                        .overflow_hidden()
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.open_watch_video(v_thumb.clone(), cx);
                            }),
                        )
                        .child(thumb),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .id((id_prefix, idx + 400_000))
                                .min_w_0()
                                .overflow_hidden()
                                .truncate()
                                .text_size(px(TEXT_BASE))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(t.text_primary)
                                .hover(move |s| s.text_color(t.accent))
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        this.open_watch_video(v_watch.clone(), cx);
                                    }),
                                )
                                .child(video.title.clone()),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(6.0))
                                .child(if !cid.is_empty() {
                                    div()
                                        .id((id_prefix, idx + 500_000))
                                        .text_size(px(TEXT_XS))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(t.accent)
                                        .hover(move |s| s.text_color(t.accent_hover))
                                        .cursor_pointer()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                this.open_channel(cid.clone(), cx);
                                            }),
                                        )
                                        .child(video.channel_name.clone())
                                        .into_any_element()
                                } else {
                                    div()
                                        .text_size(px(TEXT_XS))
                                        .text_color(t.text_secondary)
                                        .child(video.channel_name.clone())
                                        .into_any_element()
                                })
                                .when(!meta_parts.is_empty(), |el| {
                                    el.child(
                                        div()
                                            .text_size(px(TEXT_XS))
                                            .text_color(t.text_muted)
                                            .child(format!("· {}", meta_parts.join(" · "))),
                                    )
                                }),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_shrink_0()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .id((id_prefix, idx + 600_000))
                                .px(px(11.0))
                                .h(px(30.0))
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .rounded(px(RADIUS_SM))
                                .bg(t.accent)
                                .hover(move |s| s.bg(t.accent_hover))
                                .cursor_pointer()
                                .text_size(px(TEXT_XS))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(t.accent_text)
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        if one_click_dl {
                                            this.handle_quick_download(v_dl.clone(), cx);
                                        } else {
                                            this.open_format_picker(v_dl.clone(), cx);
                                        }
                                    }),
                                )
                                .child(svg_icon(Icon::Download, 12.0, t.accent_text))
                                .child(if one_click_dl { "Download" } else { "Formats" }),
                        )
                        .child(
                            div()
                                .id((id_prefix, idx + 700_000))
                                .px(px(9.0))
                                .h(px(30.0))
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .rounded(px(RADIUS_SM))
                                .bg(t.surface_bg)
                                .border_1()
                                .border_color(if in_watch_later { t.accent } else { t.border })
                                .hover(move |s| s.bg(t.card_hover_bg))
                                .cursor_pointer()
                                .text_size(px(TEXT_XS))
                                .text_color(if in_watch_later {
                                    t.accent
                                } else {
                                    t.text_secondary
                                })
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        this.toggle_watch_later(v_wl.clone(), cx);
                                    }),
                                )
                                .child(svg_icon(
                                    Icon::Bookmark,
                                    12.0,
                                    if in_watch_later {
                                        t.accent
                                    } else {
                                        t.text_secondary
                                    },
                                ))
                                .when(in_watch_later, |el| el.child("Saved")),
                        ),
                ),
        )
        .into_any_element()
}
