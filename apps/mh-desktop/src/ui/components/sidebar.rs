//! Collapsible left sidebar with four normal-user destinations:
//! Home, Downloads (live active-count badge), Library, Settings.

use gpui::{Context, div, prelude::*, px};

use crate::state::Route;
use crate::theme::{RADIUS_MD, RADIUS_SM, SP_LG, SP_MD, SP_SM, TEXT_BASE, TEXT_SM, Theme};
use crate::ui::shell::AppShell;

struct Item {
    id: &'static str,
    icon: &'static str,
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
    let items = [
        Item {
            id: "nav-home",
            icon: "⌂",
            label: "Home",
            route: Route::Home,
        },
        Item {
            id: "nav-downloads",
            icon: "⬇",
            label: "Downloads",
            route: Route::Downloads,
        },
        Item {
            id: "nav-library",
            icon: "▦",
            label: "Library",
            route: Route::Library,
        },
        Item {
            id: "nav-settings",
            icon: "⚙",
            label: "Settings",
            route: Route::Settings,
        },
    ];
    let mut sidebar = div()
        .flex()
        .flex_col()
        .gap(px(SP_SM))
        .w(px(if collapsed { 64. } else { 200. }))
        .p(px(SP_MD))
        .bg(theme.surface_bg)
        .border_r_1()
        .border_color(theme.border);
    for item in items {
        let active = &item.route == current;
        let route = item.route.clone();
        let mut row = div()
            .id(item.id)
            .flex()
            .items_center()
            .gap(px(SP_MD))
            .px(px(SP_MD))
            .py(px(SP_SM))
            .rounded(px(RADIUS_MD))
            .cursor_pointer()
            .text_size(px(TEXT_BASE))
            .text_color(if active {
                theme.text_primary
            } else {
                theme.text_secondary
            })
            .when(active, |el| el.bg(theme.card_hover_bg))
            .hover(|el| el.bg(theme.card_hover_bg))
            .on_click(cx.listener(move |shell, _event, _window, cx| {
                shell.navigate(route.clone(), cx);
            }))
            .child(item.icon);
        if !collapsed {
            row = row.child(item.label);
            if item.route == Route::Downloads && active_downloads > 0 {
                row = row.child(
                    div()
                        .px(px(SP_SM))
                        .rounded(px(RADIUS_SM))
                        .bg(theme.accent)
                        .text_color(theme.accent_text)
                        .text_size(px(TEXT_SM))
                        .child(active_downloads.to_string()),
                );
            }
        }
        sidebar = sidebar.child(row);
    }
    let _ = SP_LG;
    sidebar
}
