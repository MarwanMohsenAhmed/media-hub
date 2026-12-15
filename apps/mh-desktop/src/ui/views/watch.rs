//! Watch view (YouTube metadata, 1-click presets, optional
//! exact-format probe, related videos) and the universal
//! external URL view (any yt-dlp-supported link).

use gpui::{AnyElement, Context, ObjectFit, div, img, prelude::*, px};
use mh_downloader::types::{DownloadRequest, QualityPreset};
use mh_youtube::VideoInfo;

use crate::state::LoadState;
use crate::strings::Strings;
use crate::theme::{
    RADIUS_MD, SP_LG, SP_MD, SP_SM, SP_XS, TEXT_BASE, TEXT_LG, TEXT_SM, TEXT_XL, Theme,
};
use crate::thumb_cache::ThumbState;
use crate::ui::components::video_card;
use crate::ui::icons::{Icon, icon};
use crate::ui::shell::{AppShell, open_external_in_os};
use crate::ui::views::skeleton_grid;

fn pill(
    id: impl Into<gpui::ElementId>,
    label: String,
    primary: bool,
    theme: Theme,
) -> gpui::Stateful<gpui::Div> {
    let (bg, fg) = if primary {
        (theme.primary, theme.on_primary)
    } else {
        (theme.card, theme.text_primary)
    };
    div()
        .id(id)
        .px(px(SP_MD))
        .py(px(SP_SM))
        .rounded(px(999.))
        .bg(bg)
        .text_size(px(TEXT_SM))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(fg)
        .cursor_pointer()
        .hover(move |style| {
            style.bg(if primary {
                theme.primary_hover
            } else {
                theme.card_hover
            })
        })
        .child(label)
}

fn preset_buttons(
    shell: &AppShell,
    theme: Theme,
    strings: Strings,
    cx: &mut Context<AppShell>,
    make_request: impl Fn(QualityPreset) -> DownloadRequest + Clone + 'static,
) -> Vec<AnyElement> {
    let default_preset = QualityPreset::from_key(&shell.state.settings.default_preset);
    QualityPreset::QUICK_PRESETS
        .iter()
        .enumerate()
        .map(|(idx, preset)| {
            let preset = preset.clone();
            let make_request = make_request.clone();
            pill(
                ("preset", idx),
                strings.download_preset(&preset.label()),
                preset == default_preset,
                theme,
            )
            .on_click(cx.listener(move |shell, _, _, cx| {
                shell.enqueue_download(make_request(preset.clone()), cx);
            }))
            .into_any_element()
        })
        .collect()
}

fn format_pills(
    shell: &AppShell,
    theme: Theme,
    cx: &mut Context<AppShell>,
    make_request: impl Fn(QualityPreset) -> DownloadRequest + Clone + 'static,
) -> Vec<AnyElement> {
    match &shell.state.probe {
        LoadState::Ready(media) => media
            .formats
            .iter()
            .enumerate()
            .map(|(idx, format)| {
                let preset = QualityPreset::CustomFormat(format.format_id.clone());
                let make_request = make_request.clone();
                pill(("format", idx), format.label.clone(), false, theme)
                    .on_click(cx.listener(move |shell, _, _, cx| {
                        shell.enqueue_download(make_request(preset.clone()), cx);
                    }))
                    .into_any_element()
            })
            .collect(),
        _ => Vec::new(),
    }
}

