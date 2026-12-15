//! Channel page: YouTube-style header with avatar, bold title,
//! high-contrast iOS-tactile Subscribe toggle, video grid, Load More,
//! and a dedicated pulsing channel skeleton.

use gpui::{AnyElement, Context, FontWeight, ObjectFit, div, img, prelude::*, px};

use crate::state::LoadState;
use crate::strings::Strings;
use crate::theme::{RADIUS_LG, SP_LG, SP_MD, SP_SM, TEXT_2XL, TEXT_BASE, TEXT_LG, TEXT_SM, Theme};
use crate::thumb_cache::ThumbState;
use crate::ui::components::ios_button::ios_pill;
use crate::ui::components::video_card;
use crate::ui::icons::{Icon, icon};
use crate::ui::shell::AppShell;
use crate::ui::views::skeleton_channel;

pub fn render(shell: &mut AppShell, cx: &mut Context<AppShell>) -> AnyElement {
    let theme = *Theme::global(cx);
    let strings = *Strings::global(cx);

    match &shell.state.channel {
        LoadState::Idle | LoadState::Loading => skeleton_channel(theme, shell.state.skeleton_pulse),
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
            let subscribed = shell.state.is_subscribed(&info.channel_id);
            let channel_id = info.channel_id.clone();
            let name = info.name.clone();
            let avatar_url = info.avatar_url.clone();

            let avatar: AnyElement = if info.avatar_url.trim().is_empty() {
                div()
                    .w(px(80.))
                    .h(px(80.))
                    .flex_none()
                    .rounded(px(999.))
                    .bg(theme.card)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon(Icon::Play, 28., theme.text_muted))
                    .into_any_element()
            } else {
                match shell
                    .thumbs
                    .update(cx, |cache, cx| cache.get_or_request(&info.avatar_url, cx))
                {
                    ThumbState::Ready(path) => img(path)
                        .w(px(80.))
                        .h(px(80.))
                        .flex_none()
                        .rounded(px(999.))
                        .object_fit(ObjectFit::Cover)
                        .into_any_element(),
                    _ => div()
                        .w(px(80.))
                        .h(px(80.))
                        .flex_none()
                        .rounded(px(999.))
                        .bg(theme.thumb)
                        .into_any_element(),
                }
            };

            let cards: Vec<AnyElement> = info
                .videos
                .iter()
                .enumerate()
                .map(|(idx, card)| video_card::render(shell, card, idx, cx).into_any_element())
                .collect();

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
                                .items_center()
                                .gap(px(20.))
                                .flex_1()
                                .child(avatar)
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(SP_SM))
                                        .flex_1()
                                        .child(
                                            div()
                                                .text_size(px(TEXT_2XL))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(theme.text_primary)
                                                .child(info.name.clone()),
                                        )
                                        .when_some(info.subscriber_count.clone(), |el, subs| {
                                            el.child(
                                                div()
                                                    .text_size(px(TEXT_SM))
                                                    .text_color(theme.text_secondary)
                                                    .child(subs),
                                            )
                                        })
                                        .when(!info.description.trim().is_empty(), |el| {
                                            el.child(
                                                div()
                                                    .text_size(px(TEXT_BASE))
                                                    .text_color(theme.text_secondary)
                                                    .child(
                                                        info.description
                                                            .chars()
                                                            .take(220)
                                                            .collect::<String>(),
                                                    ),
                                            )
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .id("channel-subscribe")
                                .flex()
                                .items_center()
                                .gap(px(SP_SM))
                                .flex_none()
                                .px(px(20.))
                                .py(px(10.))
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
                                            el.bg(theme.card_hover).border_color(theme.text_muted)
                                        })
                                })
                                .when(!subscribed, |el| {
                                    el.bg(theme.chip_active_bg)
                                        .border_color(theme.chip_active_bg)
                                        .text_color(theme.chip_active_text)
                                        .hover(|el| el.opacity(0.9))
                                })
                                .active(|el| el.opacity(0.72))
                                .on_click(cx.listener(move |shell, _event, _window, cx| {
                                    shell.toggle_subscription(
                                        channel_id.clone(),
                                        name.clone(),
                                        avatar_url.clone(),
                                        cx,
                                    );
                                }))
                                .when(subscribed, |el| {
                                    el.child(icon(Icon::Check, 15., theme.text_primary))
                                })
                                .child(if subscribed {
                                    strings.subscribed
                                } else {
                                    strings.subscribe
                                }),
                        ),
                )
                .child(div().flex().flex_wrap().gap(px(SP_LG)).children(cards));

            if shell.state.channel_cursor.is_some() {
                let loading_more = shell.state.channel_loading_more;
                column = column.child(
                    div().flex().justify_center().py(px(SP_SM)).child(
                        ios_pill(
                            "channel-load-more",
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
                                shell.load_more_channel(cx);
                            },
                        )),
                    ),
                );
            }
            column.into_any_element()
        }
    }
}
