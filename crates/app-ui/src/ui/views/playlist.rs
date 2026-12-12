//! Live YouTube Playlist view with header, video count, "Queue All Videos" button,
//! and virtualized `uniform_list` video rows (Phase 3).

use std::ops::Range;

use gpui::{AnyElement, Context, MouseButton, div, prelude::*, px, uniform_list};

use crate::state::LoadState;
use crate::theme::{
    RADIUS_LG, RADIUS_MD, RADIUS_SM, SP_LG, SP_MD, TEXT_BASE, TEXT_SM, TEXT_XL, TEXT_XS, Theme,
};
use crate::ui::shell::AppShell;
use crate::ui::views::{render_cached_thumbnail, render_error_card};

pub fn render_playlist_view(
    shell: &mut AppShell,
    route_playlist_id: &str,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let t = *Theme::global(cx);
    let (state, page_opt) = {
        let feed = shell.feed.read(cx);
        (feed.playlist_state.clone(), feed.playlist_page.clone())
    };
    let pid_owned = route_playlist_id.to_string();

    match state {
        LoadState::Idle | LoadState::Loading if page_opt.is_none() => div()
            .size_full()
            .p(px(SP_LG))
            .child(
                div()
                    .p(px(24.0))
                    .rounded(px(RADIUS_LG))
                    .bg(t.card_bg)
                    .border_1()
                    .border_color(t.border)
                    .text_size(px(TEXT_SM))
                    .text_color(t.text_secondary)
                    .child(format!("Loading YouTube playlist ({route_playlist_id})...")),
            )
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
                                this.queue_all_playlist_videos(videos_for_batch.clone(), cx);
                            }),
                        )
                        .child(format!("↓ Queue All Videos ({})", page.videos.len())),
                );

            let count = page.videos.len();
            let body: AnyElement = if count == 0 {
                div()
                    .p(px(20.0))
                    .text_size(px(TEXT_SM))
                    .text_color(t.text_muted)
                    .child("This playlist contains no publicly accessible videos.")
                    .into_any_element()
            } else {
                uniform_list(
                    "playlist-videos-list",
                    count,
                    cx.processor(|this, range: Range<usize>, _window, cx| {
                        let videos = this
                            .feed
                            .read(cx)
                            .playlist_page
                            .as_ref()
                            .map(|p| p.videos.clone())
                            .unwrap_or_default();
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
