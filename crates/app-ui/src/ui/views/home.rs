//! Live YouTube Home Feed view with category pills, Refresh action,
//! and responsive virtualized 16:9 grid via GPUI `uniform_list`.

use std::ops::Range;

use core_types::FeedCategory;
use gpui::{AnyElement, Context, MouseButton, Window, div, prelude::*, px, uniform_list};

use crate::state::{LoadState, ViewMode};
use crate::theme::{RADIUS_MD, RADIUS_SM, SP_LG, SP_MD, SP_SM, TEXT_SM, TEXT_XL, TEXT_XS, Theme};
use crate::ui::icons::{Icon, svg_icon};
use crate::ui::shell::AppShell;
use crate::ui::views::{
    VideoGridLayout, download_status_for_video, render_error_card, render_load_more_footer,
    render_loading_skeleton_grid_for, render_video_card_sized, render_video_list_row,
    render_view_mode_toggle,
};

fn category_icon(cat: FeedCategory) -> Icon {
    match cat {
        FeedCategory::Trending => Icon::Flame,
        FeedCategory::Music => Icon::Music,
        FeedCategory::Gaming => Icon::Gamepad,
        FeedCategory::News => Icon::Newspaper,
        FeedCategory::Tech => Icon::Cpu,
    }
}

pub fn render_home_view(
    shell: &mut AppShell,
    window: &Window,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let t = *Theme::global(cx);
    let (active_category, home_state, video_count, has_more, loading_more) = {
        let feed = shell.feed.read(cx);
        (
            feed.category,
            feed.home_state.clone(),
            feed.home_videos.len(),
            feed.home_next_cursor.is_some(),
            feed.home_loading_more,
        )
    };
    let (sidebar_collapsed, inspector_open) = {
        let nav = shell.nav.read(cx);
        (nav.sidebar_collapsed, nav.inspector.is_open())
    };
    let grid = VideoGridLayout::from_window(window, sidebar_collapsed, inspector_open, SP_LG * 2.0);
    let is_loading = matches!(home_state, LoadState::Loading);
    let view_mode = shell.home_view_mode;

    let mut pills: Vec<AnyElement> = Vec::with_capacity(FeedCategory::ALL.len());
    for (idx, cat) in FeedCategory::ALL.iter().copied().enumerate() {
        let selected = cat == active_category;
        let icon_color = if selected {
            t.accent_text
        } else {
            t.text_secondary
        };
        pills.push(
            div()
                .id(("feed-cat", idx))
                .h(px(32.0))
                .px(px(14.0))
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
                .flex()
                .items_center()
                .gap(px(6.0))
                .text_size(px(TEXT_SM))
                .font_weight(if selected {
                    gpui::FontWeight::SEMIBOLD
                } else {
                    gpui::FontWeight::MEDIUM
                })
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
                .child(svg_icon(category_icon(cat), 13.0, icon_color))
                .child(cat.label())
                .into_any_element(),
        );
    }

    let subtitle = if is_loading {
        format!("Updating {} feed...", active_category.label())
    } else if video_count > 0 {
        format!("{} on YouTube  ·  {} videos", active_category.label(), video_count)
    } else {
        format!("{} on YouTube", active_category.label())
    };

    let header = div()
        .flex()
        .flex_col()
        .gap(px(SP_MD))
        .pb(px(SP_MD))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(SP_MD))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .child(
                            div()
                                .text_size(px(TEXT_XL))
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(t.text_primary)
                                .child("Discover"),
                        )
                        .child(
                            div()
                                .text_size(px(TEXT_XS))
                                .text_color(if is_loading { t.accent } else { t.text_muted })
                                .child(subtitle),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(SP_SM))
                        .child(render_view_mode_toggle(
                            "home",
                            view_mode,
                            |this, next, cx| {
                                this.home_view_mode = next;
                                cx.notify();
                            },
                            cx,
                        ))
                        .child(
                            div()
                                .id("home-refresh-btn")
                                .h(px(34.0))
                                .px(px(14.0))
                                .rounded(px(RADIUS_MD))
                                .bg(if is_loading { t.surface_bg } else { t.card_bg })
                                .border_1()
                                .border_color(t.border)
                                .hover(move |s| {
                                    if is_loading {
                                        s.bg(t.surface_bg)
                                    } else {
                                        s.bg(t.card_hover_bg)
                                    }
                                })
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .text_size(px(TEXT_SM))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(if is_loading {
                                    t.text_muted
                                } else {
                                    t.text_primary
                                })
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        this.load_home_feed(active_category, true, cx);
                                    }),
                                )
                                .child(svg_icon(
                                    Icon::Refresh,
                                    13.0,
                                    if is_loading {
                                        t.text_muted
                                    } else {
                                        t.text_primary
                                    },
                                ))
                                .child(if is_loading {
                                    "Refreshing..."
                                } else {
                                    "Refresh"
                                }),
                        ),
                ),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(SP_SM))
                .children(pills),
        )
        .when(is_loading && video_count > 0, |el| {
            el.child(
                div()
                    .px(px(SP_MD))
                    .py(px(6.0))
                    .rounded(px(RADIUS_SM))
                    .bg(t.surface_bg)
                    .border_1()
                    .border_color(t.border)
                    .text_size(px(TEXT_XS))
                    .text_color(t.text_secondary)
                    .child(format!(
                        "Fetching latest {} videos in the background...",
                        active_category.label()
                    )),
            )
        });

    let body: AnyElement = match home_state {
        LoadState::Idle | LoadState::Loading if video_count == 0 => {
            render_loading_skeleton_grid_for(
                &format!(
                    "Fetching {} videos from YouTube...",
                    active_category.label()
                ),
                grid,
                cx,
            )
        }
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
            let row_count = match view_mode {
                ViewMode::Grid => video_count.div_ceil(grid.cols),
                ViewMode::List => video_count,
            };
            let grid_el = uniform_list(
                "home-feed-grid",
                row_count,
                cx.processor(move |this, range: Range<usize>, window, cx| {
                    let (videos, has_more, loading_more) = {
                        let feed = this.feed.read(cx);
                        (
                            feed.home_videos.clone(),
                            feed.home_next_cursor.is_some(),
                            feed.home_loading_more,
                        )
                    };
                    if this.home_view_mode == ViewMode::List {
                        if has_more && !loading_more && range.end + 4 >= videos.len() {
                            this.load_more_home(cx);
                        }
                        let mut rows = Vec::with_capacity(range.len());
                        for idx in range {
                            if let Some(video) = videos.get(idx) {
                                rows.push(render_video_list_row(this, video, "home-list", idx, cx));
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
                            let _ = weak.update(cx, |shell, cx| shell.load_more_home(cx));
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
                                "home-card",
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
            .track_scroll(&shell.home_scroll)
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
                    "home-scrollbar",
                    shell.home_scroll.0.borrow().base_handle.clone(),
                    t,
                    cx,
                ));

            let mut container = div().flex().flex_col().flex_1().min_h_0().w_full().child(scroll_row);
            if let Some(footer) = render_load_more_footer(
                "home-load-more",
                video_count,
                has_more,
                loading_more,
                |this, cx| this.load_more_home(cx),
                cx,
            ) {
                container = container.child(footer);
            }
            container.into_any_element()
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
