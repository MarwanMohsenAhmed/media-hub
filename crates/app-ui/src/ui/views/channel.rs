//! Live YouTube Channel view with banner, avatar, subscriber count,
//! persisted Subscribe toggle, and virtualized 3-column video grid (Phase 3).

use std::ops::Range;

use gpui::{AnyElement, Context, MouseButton, div, prelude::*, px, uniform_list};

use crate::state::LoadState;
use crate::theme::{RADIUS_LG, RADIUS_MD, SP_LG, SP_MD, TEXT_SM, TEXT_XL, TEXT_XS, Theme};
use crate::ui::shell::AppShell;
use crate::ui::views::{
    render_cached_thumbnail, render_error_card, render_loading_skeleton_grid, render_video_card,
};

const COLS_PER_ROW: usize = 3;

pub fn render_channel_view(
    shell: &mut AppShell,
    route_channel_id: &str,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let t = *Theme::global(cx);
    let (state, page_opt) = {
        let feed = shell.feed.read(cx);
        (feed.channel_state.clone(), feed.channel_page.clone())
    };

    let cid_owned = route_channel_id.to_string();

    match state {
        LoadState::Idle | LoadState::Loading if page_opt.is_none() => div()
            .size_full()
            .p(px(SP_LG))
            .child(render_loading_skeleton_grid(
                &format!("Loading YouTube channel ({route_channel_id})..."),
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
                    .child(render_cached_thumbnail(shell, banner_url, 120.0, None, cx))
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
                .child(render_cached_thumbnail(
                    shell,
                    &page.avatar_url,
                    64.0,
                    None,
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
                );

            let video_count = page.videos.len();
            let body: AnyElement = if video_count == 0 {
                div()
                    .p(px(20.0))
                    .text_size(px(TEXT_SM))
                    .text_color(t.text_muted)
                    .child("No uploads returned for this channel.")
                    .into_any_element()
            } else {
                let row_count = video_count.div_ceil(COLS_PER_ROW);
                uniform_list(
                    "channel-videos-list",
                    row_count,
                    cx.processor(|this, range: Range<usize>, _window, cx| {
                        let videos = this
                            .feed
                            .read(cx)
                            .channel_page
                            .as_ref()
                            .map(|p| p.videos.clone())
                            .unwrap_or_default();
                        let mut rows = Vec::with_capacity(range.len());

                        for row_idx in range {
                            let start = row_idx * COLS_PER_ROW;
                            let end = (start + COLS_PER_ROW).min(videos.len());
                            let mut cols: Vec<AnyElement> = Vec::with_capacity(COLS_PER_ROW);
                            for (offset, video) in videos[start..end].iter().enumerate() {
                                cols.push(render_video_card(
                                    this,
                                    video,
                                    "ch-card",
                                    start + offset,
                                    cx,
                                ));
                            }
                            while cols.len() < COLS_PER_ROW {
                                cols.push(div().flex_1().min_w_0().into_any_element());
                            }
                            rows.push(
                                div()
                                    .w_full()
                                    .pb(px(14.0))
                                    .flex()
                                    .flex_row()
                                    .gap(px(14.0))
                                    .children(cols)
                                    .into_any_element(),
                            );
                        }
                        rows
                    }),
                )
                .flex_1()
                .w_full()
                .into_any_element()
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