pub fn render_watch(shell: &mut AppShell, cx: &mut Context<AppShell>) -> AnyElement {
    let theme = *Theme::global(cx);
    let strings = *Strings::global(cx);
    match &shell.state.watch {
        LoadState::Idle | LoadState::Loading => div()
            .flex()
            .flex_col()
            .gap(px(SP_LG))
            .child(
                div()
                    .text_size(px(TEXT_LG))
                    .text_color(theme.text_secondary)
                    .child(strings.loading_video),
            )
            .child(skeleton_grid(theme))
            .into_any_element(),
        LoadState::Error(message) => {
            let message = message.clone();
            let video_id = match &shell.state.route {
                crate::state::Route::Watch { video_id } => video_id.clone(),
                _ => String::new(),
            };
            div()
                .flex()
                .flex_col()
                .gap(px(SP_MD))
                .child(
                    div()
                        .text_size(px(TEXT_LG))
                        .text_color(theme.error)
                        .child(message),
                )
                .child(
                    pill("watch-retry", strings.retry.to_string(), true, theme).on_click(
                        cx.listener(move |shell, _, _, cx| {
                            shell.open_watch(video_id.clone(), cx);
                        }),
                    ),
                )
                .into_any_element()
        }
        LoadState::Ready(info) => render_watch_ready(shell, info.clone(), theme, strings, cx),
    }
}

