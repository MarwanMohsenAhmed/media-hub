//! Home feed: YouTube 32px iOS-tactile category chips over a
//! wrapping 312px video grid with a dedicated pulsing skeleton.

use gpui::{AnyElement, Context, div, prelude::*, px};
use mh_youtube::FeedCategory;

use crate::state::LoadState;
use crate::strings::Strings;
use crate::theme::{SP_LG, SP_MD, SP_SM, TEXT_BASE, TEXT_LG, Theme};
use crate::ui::components::ios_button::{ios_chip, ios_pill};
use crate::ui::components::video_card;
use crate::ui::shell::AppShell;
use crate::ui::views::skeleton_home;

pub fn render(shell: &mut AppShell, cx: &mut Context<AppShell>) -> AnyElement {
    let theme = *Theme::global(cx);
    let strings = *Strings::global(cx);
    let active = shell.state.feed_category;

    let pills: Vec<AnyElement> = FeedCategory::ALL
        .iter()
        .enumerate()
        .map(|(index, category)| {
            let category = *category;
            let is_active = category == active;
            ios_chip(
                ("feed-category", index),
                strings.categories[index],
                is_active,
                theme,
            )
            .on_click(cx.listener(move |shell, _event, _window, cx| {
                shell.load_feed(category, false, cx);
            }))
            .into_any_element()
        })
        .collect();

    let body: AnyElement = match &shell.state.feed {
        LoadState::Idle | LoadState::Loading => skeleton_home(theme, shell.state.skeleton_pulse),
        LoadState::Error(message) => {
            let message = message.clone();
            div()
                .flex()
                .flex_col()
                .items_start()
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
                .child(
                    ios_pill("feed-retry", strings.retry.to_string(), true, false, theme).on_click(
                        cx.listener(move |shell, _event, _window, cx| {
                            shell.load_feed(active, true, cx);
                        }),
                    ),
                )
                .into_any_element()
        }
        LoadState::Ready(page) => {
            let videos = page.items.clone();
            let cards: Vec<AnyElement> = videos
                .iter()
                .enumerate()
                .map(|(idx, card)| video_card::render(shell, card, idx, cx).into_any_element())
                .collect();
            let mut column = div()
                .flex()
                .flex_col()
                .gap(px(SP_LG))
                .child(div().flex().flex_wrap().gap(px(SP_LG)).children(cards));
            if shell.state.feed_cursor.is_some() {
                let loading_more = shell.state.feed_loading_more;
                column = column.child(
                    div().flex().justify_center().py(px(SP_SM)).child(
                        ios_pill(
                            "feed-load-more",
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
                                shell.load_more_feed(cx);
                            },
                        )),
                    ),
                );
            }
            column.into_any_element()
        }
    };

    div()
        .flex()
        .flex_col()
        .gap(px(20.))
        .child(div().flex().flex_wrap().gap(px(SP_MD)).children(pills))
        .child(body)
        .into_any_element()
}
