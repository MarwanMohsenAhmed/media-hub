//! Home feed: YouTube 32px category chips over a wrapping
//! 312px video grid.

use gpui::{AnyElement, Context, FontWeight, div, prelude::*, px};
use mh_youtube::FeedCategory;

use crate::state::LoadState;
use crate::strings::Strings;
use crate::theme::{RADIUS_SM, SP_LG, SP_MD, SP_SM, TEXT_BASE, TEXT_LG, Theme};
use crate::ui::components::video_card;
use crate::ui::shell::AppShell;
use crate::ui::views::skeleton_grid;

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
            div()
                .id(("feed-category", index))
                .flex()
                .items_center()
                .h(px(32.))
                .px(px(SP_MD))
                .rounded(px(RADIUS_SM))
                .text_size(px(TEXT_BASE))
                .font_weight(FontWeight::MEDIUM)
                .cursor_pointer()
                .when(is_active, |el| {
                    el.bg(theme.chip_active_bg)
                        .text_color(theme.chip_active_text)
                        .font_weight(FontWeight::SEMIBOLD)
                })
                .when(!is_active, |el| {
                    el.bg(theme.card)
                        .text_color(theme.text_primary)
                        .hover(|el| el.bg(theme.card_hover))
                })
                .on_click(cx.listener(move |shell, _event, _window, cx| {
                    shell.load_feed(category, false, cx);
                }))
                .child(strings.categories[index])
                .into_any_element()
        })
        .collect();

    let body: AnyElement = match &shell.state.feed {
        LoadState::Idle | LoadState::Loading => skeleton_grid(theme),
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
                    div()
                        .id("feed-retry")
                        .px(px(SP_LG))
                        .py(px(SP_SM))
                        .rounded(px(999.))
                        .bg(theme.primary)
                        .text_color(theme.on_primary)
                        .font_weight(FontWeight::SEMIBOLD)
                        .cursor_pointer()
                        .hover(|el| el.bg(theme.primary_hover))
                        .on_click(cx.listener(move |shell, _event, _window, cx| {
                            shell.load_feed(active, true, cx);
                        }))
                        .child(strings.retry),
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
                        div()
                            .id("feed-load-more")
                            .px(px(20.))
                            .py(px(10.))
                            .rounded(px(999.))
                            .bg(theme.card)
                            .text_size(px(TEXT_BASE))
                            .text_color(theme.text_primary)
                            .font_weight(FontWeight::SEMIBOLD)
                            .cursor_pointer()
                            .hover(|el| el.bg(theme.card_hover))
                            .on_click(cx.listener(|shell, _event, _window, cx| {
                                shell.load_more_feed(cx);
                            }))
                            .child(if loading_more {
                                strings.loading_more
                            } else {
                                strings.load_more
                            }),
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