fn render_watch_ready(
    shell: &mut AppShell,
    info: VideoInfo,
    theme: Theme,
    strings: Strings,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let card = info.card.clone();
    let thumb_state = shell.thumbs.update(cx, |cache, cx| {
        cache.get_or_request(&card.thumbnail_url, cx)
    });
    let thumb: AnyElement = match thumb_state {
        ThumbState::Ready(path) => img(path)
            .w(px(380.))
            .h(px(214.))
            .rounded(px(RADIUS_MD))
            .object_fit(ObjectFit::Cover)
            .into_any_element(),
        _ => div()
            .w(px(380.))
            .h(px(214.))
            .rounded(px(RADIUS_MD))
            .bg(theme.thumb)
            .flex()
            .items_center()
            .justify_center()
            .child(icon(Icon::Play, 40., theme.text_muted))
            .into_any_element(),
    };

    let subscribed = shell.state.is_subscribed(&card.channel_id);
    let channel_ref = card.channel_id.clone();
    let sub_channel = card.channel_id.clone();
    let sub_name = card.channel_name.clone();
    let watch_url = card.watch_url.clone();
    let mut meta = format!("{} · {}", card.views_text, card.published_text);
    if let Some(likes) = &info.likes_text {
        meta.push_str(" · ");
        meta.push_str(&strings.likes(likes));
    }
    if let Some(subs) = &info.subscriber_count_text {
        meta.push_str(" · ");
        meta.push_str(&strings.subscribers(subs));
    }

    let make_request = {
        let card = card.clone();
        move |preset: QualityPreset| DownloadRequest {
            url: card.watch_url.clone(),
            title: card.title.clone(),
            channel_name: card.channel_name.clone(),
            thumbnail_url: card.thumbnail_url.clone(),
            preset,
            output_dir: None,
        }
    };
    let presets = preset_buttons(shell, theme, strings, cx, make_request.clone());
    let formats = format_pills(shell, theme, cx, make_request);
    let probe_url = card.watch_url.clone();
    let probe_section: AnyElement = match &shell.state.probe {
        LoadState::Idle => pill(
            "inspect-formats",
            strings.inspect_formats.to_string(),
            false,
            theme,
        )
        .on_click(cx.listener(move |shell, _, _, cx| {
            shell.probe_formats_for_url(probe_url.clone(), cx);
        }))
        .into_any_element(),
        LoadState::Loading => div()
            .text_size(px(TEXT_SM))
            .text_color(theme.text_secondary)
            .child(strings.probing_formats)
            .into_any_element(),
        LoadState::Ready(_) => div()
            .flex()
            .flex_col()
            .gap(px(SP_SM))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(SP_XS))
                    .child(icon(Icon::List, 16., theme.text_secondary))
                    .child(
                        div()
                            .text_size(px(TEXT_SM))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(theme.text_secondary)
                            .child(strings.exact_formats),
                    ),
            )
            .child(div().flex().flex_wrap().gap(px(SP_SM)).children(formats))
            .into_any_element(),
        LoadState::Error(message) => div()
            .text_size(px(TEXT_SM))
            .text_color(theme.error)
            .child(message.clone())
            .into_any_element(),
    };

    let expanded = shell.state.watch_desc_expanded;
    let description = info.description.trim().to_string();
    let desc_card: Option<AnyElement> = if description.is_empty() {
        None
    } else {
        let shown = if expanded || description.chars().count() <= 420 {
            description.clone()
        } else {
            format!("{}...", description.chars().take(420).collect::<String>())
        };
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(SP_SM))
                .p(px(SP_MD))
                .rounded(px(RADIUS_MD))
                .bg(theme.card)
                .border_1()
                .border_color(theme.border)
                .child(
                    div()
                        .text_size(px(TEXT_SM))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(theme.text_secondary)
                        .child(strings.description),
                )
                .child(
                    div()
                        .text_size(px(TEXT_BASE))
                        .text_color(theme.text_primary)
                        .child(shown),
                )
                .child(
                    div()
                        .id("desc-toggle")
                        .text_size(px(TEXT_SM))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(theme.primary)
                        .cursor_pointer()
                        .on_click(cx.listener(|shell, _, _, cx| {
                            shell.state.watch_desc_expanded = !shell.state.watch_desc_expanded;
                            cx.notify();
                        }))
                        .child(if expanded {
                            strings.show_less
                        } else {
                            strings.show_more
                        }),
                )
                .into_any_element(),
        )
    };

    let related: Vec<AnyElement> = info
        .related
        .iter()
        .enumerate()
        .map(|(idx, related_card)| {
            video_card::render(shell, related_card, idx, cx).into_any_element()
        })
        .collect();

    div()
        .flex()
        .flex_col()
        .gap(px(SP_LG))
        .child(
            div()
                .flex()
                .gap(px(SP_LG))
                .p(px(SP_LG))
                .rounded(px(RADIUS_MD))
                .bg(theme.surface)
                .border_1()
                .border_color(theme.border)
                .child(thumb)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(SP_MD))
                        .flex_1()
                        .child(
                            div()
                                .text_size(px(TEXT_XL))
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(theme.text_primary)
                                .child(card.title.clone()),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(SP_MD))
                                .child(
                                    div()
                                        .id("watch-channel")
                                        .text_size(px(TEXT_BASE))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(theme.text_primary)
                                        .cursor_pointer()
                                        .hover(|style| style.text_color(theme.primary))
                                        .on_click(cx.listener(move |shell, _, _, cx| {
                                            if !channel_ref.is_empty() {
                                                shell.open_channel(channel_ref.clone(), cx);
                                            }
                                        }))
                                        .child(card.channel_name.clone()),
                                )
                                .child(
                                    pill(
                                        "watch-subscribe",
                                        if subscribed {
                                            strings.subscribed.to_string()
                                        } else {
                                            strings.subscribe.to_string()
                                        },
                                        !subscribed,
                                        theme,
                                    )
                                    .on_click(cx.listener(
                                        move |shell, _, _, cx| {
                                            shell.toggle_subscription(
                                                sub_channel.clone(),
                                                sub_name.clone(),
                                                String::new(),
                                                cx,
                                            );
                                        },
                                    )),
                                )
                                .child(
                                    div()
                                        .id("watch-browser")
                                        .flex()
                                        .items_center()
                                        .gap(px(SP_XS))
                                        .px(px(SP_MD))
                                        .py(px(SP_SM))
                                        .rounded(px(999.))
                                        .bg(theme.card)
                                        .cursor_pointer()
                                        .hover(move |style| style.bg(theme.card_hover))
                                        .on_click(cx.listener(move |_, _, _, _| {
                                            open_external_in_os(&watch_url);
                                        }))
                                        .child(icon(Icon::External, 16., theme.text_primary))
                                        .child(
                                            div()
                                                .text_size(px(TEXT_SM))
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(theme.text_primary)
                                                .child(strings.watch_in_browser),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(TEXT_SM))
                                .text_color(theme.text_secondary)
                                .child(meta),
                        )
                        .child(div().flex().flex_wrap().gap(px(SP_SM)).children(presets))
                        .child(probe_section),
                ),
        )
        .children(desc_card)
        .child(
            div()
                .text_size(px(TEXT_LG))
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(theme.text_primary)
                .child(strings.related_videos),
        )
        .child(div().flex().flex_wrap().gap(px(SP_LG)).children(related))
        .into_any_element()
}

