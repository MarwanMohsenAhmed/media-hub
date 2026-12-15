//! YouTube-style guide sidebar: 240px expanded guide with 40px
//! rounded nav rows and 72px collapsed mini-guide with stacked
//! icon + micro-label. Seamless with the canvas background.

use gpui::{Context, FontWeight, div, prelude::*, px};

use crate::state::Route;
use crate::strings::Strings;
use crate::theme::{RADIUS_MD, SP_MD, SP_SM, SP_XS, TEXT_2XS, TEXT_BASE, TEXT_SM, TEXT_XS, Theme};
use crate::ui::icons::{Icon, icon};
use crate::ui::shell::AppShell;

struct Item {
    id: &'static str,
    icon: Icon,
    label: &'static str,
    route: Route,
}

pub fn render_sidebar(
    collapsed: bool,
    current: &Route,
    active_downloads: usize,
    theme: Theme,
    cx: &mut Context<AppShell>,
) -> impl IntoElement {
    let strings = *Strings::global(cx);
    let items = [
        Item {
            id: "nav-home",
            icon: Icon::Home,
            label: strings.nav_home,
            route: Route::Home,
        },
        Item {
            id: "nav-downloads",
            icon: Icon::Download,
            label: strings.nav_downloads,
            route: Route::Downloads,
        },
        Item {
            id: "nav-library",
            icon: Icon::Library,
            label: strings.nav_library,
            route: Route::Library,
        },
        Item {
            id: "nav-settings",
            icon: Icon::Settings,
            label: strings.nav_settings,
            route: Route::Settings,
        },
    ];

    let mut sidebar = div()
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(SP_XS))
        .w(px(if collapsed { 72. } else { 240. }))
        .px(px(if collapsed { SP_XS } else { SP_MD }))
        .py(px(SP_SM))
        .bg(theme.surface);

    for item in items {
        let active = &item.route == current;
        let route = item.route.clone();
        let icon_color = if active {
            theme.primary
        } else {
            theme.text_primary
        };

        if collapsed {
            // YouTube mini-guide: stacked icon + 11px label
            let mut tile = div()
                .id(item.id)
                .relative()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(SP_XS))
                .py(px(SP_MD))
                .rounded(px(RADIUS_MD))
                .cursor_pointer()
                .when(active, |el| el.bg(theme.card))
                .hover(|el| el.bg(theme.card_hover))
                .active(|el| el.opacity(0.85))
                .on_click(cx.listener(move |shell, _event, _window, cx| {
                    shell.navigate(route.clone(), cx);
                }))
                .child(icon(item.icon, 20., icon_color))
                .child(
                    div()
                        .text_size(px(TEXT_2XS))
                        .text_color(if active {
                            theme.text_primary
                        } else {
                            theme.text_secondary
                        })
                        .child(item.label),
                );
            if item.route == Route::Downloads && active_downloads > 0 {
                tile = tile.child(
                    div()
                        .absolute()
                        .top(px(6.))
                        .right(px(12.))
                        .px(px(5.))
                        .py(px(1.))
                        .rounded(px(999.))
                        .bg(theme.primary)
                        .text_color(theme.on_primary)
                        .text_size(px(TEXT_2XS))
                        .font_weight(FontWeight::BOLD)
                        .child(active_downloads.to_string()),
                );
            }
            sidebar = sidebar.child(tile);
        } else {
            // YouTube expanded guide row: 40px height, 10px radius, 14px text
            let mut row = div()
                .id(item.id)
                .flex()
                .items_center()
                .gap(px(20.))
                .h(px(40.))
                .px(px(SP_MD))
                .rounded(px(RADIUS_MD))
                .cursor_pointer()
                .text_size(px(TEXT_BASE))
                .when(active, |el| {
                    el.bg(theme.card)
                        .text_color(theme.text_primary)
                        .font_weight(FontWeight::SEMIBOLD)
                })
                .when(!active, |el| el.text_color(theme.text_primary))
                .hover(|el| el.bg(theme.card_hover))
                .active(|el| el.opacity(0.85))
                .on_click(cx.listener(move |shell, _event, _window, cx| {
                    shell.navigate(route.clone(), cx);
                }))
                .child(icon(item.icon, 20., icon_color))
                .child(div().flex_1().child(item.label));

            if item.route == Route::Downloads && active_downloads > 0 {
                row = row.child(
                    div()
                        .px(px(SP_SM))
                        .py(px(2.))
                        .rounded(px(999.))
                        .bg(theme.primary)
                        .text_color(theme.on_primary)
                        .text_size(px(TEXT_XS))
                        .font_weight(FontWeight::BOLD)
                        .child(active_downloads.to_string()),
                );
            }
            sidebar = sidebar.child(row);
        }
    }

    if !collapsed {
        sidebar = sidebar
            .child(div().my(px(SP_SM)).h(px(1.)).w_full().bg(theme.border))
            .child(div().flex_1())
            .child(
                div()
                    .p(px(SP_MD))
                    .rounded(px(RADIUS_MD))
                    .bg(theme.elevated)
                    .border_1()
                    .border_color(theme.border)
                    .flex()
                    .flex_col()
                    .gap(px(SP_XS))
                    .child(
                        div()
                            .text_size(px(TEXT_SM))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_primary)
                            .child(strings.paste_any_link),
                    )
                    .child(
                        div()
                            .text_size(px(TEXT_XS))
                            .text_color(theme.text_secondary)
                            .child(strings.paste_any_link_hint),
                    ),
            );
    }

    sidebar
}
