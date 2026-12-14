//! Live YouTube Playlist view with header, video count, "Queue All Videos" button,
//! and virtualized `uniform_list` video rows (Phase 3).

use std::ops::Range;

use gpui::{AnyElement, Context, MouseButton, Window, div, prelude::*, px, uniform_list};

use crate::state::{LoadState, ViewMode};
use crate::theme::{
    RADIUS_LG, RADIUS_MD, RADIUS_SM, SP_LG, SP_MD, SP_SM, TEXT_BASE, TEXT_SM, TEXT_XL, TEXT_XS,
    Theme,
};
use crate::ui::shell::AppShell;
use crate::ui::views::{
    VideoGridLayout, download_status_for_video, render_cached_thumbnail, render_error_card,
    render_load_more_footer, render_loading_list_skeletons, render_loading_skeleton_grid_for,
    render_video_card_sized, render_view_mode_toggle,
};

pub fn render_playlist_view(
    shell: &mut AppShell,
    route_playlist_id: &str,
    window: &Window,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let t = *Theme::global(cx);
    let (state, page_opt) = {
        let feed = shell.feed.read(cx);
        (feed.playlist_state.clone(), feed.playlist_page.clone())
    };
    let (sidebar_collapsed, inspector_open) = {
        let nav = shell.nav.read(cx);
        (nav.sidebar_collapsed, nav.inspector.is_open())
    };
    let grid = VideoGridLayout::from_window(window, sidebar_collapsed, inspector_open, SP_LG * 2.0);
    let view_mode = shell.playlist_view_mode;
    let pid_owned = route_playlist_id.to_string();

    match state {
        LoadState::Idle | LoadState::Loading if page_opt.is_none() => div()
            .size_full()
            .p(px(SP_LG))
            .flex()
            .flex_col()
            .child(match view_mode {
                ViewMode::Grid => render_loading_skeleton_grid_for(
                    &format!("Loading YouTube playlist ({route_playlist_id})..."),
                    grid,
                    cx,
                ),
                ViewMode::List => render_loading_list_skeletons(
                    &format!("Loading YouTube playlist ({route_playlist_id})..."),
                    6,
                    cx,
                ),
            })
            .into_any_element(),
        LoadState::Error(err) => div()
            .size_full()
            .p(px(SP_LG))
            .child(render_error_card(
                "Failed to load playlist",
                err,
                "playlist-retry-btn",
                move |this, cx| this.load_playlist(pid_owned.clone(), true, cx),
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
                    .child("Playlist data unavailable.")
                    .into_any_element();
            };

            let videos_for_batch = page.videos.clone();
            let count_label = page
                .video_count
                .map(|c| format!("{c} videos"))
                .unwrap_or_else(|| format!("{} videos", page.videos.len()));

            let header = div()
                .pb(px(SP_MD))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(14.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(px(TEXT_XL))
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(t.text_primary)
                                .child(page.title.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(TEXT_XS))
                                .text_color(t.text_muted)
                                .child(format!("{} · {count_label}", page.channel_name)),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(SP_SM))
                        .child(render_view_mode_toggle(
                            "playlist",
                            view_mode,
                            |this, next, cx| {
                                this.playlist_view_mode = next;
                                cx.notify();
                            },
                            cx,
                        ))
                        .child(
                            div()
                                .id("playlist-queue-all")
                                .px(px(16.0))
                                .py(px(9.0))
                                .rounded(px(RADIUS_MD))
                                .bg(t.accent)
                                .hover(move |s| s.bg(t.accent_hover))
                                .text_size(px(TEXT_SM))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(t.accent_text)
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        this.queue_all_playlist_videos(
                                            videos_for_batch.clone(),
                                            cx,
                                        );
                                    }),
                                )
                                .child(format!("↓ Queue All Videos ({})", page.videos.len())),
                        ),
                );

            let (has_more, loading_more) = {
                let feed = shell.feed.read(cx);
                (
                    feed.playlist_next_cursor.is_some(),
                    feed.playlist_loading_more,
                )
            };
            let count = page.videos.len();
            let body: AnyElement = if count == 0 {
                div()
                    .p(px(20.0))
                    .text_size(px(TEXT_SM))
                    .text_color(t.text_muted)
                    .child("This playlist contains no publicly accessible videos.")
                    .into_any_element()
            } else {
                let row_count = match view_mode {
                    ViewMode::Grid => count.div_ceil(grid.cols),
                    ViewMode::List => count,
                };
                let list_el = uniform_list(
                    "playlist-videos-list",
                    row_count,
                    cx.processor(|this, range: Range<usize>, window, cx| {
                        let (videos, has_more, loading_more) = {
                            let feed = this.feed.read(cx);
                            (
                                feed.playlist_page
                                    .as_ref()
                                    .map(|p| p.videos.clone())
                                    .unwrap_or_default(),
                                feed.playlist_next_cursor.is_some(),
                                feed.playlist_loading_more,
                            )
                        };
                        if this.playlist_view_mode == ViewMode::Grid {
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
                                && (range.end * layout.cols) + layout.cols >= videos.len()
                            {
                                cx.spawn(async move |weak, cx| {
                                    let _ = weak
                                        .update(cx, |shell, cx| shell.load_more_playlist(cx));
                                })
                                .detach();
                            }
                            let mut rows = Vec::with_capacity(range.len());
                            for row_idx in range {
                                let start = row_idx * layout.cols;
                                if start >= videos.len() {
                                    continue;
                                }
                                let end = (start + layout.cols).min(videos.len());
                                let mut cols: Vec<AnyElement> = Vec::with_capacity(layout.cols);
                                let card_theme = *Theme::global(cx);
                                for video in &videos[start..end] {
                                    let dl_status = download_status_for_video(this, video, cx);
                                    cols.push(render_video_card_sized(
                                        this,
                                        video,
                                        "pl-card",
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
                            return rows;
                        }
                        if has_more && !loading_more && range.end + 4 >= videos.len() {
                            cx.spawn(async move |weak, cx| {
                                let _ = weak.update(cx, |shell, cx| shell.load_more_playlist(cx));
                            })
                            .detach();
                        }
                        let t = *Theme::global(cx);
                        let mut rows = Vec::with_capacity(range.len());

                        for idx in range {
                            if let Some(video) = videos.get(idx) {
                                let thumb = render_cached_thumbnail(
                                    this,
                                    &video.thumbnail_url,
                                    76.0,
                                    Some(video.formatted_duration()),
                                    cx,
                                );
                                let v_watch = video.clone();
                                let v_dl = video.clone();

                                rows.push(
                                    div()
                                        .w_full()
                                        .pb(px(8.0))
                                        .child(
                                            div()
                                                .p(px(10.0))
                                                .rounded(px(RADIUS_LG))
                                                .bg(t.card_bg)
                                                .border_1()
                                                .border_color(t.border)
                                                .hover(move |s| s.border_color(t.accent))
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(12.0))
                                                .child(
                                                    div()
                                                        .w(px(26.0))
                                                        .text_size(px(TEXT_XS))
                                                        .text_color(t.text_muted)
                                                        .child(format!("{}", idx + 1)),
                                                )
                                                .child(
                                                    div()
                                                        .id(("pl-thumb", idx))
                                                        .w(px(136.0))
                                                        .rounded(px(RADIUS_MD))
                                                        .overflow_hidden()
                                                        .flex_shrink_0()
                                                        .cursor_pointer()
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(move |this, _, _, cx| {
                                                                this.open_watch_video(
                                                                    v_watch.clone(),
                                                                    cx,
                                                                );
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
                                                        .gap(px(3.0))
                                                        .child(
                                                            div()
                                                                .text_size(px(TEXT_BASE))
                                                                .font_weight(
                                                                    gpui::FontWeight::MEDIUM,
                                                                )
                                                                .text_color(t.text_primary)
                                                                .child(video.title.clone()),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_size(px(TEXT_XS))
                                                                .text_color(t.text_muted)
                                                                .child(video.channel_name.clone()),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .id(("pl-dl", idx))
                                                        .px(px(12.0))
                                                        .py(px(6.0))
                                                        .rounded(px(RADIUS_SM))
                                                        .bg(t.accent)
                                                        .hover(move |s| s.bg(t.accent_hover))
                                                        .text_size(px(TEXT_XS))
                                                        .text_color(t.accent_text)
                                                        .cursor_pointer()
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(move |this, _, _, cx| {
                                                                this.handle_quick_download(
                                                                    v_dl.clone(),
                                                                    cx,
                                                                );
                                                            }),
                                                        )
                                                        .child("↓ Download"),
                                                ),
                                        )
                                        .into_any_element(),
                                );
                            }
                        }
                        rows
                    }),
                )
                .track_scroll(&shell.playlist_scroll)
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
                        "playlist-scrollbar",
                        shell.playlist_scroll.0.borrow().base_handle.clone(),
                        t,
                        cx,
                    ));

                let mut container = div().flex().flex_col().flex_1().min_h_0().w_full().child(scroll_row);
                if let Some(footer) = render_load_more_footer(
                    "playlist-load-more",
                    count,
                    has_more,
                    loading_more,
                    |this, cx| this.load_more_playlist(cx),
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
