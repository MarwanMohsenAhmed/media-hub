//! Watch view (authentic YouTube 2-column layout: large 16:9 hero,
//! channel + subscribe action bar, 1-click iOS-tactile download presets,
//! exact-format probe, rounded description box, and right-rail Up Next
//! related videos) + universal External URL view, each with its own
//! dedicated pulsing skeleton.

use gpui::{AnyElement, Context, FontWeight, ObjectFit, div, img, prelude::*, px};
use mh_downloader::types::{DownloadRequest, QualityPreset};
use mh_youtube::{VideoCard, VideoInfo};

use crate::state::LoadState;
use crate::strings::Strings;
use crate::theme::{
    RADIUS_LG, RADIUS_MD, RADIUS_SM, RADIUS_XS, SP_LG, SP_MD, SP_SM, SP_XS, TEXT_2XS, TEXT_BASE,
    TEXT_LG, TEXT_SM, TEXT_XL, TEXT_XS, Theme,
};
use crate::thumb_cache::ThumbState;
use crate::ui::components::ios_button::ios_pill;
use crate::ui::icons::{Icon, icon};
use crate::ui::shell::{AppShell, open_external_in_os};
use crate::ui::views::{skeleton_external, skeleton_watch};

fn join_non_empty(parts: Vec<String>) -> String {
    parts
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" \u{b7} ")
}

fn channel_initial(name: &str) -> String {
    name.trim()
        .chars()
        .next()
        .map(|ch| ch.to_uppercase().collect())
        .unwrap_or_else(|| "?".to_string())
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
            ios_pill(
                ("preset", idx),
                strings.download_preset(&preset.label()),
                preset == default_preset,
                false,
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
                ios_pill(("format", idx), format.label.clone(), false, false, theme)
                    .on_click(cx.listener(move |shell, _, _, cx| {
                        shell.enqueue_download(make_request(preset.clone()), cx);
                    }))
                    .into_any_element()
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// Compact horizontal YouTube "Up Next" row for the Watch sidebar.
fn related_row(
    shell: &mut AppShell,
    card: &VideoCard,
    idx: usize,
    theme: Theme,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let thumb_state = shell.thumbs.update(cx, |cache, cx| {
        cache.get_or_request(&card.thumbnail_url, cx)
    });
    let video_id = card.id.clone();
    let download_card = card.clone();
    let preset = QualityPreset::from_key(&shell.state.settings.default_preset);
    let meta = join_non_empty(vec![card.views_text.clone(), card.published_text.clone()]);
    let duration_label = mh_youtube::format_duration(card.duration_secs, card.is_live);

    div()
        .id(("related-row", idx))
        .flex()
        .gap(px(SP_SM))
        .p(px(SP_XS))
        .rounded(px(RADIUS_MD))
        .cursor_pointer()
        .hover(move |el| el.bg(theme.elevated))
        .active(|el| el.opacity(0.78))
        .on_click(cx.listener(move |shell, _, _, cx| {
            shell.open_watch(video_id.clone(), cx);
        }))
        .child(
            div()
                .relative()
                .w(px(168.))
                .h(px(94.))
                .flex_none()
                .rounded(px(RADIUS_SM))
                .overflow_hidden()
                .bg(theme.thumb)
                .child(match thumb_state {
                    ThumbState::Ready(path) => img(path)
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .into_any_element(),
                    _ => div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon(Icon::Play, 22., theme.text_muted))
                        .into_any_element(),
                })
                .when(!duration_label.trim().is_empty(), |el| {
                    el.child(
                        div()
                            .absolute()
                            .bottom(px(4.))
                            .right(px(4.))
                            .px(px(5.))
                            .py(px(1.))
                            .rounded(px(RADIUS_XS))
                            .bg(theme.background.alpha(0.84))
                            .text_color(theme.text_primary)
                            .text_size(px(TEXT_2XS))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(duration_label),
                    )
                }),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(SP_XS))
                .flex_1()
                .overflow_hidden()
                .child(
                    div()
                        .h(px(38.))
                        .overflow_hidden()
                        .line_height(px(19.))
                        .text_size(px(TEXT_BASE))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_primary)
                        .child(card.title.clone()),
                )
                .child(
                    div()
                        .text_size(px(TEXT_XS))
                        .text_color(theme.text_secondary)
                        .child(card.channel_name.clone()),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(SP_XS))
                        .child(
                            div()
                                .flex_1()
                                .overflow_hidden()
                                .text_size(px(TEXT_XS))
                                .text_color(theme.text_secondary)
                                .child(meta),
                        )
                        .child(
                            div()
                                .id(("related-download", idx))
                                .flex()
                                .items_center()
                                .justify_center()
                                .w(px(28.))
                                .h(px(28.))
                                .flex_none()
                                .rounded(px(999.))
                                .bg(theme.card)
                                .border_1()
                                .border_color(theme.border)
                                .cursor_pointer()
                                .hover(move |el| el.bg(theme.primary).border_color(theme.primary))
                                .active(|el| el.opacity(0.72))
                                .on_click(cx.listener(move |shell, _, _, cx| {
                                    cx.stop_propagation();
                                    shell.start_quick_download(&download_card, preset.clone(), cx);
                                }))
                                .child(icon(Icon::Download, 14., theme.text_primary)),
                        ),
                ),
        )
        .into_any_element()
}

