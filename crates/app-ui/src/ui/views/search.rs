//! Live YouTube Search view with filter pills (`All`, `Videos`, `Channels`, `Playlists`)
//! and virtualized `uniform_list` rich rows (Phase 3).

use std::ops::Range;

use core_types::{SearchFilter, SearchResultItem};
use gpui::{AnyElement, Context, MouseButton, Window, div, prelude::*, px, uniform_list};

use crate::state::{LoadState, ViewMode};
use crate::theme::{
    RADIUS_LG, RADIUS_MD, RADIUS_SM, SP_LG, SP_MD, SP_SM, TEXT_BASE, TEXT_SM, TEXT_XL, TEXT_XS,
    Theme,
};
use crate::ui::shell::AppShell;
use crate::ui::views::{
    ThumbRounding, VideoGridLayout, download_status_for_video, render_cached_thumbnail,
    render_cached_thumbnail_rounded, render_error_card, render_load_more_footer,
    render_loading_list_skeletons, render_loading_skeleton_grid_for, render_video_card_sized,
    render_view_mode_toggle,
};

pub fn render_search_view(
    shell: &mut AppShell,
    route_query: &str,
    window: &Window,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let t = *Theme::global(cx);
    let (active_filter, search_state, result_count, has_more, loading_more) = {
        let feed = shell.feed.read(cx);
        (
            feed.search_filter,
            feed.search_state.clone(),
            feed.search_results.len(),
            feed.search_next_cursor.is_some(),
            feed.search_loading_more,
        )
    };

    let (sidebar_collapsed, inspector_open) = {
        let nav = shell.nav.read(cx);
        (nav.sidebar_collapsed, nav.inspector.is_open())
    };
    let grid = VideoGridLayout::from_window(window, sidebar_collapsed, inspector_open, SP_LG * 2.0);
    let view_mode = shell.search_view_mode;

    let query_owned = route_query.to_string();

    let mut filter_pills: Vec<AnyElement> = Vec::new();
    for (idx, filter) in SearchFilter::ALL.iter().copied().enumerate() {
        let selected = filter == active_filter;
        let q_clone = query_owned.clone();
        filter_pills.push(
            div()
                .id(("search-filter", idx))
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
                        this.run_search(q_clone.clone(), filter, true, cx);
                    }),
                )
                .child(filter.label())
                .into_any_element(),
        );
    }

    let header = div()
        .pb(px(SP_MD))
        .flex()
        .flex_col()
        .gap(px(SP_SM))
        .child(
            div()
                .text_size(px(TEXT_XL))
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(t.text_primary)
                .child(format!("Search results for \"{route_query}\"")),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(SP_SM))
                .children(filter_pills)
                .child(
                    div()
                        .ml_auto()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(SP_SM))
                        .child(
                            div()
                                .text_size(px(TEXT_XS))
                                .text_color(t.text_muted)
                                .child(format!("{result_count} results")),
                        )
                        .child(render_view_mode_toggle(
                            "search",
                            view_mode,
                            |this, next, cx| {
                                this.search_view_mode = next;
                                cx.notify();
                            },
                            cx,
                        )),
                ),
        );

    let body: AnyElement = match search_state {
        LoadState::Idle | LoadState::Loading if result_count == 0 => match view_mode {
            ViewMode::Grid => render_loading_skeleton_grid_for(
                &format!("Searching YouTube for \"{route_query}\"..."),
                grid,
                cx,
            ),
            ViewMode::List => render_loading_list_skeletons(
                &format!("Searching YouTube for \"{route_query}\"..."),
                6,
                cx,
            ),
        },
        LoadState::Error(err) => {
            let q_retry = query_owned.clone();
            render_error_card(
                "YouTube search failed",
                err,
                "search-retry-btn",
                move |this, cx| this.run_search(q_retry.clone(), active_filter, true, cx),
                cx,
            )
        }
        _ if result_count == 0 => div()
            .p(px(24.0))
            .rounded(px(RADIUS_LG))
            .bg(t.card_bg)
            .border_1()
            .border_color(t.border)
            .text_size(px(TEXT_SM))
            .text_color(t.text_muted)
            .child("No matching YouTube results found. Try a different query or filter.")
            .into_any_element(),
        _ => {
            let row_count = match view_mode {
                ViewMode::Grid => result_count.div_ceil(grid.cols),
                ViewMode::List => result_count,
            };
            let list_el = uniform_list(
                "search-results-list",
                row_count,
                cx.processor(|this, range: Range<usize>, window, cx| {
                    let (items, has_more, loading_more) = {
                        let feed = this.feed.read(cx);
                        (
                            feed.search_results.clone(),
                            feed.search_next_cursor.is_some(),
                            feed.search_loading_more,
                        )
                    };
                    if this.search_view_mode == ViewMode::Grid {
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
                        if has_more
                            && !loading_more
                            && (range.end * layout.cols) + layout.cols >= items.len()
                        {
                            cx.spawn(async move |weak, cx| {
                                let _ = weak.update(cx, |shell, cx| shell.load_more_search(cx));
                            })
                            .detach();
                        }
                        let mut rows = Vec::with_capacity(range.len());
                        for row_idx in range {
                            let start = row_idx * layout.cols;
                            if start >= items.len() {
                                continue;
                            }
                            let end = (start + layout.cols).min(items.len());
                            let mut cols: Vec<AnyElement> = Vec::with_capacity(layout.cols);
                            for (offset, item) in items[start..end].iter().enumerate() {
                                cols.push(render_search_grid_card(
                                    this,
                                    item,
                                    start + offset,
                                    layout.thumb_height,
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
                        return rows;
                    }
                    if has_more && !loading_more && range.end + 4 >= items.len() {
                        cx.spawn(async move |weak, cx| {
                            let _ = weak.update(cx, |shell, cx| shell.load_more_search(cx));
                        })
                        .detach();
                    }

                    let mut rows = Vec::with_capacity(range.len());
                    for idx in range {
                        if let Some(item) = items.get(idx) {
                            rows.push(render_search_row(this, item, idx, cx));
                        }
                    }
                    rows
                }),
            )
            .track_scroll(&shell.search_scroll)
            .flex_1()
            .w_full()
            .into_any_element();

            let scroll_row = div()
                .flex()
                .flex_row()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(list_el)
                .child(shell.render_vertical_scrollbar(
                    "search-scrollbar",
                    shell.search_scroll.0.borrow().base_handle.clone(),
                    t,
                    cx,
                ));

            let mut container = div().flex().flex_col().flex_1().min_h_0().w_full().child(scroll_row);
            if let Some(footer) = render_load_more_footer(
                "search-load-more",
                result_count,
                has_more,
                loading_more,
                |this, cx| this.load_more_search(cx),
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

fn render_search_row(
    shell: &mut AppShell,
    item: &SearchResultItem,
    idx: usize,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let t = *Theme::global(cx);

    let card = match item {
        SearchResultItem::Video(video) => {
            let in_wl = shell.library.read(cx).is_in_watch_later(&video.id);
            let thumb = render_cached_thumbnail(
                shell,
                &video.thumbnail_url,
                112.0,
                Some(video.formatted_duration()),
                cx,
            );

            let v_watch = video.clone();
            let v_dl = video.clone();
            let v_wl = video.clone();
            let cid = video.channel_id.clone();

            div()
                .p(px(SP_MD))
                .rounded(px(RADIUS_LG))
                .bg(t.card_bg)
                .border_1()
                .border_color(t.border)
                .hover(move |s| s.border_color(t.accent))
                .flex()
                .flex_row()
                .gap(px(14.0))
                .child(
                    div()
                        .id(("sr-thumb", idx))
                        .w(px(200.0))
                        .flex_shrink_0()
                        .rounded(px(RADIUS_MD))
                        .overflow_hidden()
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.open_watch_video(v_watch.clone(), cx);
                            }),
                        )
                        .child(thumb),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .justify_between()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .text_size(px(TEXT_BASE))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(t.text_primary)
                                        .child(video.title.clone()),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .id(("sr-chan", idx))
                                                .text_size(px(TEXT_XS))
                                                .text_color(t.accent)
                                                .cursor_pointer()
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _, _, cx| {
                                                        if !cid.is_empty() {
                                                            this.open_channel(cid.clone(), cx);
                                                        }
                                                    }),
                                                )
                                                .child(video.channel_name.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(TEXT_XS))
                                                .text_color(t.text_muted)
                                                .child(format!(
                                                    "· {} · {}",
                                                    video.views_text, video.published_text
                                                )),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .id(("sr-dl", idx))
                                        .px(px(12.0))
                                        .py(px(6.0))
                                        .rounded(px(RADIUS_SM))
                                        .bg(t.accent)
                                        .hover(move |s| s.bg(t.accent_hover))
                                        .text_size(px(TEXT_XS))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(t.accent_text)
                                        .cursor_pointer()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                this.handle_quick_download(v_dl.clone(), cx);
                                            }),
                                        )
                                        .child("↓ Download"),
                                )
                                .child(
                                    div()
                                        .id(("sr-wl", idx))
                                        .px(px(10.0))
                                        .py(px(6.0))
                                        .rounded(px(RADIUS_SM))
                                        .bg(t.surface_bg)
                                        .hover(move |s| s.bg(t.card_hover_bg))
                                        .text_size(px(TEXT_XS))
                                        .text_color(if in_wl {
                                            t.accent
                                        } else {
                                            t.text_secondary
                                        })
                                        .cursor_pointer()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                this.toggle_watch_later(v_wl.clone(), cx);
                                            }),
                                        )
                                        .child(if in_wl { "✓ Saved" } else { "+ Watch Later" }),
                                ),
                        ),
                )
        }
        SearchResultItem::Channel {
            channel_id,
            name,
            avatar_url,
            subscriber_count,
            description,
        } => {
            let thumb = render_cached_thumbnail(shell, avatar_url, 72.0, None, cx);
            let cid = channel_id.clone();
            let sub_cid = channel_id.clone();
            let sub_name = name.clone();
            let sub_avatar = avatar_url.clone();
            let is_sub = shell.library.read(cx).is_subscribed(channel_id);

            div()
                .p(px(SP_MD))
                .rounded(px(RADIUS_LG))
                .bg(t.card_bg)
                .border_1()
                .border_color(t.border)
                .hover(move |s| s.border_color(t.accent))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(14.0))
                .child(
                    div()
                        .w(px(72.0))
                        .h(px(72.0))
                        .rounded(px(999.0))
                        .overflow_hidden()
                        .flex_shrink_0()
                        .child(thumb),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(px(TEXT_BASE))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(t.text_primary)
                                .child(format!("Channel · {name}")),
                        )
                        .child(
                            div()
                                .text_size(px(TEXT_XS))
                                .text_color(t.text_muted)
                                .child(
                                    subscriber_count
                                        .clone()
                                        .unwrap_or_else(|| "YouTube Channel".to_string()),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(TEXT_XS))
                                .text_color(t.text_secondary)
                                .child(description.clone()),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(8.0))
                        .child(
                            div()
                                .id(("sr-open-ch", idx))
                                .px(px(12.0))
                                .py(px(7.0))
                                .rounded(px(RADIUS_SM))
                                .bg(t.surface_bg)
                                .hover(move |s| s.bg(t.card_hover_bg))
                                .text_size(px(TEXT_XS))
                                .text_color(t.text_primary)
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        this.open_channel(cid.clone(), cx);
                                    }),
                                )
                                .child("Open Channel"),
                        )
                        .child(
                            div()
                                .id(("sr-sub-ch", idx))
                                .px(px(12.0))
                                .py(px(7.0))
                                .rounded(px(RADIUS_SM))
                                .bg(if is_sub { t.surface_bg } else { t.accent })
                                .text_size(px(TEXT_XS))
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
                )
        }
        SearchResultItem::Playlist {
            playlist_id,
            title,
            channel_name,
            thumbnail_url,
            video_count,
        } => {
            let thumb = render_cached_thumbnail(
                shell,
                thumbnail_url,
                96.0,
                video_count.map(|n| format!("{n} videos")),
                cx,
            );
            let pid = playlist_id.clone();

            div()
                .p(px(SP_MD))
                .rounded(px(RADIUS_LG))
                .bg(t.card_bg)
                .border_1()
                .border_color(t.border)
                .hover(move |s| s.border_color(t.accent))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(14.0))
                .child(
                    div()
                        .w(px(172.0))
                        .rounded(px(RADIUS_MD))
                        .overflow_hidden()
                        .flex_shrink_0()
                        .child(thumb),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(px(TEXT_BASE))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(t.text_primary)
                                .child(format!("Playlist · {title}")),
                        )
                        .child(
                            div()
                                .text_size(px(TEXT_XS))
                                .text_color(t.text_muted)
                                .child(channel_name.clone()),
                        ),
                )
                .child(
                    div()
                        .id(("sr-open-pl", idx))
                        .px(px(12.0))
                        .py(px(7.0))
                        .rounded(px(RADIUS_SM))
                        .bg(t.accent)
                        .hover(move |s| s.bg(t.accent_hover))
                        .text_size(px(TEXT_XS))
                        .text_color(t.accent_text)
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.open_playlist(pid.clone(), cx);
                            }),
                        )
                        .child("Open Playlist"),
                )
        }
    };

    div().w_full().pb(px(10.0)).child(card).into_any_element()
}

