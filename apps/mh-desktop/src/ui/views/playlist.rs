//! Playlist page: header card with Download All over a wrapping
//! grid of the playlist's videos.

use gpui::{AnyElement, Context, FontWeight, div, prelude::*, px};
use mh_downloader::types::QualityPreset;

use crate::state::LoadState;
use crate::strings::Strings;
use crate::theme::{RADIUS_MD, SP_LG, SP_MD, SP_SM, TEXT_BASE, TEXT_LG, TEXT_SM, TEXT_XL, Theme};
use crate::ui::components::video_card;
use crate::ui::icons::{Icon, icon};
use crate::ui::shell::AppShell;
use crate::ui::views::skeleton_grid;

pub fn render(shell: &mut AppShell, cx: &mut Context<AppShell>) -> AnyElement {
    let theme = *Theme::global(cx);
    let strings = *Strings::global(cx);

    match &shell.state.playlist {
        LoadState::Idle | LoadState::Loading => skeleton_grid(theme),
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
            div()
                .flex()
                .flex_col()
                .gap(px(SP_LG))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(SP_LG))
                        .p(px(SP_LG))
                        .rounded(px(RADIUS_MD))
                        .bg(theme.card)
                        .border_1()
                        .border_color(theme.border)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(SP_SM))
                                .child(
                                    div()
                                        .text_size(px(TEXT_XL))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(theme.text_primary)
                                        .child(info.title.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(TEXT_SM))
                                        .text_color(theme.text_muted)
                                        .child(format!(
                                            "{} · {}",
                                            info.channel_name,
                                            strings.videos_count(info.videos.len())
                                        )),
                                ),
                        )
                        .child(
                            div()
                                .id("playlist-download-all")
                                .flex()
                                .items_center()
                                .gap(px(SP_SM))
                                .px(px(SP_LG))
                                .py(px(SP_MD))
                                .rounded(px(999.))
                                .bg(theme.primary)
                                .text_color(theme.on_primary)
                                .text_size(px(TEXT_BASE))
                                .font_weight(FontWeight::SEMIBOLD)
                                .cursor_pointer()
                                .hover(|el| el.bg(theme.primary_hover))
                                .active(|el| el.opacity(0.85))
                                .on_click(cx.listener(move |shell, _event, _window, cx| {
                                    for video in &videos {
                                        shell.start_quick_download(video, preset.clone(), cx);
                                    }
                                }))
                                .child(icon(Icon::Download, 16., theme.on_primary))
                                .child(strings.download_all),
                        ),
                )
                .child(div().flex().flex_wrap().gap(px(SP_LG)).children(cards))
                .into_any_element()
        }
    }
}
