//! Library view: watch history and subscriptions, both backed
//! by mh-storage and hydrated at startup.

use gpui::{AnyElement, Context, FontWeight, ObjectFit, div, img, prelude::*, px};
use mh_youtube::VideoCard;

use crate::state::LibraryTab;
use crate::strings::Strings;
use crate::theme::{
    RADIUS_LG, RADIUS_SM, SP_LG, SP_MD, SP_SM, TEXT_2XL, TEXT_BASE, TEXT_LG, TEXT_SM, Theme,
};
use crate::thumb_cache::ThumbState;
use crate::ui::components::video_card;
use crate::ui::icons::{Icon, icon};
use crate::ui::shell::AppShell;

fn empty_state(message: &'static str, theme: Theme) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(SP_MD))
        .p(px(24.))
        .rounded(px(RADIUS_LG))
        .bg(theme.elevated)
        .border_1()
        .border_color(theme.border)
        .child(icon(Icon::Library, 32., theme.text_muted))
        .child(
            div()
                .text_size(px(TEXT_LG))
                .text_color(theme.text_secondary)
                .child(message),
        )
        .into_any_element()
}

pub fn render(shell: &mut AppShell, cx: &mut Context<AppShell>) -> AnyElement {
    let theme = *Theme::global(cx);
    let strings = *Strings::global(cx);
    let tabs = [
        (
            LibraryTab::History,
            strings.tab_history,
            shell.state.history.len(),
        ),
        (
            LibraryTab::Subscriptions,
            strings.tab_subscriptions,
            shell.state.subscriptions.len(),
        ),
    ];
    let tab_pills: Vec<AnyElement> = tabs
        .into_iter()
        .enumerate()
        .map(|(idx, (tab, label, count))| {
            let selected = shell.state.library_tab == tab;
            div()
                .id(("library-tab", idx))
                .flex()
                .items_center()
                .h(px(32.))
                .px(px(SP_MD))
                .rounded(px(RADIUS_SM))
                .bg(if selected {
                    theme.chip_active_bg
                } else {
                    theme.card
                })
                .text_size(px(TEXT_BASE))
                .font_weight(if selected {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(if selected {
                    theme.chip_active_text
                } else {
                    theme.text_primary
                })
                .cursor_pointer()
                .when(!selected, |el| {
                    el.hover(move |style| style.bg(theme.card_hover))
                })
                .on_click(cx.listener(move |shell, _, _, cx| {
                    shell.state.library_tab = tab;
                    cx.notify();
                }))
                .child(strings.tab_count(label, count))
                .into_any_element()
        })
        .collect();

    let clear_button: Option<AnyElement> =
        if shell.state.library_tab == LibraryTab::History && !shell.state.history.is_empty() {
            Some(
                div()
                    .id("clear-history")
                    .flex()
                    .items_center()
                    .gap(px(SP_SM))
                    .px(px(SP_MD))
                    .py(px(SP_SM))
                    .rounded(px(999.))
                    .bg(theme.card)
                    .cursor_pointer()
                    .hover(move |style| style.bg(theme.card_hover))
                    .on_click(cx.listener(|shell, _, _, cx| {
                        shell.clear_watch_history(cx);
                    }))
                    .child(icon(Icon::Trash, 15., theme.error))
                    .child(
                        div()
                            .text_size(px(TEXT_SM))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.error)
                            .child(strings.clear_history),
                    )
                    .into_any_element(),
            )
        } else {
            None
        };

    let body: AnyElement = match shell.state.library_tab {
        LibraryTab::History => {
            if shell.state.history.is_empty() {
                empty_state(strings.history_empty, theme)
            } else {
                let cards: Vec<AnyElement> = shell
                    .state
                    .history
                    .clone()
                    .iter()
                    .enumerate()
                    .map(|(idx, item)| {
                        let card = VideoCard {
                            id: item.video_id.clone(),
                            title: item.title.clone(),
                            channel_name: item.channel_name.clone(),
                            channel_id: item.channel_id.clone(),
                            thumbnail_url: item.thumbnail_url.clone(),
                            duration_secs: item.duration_secs,
                            views_text: String::new(),
                            published_text: String::new(),
                            watch_url: item.source_url.clone(),
                        };
                        video_card::render(shell, &card, idx, cx).into_any_element()
                    })
                    .collect();
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(SP_LG))
                    .children(cards)
                    .into_any_element()
            }
        }
        LibraryTab::Subscriptions => {
            if shell.state.subscriptions.is_empty() {
                empty_state(strings.subscriptions_empty, theme)
            } else {
                let cards: Vec<AnyElement> = shell
                    .state
                    .subscriptions
                    .clone()
                    .iter()
                    .enumerate()
                    .map(|(idx, sub)| {
                        let avatar: AnyElement = if sub.avatar_url.trim().is_empty() {
                            div()
                                .w(px(56.))
                                .h(px(56.))
                                .flex_none()
                                .rounded(px(999.))
                                .bg(theme.thumb)
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(icon(Icon::Play, 22., theme.text_muted))
                                .into_any_element()
                        } else {
                            match shell
                                .thumbs
                                .update(cx, |cache, cx| cache.get_or_request(&sub.avatar_url, cx))
                            {
                                ThumbState::Ready(path) => img(path)
                                    .w(px(56.))
                                    .h(px(56.))
                                    .flex_none()
                                    .rounded(px(999.))
                                    .object_fit(ObjectFit::Cover)
                                    .into_any_element(),
                                _ => div()
                                    .w(px(56.))
                                    .h(px(56.))
                                    .flex_none()
                                    .rounded(px(999.))
                                    .bg(theme.thumb)
                                    .into_any_element(),
                            }
                        };
                        let open_id = sub.channel_id.clone();
                        let unsub_id = sub.channel_id.clone();
                        div()
                            .id(("subscription", idx))
                            .flex()
                            .items_center()
                            .gap(px(SP_MD))
                            .w(px(340.))
                            .p(px(SP_MD))
                            .rounded(px(RADIUS_LG))
                            .bg(theme.elevated)
                            .border_1()
                            .border_color(theme.border)
                            .cursor_pointer()
                            .hover(move |style| style.bg(theme.card))
                            .on_click(cx.listener(move |shell, _, _, cx| {
                                shell.open_channel(open_id.clone(), cx);
                            }))
                            .child(avatar)
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(px(TEXT_BASE))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_primary)
                                    .child(sub.name.clone()),
                            )
                            .child(
                                div()
                                    .id(("unsubscribe", idx))
                                    .px(px(SP_MD))
                                    .py(px(SP_SM))
                                    .rounded(px(999.))
                                    .bg(theme.card)
                                    .text_size(px(TEXT_SM))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_primary)
                                    .cursor_pointer()
                                    .hover(move |style| style.bg(theme.card_hover))
                                    .on_click(cx.listener(move |shell, _, _, cx| {
                                        cx.stop_propagation();
                                        shell.unsubscribe_channel(unsub_id.clone(), cx);
                                    }))
                                    .child(strings.unsubscribe),
                            )
                            .into_any_element()
                    })
                    .collect();
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(SP_LG))
                    .children(cards)
                    .into_any_element()
            }
        }
    };

    div()
        .flex()
        .flex_col()
        .gap(px(SP_LG))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(TEXT_2XL))
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme.text_primary)
                        .child(strings.library_title),
                )
                .children(clear_button),
        )
        .child(div().flex().gap(px(SP_MD)).children(tab_pills))
        .child(body)
        .into_any_element()
}