fn render_search_grid_card(
    shell: &mut AppShell,
    item: &SearchResultItem,
    idx: usize,
    thumb_height: f32,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let t = *Theme::global(cx);
    match item {
        SearchResultItem::Video(video) => {
            let dl_status = download_status_for_video(shell, video, cx);
            render_video_card_sized(shell, video, "sr-card", thumb_height, dl_status, t, cx)
        }
        SearchResultItem::Channel {
            channel_id,
            name,
            avatar_url,
            subscriber_count,
            ..
        } => {
            let cid = channel_id.clone();
            let avatar = render_cached_thumbnail_rounded(
                shell,
                avatar_url,
                72.0,
                None,
                ThumbRounding::All(999.0),
                cx,
            );
            div()
                .flex_1()
                .min_w_0()
                .p(px(SP_MD))
                .rounded(px(RADIUS_LG))
                .bg(t.card_bg)
                .border_1()
                .border_color(t.border)
                .hover(move |s| s.border_color(t.accent).bg(t.card_hover_bg))
                .flex()
                .flex_col()
                .items_center()
                .justify_between()
                .gap(px(SP_SM))
                .child(
                    div()
                        .w(px(72.0))
                        .h(px(72.0))
                        .rounded(px(999.0))
                        .overflow_hidden()
                        .child(avatar),
                )
                .child(
                    div()
                        .w_full()
                        .text_center()
                        .overflow_hidden()
                        .truncate()
                        .text_size(px(TEXT_BASE))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.text_primary)
                        .child(name.clone()),
                )
                .child(
                    div()
                        .text_size(px(TEXT_XS))
                        .text_color(t.text_muted)
                        .child(
                            subscriber_count
                                .clone()
                                .unwrap_or_else(|| "Channel".to_string()),
                        ),
                )
                .child(
                    div()
                        .id(("sr-grid-open-ch", idx))
                        .w_full()
                        .h(px(30.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(RADIUS_SM))
                        .bg(t.accent)
                        .hover(move |s| s.bg(t.accent_hover))
                        .text_size(px(TEXT_XS))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.accent_text)
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.open_channel(cid.clone(), cx);
                            }),
                        )
                        .child("Open Channel"),
                )
                .into_any_element()
        }
        SearchResultItem::Playlist {
            playlist_id,
            title,
            channel_name,
            thumbnail_url,
            video_count,
        } => {
            let pid = playlist_id.clone();
            let badge = video_count.map(|c| format!("{c} videos"));
            let thumb = render_cached_thumbnail_rounded(
                shell,
                thumbnail_url,
                thumb_height,
                badge,
                ThumbRounding::Top(RADIUS_LG - 1.0),
                cx,
            );
            div()
                .flex_1()
                .min_w_0()
                .rounded(px(RADIUS_LG))
                .bg(t.card_bg)
                .border_1()
                .border_color(t.border)
                .hover(move |s| s.border_color(t.accent).bg(t.card_hover_bg))
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(thumb)
                .child(
                    div()
                        .p(px(SP_MD))
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .truncate()
                                .text_size(px(TEXT_SM))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(t.text_primary)
                                .child(title.clone()),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .truncate()
                                .text_size(px(TEXT_XS))
                                .text_color(t.text_muted)
                                .child(channel_name.clone()),
                        )
                        .child(
                            div()
                                .id(("sr-grid-open-pl", idx))
                                .w_full()
                                .h(px(30.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(RADIUS_SM))
                                .bg(t.accent)
                                .hover(move |s| s.bg(t.accent_hover))
                                .text_size(px(TEXT_XS))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(t.accent_text)
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        this.open_playlist(pid.clone(), cx);
                                    }),
                                )
                                .child("Open Playlist"),
                        ),
                )
                .into_any_element()
        }
    }
}