pub fn render_external(shell: &mut AppShell, url: &str, cx: &mut Context<AppShell>) -> AnyElement {
    let theme = *Theme::global(cx);
    let strings = *Strings::global(cx);
    match &shell.state.probe {
        LoadState::Idle | LoadState::Loading => div()
            .flex()
            .flex_col()
            .gap(px(SP_LG))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(SP_SM))
                    .child(icon(Icon::Globe, 20., theme.primary))
                    .child(
                        div()
                            .text_size(px(TEXT_LG))
                            .text_color(theme.text_secondary)
                            .child(strings.inspecting_url),
                    ),
            )
            .child(
                div()
                    .text_size(px(TEXT_SM))
                    .text_color(theme.text_muted)
                    .child(url.to_string()),
            )
            .child(skeleton_grid(theme))
            .into_any_element(),
        LoadState::Error(message) => {
            let message = message.clone();
            let direct_url = url.to_string();
            div()
                .flex()
                .flex_col()
                .gap(px(SP_MD))
                .child(
                    div()
                        .text_size(px(TEXT_LG))
                        .text_color(theme.error)
                        .child(message),
                )
                .child(
                    pill(
                        "direct-download",
                        strings.try_direct_download.to_string(),
                        true,
                        theme,
                    )
                    .on_click(cx.listener(move |shell, _, _, cx| {
                        shell.enqueue_download(
                            DownloadRequest {
                                url: direct_url.clone(),
                                title: String::new(),
                                channel_name: String::new(),
                                thumbnail_url: String::new(),
                                preset: QualityPreset::BestMp4,
                                output_dir: None,
                            },
                            cx,
                        );
                    })),
                )
                .into_any_element()
        }
        LoadState::Ready(media) => {
            let media = media.clone();
            let make_request = {
                let media = media.clone();
                move |preset: QualityPreset| DownloadRequest {
                    url: media.url.clone(),
                    title: media.title.clone(),
                    channel_name: media.uploader.clone(),
                    thumbnail_url: media.thumbnail_url.clone(),
                    preset,
                    output_dir: None,
                }
            };
            let presets = preset_buttons(shell, theme, strings, cx, make_request.clone());
            let formats = format_pills(shell, theme, cx, make_request);
            div()
                .flex()
                .flex_col()
                .gap(px(SP_LG))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(SP_MD))
                        .p(px(SP_LG))
                        .rounded(px(RADIUS_MD))
                        .bg(theme.surface)
                        .border_1()
                        .border_color(theme.border)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(SP_SM))
                                .child(icon(Icon::Globe, 20., theme.primary))
                                .child(
                                    div()
                                        .text_size(px(TEXT_XL))
                                        .font_weight(gpui::FontWeight::BOLD)
                                        .text_color(theme.text_primary)
                                        .child(media.title.clone()),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(TEXT_BASE))
                                .text_color(theme.text_secondary)
                                .child(media.uploader.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(TEXT_SM))
                                .text_color(theme.text_muted)
                                .child(media.url.clone()),
                        )
                        .child(div().flex().flex_wrap().gap(px(SP_SM)).children(presets))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(SP_SM))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(SP_XS))
                                        .child(icon(Icon::List, 16., theme.text_secondary))
                                        .child(
                                            div()
                                                .text_size(px(TEXT_SM))
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(theme.text_secondary)
                                                .child(strings.exact_formats),
                                        ),
                                )
                                .child(div().flex().flex_wrap().gap(px(SP_SM)).children(formats)),
                        ),
                )
                .into_any_element()
        }
    }
}
