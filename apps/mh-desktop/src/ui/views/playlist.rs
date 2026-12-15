//! Playlist page: YouTube-style header card with iOS-tactile
//! Download All button, wrapping video grid, Load More pagination,
//! and a dedicated pulsing playlist skeleton.

use gpui::{AnyElement, Context, FontWeight, div, prelude::*, px};
use mh_downloader::types::QualityPreset;

use crate::state::LoadState;
use crate::strings::Strings;
use crate::theme::{RADIUS_LG, SP_LG, SP_MD, SP_SM, TEXT_2XL, TEXT_BASE, TEXT_LG, TEXT_SM, Theme};
use crate::ui::components::ios_button::ios_pill;
use crate::ui::components::video_card;
use crate::ui::icons::{Icon, icon};
use crate::ui::shell::AppShell;
use crate::ui::views::skeleton_playlist;

pub fn render(shell: &mut AppShell, cx: &mut Context<AppShell>) -> AnyElement {
    let theme = *Theme::global(cx);
    let strings = *Strings::global(cx);

    match &shell.state.playlist {
        LoadState::Idle | LoadState::Loading => {
            skeleton_playlist(theme, shell.state.skeleton_pulse)
        }
        LoadState::Error(message) => {
            let message = message.clone();
            div()
                .flex()
                .flex_col()
                .gap(px(SP_MD))
                .child(
                    div()
                        .text_size(px(TEXT_LG))
                        .text_color(theme.error)
                        .child(strings.load_failed),
                )
                .child(
                    div()
                        .text_size(px(TEXT_BASE))
                        .text_color(theme.text_muted)
                        .child(message),
                )
                .into_any_element()
        }
        LoadState::Ready(info) => {
            let info = info.clone();
            let videos = info.videos.clone();
            let preset = QualityPreset::from_key(&shell.state.settings.default_preset);
            let cards: Vec<AnyElement> = info
                .videos
                .iter()
                .enumerate()
                .map(|(idx, card)| video_card::render(shell, card, idx, cx).into_any_element())
                .collect();

            let count_text = strings.videos_count(info.videos.len());
            let subtitle = if info.channel_name.trim().is_empty() {
                count_text
            } else {
                format!("{} \u{b7} {}", info.channel_name, count_text)
            };

            let mut column = div()
                .flex()
                .flex_col()
                .gap(px(20.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(SP_LG))
                        .p(px(20.))
                        .rounded(px(RADIUS_LG))
                        .bg(theme.elevated)
                        .border_1()
                        .border_color(theme.border)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(SP_SM))
                                .child(
                                    div()
                                        .text_size(px(TEXT_2XL))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(theme.text_primary)
                                        .child(info.title.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(TEXT_SM))
                                        .text_color(theme.text_secondary)
                                        .child(subtitle),
                                ),
                        )
                        .child(
                            div()
                                .id("playlist-download-all")
                                .flex()
                                .items_center()
                                .gap(px(SP_SM))
                                .flex_none()
                                .px(px(20.))
                                .py(px(10.))
                                .rounded(px(999.))
                                .bg(theme.primary)
                                .border_1()
                                .border_color(theme.primary)
                                .text_color(theme.on_primary)
                                .text_size(px(TEXT_BASE))
                                .font_weight(FontWeight::SEMIBOLD)
                                .cursor_pointer()
                                .hover(|el| {
                                    el.bg(theme.primary_hover).border_color(theme.primary_hover)
                                })
                                .active(|el| el.opacity(0.72))
                                .on_click(cx.listener(move |shell, _event, _window, cx| {
                                    for video in &videos {
                                        shell.start_quick_download(video, preset.clone(), cx);
                                    }
                                }))
                                .child(icon(Icon::Download, 16., theme.on_primary))
                                .child(strings.download_all),
                        ),
                )
                .child(div().flex().flex_wrap().gap(px(SP_LG)).children(cards));

            if shell.state.playlist_cursor.is_some() {
                let loading_more = shell.state.playlist_loading_more;
                column = column.child(
                    div().flex().justify_center().py(px(SP_SM)).child(
                        ios_pill(
                            "playlist-load-more",
                            if loading_more {
                                strings.loading_more.to_string()
                            } else {
                                strings.load_more.to_string()
                            },
                            false,
                            loading_more,
                            theme,
                        )
                        .on_click(cx.listener(
                            |shell, _event, _window, cx| {
                                shell.load_more_playlist(cx);
                            },
                        )),
                    ),
                );
            }
            column.into_any_element()
        }
    }
}
