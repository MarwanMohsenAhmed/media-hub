//! Live YouTube Search view with filter pills (`All`, `Videos`, `Channels`, `Playlists`)
//! and virtualized `uniform_list` rich rows (Phase 3).

use std::ops::Range;

use core_types::{SearchFilter, SearchResultItem};
use gpui::{AnyElement, Context, MouseButton, div, prelude::*, px, uniform_list};

use crate::state::LoadState;
use crate::theme::{
    RADIUS_LG, RADIUS_MD, RADIUS_SM, SP_LG, SP_MD, SP_SM, TEXT_BASE, TEXT_SM, TEXT_XL, TEXT_XS,
    Theme,
};
use crate::ui::shell::AppShell;
use crate::ui::views::{render_cached_thumbnail, render_error_card};

pub fn render_search_view(
    shell: &mut AppShell,
    route_query: &str,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let t = *Theme::global(cx);
    let (active_filter, search_state, result_count) = {
        let feed = shell.feed.read(cx);
        (
            feed.search_filter,
            feed.search_state.clone(),
            feed.search_results.len(),
        )
    };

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
                        .text_size(px(TEXT_XS))
                        .text_color(t.text_muted)
                        .child(format!("{result_count} results")),
                ),
        );

    let body: AnyElement = match search_state {
        LoadState::Idle | LoadState::Loading if result_count == 0 => div()
            .p(px(24.0))
            .rounded(px(RADIUS_LG))
            .bg(t.card_bg)
            .border_1()
            .border_color(t.border)
            .text_size(px(TEXT_SM))
            .text_color(t.text_secondary)
            .child(format!("Searching YouTube for \"{route_query}\"..."))
            .into_any_element(),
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
        _ => uniform_list(
            "search-results-list",
            result_count,
            cx.processor(|this, range: Range<usize>, _window, cx| {
                let items = this.feed.read(cx).search_results.clone();
                let mut rows = Vec::with_capacity(range.len());

                for idx in range {
                    if let Some(item) = items.get(idx) {
                        rows.push(render_search_row(this, item, idx, cx));
                    }
                }
                rows
            }),
        )
        .flex_1()
        .w_full()
        .into_any_element(),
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
