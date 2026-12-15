//! 56px YouTube-style masthead fused with a custom Windows 11
//! frameless titlebar: drag zones, hamburger toggle, MediaHub
//! brand mark, YouTube split-pill search bar, circular refresh,
//! and native-feel Minimize / Maximize-Restore / Close controls.

use gpui::{
    BoxShadow, Context, Entity, FontWeight, MouseButton, WindowControlArea, div, linear_color_stop,
    linear_gradient, prelude::*, px,
};

use crate::state::Route;
use crate::strings::Strings;
use crate::theme::{RADIUS_SM, SP_LG, SP_MD, SP_SM, TEXT_LG, Theme};
use crate::ui::icons::{Icon, icon};
use crate::ui::shell::AppShell;
use crate::ui::text_input::TextInput;

pub fn brand_gradient(theme: Theme) -> gpui::Background {
    linear_gradient(
        135.,
        linear_color_stop(theme.primary, 0.),
        linear_color_stop(theme.accent_end, 1.),
    )
}

pub fn render_topbar(
    omnibar: Entity<TextInput>,
    is_maximized: bool,
    theme: Theme,
    cx: &mut Context<AppShell>,
) -> impl IntoElement {
    let strings = *Strings::global(cx);
    let _ = strings.omnibar_go;

    div()
        .flex()
        .items_center()
        .w_full()
        .h(px(56.))
        .pl(px(SP_MD))
        .bg(theme.surface)
        // Left cluster: hamburger + YouTube-style brand mark
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(SP_MD))
                .flex_none()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|_, _, _, cx| cx.stop_propagation()),
                )
                .child(
                    div()
                        .id("toggle-sidebar")
                        .flex()
                        .items_center()
                        .justify_center()
                        .w(px(40.))
                        .h(px(40.))
                        .rounded(px(999.))
                        .cursor_pointer()
                        .hover(|el| el.bg(theme.card_hover))
                        .active(|el| el.opacity(0.8))
                        .on_click(cx.listener(|shell, _event, _window, cx| {
                            shell.toggle_sidebar(cx);
                        }))
                        .child(icon(Icon::Menu, 20., theme.text_primary)),
                )
                .child(
                    div()
                        .id("brand-home")
                        .flex()
                        .items_center()
                        .gap(px(SP_SM))
                        .pr(px(SP_SM))
                        .cursor_pointer()
                        .on_click(cx.listener(|shell, _event, _window, cx| {
                            shell.navigate(Route::Home, cx);
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_center()
                                .w(px(30.))
                                .h(px(22.))
                                .rounded(px(RADIUS_SM))
                                .bg(brand_gradient(theme))
                                .shadow(vec![
                                    BoxShadow::new(px(0.), px(2.), theme.primary.alpha(0.3).into())
                                        .blur_radius(px(8.)),
                                ])
                                .child(icon(Icon::Play, 13., theme.on_primary)),
                        )
                        .child(
                            div()
                                .text_size(px(TEXT_LG))
                                .font_weight(FontWeight::BOLD)
                                .text_color(theme.text_primary)
                                .child(strings.app_name),
                        ),
                ),
        )
        // Left draggable titlebar spacer
        .child(
            div()
                .flex_1()
                .h_full()
                .min_w(px(SP_LG))
                .window_control_area(WindowControlArea::Drag),
        )
        // Center: YouTube split-pill search bar
        .child(
            div()
                .flex()
                .items_center()
                .w(px(580.))
                .max_w(px(620.))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|_, _, _, cx| cx.stop_propagation()),
                )
                .child(div().flex_1().child(omnibar))
                .child(
                    div()
                        .id("omnibar-go")
                        .flex()
                        .items_center()
                        .justify_center()
                        .w(px(64.))
                        .h(px(40.))
                        .rounded_r(px(999.))
                        .bg(theme.card)
                        .border_t_1()
                        .border_b_1()
                        .border_r_1()
                        .border_color(theme.border)
                        .cursor_pointer()
                        .hover(|el| el.bg(theme.card_hover))
                        .active(|el| el.opacity(0.85))
                        .on_click(cx.listener(|shell, _event, _window, cx| {
                            shell.submit_omnibar(cx);
                        }))
                        .child(icon(Icon::Search, 18., theme.text_primary)),
                ),
        )
        // Right draggable titlebar spacer
        .child(
            div()
                .flex_1()
                .h_full()
                .min_w(px(SP_LG))
                .window_control_area(WindowControlArea::Drag),
        )
        // Right cluster: circular refresh + Windows caption controls
        .child(
            div()
                .flex()
                .items_center()
                .h_full()
                .flex_none()
                .child(
                    div()
                        .id("refresh")
                        .flex()
                        .items_center()
                        .justify_center()
                        .w(px(38.))
                        .h(px(38.))
                        .mr(px(SP_SM))
                        .rounded(px(999.))
                        .cursor_pointer()
                        .hover(|el| el.bg(theme.card_hover))
                        .active(|el| el.opacity(0.8))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|_, _, _, cx| cx.stop_propagation()),
                        )
                        .on_click(cx.listener(|shell, _event, _window, cx| {
                            shell.refresh(cx);
                        }))
                        .child(icon(Icon::Refresh, 18., theme.text_primary)),
                )
                .child(div().w(px(1.)).h(px(20.)).mr(px(SP_SM)).bg(theme.border))
                // Windows 11 native-feel caption buttons
                .child(
                    div()
                        .id("win-minimize")
                        .flex()
                        .items_center()
                        .justify_center()
                        .w(px(46.))
                        .h_full()
                        .cursor_pointer()
                        .window_control_area(WindowControlArea::Min)
                        .hover(|el| el.bg(theme.card_hover))
                        .active(|el| el.opacity(0.8))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|_, _, _, cx| cx.stop_propagation()),
                        )
                        .on_click(cx.listener(|_, _, window, _| window.minimize_window()))
                        .child(icon(Icon::WindowMinimize, 14., theme.text_primary)),
                )
                .child(
                    div()
                        .id("win-maximize")
                        .flex()
                        .items_center()
                        .justify_center()
                        .w(px(46.))
                        .h_full()
                        .cursor_pointer()
                        .window_control_area(WindowControlArea::Max)
                        .hover(|el| el.bg(theme.card_hover))
                        .active(|el| el.opacity(0.8))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|_, _, _, cx| cx.stop_propagation()),
                        )
                        .on_click(cx.listener(|_, _, window, _| window.zoom_window()))
                        .child(icon(
                            if is_maximized {
                                Icon::WindowRestore
                            } else {
                                Icon::WindowMaximize
                            },
                            14.,
                            theme.text_primary,
                        )),
                )
                .child(
                    div()
                        .id("win-close")
                        .flex()
                        .items_center()
                        .justify_center()
                        .w(px(46.))
                        .h_full()
                        .cursor_pointer()
                        .window_control_area(WindowControlArea::Close)
                        .hover(move |el| {
                            el.bg(theme.window_close_hover).text_color(theme.on_primary)
                        })
                        .active(|el| el.opacity(0.85))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|_, _, _, cx| cx.stop_propagation()),
                        )
                        .on_click(cx.listener(|_, _, window, _| window.remove_window()))
                        .child(icon(Icon::WindowClose, 14., theme.text_primary)),
                ),
        )
}
