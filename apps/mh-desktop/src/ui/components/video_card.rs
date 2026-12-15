//! Reusable 280px video card: 16:9 thumbnail with duration
//! badge, two-line title, channel, views/date, and one-click
//! download. Used by Home, Search, Channel, and Playlist.

use gpui::{Context, FontWeight, ObjectFit, div, img, prelude::*, px};
use mh_downloader::types::QualityPreset;
use mh_youtube::VideoCard;

use crate::strings::Strings;
use crate::theme::{RADIUS_MD, RADIUS_SM, SP_MD, SP_SM, TEXT_BASE, TEXT_SM, TEXT_XS, Theme};
use crate::thumb_cache::ThumbState;
use crate::ui::icons::{Icon, icon};
use crate::ui::shell::AppShell;

pub fn render(
    shell: &mut AppShell,
    card: &VideoCard,
    idx: usize,
    cx: &mut Context<AppShell>,
) -> impl IntoElement {
    let theme = *Theme::global(cx);
    let strings = *Strings::global(cx);
    let thumb_state = shell.thumbs.update(cx, |cache, cx| {
        cache.get_or_request(&card.thumbnail_url, cx)
    });
    let video_id = card.id.clone();
    let title_video_id = card.id.clone();
    let channel_id = card.channel_id.clone();
    let download_card = card.clone();
    let preset = QualityPreset::from_key(&shell.state.settings.default_preset);

    let thumbnail = div()
        .id(("video-thumb", idx))
        .relative()
        .w(px(280.))
        .h(px(158.))
        .rounded(px(RADIUS_MD))
        .overflow_hidden()
        .bg(theme.thumb)
        .cursor_pointer()
        .hover(|el| el.opacity(0.92))
        .on_click(cx.listener(move |shell, _event, _window, cx| {
            shell.open_watch(video_id.clone(), cx);
        }))
        .child(match thumb_state {
            ThumbState::Ready(path) => div()
                .size_full()
                .child(img(path).size_full().object_fit(ObjectFit::Cover))
                .into_any_element(),
            ThumbState::Loading | ThumbState::Failed => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(icon(Icon::Play, 36., theme.text_muted))
                .into_any_element(),
        })
        .child(
            div()
                .absolute()
                .bottom(px(SP_SM))
                .right(px(SP_SM))
                .px(px(SP_SM))
                .py(px(2.))
                .rounded(px(RADIUS_SM))
                .bg(theme.background.alpha(0.85))
                .text_color(theme.text_primary)
                .text_size(px(TEXT_XS))
                .font_weight(FontWeight::SEMIBOLD)
                .child(mh_youtube::format_duration(card.duration_secs)),
        );

    let mut channel = div()
        .id(("video-channel", idx))
        .text_size(px(TEXT_SM))
        .text_color(theme.text_secondary)
        .child(card.channel_name.clone());
    if !channel_id.is_empty() {
        channel = channel
            .cursor_pointer()
            .hover(|el| el.text_color(theme.primary))
            .on_click(cx.listener(move |shell, _event, _window, cx| {
                shell.open_channel(channel_id.clone(), cx);
            }));
    }

    div()
        .flex()
        .flex_col()
        .gap(px(SP_SM))
        .w(px(280.))
        .child(thumbnail)
        .child(
            div()
                .id(("video-title", idx))
                .h(px(40.))
                .overflow_hidden()
                .text_size(px(TEXT_BASE))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_primary)
                .cursor_pointer()
                .hover(|el| el.text_color(theme.primary))
                .on_click(cx.listener(move |shell, _event, _window, cx| {
                    shell.open_watch(title_video_id.clone(), cx);
                }))
                .child(card.title.clone()),
        )
        .child(channel)
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(SP_MD))
                .child(
                    div()
                        .text_size(px(TEXT_SM))
                        .text_color(theme.text_muted)
                        .child(
                            match (card.views_text.is_empty(), card.published_text.is_empty()) {
                                (true, true) => String::new(),
                                (false, true) => card.views_text.clone(),
                                (true, false) => card.published_text.clone(),
                                (false, false) => {
                                    format!("{} \u{b7} {}", card.views_text, card.published_text)
                                }
                            },
                        ),
                )
                .child(
                    div()
                        .id(("video-download", idx))
                        .flex()
                        .items_center()
                        .gap(px(SP_SM))
                        .px(px(SP_MD))
                        .py(px(SP_SM))
                        .rounded(px(999.))
                        .bg(theme.primary)
                        .text_color(theme.on_primary)
                        .text_size(px(TEXT_SM))
                        .font_weight(FontWeight::SEMIBOLD)
                        .cursor_pointer()
                        .hover(|el| el.bg(theme.primary_hover))
                        .active(|el| el.opacity(0.85))
                        .on_click(cx.listener(move |shell, _event, _window, cx| {
                            shell.start_quick_download(&download_card, preset.clone(), cx);
                        }))
                        .child(icon(Icon::Download, 14., theme.on_primary))
                        .child(strings.download),
                ),
        )
}
