pub mod channel;
pub mod home;
pub mod playlist;
pub mod search;
pub mod settings;

use core_types::VideoItem;
use gpui::{
    AnyElement, Context, MouseButton, ObjectFit, SharedString, div, img, prelude::*, px, rgb,
};

use crate::theme::{
    RADIUS_LG, RADIUS_MD, RADIUS_SM, SP_MD, SP_SM, SP_XS, TEXT_BASE, TEXT_SM, TEXT_XS, Theme,
};
use crate::thumbnails::ThumbnailState;
use crate::ui::shell::AppShell;

/// Renders a non-blocking cached thumbnail with `gpui::img(path)` or a clean skeleton placeholder.
pub fn render_cached_thumbnail(
    shell: &mut AppShell,
    url: &str,
    height_px: f32,
    duration_badge: Option<String>,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let t = *Theme::global(cx);
    let state = shell
        .thumbs
        .update(cx, |cache, cx| cache.get_or_request(url, cx));

    let mut container = div()
        .relative()
        .w_full()
        .h(px(height_px))
        .bg(t.thumb_bg)
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center();

    match state {
        ThumbnailState::Ready(path) => {
            container = container.child(img(path).size_full().object_fit(ObjectFit::Cover));
        }
        ThumbnailState::Loading => {
            container = container.child(
                div()
                    .text_size(px(TEXT_XS))
                    .text_color(t.text_muted)
                    .child("Loading preview..."),
            );
        }
        ThumbnailState::Failed => {
            container = container.child(
                div()
                    .text_size(px(TEXT_XS))
                    .text_color(t.text_muted)
                    .child("YouTube"),
            );
        }
    }

    if let Some(badge) = duration_badge {
        container = container.child(
            div()
                .absolute()
                .bottom(px(6.0))
                .right(px(6.0))
                .px(px(6.0))
                .py(px(2.0))
                .rounded(px(4.0))
                .bg(rgb(0x0B0E14))
                .text_size(px(11.0))
                .text_color(rgb(0xFFFFFF))
                .child(badge),
        );
    }

    container.into_any_element()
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

/// Renders a clean 16:9 loading skeleton grid (6 cards) while YouTube data is in flight.
pub fn render_loading_skeleton_grid(label: &str, cx: &mut Context<AppShell>) -> AnyElement {
    let t = *Theme::global(cx);
    let mut rows: Vec<AnyElement> = Vec::new();

    for _row_idx in 0..2 {
        let mut cards: Vec<AnyElement> = Vec::new();
        for _col_idx in 0..3 {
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
                    .child(div().w_full().h(px(148.0)).bg(t.thumb_bg))
                    .child(
                        div()
                            .p(px(SP_MD))
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .w(px(200.0))
                                    .h(px(14.0))
                                    .rounded(px(4.0))
                                    .bg(t.badge_bg),
                            )
                            .child(
                                div()
                                    .w(px(130.0))
                                    .h(px(11.0))
                                    .rounded(px(4.0))
                                    .bg(t.badge_bg),
                            ),
                    )
                    .into_any_element(),
            );
        }
        rows.push(
            div()
                .flex()
                .flex_row()
                .gap(px(14.0))
                .children(cards)
                .into_any_element(),
        );
    }

    div()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(
            div()
                .text_size(px(TEXT_SM))
                .text_color(t.text_muted)
                .child(label.to_string()),
        )
        .children(rows)
        .into_any_element()
}

/// Shared video card used by Home Feed and Channel uploads virtualized grids.
pub fn render_video_card(
    shell: &mut AppShell,
    video: &VideoItem,
    id_prefix: &'static str,
    idx: usize,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let t = *Theme::global(cx);
    let in_watch_later = shell.library.read(cx).is_in_watch_later(&video.id);

    let video_watch = video.clone();
    let video_dl = video.clone();
    let video_wl = video.clone();
    let channel_id = video.channel_id.clone();
    let channel_name = video.channel_name.clone();

    let thumb_el = render_cached_thumbnail(
        shell,
        &video.thumbnail_url,
        152.0,
        Some(video.formatted_duration()),
        cx,
    );

    let mut card = div()
        .id((id_prefix, idx))
        .flex_1()
        .min_w_0()
        .rounded(px(RADIUS_LG))
        .bg(t.card_bg)
        .border_1()
        .border_color(t.border)
        .hover(move |s| s.border_color(t.accent))
        .overflow_hidden()
        .flex()
        .flex_col();

    let video_thumb_watch = video.clone();
    card = card.child(
        div()
            .id(("thumb-click", idx))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.open_watch_video(video_thumb_watch.clone(), cx);
                }),
            )
            .child(thumb_el),
    );

    let mut meta = div()
        .p(px(SP_MD))
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .h(px(36.0))
                .overflow_hidden()
                .text_size(px(TEXT_SM))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(t.text_primary)
                .child(video.title.clone()),
        );

    let chan_row = if !channel_id.is_empty() {
        div()
            .id(("chan-link", idx))
            .text_size(px(TEXT_XS))
            .text_color(t.accent)
            .hover(move |s| s.text_color(t.accent_hover))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.open_channel(channel_id.clone(), cx);
                }),
            )
            .child(channel_name)
            .into_any_element()
    } else {
        div()
            .text_size(px(TEXT_XS))
            .text_color(t.text_secondary)
            .child(channel_name)
            .into_any_element()
    };

    meta = meta.child(chan_row).child(
        div()
            .text_size(px(11.0))
            .text_color(t.text_muted)
            .child(format!("{} · {}", video.views_text, video.published_text)),
    );

    let actions = div()
        .pt(px(SP_XS))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .child(
            div()
                .id(("card-watch", idx))
                .px(px(10.0))
                .py(px(5.0))
                .rounded(px(RADIUS_SM))
                .bg(t.surface_bg)
                .hover(move |s| s.bg(t.card_hover_bg))
                .text_size(px(11.0))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(t.text_primary)
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.open_watch_video(video_watch.clone(), cx);
                    }),
                )
                .child("▶ Watch"),
        )
        .child(
            div()
                .id(("card-dl", idx))
                .px(px(10.0))
                .py(px(5.0))
                .rounded(px(RADIUS_SM))
                .bg(t.accent)
                .hover(move |s| s.bg(t.accent_hover))
                .text_size(px(11.0))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(t.accent_text)
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.handle_quick_download(video_dl.clone(), cx);
                    }),
                )
                .child("↓ Download"),
        )
        .child(
            div()
                .id(("card-wl", idx))
                .ml_auto()
                .px(px(8.0))
                .py(px(5.0))
                .rounded(px(RADIUS_SM))
                .bg(if in_watch_later {
                    t.badge_bg
                } else {
                    t.surface_bg
                })
                .hover(move |s| s.bg(t.card_hover_bg))
                .text_size(px(11.0))
                .text_color(if in_watch_later {
                    t.accent
                } else {
                    t.text_secondary
                })
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.toggle_watch_later(video_wl.clone(), cx);
                    }),
                )
                .child(if in_watch_later { "✓ Saved" } else { "+ Later" }),
        );

    card.child(meta.child(actions)).into_any_element()
}