pub fn render_watch(shell: &mut AppShell, cx: &mut Context<AppShell>) -> AnyElement {
    let theme = *Theme::global(cx);
    let strings = *Strings::global(cx);
    match &shell.state.watch {
        LoadState::Idle | LoadState::Loading => skeleton_watch(theme, shell.state.skeleton_pulse),
        LoadState::Error(message) => {
            let message = message.clone();
            let video_id = match &shell.state.route {
                crate::state::Route::Watch { video_id } => video_id.clone(),
                _ => String::new(),
            };
            div()
                .flex()
                .flex_col()
                .items_start()
                .gap(px(SP_MD))
                .child(
                    div()
                        .text_size(px(TEXT_LG))
                        .text_color(theme.error)
                        .child(message),
                )
                .child(
                    ios_pill("watch-retry", strings.retry.to_string(), true, false, theme)
                        .on_click(cx.listener(move |shell, _, _, cx| {
                            shell.open_watch(video_id.clone(), cx);
                        })),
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
    let hero_watch_url = card.watch_url.clone();
    let hero: AnyElement = div()
        .id("watch-hero")
        .relative()
        .w_full()
        .h(px(400.))
        .rounded(px(RADIUS_LG))
        .overflow_hidden()
        .bg(theme.thumb)
        .cursor_pointer()
        .hover(|el| el.opacity(0.95))
        .active(|el| el.opacity(0.84))
        .on_click(cx.listener(move |_, _, _, _| {
            open_external_in_os(&hero_watch_url);
        }))
        .child(match thumb_state {
            ThumbState::Ready(path) => img(path)
                .size_full()
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            _ => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(icon(Icon::Play, 52., theme.text_muted))
                .into_any_element(),
        })
        .child(
            div()
                .absolute()
                .bottom(px(SP_LG))
                .right(px(SP_LG))
                .flex()
                .items_center()
                .gap(px(SP_SM))
                .px(px(SP_LG))
                .py(px(10.))
                .rounded(px(999.))
                .bg(theme.background.alpha(0.84))
                .text_color(theme.text_primary)
                .text_size(px(TEXT_SM))
                .font_weight(FontWeight::SEMIBOLD)
                .child(icon(Icon::External, 15., theme.text_primary))
                .child(strings.watch_in_browser),
        )
        .into_any_element();

    let subscribed = shell.state.is_subscribed(&card.channel_id);
    let channel_ref = card.channel_id.clone();
    let sub_channel = card.channel_id.clone();
    let sub_name = card.channel_name.clone();
    let watch_url = card.watch_url.clone();

    let mut meta_parts = vec![card.views_text.clone(), card.published_text.clone()];
    if let Some(likes) = &info.likes_text {
        meta_parts.push(strings.likes(likes));
    }
    let meta = join_non_empty(meta_parts);

    let make_request = {
        let card = card.clone();
        move |preset: QualityPreset| DownloadRequest {
            url: card.watch_url.clone(),
            title: card.title.clone(),
            channel_name: card.channel_name.clone(),
            thumbnail_url: card.thumbnail_url.clone(),
            preset,
            output_dir: None,
            options: Default::default(),
        }
    };
    let presets = preset_buttons(shell, theme, strings, cx, make_request.clone());
    let formats = format_pills(shell, theme, cx, make_request);
    let probe_url = card.watch_url.clone();
    let probe_section: AnyElement = match &shell.state.probe {
        LoadState::Idle => ios_pill(
            "inspect-formats",
            strings.inspect_formats.to_string(),
            false,
            false,
            theme,
        )
        .on_click(cx.listener(move |shell, _, _, cx| {
            shell.probe_formats_for_url(probe_url.clone(), cx);
        }))
        .into_any_element(),
        LoadState::Loading => ios_pill(
            "inspect-formats-busy",
            strings.probing_formats.to_string(),
            false,
            true,
            theme,
        )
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
                            .font_weight(FontWeight::SEMIBOLD)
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
    let is_long_desc = description.chars().count() > 420;
    let shown_desc = if expanded || !is_long_desc {
        description.clone()
    } else {
        format!("{}...", description.chars().take(420).collect::<String>())
    };

    let desc_card = div()
        .flex()
        .flex_col()
        .gap(px(SP_SM))
        .p(px(SP_MD))
        .rounded(px(RADIUS_LG))
        .bg(theme.card)
        .when(!meta.is_empty(), |el| {
            el.child(
                div()
                    .text_size(px(TEXT_BASE))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child(meta),
            )
        })
        .when(!shown_desc.is_empty(), |el| {
            el.child(
                div()
                    .text_size(px(TEXT_BASE))
                    .line_height(px(20.))
                    .text_color(theme.text_primary)
                    .child(shown_desc),
            )
        })
        .when(is_long_desc, |el| {
            el.child(
                div()
                    .id("desc-toggle")
                    .text_size(px(TEXT_BASE))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .cursor_pointer()
                    .hover(|el| el.text_color(theme.primary))
                    .active(|el| el.opacity(0.72))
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
        });

    let related: Vec<AnyElement> = info
        .related
        .iter()
        .enumerate()
        .map(|(idx, related_card)| related_row(shell, related_card, idx, theme, cx))
        .collect();

    // Authentic YouTube 2-column watch page
    div()
        .flex()
        .items_start()
        .gap(px(24.))
        // Left primary column
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(SP_MD))
                .flex_1()
                .min_w(px(520.))
                .child(hero)
                .child(
                    div()
                        .text_size(px(TEXT_XL))
                        .line_height(px(28.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme.text_primary)
                        .child(card.title.clone()),
                )
                // Channel + Subscribe + Action buttons row
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .flex_wrap()
                        .gap(px(SP_MD))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(SP_MD))
                                .child(
                                    div()
                                        .w(px(40.))
                                        .h(px(40.))
                                        .flex_none()
                                        .rounded(px(999.))
                                        .bg(theme.card)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_size(px(TEXT_BASE))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(theme.text_primary)
                                        .child(channel_initial(&card.channel_name)),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .child(
                                            div()
                                                .id("watch-channel")
                                                .text_size(px(TEXT_BASE))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(theme.text_primary)
                                                .cursor_pointer()
                                                .hover(|style| style.text_color(theme.primary))
                                                .active(|style| style.opacity(0.72))
                                                .on_click(cx.listener(move |shell, _, _, cx| {
                                                    if !channel_ref.is_empty() {
                                                        shell.open_channel(channel_ref.clone(), cx);
                                                    }
                                                }))
                                                .child(card.channel_name.clone()),
                                        )
                                        .when_some(
                                            info.subscriber_count_text.clone(),
                                            |el, subs| {
                                                el.child(
                                                    div()
                                                        .text_size(px(TEXT_XS))
                                                        .text_color(theme.text_secondary)
                                                        .child(strings.subscribers(&subs)),
                                                )
                                            },
                                        ),
                                )
                                .child(
                                    div()
                                        .id("watch-subscribe")
                                        .flex()
                                        .items_center()
                                        .gap(px(SP_XS))
                                        .ml(px(SP_SM))
                                        .px(px(SP_LG))
                                        .py(px(9.))
                                        .rounded(px(999.))
                                        .border_1()
                                        .cursor_pointer()
                                        .text_size(px(TEXT_BASE))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .when(subscribed, |el| {
                                            el.bg(theme.card)
                                                .border_color(theme.border)
                                                .text_color(theme.text_primary)
                                                .hover(move |el| {
                                                    el.bg(theme.card_hover)
                                                        .border_color(theme.text_muted)
                                                })
                                        })
                                        .when(!subscribed, |el| {
                                            el.bg(theme.chip_active_bg)
                                                .border_color(theme.chip_active_bg)
                                                .text_color(theme.chip_active_text)
                                                .hover(|el| el.opacity(0.9))
                                        })
                                        .active(|el| el.opacity(0.72))
                                        .on_click(cx.listener(move |shell, _, _, cx| {
                                            shell.toggle_subscription(
                                                sub_channel.clone(),
                                                sub_name.clone(),
                                                String::new(),
                                                cx,
                                            );
                                        }))
                                        .when(subscribed, |el| {
                                            el.child(icon(Icon::Check, 14., theme.text_primary))
                                        })
                                        .child(if subscribed {
                                            strings.subscribed
                                        } else {
                                            strings.subscribe
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .id("watch-browser")
                                .flex()
                                .items_center()
                                .gap(px(SP_SM))
                                .px(px(SP_MD))
                                .py(px(9.))
                                .rounded(px(999.))
                                .bg(theme.card)
                                .border_1()
                                .border_color(theme.border)
                                .cursor_pointer()
                                .hover(move |style| {
                                    style.bg(theme.card_hover).border_color(theme.text_muted)
                                })
                                .active(|el| el.opacity(0.72))
                                .on_click(cx.listener(move |_, _, _, _| {
                                    open_external_in_os(&watch_url);
                                }))
                                .child(icon(Icon::External, 15., theme.text_primary))
                                .child(
                                    div()
                                        .text_size(px(TEXT_SM))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme.text_primary)
                                        .child(strings.watch_in_browser),
                                ),
                        ),
                )
                // Download presets & exact-format probe panel
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(SP_MD))
                        .p(px(SP_MD))
                        .rounded(px(RADIUS_LG))
                        .bg(theme.elevated)
                        .border_1()
                        .border_color(theme.border)
                        .child(div().flex().flex_wrap().gap(px(SP_SM)).children(presets))
                        .child(probe_section),
                )
                .child(desc_card),
        )
        // Right Up Next column
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(SP_SM))
                .w(px(360.))
                .flex_none()
                .child(
                    div()
                        .text_size(px(TEXT_BASE))
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme.text_primary)
                        .pb(px(SP_XS))
                        .child(strings.related_videos),
                )
                .children(related),
        )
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
            .child(skeleton_external(theme, shell.state.skeleton_pulse))
            .into_any_element(),
        LoadState::Error(message) => {
            let message = message.clone();
            let direct_url = url.to_string();
            div()
                .flex()
                .flex_col()
                .items_start()
                .gap(px(SP_MD))
                .child(
                    div()
                        .text_size(px(TEXT_LG))
                        .text_color(theme.error)
                        .child(message),
                )
                .child(
                    ios_pill(
                        "direct-download",
                        strings.try_direct_download.to_string(),
                        true,
                        false,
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
                                options: Default::default(),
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
                    options: Default::default(),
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
                        .p(px(20.))
                        .rounded(px(RADIUS_LG))
                        .bg(theme.elevated)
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
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(theme.text_primary)
                                        .child(media.title.clone()),
                                ),
                        )
                        .when(!media.uploader.trim().is_empty(), |el| {
                            el.child(
                                div()
                                    .text_size(px(TEXT_BASE))
                                    .text_color(theme.text_secondary)
                                    .child(media.uploader.clone()),
                            )
                        })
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
                                                .font_weight(FontWeight::SEMIBOLD)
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
