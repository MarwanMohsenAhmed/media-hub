//! Search results: YouTube iOS-tactile filter chips, channel/playlist
//! rows, wrapping video grid, and a dedicated pulsing search skeleton.

use gpui::{AnyElement, Context, FontWeight, div, prelude::*, px};
use mh_youtube::{SearchFilter, SearchItem};

use crate::state::LoadState;
use crate::strings::Strings;
use crate::theme::{RADIUS_LG, SP_LG, SP_MD, SP_SM, TEXT_BASE, TEXT_LG, TEXT_SM, TEXT_XL, Theme};
use crate::ui::components::ios_button::{ios_chip, ios_pill};
use crate::ui::components::video_card;
use crate::ui::shell::AppShell;
use crate::ui::views::skeleton_search;

fn join_non_empty(parts: &[&str]) -> String {
    parts
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" \u{b7} ")
}

pub fn render(shell: &mut AppShell, cx: &mut Context<AppShell>) -> AnyElement {
    let theme = *Theme::global(cx);
    let strings = *Strings::global(cx);
    let query = shell.state.search_query.clone();
    let active_filter = shell.state.search_filter;

    let pills: Vec<AnyElement> = SearchFilter::ALL
        .iter()
        .enumerate()
        .map(|(index, filter)| {
            let filter = *filter;
            let is_active = filter == active_filter;
            let pill_query = query.clone();
            ios_chip(
                ("search-filter", index),
                strings.search_filters[index],
                is_active,
                theme,
            )
            .on_click(cx.listener(move |shell, _event, _window, cx| {
                shell.run_search(pill_query.clone(), filter, cx);
            }))
            .into_any_element()
        })
        .collect();

    let body: AnyElement = match &shell.state.search {
        LoadState::Idle | LoadState::Loading => skeleton_search(theme, shell.state.skeleton_pulse),
        LoadState::Error(message) => {
            let message = message.clone();
            let retry_query = query.clone();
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
                    ios_pill(
                        "search-retry",
                        strings.retry.to_string(),
                        true,
                        false,
                        theme,
                    )
                    .on_click(cx.listener(
                        move |shell, _event, _window, cx| {
                            shell.run_search(retry_query.clone(), active_filter, cx);
                        },
                    )),
                )
                .into_any_element()
        }
        LoadState::Ready(page) if page.items.is_empty() => div()
            .text_size(px(TEXT_LG))
            .text_color(theme.text_secondary)
            .child(strings.no_results)
            .into_any_element(),
        LoadState::Ready(page) => {
            let items = page.items.clone();
            let mut rows: Vec<AnyElement> = Vec::new();
            let mut cards: Vec<AnyElement> = Vec::new();
            for (idx, item) in items.iter().enumerate() {
                match item {
                    SearchItem::Video(card) => {
                        cards.push(video_card::render(shell, card, idx, cx).into_any_element());
                    }
                    SearchItem::Channel {
                        channel_id,
                        name,
                        subscriber_count,
                        description,
                        ..
                    } => {
                        let channel_id = channel_id.clone();
                        let sub_text = subscriber_count.as_deref().unwrap_or("");
                        let detail = join_non_empty(&[sub_text, description]);
                        rows.push(
                            div()
                                .id(("search-channel", idx))
                                .flex()
                                .flex_col()
                                .gap(px(SP_SM))
                                .p(px(SP_LG))
                                .rounded(px(RADIUS_LG))
                                .bg(theme.elevated)
                                .border_1()
                                .border_color(theme.border)
                                .cursor_pointer()
                                .hover(move |el| el.bg(theme.card).border_color(theme.text_muted))
                                .active(|el| el.opacity(0.78))
                                .on_click(cx.listener(move |shell, _event, _window, cx| {
                                    shell.open_channel(channel_id.clone(), cx);
                                }))
                                .child(
                                    div()
                                        .text_size(px(TEXT_LG))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(theme.text_primary)
                                        .child(name.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(TEXT_SM))
                                        .text_color(theme.text_secondary)
                                        .child(detail),
                                )
                                .into_any_element(),
                        );
                    }
                    SearchItem::Playlist {
                        playlist_id,
                        title,
                        channel_name,
                        video_count,
                        ..
                    } => {
                        let playlist_id = playlist_id.clone();
                        rows.push(
                            div()
                                .id(("search-playlist", idx))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(SP_MD))
                                .p(px(SP_LG))
                                .rounded(px(RADIUS_LG))
                                .bg(theme.elevated)
                                .border_1()
                                .border_color(theme.border)
                                .cursor_pointer()
                                .hover(move |el| el.bg(theme.card).border_color(theme.text_muted))
                                .active(|el| el.opacity(0.78))
                                .on_click(cx.listener(move |shell, _event, _window, cx| {
                                    shell.open_playlist(playlist_id.clone(), cx);
                                }))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(SP_SM))
                                        .child(
                                            div()
                                                .text_size(px(TEXT_LG))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(theme.text_primary)
                                                .child(title.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(TEXT_SM))
                                                .text_color(theme.text_secondary)
                                                .child(channel_name.clone()),
                                        ),
                                )
                                .child(
                                    div()
                                        .px(px(SP_MD))
                                        .py(px(SP_SM))
                                        .rounded(px(999.))
                                        .bg(theme.card)
                                        .text_color(theme.text_primary)
                                        .text_size(px(TEXT_SM))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(
                                            strings.videos_count(video_count.unwrap_or(0) as usize),
                                        ),
                                )
                                .into_any_element(),
                        );
                    }
                }
            }
            div()
                .flex()
                .flex_col()
                .gap(px(SP_LG))
                .children(rows)
                .child(div().flex().flex_wrap().gap(px(SP_LG)).children(cards))
                .into_any_element()
        }
    };

    div()
        .flex()
        .flex_col()
        .gap(px(SP_LG))
        .child(
            div()
                .text_size(px(TEXT_XL))
                .font_weight(FontWeight::BOLD)
                .text_color(theme.text_primary)
                .child(strings.results_for(&query)),
        )
        .child(div().flex().flex_wrap().gap(px(SP_MD)).children(pills))
        .child(body)
        .into_any_element()
}
