//! YouTube-style guide sidebar with smooth spring-animated
//! width/content transitions (240px expanded guide <-> 72px
//! collapsed mini-guide) and iOS tactile press feedback.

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
    geom_anim: f32,
    opacity_anim: f32,
    current: &Route,
    active_downloads: usize,
    theme: Theme,
    cx: &mut Context<AppShell>,
) -> impl IntoElement {
    let strings = *Strings::global(cx);
    let is_rtl = strings.is_arabic;
    let sb = theme.sidebar_palette();
    // Geometry uses underdamped spring (allows subtle overshoot, safely clamped);
    // opacity uses critically damped spring (bounce = 0, never clips).
    let width = (72.0 + (240.0 - 72.0) * geom_anim).clamp(68.0, 248.0);
    let t_op = opacity_anim.clamp(0.0, 1.0);
    let pad_x = SP_XS + (SP_MD - SP_XS) * t_op;
    let expanded_layout = t_op > 0.35;
    let label_opacity = ((t_op - 0.35) / 0.65).clamp(0.0, 1.0);
    let mini_opacity = ((0.35 - t_op) / 0.35).clamp(0.0, 1.0);
    let help_opacity = ((t_op - 0.60) / 0.40).clamp(0.0, 1.0);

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
        .w(px(width))
        .px(px(pad_x))
        .py(px(SP_SM))
        .overflow_hidden()
        .bg(sb.background)
        .border_r_1()
        .border_color(sb.border);

    for item in items {
        let active = &item.route == current;
        let route = item.route.clone();
        let icon_color = if active {
            sb.icon_active
        } else {
            sb.icon_inactive
        };

        if !expanded_layout {
            // Mini-guide: stacked icon + 11px label with iOS press depression
            let mut tile = div()
                .id(item.id)
                .relative()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(SP_XS))
                .py(px(SP_MD))
                .rounded(px(sb.row_radius))
                .border_1()
                .border_color(if active {
                    sb.active_border
                } else {
                    sb.swatch.alpha(0.)
                })
                .cursor_pointer()
                .when(active, |el| el.bg(sb.active_bg))
                .hover(move |el| el.bg(sb.hover_bg).border_color(sb.border))
                .active(|el| el.opacity(0.74))
                .on_click(cx.listener(move |shell, _event, _window, cx| {
                    shell.navigate(route.clone(), cx);
                }))
                .when(active && sb.show_indicator, |el| {
                    el.child(
                        div()
                            .absolute()
                            .when(!is_rtl, |d| d.left(px(2.)))
                            .when(is_rtl, |d| d.right(px(2.)))
                            .top(px(14.))
                            .w(px(3.))
                            .h(px(22.))
                            .rounded(px(999.))
                            .bg(sb.indicator),
                    )
                })
                .child(icon(item.icon, 20., icon_color))
                .child(
                    div()
                        .opacity(mini_opacity)
                        .whitespace_nowrap()
                        .text_size(px(TEXT_2XS))
                        .text_color(if active {
                            sb.text_active
                        } else {
                            sb.text_inactive
                        })
                        .child(item.label),
                );
            if item.route == Route::Downloads && active_downloads > 0 {
                tile = tile.child(
                    div()
                        .absolute()
                        .top(px(6.))
                        .when(!is_rtl, |d| d.right(px(10.)))
                        .when(is_rtl, |d| d.left(px(10.)))
                        .px(px(5.))
                        .py(px(1.))
                        .rounded(px(999.))
                        .bg(sb.indicator)
                        .text_color(theme.on_primary)
                        .text_size(px(TEXT_2XS))
                        .font_weight(FontWeight::BOLD)
                        .child(active_downloads.to_string()),
                );
            }
            sidebar = sidebar.child(tile);
        } else {
            // Expanded guide row
            let mut row = div()
                .id(item.id)
                .relative()
                .flex()
                .items_center()
                .gap(px(16.))
                .h(px(40.))
                .px(px(SP_MD))
                .rounded(px(sb.row_radius))
                .border_1()
                .border_color(if active {
                    sb.active_border
                } else {
                    sb.swatch.alpha(0.)
                })
                .overflow_hidden()
                .cursor_pointer()
                .text_size(px(TEXT_BASE))
                .when(active, |el| {
                    el.bg(sb.active_bg)
                        .text_color(sb.text_active)
                        .font_weight(FontWeight::SEMIBOLD)
                })
                .when(!active, |el| el.text_color(sb.text_inactive))
                .hover(move |el| el.bg(sb.hover_bg).border_color(sb.border))
                .active(|el| el.opacity(0.74))
                .on_click(cx.listener(move |shell, _event, _window, cx| {
                    shell.navigate(route.clone(), cx);
                }))
                .when(active && sb.show_indicator, |el| {
                    el.child(
                        div()
                            .absolute()
                            .when(!is_rtl, |d| d.left(px(2.)))
                            .when(is_rtl, |d| d.right(px(2.)))
                            .top(px(9.))
                            .w(px(3.))
                            .h(px(20.))
                            .rounded(px(999.))
                            .bg(sb.indicator),
                    )
                })
                .child(div().flex_none().child(icon(item.icon, 20., icon_color)))
                .child(
                    div()
                        .flex_1()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .opacity(label_opacity)
                        .child(item.label),
                );

            if item.route == Route::Downloads && active_downloads > 0 {
                row = row.child(
                    div()
                        .flex_none()
                        .opacity(label_opacity)
                        .px(px(SP_SM))
                        .py(px(2.))
                        .rounded(px(999.))
                        .bg(sb.indicator)
                        .text_color(theme.on_primary)
                        .text_size(px(TEXT_XS))
                        .font_weight(FontWeight::BOLD)
                        .child(active_downloads.to_string()),
                );
            }
            sidebar = sidebar.child(row);
        }
    }

    if help_opacity > 0.02 {
        sidebar = sidebar
            .child(
                div()
                    .my(px(SP_SM))
                    .h(px(1.))
                    .w_full()
                    .opacity(help_opacity)
                    .bg(sb.border),
            )
            .child(div().flex_1())
            .child(
                div()
                    .opacity(help_opacity)
                    .p(px(SP_MD))
                    .rounded(px(RADIUS_MD))
                    .bg(theme.elevated)
                    .border_1()
                    .border_color(theme.border)
                    .flex()
                    .flex_col()
                    .gap(px(SP_XS))
                    .overflow_hidden()
                    .child(
                        div()
                            .whitespace_nowrap()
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
