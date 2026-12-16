//! Reusable YouTube-proportioned video card (312px wide):
//! 16:9 12px-rounded thumbnail with duration badge, channel
//! monogram avatar, 2-line 15px title, channel name, views/date,
//! and compact 1-click download pill with instant Added feedback.

use gpui::{Context, FontWeight, ObjectFit, div, img, prelude::*, px};
use mh_downloader::types::QualityPreset;
use mh_youtube::VideoCard;

use crate::strings::Strings;
use crate::theme::{
    RADIUS_LG, RADIUS_XS, SP_MD, SP_SM, SP_XS, TEXT_2XS, TEXT_MD, TEXT_SM, TEXT_XS, Theme,
};
use crate::thumb_cache::ThumbState;
use crate::ui::icons::{Icon, icon};
use crate::ui::shell::AppShell;

fn channel_initial(name: &str) -> String {
    name.trim()
        .chars()
        .next()
        .map(|ch| ch.to_uppercase().collect())
        .unwrap_or_else(|| "?".to_string())
}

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
    let avatar_channel_id = card.channel_id.clone();
    let channel_id = card.channel_id.clone();
    let download_card = card.clone();
    let preset = QualityPreset::from_key(&shell.state.settings.default_preset);
    let duration_label = mh_youtube::format_duration(card.duration_secs, card.is_live);
    let just_added = shell.state.recently_queued.contains(&card.id);

    let thumbnail = div()
        .id(("video-thumb", idx))
        .relative()
        .w(px(312.))
        .h(px(176.))
        .rounded(px(RADIUS_LG))
        .overflow_hidden()
        .bg(theme.thumb)
        .border_1()
        .border_color(theme.surface)
        .cursor_pointer()
        .hover(|el| el.opacity(0.9).border_color(theme.border))
        .active(|el| el.opacity(0.8))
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
                .child(icon(Icon::Play, 34., theme.text_muted))
                .into_any_element(),
        })
        .when(!duration_label.trim().is_empty(), |el| {
            el.child(
                div()
                    .absolute()
                    .bottom(px(SP_SM))
                    .right(px(SP_SM))
                    .px(px(6.))
                    .py(px(2.))
                    .rounded(px(RADIUS_XS))
                    .bg(theme.background.alpha(0.84))
                    .text_color(theme.text_primary)
                    .text_size(px(TEXT_2XS))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(duration_label),
            )
        });

    let mut avatar = div()
        .id(("video-avatar", idx))
        .flex()
        .items_center()
        .justify_center()
        .flex_none()
        .w(px(36.))
        .h(px(36.))
        .rounded(px(999.))
        .bg(theme.card)
        .border_1()
        .border_color(theme.border)
        .text_size(px(TEXT_SM))
        .font_weight(FontWeight::BOLD)
        .text_color(theme.text_primary)
        .child(channel_initial(&card.channel_name));
    if !avatar_channel_id.is_empty() {
        avatar = avatar
            .cursor_pointer()
            .hover(|el| el.bg(theme.card_hover).border_color(theme.text_muted))
            .active(|el| el.opacity(0.78))
            .on_click(cx.listener(move |shell, _event, _window, cx| {
                shell.open_channel(avatar_channel_id.clone(), cx);
            }));
    }

    let mut channel = div()
        .id(("video-channel", idx))
        .text_size(px(TEXT_SM))
        .text_color(theme.text_secondary)
        .child(card.channel_name.clone());
    if !channel_id.is_empty() {
        channel = channel
            .cursor_pointer()
            .hover(|el| el.text_color(theme.text_primary))
            .active(|el| el.opacity(0.75))
            .on_click(cx.listener(move |shell, _event, _window, cx| {
                shell.open_channel(channel_id.clone(), cx);
            }));
    }

    let meta_text = match (
        card.views_text.trim().is_empty(),
        card.published_text.trim().is_empty(),
    ) {
        (true, true) => String::new(),
        (false, true) => card.views_text.clone(),
        (true, false) => card.published_text.clone(),
        (false, false) => format!("{} \u{b7} {}", card.views_text, card.published_text),
    };

    div()
        .flex()
        .flex_col()
        .gap(px(SP_MD))
        .w(px(312.))
        .pb(px(SP_SM))
        .child(thumbnail)
        .child(
            div().flex().gap(px(SP_MD)).child(avatar).child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(SP_XS))
                    .flex_1()
                    .overflow_hidden()
                    .child(
                        div()
                            .id(("video-title", idx))
                            .h(px(42.))
                            .overflow_hidden()
                            .line_height(px(21.))
                            .text_size(px(TEXT_MD))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_primary)
                            .cursor_pointer()
                            .hover(|el| el.text_color(theme.primary))
                            .active(|el| el.opacity(0.78))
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
                            .gap(px(SP_SM))
                            .child(
                                div()
                                    .flex_1()
                                    .overflow_hidden()
                                    .text_size(px(TEXT_XS))
                                    .text_color(theme.text_secondary)
                                    .child(meta_text),
                            )
                            .child(
                                div()
                                    .id(("video-download", idx))
                                    .flex()
                                    .items_center()
                                    .gap(px(SP_XS))
                                    .flex_none()
                                    .px(px(10.))
                                    .py(px(5.))
                                    .rounded(px(999.))
                                    .bg(if just_added {
                                        theme.success
                                    } else {
                                        theme.primary
                                    })
                                    .text_color(theme.on_primary)
                                    .text_size(px(TEXT_XS))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .cursor_pointer()
                                    .hover(move |el| {
                                        el.bg(if just_added {
                                            theme.success
                                        } else {
                                            theme.primary_hover
                                        })
                                    })
                                    .active(|el| el.opacity(0.72))
                                    .on_click(cx.listener(move |shell, _event, _window, cx| {
                                        shell.start_quick_download(
                                            &download_card,
                                            preset.clone(),
                                            cx,
                                        );
                                    }))
                                    .child(icon(
                                        if just_added {
                                            Icon::Check
                                        } else {
                                            Icon::Download
                                        },
                                        13.,
                                        theme.on_primary,
                                    ))
                                    .child(if just_added {
                                        strings.added_short
                                    } else {
                                        strings.download
                                    }),
                            ),
                    ),
            ),
        )
}
