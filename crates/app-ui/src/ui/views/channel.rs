//! Live YouTube Channel view with banner, avatar, subscriber count,
//! persisted Subscribe toggle, and virtualized 3-column video grid (Phase 3).

use std::ops::Range;

use gpui::{AnyElement, Context, MouseButton, Window, div, prelude::*, px, uniform_list};

use crate::state::{LoadState, ViewMode};
use crate::theme::{RADIUS_LG, RADIUS_MD, SP_LG, SP_MD, SP_SM, TEXT_SM, TEXT_XL, TEXT_XS, Theme};
use crate::ui::shell::AppShell;
use crate::ui::views::{
    ThumbRounding, VideoGridLayout, download_status_for_video, render_cached_thumbnail_rounded,
    render_error_card, render_load_more_footer, render_loading_skeleton_grid_for,
    render_video_card_sized, render_video_list_row, render_view_mode_toggle,
};

pub fn render_channel_view(
    shell: &mut AppShell,
    route_channel_id: &str,
    window: &Window,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let t = *Theme::global(cx);
    let (state, page_opt) = {
        let feed = shell.feed.read(cx);
        (feed.channel_state.clone(), feed.channel_page.clone())
    };
    let (sidebar_collapsed, inspector_open) = {
        let nav = shell.nav.read(cx);
        (nav.sidebar_collapsed, nav.inspector.is_open())
    };
    let grid = VideoGridLayout::from_window(window, sidebar_collapsed, inspector_open, SP_LG * 2.0);

    let cid_owned = route_channel_id.to_string();

    match state {
        LoadState::Idle | LoadState::Loading if page_opt.is_none() => div()
            .size_full()
            .p(px(SP_LG))
            .child(render_loading_skeleton_grid_for(
                &format!("Loading YouTube channel ({route_channel_id})..."),
                grid,
                cx,
            ))
            .into_any_element(),
        LoadState::Error(err) => div()
            .size_full()
            .p(px(SP_LG))
            .child(render_error_card(
                "Failed to load channel",
                err,
                "channel-retry-btn",
                move |this, cx| this.load_channel(cid_owned.clone(), true, cx),
                cx,
            ))
            .into_any_element(),
        _ => {
            let Some(page) = page_opt else {
                return div()
                    .size_full()
                    .p(px(SP_LG))
                    .text_size(px(TEXT_SM))
                    .text_color(t.text_muted)
                    .child("Channel data unavailable.")
                    .into_any_element();
            };

            let is_sub = shell.library.read(cx).is_subscribed(&page.channel_id);
            let sub_cid = page.channel_id.clone();
            let sub_name = page.name.clone();
            let sub_avatar = page.avatar_url.clone();

            let banner_el = if let Some(banner_url) = &page.banner_url {
                div()
                    .w_full()
                    .h(px(120.0))
                    .rounded(px(RADIUS_LG))
                    .overflow_hidden()
                    .child(render_cached_thumbnail_rounded(
                        shell,
                        banner_url,
                        120.0,
                        None,
                        ThumbRounding::All(RADIUS_LG),
                        cx,
                    ))
                    .into_any_element()
            } else {
                div()
                    .w_full()
                    .h(px(72.0))
                    .rounded(px(RADIUS_LG))
                    .bg(t.thumb_bg)
                    .into_any_element()
            };

            let avatar_el = div()
                .w(px(64.0))
                .h(px(64.0))
                .rounded(px(999.0))
                .overflow_hidden()
                .flex_shrink_0()
                .child(render_cached_thumbnail_rounded(
                    shell,
                    &page.avatar_url,
                    64.0,
                    None,
                    ThumbRounding::All(999.0),
                    cx,
                ));

            let desc_preview: String = page.description.chars().take(180).collect();

            let header = div()
                .pb(px(SP_MD))
                .flex()
                .flex_col()
                .gap(px(SP_MD))
                .child(banner_el)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(14.0))
                        .child(avatar_el)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(3.0))
                                .child(
                                    div()
                                        .text_size(px(TEXT_XL))
                                        .font_weight(gpui::FontWeight::BOLD)
                                        .text_color(t.text_primary)
                                        .child(page.name.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(TEXT_XS))
                                        .text_color(t.text_muted)
                                        .child(format!(
                                            "{} · {} videos loaded",
                                            page.subscriber_count
                                                .clone()
                                                .unwrap_or_else(|| "YouTube Channel".to_string()),
                                            page.videos.len()
                                        )),
                                )
                                .child(
                                    div()
                                        .text_size(px(TEXT_XS))
                                        .text_color(t.text_secondary)
                                        .child(desc_preview),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(SP_SM))
                                .child(render_view_mode_toggle(
                                    "channel",
                                    shell.channel_view_mode,
                                    |this, next, cx| {
                                        this.channel_view_mode = next;
                                        cx.notify();
                                    },
                                    cx,
                                ))
                                .child(
                                    div()
                                        .id("channel-sub-toggle")
                                        .px(px(16.0))
                                        .py(px(9.0))
                                        .rounded(px(RADIUS_MD))
                                        .bg(if is_sub { t.card_bg } else { t.accent })
                                        .border_1()
                                        .border_color(if is_sub { t.border } else { t.accent })
                                        .hover(move |s| {
                                            if is_sub {
                                                s.bg(t.card_hover_bg)
                                            } else {
                                                s.bg(t.accent_hover)
                                            }
                                        })
                                        .text_size(px(TEXT_SM))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(if is_sub {
                                            t.text_primary
                                        } else {
                                            t.accent_text
                                        })
                                        .cursor_pointer()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                this.toggle_channel_subscription(
                                                    sub_cid.clone(),
                                                    sub_name.clone(),
                                                    sub_avatar.clone(),
                                                    cx,
                                                );
                                            }),
                                        )
                                        .child(if is_sub { "✓ Subscribed" } else { "Subscribe" }),
                                ),
                        ),
                );

            let (has_more, loading_more) = {
                let feed = shell.feed.read(cx);
                (feed.channel_next_cursor.is_some(), feed.channel_loading_more)
            };
            let video_count = page.videos.len();
            let body: AnyElement = if video_count == 0 {
                div()
                    .p(px(20.0))
                    .text_size(px(TEXT_SM))
                    .text_color(t.text_muted)
                    .child("No uploads returned for this channel.")
                    .into_any_element()
            } else {
                let row_count = match shell.channel_view_mode {
                    ViewMode::Grid => video_count.div_ceil(grid.cols),
                    ViewMode::List => video_count,
                };
                let grid_el = uniform_list(
                    "channel-videos-list",
                    row_count,
                    cx.processor(|this, range: Range<usize>, window, cx| {
                        let (videos, has_more, loading_more) = {
                            let feed = this.feed.read(cx);
                            (
                                feed.channel_page
                                    .as_ref()
                                    .map(|p| p.videos.clone())
                                    .unwrap_or_default(),
                                feed.channel_next_cursor.is_some(),
                                feed.channel_loading_more,
                            )
                        };
                        if this.channel_view_mode == ViewMode::List {
                            if has_more && !loading_more && range.end + 4 >= videos.len() {
                                this.load_more_channel(cx);
                            }
                            let mut rows = Vec::with_capacity(range.len());
                            for idx in range {
                                if let Some(video) = videos.get(idx) {
                                    rows.push(render_video_list_row(this, video, "ch-list", idx, cx));
                                }
                            }
                            return rows;
                        }
                        let (sidebar_collapsed, inspector_open) = {
                            let nav = this.nav.read(cx);
                            (nav.sidebar_collapsed, nav.inspector.is_open())
                        };
                        let layout = VideoGridLayout::from_window(
                            window,
                            sidebar_collapsed,
                            inspector_open,
                            SP_LG * 2.0,
                        );
                        let total_rows = videos.len().div_ceil(layout.cols);
                        if has_more && !loading_more && range.end + 2 >= total_rows {
                            cx.spawn(async move |weak, cx| {
                                let _ = weak.update(cx, |shell, cx| shell.load_more_channel(cx));
                            })
                            .detach();
                        }

                        let mut rows = Vec::with_capacity(range.len());

                        for row_idx in range {
                            let start = row_idx * layout.cols;
                            if start >= videos.len() {
                                break;
                            }
                            let end = (start + layout.cols).min(videos.len());
                            let mut cols: Vec<AnyElement> = Vec::with_capacity(layout.cols);
                            let card_theme = *Theme::global(cx);
                            for video in &videos[start..end] {
                                let dl_status = download_status_for_video(this, video, cx);
                                cols.push(render_video_card_sized(
                                    this,
                                    video,
                                    "ch-card",
                                    layout.thumb_height,
                                    dl_status,
                                    card_theme,
                                    cx,
                                ));
                            }
                            while cols.len() < layout.cols {
                                cols.push(div().flex_1().min_w_0().into_any_element());
                            }
                            rows.push(
                                div()
                                    .w_full()
                                    .pb(px(layout.gap))
                                    .flex()
                                    .flex_row()
                                    .gap(px(layout.gap))
                                    .children(cols)
                                    .into_any_element(),
                            );
                        }
                        rows
                    }),
                )
                .track_scroll(&shell.channel_scroll)
                .flex_1()
                .w_full()
                .into_any_element();

                let scroll_row = div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(grid_el)
                    .child(shell.render_vertical_scrollbar(
                        "channel-scrollbar",
                        shell.channel_scroll.0.borrow().base_handle.clone(),
                        t,
                        cx,
                    ));

                let mut container = div().flex().flex_col().flex_1().min_h_0().w_full().child(scroll_row);
                if let Some(footer) = render_load_more_footer(
                    "channel-load-more",
                    video_count,
                    has_more,
                    loading_more,
                    |this, cx| this.load_more_channel(cx),
                    cx,
                ) {
                    container = container.child(footer);
                }
                container.into_any_element()
            };

            div()
                .size_full()
                .p(px(SP_LG))
                .flex()
                .flex_col()
                .child(header)
                .child(body)
                .into_any_element()
        }
    }
}
