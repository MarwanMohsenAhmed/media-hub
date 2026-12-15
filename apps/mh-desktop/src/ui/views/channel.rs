//! Channel page: header card with subscribe toggle over a
//! wrapping grid of the channel's videos.

use gpui::{AnyElement, Context, FontWeight, div, prelude::*, px};

use crate::state::LoadState;
use crate::strings::Strings;
use crate::theme::{RADIUS_MD, SP_LG, SP_MD, SP_SM, TEXT_BASE, TEXT_LG, TEXT_SM, TEXT_XL, Theme};
use crate::ui::components::video_card;
use crate::ui::shell::AppShell;
use crate::ui::views::skeleton_grid;

pub fn render(shell: &mut AppShell, cx: &mut Context<AppShell>) -> AnyElement {
    let theme = *Theme::global(cx);
    let strings = *Strings::global(cx);

    match &shell.state.channel {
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
            let subscribed = shell.state.is_subscribed(&info.channel_id);
            let channel_id = info.channel_id.clone();
            let name = info.name.clone();
            let avatar_url = info.avatar_url.clone();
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
                                        .child(info.name.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(TEXT_SM))
                                        .text_color(theme.text_muted)
                                        .child(info.subscriber_count.clone().unwrap_or_default()),
                                )
                                .child(
                                    div()
                                        .text_size(px(TEXT_BASE))
                                        .text_color(theme.text_secondary)
                                        .child(
                                            info.description.chars().take(220).collect::<String>(),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .id("channel-subscribe")
                                .px(px(SP_LG))
                                .py(px(SP_MD))
                                .rounded(px(999.))
                                .cursor_pointer()
                                .text_size(px(TEXT_BASE))
                                .font_weight(FontWeight::SEMIBOLD)
                                .when(subscribed, |el| {
                                    el.bg(theme.badge).text_color(theme.text_secondary)
                                })
                                .when(!subscribed, |el| {
                                    el.bg(theme.primary).text_color(theme.on_primary)
                                })
                                .hover(|el| el.opacity(0.9))
                                .on_click(cx.listener(move |shell, _event, _window, cx| {
                                    shell.toggle_subscription(
                                        channel_id.clone(),
                                        name.clone(),
                                        avatar_url.clone(),
                                        cx,
                                    );
                                }))
                                .child(if subscribed {
                                    strings.subscribed
                                } else {
                                    strings.subscribe
                                }),
                        ),
                )
                .child(div().flex().flex_wrap().gap(px(SP_LG)).children(cards))
                .into_any_element()
        }
    }
}
