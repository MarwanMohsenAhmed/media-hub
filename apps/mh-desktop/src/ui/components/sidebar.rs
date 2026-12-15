//! Collapsible left sidebar: four normal-user destinations with
//! unified stroke icons, a clear active pill, and a live
//! active-download badge.

use gpui::{Context, FontWeight, div, prelude::*, px};

use crate::state::Route;
use crate::strings::Strings;
use crate::theme::{RADIUS_MD, SP_LG, SP_MD, SP_SM, TEXT_BASE, TEXT_SM, TEXT_XS, Theme};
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
        .gap(px(SP_SM))
        .w(px(if collapsed { 68. } else { 216. }))
        .p(px(SP_MD))
        .bg(theme.surface)
        .border_r_1()
        .border_color(theme.border);
    if !collapsed {
        sidebar = sidebar.child(
            div()
                .px(px(SP_MD))
                .pt(px(SP_SM))
                .pb(px(SP_SM))
                .text_size(px(TEXT_XS))
                .font_weight(FontWeight::BOLD)
                .text_color(theme.text_muted)
                .child(strings.menu),
        );
    }
    for item in items {
        let active = &item.route == current;
        let route = item.route.clone();
        let icon_color = if active {
            theme.primary
        } else {
            theme.text_secondary
        };
        let mut row = div()
            .id(item.id)
            .flex()
            .items_center()
            .gap(px(SP_MD))
            .px(px(SP_MD))
            .py(px(SP_MD))
            .rounded(px(RADIUS_MD))
            .cursor_pointer()
            .text_size(px(TEXT_BASE))
            .when(active, |el| {
                el.bg(theme.primary.alpha(0.14))
                    .text_color(theme.text_primary)
                    .font_weight(FontWeight::SEMIBOLD)
            })
            .when(!active, |el| el.text_color(theme.text_secondary))
            .hover(|el| el.bg(theme.card_hover))
            .active(|el| el.opacity(0.85))
            .on_click(cx.listener(move |shell, _event, _window, cx| {
                shell.navigate(route.clone(), cx);
            }))
            .child(icon(item.icon, 20., icon_color));
        if !collapsed {
            row = row.child(div().flex_1().child(item.label));
            if item.route == Route::Downloads && active_downloads > 0 {
                row = row.child(
                    div()
                        .px(px(SP_SM))
                        .py(px(2.))
                        .rounded(px(999.))
                        .bg(theme.primary)
                        .text_color(theme.on_primary)
                        .text_size(px(TEXT_SM))
                        .font_weight(FontWeight::BOLD)
                        .child(active_downloads.to_string()),
                );
            }
        }
        sidebar = sidebar.child(row);
    }
    if !collapsed {
        sidebar = sidebar.child(div().flex_1()).child(
            div()
                .p(px(SP_MD))
                .rounded(px(RADIUS_MD))
                .bg(theme.card)
                .border_1()
                .border_color(theme.border)
                .flex()
                .flex_col()
                .gap(px(SP_SM))
                .child(
                    div()
                        .text_size(px(TEXT_BASE))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_primary)
                        .child(strings.paste_any_link),
                )
                .child(
                    div()
                        .text_size(px(TEXT_SM))
                        .text_color(theme.text_muted)
                        .child("YouTube, TikTok, Instagram and 1,000+ sites. Ctrl+L to jump to the bar."),
                ),
        );
    }
    let _ = SP_LG;
    sidebar
}
