//! Live YouTube Home Feed view with category pills, Refresh action,
//! and virtualized 3-column grid via GPUI `uniform_list` (Phase 3).

use std::ops::Range;

use core_types::FeedCategory;
use gpui::{AnyElement, Context, MouseButton, div, prelude::*, px, uniform_list};

use crate::state::LoadState;
use crate::theme::{RADIUS_MD, SP_LG, SP_MD, SP_SM, TEXT_SM, TEXT_XL, TEXT_XS, Theme};
use crate::ui::shell::AppShell;
use crate::ui::views::{render_error_card, render_loading_skeleton_grid, render_video_card};

const COLS_PER_ROW: usize = 3;

pub fn render_home_view(shell: &mut AppShell, cx: &mut Context<AppShell>) -> AnyElement {
    let t = *Theme::global(cx);
    let (active_category, home_state, video_count) = {
        let feed = shell.feed.read(cx);
        (feed.category, feed.home_state.clone(), feed.home_videos.len())
    };

    let mut pills: Vec<AnyElement> = Vec::new();
    for (idx, cat) in FeedCategory::ALL.iter().copied().enumerate() {
        let selected = cat == active_category;
        pills.push(
            div()
                .id(("feed-cat", idx))
                .px(px(14.0))
                .py(px(6.0))
                .rounded(px(999.0))
                .bg(if selected { t.accent } else { t.card_bg })
                .border_1()
                .border_color(if selected { t.accent } else { t.border })
                .hover(move |s| {
                    if selected {
                        s.bg(t.accent_hover)
                    } else {
                        s.bg(t.card_hover_bg)
                    }
                })
                .text_size(px(TEXT_SM))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(if selected {
                    t.accent_text
                } else {
                    t.text_primary
                })
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.load_home_feed(cat, true, cx);
                    }),
                )
                .child(cat.label())
                .into_any_element(),
        );
    }

    let header = div()
        .flex()
        .flex_col()
        .gap(px(SP_MD))
        .pb(px(SP_MD))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(TEXT_XL))
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(t.text_primary)
                                .child("Discover YouTube"),
                        )
                        .child(
                            div()
                                .text_size(px(TEXT_XS))
                                .text_color(t.text_muted)
                                .child(format!(
                                    "Live RustyPipe feed · {} · {} videos loaded",
                                    active_category.label(),
                                    video_count
                                )),
                        ),
                )
                .child(
                    div()
                        .id("home-refresh-btn")
                        .px(px(12.0))
                        .py(px(7.0))
                        .rounded(px(RADIUS_MD))
                        .bg(t.card_bg)
                        .border_1()
                        .border_color(t.border)
                        .hover(move |s| s.bg(t.card_hover_bg))
                        .text_size(px(TEXT_SM))
                        .text_color(t.text_primary)
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.load_home_feed(active_category, true, cx);
                            }),
                        )
                        .child("↻ Refresh"),
                ),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(SP_SM))
                .children(pills),
        );

    let body: AnyElement = match home_state {
        LoadState::Idle | LoadState::Loading if video_count == 0 => render_loading_skeleton_grid(
            &format!(
                "Fetching live {} videos from YouTube...",
                active_category.label()
            ),
            cx,
        ),
        LoadState::Error(err) => render_error_card(
            format!("Unable to load {} feed", active_category.label()),
            err,
            "home-retry-btn",
            move |this, cx| this.load_home_feed(active_category, true, cx),
            cx,
        ),
        _ if video_count == 0 => div()
            .p(px(24.0))
            .text_size(px(TEXT_SM))
            .text_color(t.text_muted)
            .child("No videos returned for this category. Click Refresh to retry.")
            .into_any_element(),
        _ => {
            let row_count = video_count.div_ceil(COLS_PER_ROW);
            uniform_list(
                "home-feed-grid",
                row_count,
                cx.processor(|this, range: Range<usize>, _window, cx| {
                    let videos = this.feed.read(cx).home_videos.clone();
                    let mut rows = Vec::with_capacity(range.len());

                    for row_idx in range {
                        let start = row_idx * COLS_PER_ROW;
                        let end = (start + COLS_PER_ROW).min(videos.len());
                        let mut cols: Vec<AnyElement> = Vec::with_capacity(COLS_PER_ROW);

                        for (offset, video) in videos[start..end].iter().enumerate() {
                            cols.push(render_video_card(
                                this,
                                video,
                                "home-card",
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
        }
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
