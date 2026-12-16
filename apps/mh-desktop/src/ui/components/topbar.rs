//! 56px YouTube-style masthead fused with a custom Windows 11
//! frameless titlebar: drag zones, hamburger toggle, MediaHub
//! brand mark, YouTube split-pill search bar, circular refresh,
//! working Minimize / Maximize-Restore / Close controls, and
//! YouTube's animated top loading progress slider.

use gpui::{
    AnyElement, BoxShadow, Context, Entity, FontWeight, WindowControlArea, div, linear_color_stop,
    linear_gradient, prelude::*, px, relative, rgb,
};

use crate::state::Route;
use crate::strings::Strings;
use crate::theme::{
    LogoStyle, RADIUS_SM, SP_LG, SP_MD, SP_SM, TEXT_LG, Theme, TopbarPalette, WindowButtonsStyle,
};
use crate::ui::icons::{Icon, icon};
use crate::ui::shell::AppShell;
use crate::ui::text_input::TextInput;

fn render_brand_badge(theme: Theme, tb: TopbarPalette) -> AnyElement {
    match theme.logo_style {
        LogoStyle::Default => div()
            .flex()
            .items_center()
            .justify_center()
            .w(px(30.))
            .h(px(22.))
            .rounded(px(RADIUS_SM))
            .bg(tb.brand_bg)
            .shadow(vec![
                BoxShadow::new(px(0.), px(2.), theme.primary.alpha(0.3).into()).blur_radius(px(8.)),
            ])
            .child(icon(Icon::Play, 13., tb.brand_fg))
            .into_any_element(),
        LogoStyle::MacOS => div()
            .flex()
            .items_center()
            .justify_center()
            .w(px(26.))
            .h(px(26.))
            .rounded(px(7.))
            .bg(linear_gradient(
                135.,
                linear_color_stop(rgb(0x0a84ff), 0.),
                linear_color_stop(rgb(0x5e5ce6), 1.),
            ))
            .border_1()
            .border_color(rgb(0xffffff).alpha(0.28))
            .shadow(vec![
                BoxShadow::new(px(0.), px(2.), rgb(0x0a84ff).alpha(0.35).into()).blur_radius(px(8.)),
            ])
            .child(icon(Icon::Play, 12., rgb(0xffffff)))
            .into_any_element(),
        LogoStyle::ClassicMac => div()
            .flex()
            .items_center()
            .justify_center()
            .w(px(28.))
            .h(px(24.))
            .rounded(px(12.))
            .bg(linear_gradient(
                180.,
                linear_color_stop(rgb(0x7ac7ff), 0.),
                linear_color_stop(rgb(0x1b6be6), 1.),
            ))
            .border_1()
            .border_color(rgb(0x164e9e))
            .child(icon(Icon::Play, 12., rgb(0xffffff)))
            .into_any_element(),
        LogoStyle::Win11 => div()
            .flex()
            .flex_col()
            .justify_center()
            .items_center()
            .gap(px(2.))
            .w(px(24.))
            .h(px(24.))
            .rounded(px(5.))
            .bg(tb.control_bg)
            .border_1()
            .border_color(tb.border)
            .child(
                div()
                    .flex()
                    .gap(px(2.))
                    .child(div().w(px(7.)).h(px(7.)).rounded(px(1.5)).bg(rgb(0x0078d4)))
                    .child(div().w(px(7.)).h(px(7.)).rounded(px(1.5)).bg(rgb(0x60cdff))),
            )
            .child(
                div()
                    .flex()
                    .gap(px(2.))
                    .child(div().w(px(7.)).h(px(7.)).rounded(px(1.5)).bg(rgb(0x60cdff)))
                    .child(div().w(px(7.)).h(px(7.)).rounded(px(1.5)).bg(rgb(0x0078d4))),
            )
            .into_any_element(),
        LogoStyle::WinXP => div()
            .flex()
            .flex_col()
            .justify_center()
            .items_center()
            .gap(px(2.))
            .w(px(26.))
            .h(px(24.))
            .rounded(px(5.))
            .bg(linear_gradient(
                180.,
                linear_color_stop(rgb(0xffffff).alpha(0.22), 0.),
                linear_color_stop(rgb(0x000000).alpha(0.18), 1.),
            ))
            .border_1()
            .border_color(rgb(0xffffff).alpha(0.45))
            .child(
                div()
                    .flex()
                    .gap(px(2.))
                    .child(div().w(px(7.)).h(px(7.)).rounded(px(1.)).bg(rgb(0xf25022)))
                    .child(div().w(px(7.)).h(px(7.)).rounded(px(1.)).bg(rgb(0x7fba00))),
            )
            .child(
                div()
                    .flex()
                    .gap(px(2.))
                    .child(div().w(px(7.)).h(px(7.)).rounded(px(1.)).bg(rgb(0x00a4ef)))
                    .child(div().w(px(7.)).h(px(7.)).rounded(px(1.)).bg(rgb(0xffb900))),
            )
            .into_any_element(),
        LogoStyle::Win98 => div()
            .flex()
            .flex_col()
            .justify_center()
            .items_center()
            .gap(px(1.5))
            .w(px(24.))
            .h(px(22.))
            .rounded(px(2.))
            .bg(rgb(0xc0c0c0))
            .border_1()
            .border_color(rgb(0xffffff))
            .child(
                div()
                    .flex()
                    .gap(px(1.5))
                    .child(div().w(px(6.)).h(px(6.)).bg(rgb(0xe83b28)))
                    .child(div().w(px(6.)).h(px(6.)).bg(rgb(0x63b81e))),
            )
            .child(
                div()
                    .flex()
                    .gap(px(1.5))
                    .child(div().w(px(6.)).h(px(6.)).bg(rgb(0x0088d1)))
                    .child(div().w(px(6.)).h(px(6.)).bg(rgb(0xf5b400))),
            )
            .into_any_element(),
        LogoStyle::Ubuntu => div()
            .flex()
            .items_center()
            .justify_center()
            .w(px(26.))
            .h(px(26.))
            .rounded(px(999.))
            .bg(rgb(0xe95420))
            .border_1()
            .border_color(rgb(0xffffff).alpha(0.35))
            .child(icon(Icon::Play, 12., rgb(0xffffff)))
            .into_any_element(),
        LogoStyle::Minimal => div()
            .flex()
            .items_center()
            .justify_center()
            .w(px(24.))
            .h(px(24.))
            .rounded(px(999.))
            .border_1()
            .border_color(tb.text_primary.alpha(0.65))
            .child(icon(Icon::Play, 11., tb.text_primary))
            .into_any_element(),
    }
}

fn render_window_buttons(
    is_maximized: bool,
    is_window_active: bool,
    theme: Theme,
    tb: TopbarPalette,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    match theme.window_buttons {
        WindowButtonsStyle::MacOS | WindowButtonsStyle::ClassicMac => {
            let is_classic = theme.window_buttons == WindowButtonsStyle::ClassicMac;
            let size = if is_classic { 14. } else { 13. };
            let inactive_dot = if theme.mode == crate::theme::ThemeMode::Dark {
                rgb(0x4a4a4e)
            } else {
                rgb(0xc8c8cc)
            };
            let (close_bg, min_bg, max_bg): (gpui::Background, gpui::Background, gpui::Background) =
                if !is_window_active {
                    (
                        inactive_dot.into(),
                        inactive_dot.into(),
                        inactive_dot.into(),
                    )
                } else if is_classic {
                    (
                        linear_gradient(
                            180.,
                            linear_color_stop(rgb(0xff8a80), 0.),
                            linear_color_stop(rgb(0xe0342b), 1.),
                        ),
                        linear_gradient(
                            180.,
                            linear_color_stop(rgb(0xffe082), 0.),
                            linear_color_stop(rgb(0xe59c12), 1.),
                        ),
                        linear_gradient(
                            180.,
                            linear_color_stop(rgb(0x7ee88e), 0.),
                            linear_color_stop(rgb(0x1ea836), 1.),
                        ),
                    )
                } else {
                    (
                        rgb(0xff5f57).into(),
                        rgb(0xfebc2e).into(),
                        rgb(0x28c840).into(),
                    )
                };
            div()
                .group("traffic-lights")
                .flex()
                .items_center()
                .gap(px(8.))
                .pl(px(4.))
                .pr(px(SP_SM))
                .child(
                    div()
                        .id("win-close")
                        .flex()
                        .items_center()
                        .justify_center()
                        .w(px(size))
                        .h(px(size))
                        .rounded(px(999.))
                        .bg(close_bg)
                        .border_1()
                        .border_color(rgb(0x000000).alpha(0.22))
                        .cursor_pointer()
                        .hover(|el| el.opacity(0.9))
                        .active(|el| el.opacity(0.65))
                        .on_click(cx.listener(|_, _event, window, _| {
                            window.remove_window();
                        }))
                        .child(
                            div()
                                .opacity(0.)
                                .group_hover("traffic-lights", |el| el.opacity(1.))
                                .child(icon(Icon::WindowClose, 8., rgb(0x4d0000))),
                        ),
                )
                .child(
                    div()
                        .id("win-minimize")
                        .flex()
                        .items_center()
                        .justify_center()
                        .w(px(size))
                        .h(px(size))
                        .rounded(px(999.))
                        .bg(min_bg)
                        .border_1()
                        .border_color(rgb(0x000000).alpha(0.22))
                        .cursor_pointer()
                        .hover(|el| el.opacity(0.9))
                        .active(|el| el.opacity(0.65))
                        .on_click(cx.listener(|_, _event, window, _| {
                            window.minimize_window();
                        }))
                        .child(
                            div()
                                .opacity(0.)
                                .group_hover("traffic-lights", |el| el.opacity(1.))
                                .child(icon(Icon::WindowMinimize, 8., rgb(0x5c3c00))),
                        ),
                )
                .child(
                    div()
                        .id("win-maximize")
                        .flex()
                        .items_center()
                        .justify_center()
                        .w(px(size))
                        .h(px(size))
                        .rounded(px(999.))
                        .bg(max_bg)
                        .border_1()
                        .border_color(rgb(0x000000).alpha(0.22))
                        .cursor_pointer()
                        .hover(|el| el.opacity(0.9))
                        .active(|el| el.opacity(0.65))
                        .on_click(cx.listener(|_, _event, window, cx| {
                            if window.is_maximized() {
                                restore_window(window);
                            } else {
                                window.zoom_window();
                            }
                            cx.notify();
                        }))
                        .child(
                            div()
                                .opacity(0.)
                                .group_hover("traffic-lights", |el| el.opacity(1.))
                                .child(icon(Icon::Plus, 8., rgb(0x004d0e))),
                        ),
                )
                .into_any_element()
        }
        WindowButtonsStyle::Win98 => div()
            .flex()
            .items_center()
            .gap(px(3.))
            .pr(px(SP_SM))
            .child(
                div()
                    .id("win-minimize")
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(22.))
                    .h(px(20.))
                    .rounded(px(1.))
                    .bg(rgb(0xc0c0c0))
                    .border_1()
                    .border_color(rgb(0xffffff))
                    .cursor_pointer()
                    .hover(|el| el.bg(rgb(0xd4d0c8)))
                    .active(|el| el.bg(rgb(0xa0a0a0)))
                    .on_click(cx.listener(|_, _event, window, _| {
                        window.minimize_window();
                    }))
                    .child(icon(Icon::WindowMinimize, 11., rgb(0x111111))),
            )
            .child(
                div()
                    .id("win-maximize")
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(22.))
                    .h(px(20.))
                    .rounded(px(1.))
                    .bg(rgb(0xc0c0c0))
                    .border_1()
                    .border_color(rgb(0xffffff))
                    .cursor_pointer()
                    .hover(|el| el.bg(rgb(0xd4d0c8)))
                    .active(|el| el.bg(rgb(0xa0a0a0)))
                    .on_click(cx.listener(|_, _event, window, cx| {
                        if window.is_maximized() {
                            restore_window(window);
                        } else {
                            window.zoom_window();
                        }
                        cx.notify();
                    }))
                    .child(icon(
                        if is_maximized {
                            Icon::WindowRestore
                        } else {
                            Icon::WindowMaximize
                        },
                        11.,
                        rgb(0x111111),
                    )),
            )
            .child(
                div()
                    .id("win-close")
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(22.))
                    .h(px(20.))
                    .rounded(px(1.))
                    .bg(rgb(0xc0c0c0))
                    .border_1()
                    .border_color(rgb(0xffffff))
                    .cursor_pointer()
                    .hover(|el| el.bg(rgb(0xd4d0c8)))
                    .active(|el| el.bg(rgb(0xa0a0a0)))
                    .on_click(cx.listener(|_, _event, window, _| {
                        window.remove_window();
                    }))
                    .child(icon(Icon::WindowClose, 11., rgb(0x111111))),
            )
            .into_any_element(),
        WindowButtonsStyle::Ubuntu => div()
            .flex()
            .items_center()
            .gap(px(6.))
            .pr(px(SP_SM))
            .child(
                div()
                    .id("win-minimize")
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(24.))
                    .h(px(24.))
                    .rounded(px(999.))
                    .bg(rgb(0x4d444d))
                    .cursor_pointer()
                    .hover(|el| el.bg(rgb(0x635763)))
                    .active(|el| el.opacity(0.75))
                    .on_click(cx.listener(|_, _event, window, _| {
                        window.minimize_window();
                    }))
                    .child(icon(Icon::WindowMinimize, 11., rgb(0xffffff))),
            )
            .child(
                div()
                    .id("win-maximize")
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(24.))
                    .h(px(24.))
                    .rounded(px(999.))
                    .bg(rgb(0x4d444d))
                    .cursor_pointer()
                    .hover(|el| el.bg(rgb(0x635763)))
                    .active(|el| el.opacity(0.75))
                    .on_click(cx.listener(|_, _event, window, cx| {
                        if window.is_maximized() {
                            restore_window(window);
                        } else {
                            window.zoom_window();
                        }
                        cx.notify();
                    }))
                    .child(icon(
                        if is_maximized {
                            Icon::WindowRestore
                        } else {
                            Icon::WindowMaximize
                        },
                        11.,
                        rgb(0xffffff),
                    )),
            )
            .child(
                div()
                    .id("win-close")
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(24.))
                    .h(px(24.))
                    .rounded(px(999.))
                    .bg(if is_window_active {
                        rgb(0xe95420)
                    } else {
                        rgb(0x4d444d)
                    })
                    .cursor_pointer()
                    .hover(|el| el.bg(rgb(0xf26e41)))
                    .active(|el| el.opacity(0.75))
                    .on_click(cx.listener(|_, _event, window, _| {
                        window.remove_window();
                    }))
                    .child(icon(Icon::WindowClose, 11., rgb(0xffffff))),
            )
            .into_any_element(),
        WindowButtonsStyle::WinXP => div()
            .flex()
            .items_center()
            .gap(px(4.))
            .pr(px(SP_SM))
            .child(
                div()
                    .id("win-minimize")
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(26.))
                    .h(px(24.))
                    .rounded(px(4.))
                    .bg(linear_gradient(
                        180.,
                        linear_color_stop(rgb(0x4b91ff), 0.),
                        linear_color_stop(rgb(0x1450c8), 1.),
                    ))
                    .border_1()
                    .border_color(rgb(0xffffff).alpha(0.65))
                    .cursor_pointer()
                    .hover(|el| el.opacity(0.9))
                    .active(|el| el.opacity(0.72))
                    .on_click(cx.listener(|_, _event, window, _| {
                        window.minimize_window();
                    }))
                    .child(icon(Icon::WindowMinimize, 12., rgb(0xffffff))),
            )
            .child(
                div()
                    .id("win-maximize")
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(26.))
                    .h(px(24.))
                    .rounded(px(4.))
                    .bg(linear_gradient(
                        180.,
                        linear_color_stop(rgb(0x4b91ff), 0.),
                        linear_color_stop(rgb(0x1450c8), 1.),
                    ))
                    .border_1()
                    .border_color(rgb(0xffffff).alpha(0.65))
                    .cursor_pointer()
                    .hover(|el| el.opacity(0.9))
                    .active(|el| el.opacity(0.72))
                    .on_click(cx.listener(|_, _event, window, cx| {
                        if window.is_maximized() {
                            restore_window(window);
                        } else {
                            window.zoom_window();
                        }
                        cx.notify();
                    }))
                    .child(icon(
                        if is_maximized {
                            Icon::WindowRestore
                        } else {
                            Icon::WindowMaximize
                        },
                        12.,
                        rgb(0xffffff),
                    )),
            )
            .child(
                div()
                    .id("win-close")
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(26.))
                    .h(px(24.))
                    .rounded(px(4.))
                    .bg(linear_gradient(
                        180.,
                        linear_color_stop(rgb(0xf06554), 0.),
                        linear_color_stop(rgb(0xc12718), 1.),
                    ))
                    .border_1()
                    .border_color(rgb(0xffffff).alpha(0.7))
                    .cursor_pointer()
                    .hover(|el| el.opacity(0.9))
                    .active(|el| el.opacity(0.72))
                    .on_click(cx.listener(|_, _event, window, _| {
                        window.remove_window();
                    }))
                    .child(icon(Icon::WindowClose, 12., rgb(0xffffff))),
            )
            .into_any_element(),
        WindowButtonsStyle::Win11 => div()
            .flex()
            .items_center()
            .h_full()
            .child(
                div()
                    .id("win-minimize")
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(46.))
                    .h_full()
                    .cursor_pointer()
                    .hover(|el| el.bg(tb.control_hover))
                    .active(|el| el.bg(tb.control_active).opacity(0.8))
                    .on_click(cx.listener(|_, _event, window, _| {
                        window.minimize_window();
                    }))
                    .child(icon(Icon::WindowMinimize, 14., tb.text_primary)),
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
                    .hover(|el| el.bg(tb.control_hover))
                    .active(|el| el.bg(tb.control_active).opacity(0.8))
                    .on_click(cx.listener(|_, _event, window, cx| {
                        if window.is_maximized() {
                            restore_window(window);
                        } else {
                            window.zoom_window();
                        }
                        cx.notify();
                    }))
                    .child(icon(
                        if is_maximized {
                            Icon::WindowRestore
                        } else {
                            Icon::WindowMaximize
                        },
                        14.,
                        tb.text_primary,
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
                    .hover(move |el| el.bg(theme.window_close_hover))
                    .active(|el| el.opacity(0.8))
                    .on_click(cx.listener(|_, _event, window, _| {
                        window.remove_window();
                    }))
                    .child(icon(Icon::WindowClose, 14., tb.text_primary)),
            )
            .into_any_element(),
    }
}

pub fn render_topbar(
    omnibar: Entity<TextInput>,
    is_maximized: bool,
    is_window_active: bool,
    loading_progress: f32,
    theme: Theme,
    cx: &mut Context<AppShell>,
) -> impl IntoElement {
    let strings = *Strings::global(cx);
    let tb = theme.topbar_palette();
    let left_buttons = theme.window_buttons.is_left_side();
    let is_loading = loading_progress > 0.0;
    let has_query = !omnibar.read(cx).value().trim().is_empty();
    let omnibar_for_clear = omnibar.clone();

    div()
        .relative()
        .flex()
        .flex_col()
        .w_full()
        .bg(tb.background)
        .border_b_1()
        .border_color(tb.border)
        .child(
            div()
                .flex()
                .items_center()
                .w_full()
                .h(px(56.))
                .pl(px(SP_MD))
                // Left cluster: optional macOS traffic lights + hamburger + brand mark
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(SP_MD))
                        .flex_none()
                        .when(left_buttons, |el| {
                            el.child(render_window_buttons(
                                is_maximized,
                                is_window_active,
                                theme,
                                tb,
                                cx,
                            ))
                        })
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
                                .hover(|el| el.bg(tb.control_hover))
                                .active(|el| el.bg(tb.control_active).opacity(0.8))
                                .on_click(cx.listener(|shell, _event, _window, cx| {
                                    shell.toggle_sidebar(cx);
                                }))
                                .child(icon(Icon::Menu, 20., tb.text_primary)),
                        )
                        .child(
                            div()
                                .id("brand-home")
                                .flex()
                                .items_center()
                                .gap(px(SP_SM))
                                .px(px(SP_SM))
                                .py(px(6.))
                                .rounded(px(RADIUS_SM))
                                .cursor_pointer()
                                .hover(|el| el.bg(tb.control_hover))
                                .active(|el| el.opacity(0.78))
                                .on_click(cx.listener(|shell, _event, _window, cx| {
                                    shell.navigate(Route::Home, cx);
                                }))
                                .child(render_brand_badge(theme, tb))
                                .child(
                                    div()
                                        .text_size(px(TEXT_LG))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(tb.text_primary)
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
                        .child(div().flex_1().child(omnibar))
                        .children(has_query.then(|| {
                            div()
                                .id("omnibar-clear")
                                .flex()
                                .items_center()
                                .justify_center()
                                .w(px(36.))
                                .h(px(40.))
                                .bg(tb.input_bg)
                                .border_t_1()
                                .border_b_1()
                                .border_color(tb.input_border)
                                .cursor_pointer()
                                .hover(|el| el.bg(tb.control_hover))
                                .on_click(cx.listener(move |_shell, _event, _window, cx| {
                                    omnibar_for_clear.update(cx, |input, cx| input.clear(cx));
                                }))
                                .child(icon(Icon::Close, 16., tb.text_primary))
                                .into_any_element()
                        }))
                        .child(
                            div()
                                .id("omnibar-go")
                                .flex()
                                .items_center()
                                .justify_center()
                                .w(px(64.))
                                .h(px(40.))
                                .rounded_r(px(tb.search_radius))
                                .bg(tb.control_bg)
                                .border_t_1()
                                .border_b_1()
                                .border_r_1()
                                .border_color(tb.input_border)
                                .cursor_pointer()
                                .hover(|el| el.bg(tb.control_hover).border_color(tb.text_muted))
                                .active(|el| el.bg(tb.control_active).opacity(0.8))
                                .on_click(cx.listener(|shell, _event, _window, cx| {
                                    shell.submit_omnibar(cx);
                                }))
                                .child(icon(Icon::Search, 18., tb.text_primary)),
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
                // Right cluster: circular refresh + working Windows caption controls
                .child(
                    div()
                        .flex()
                        .items_center()
                        .h_full()
                        .flex_none()
                        .child(
                            div()
                                .id("quick-theme-switch")
                                .flex()
                                .items_center()
                                .justify_center()
                                .w(px(38.))
                                .h(px(38.))
                                .mr(px(4.))
                                .rounded(px(999.))
                                .cursor_pointer()
                                .hover(|el| el.bg(tb.control_hover))
                                .active(|el| el.bg(tb.control_active).opacity(0.78))
                                .on_click(cx.listener(|shell, _event, _window, cx| {
                                    shell.cycle_shell_preset(cx);
                                }))
                                .child(icon(Icon::Palette, 18., tb.text_primary)),
                        )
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
                                .when(is_loading, |el| {
                                    el.bg(tb.accent.alpha(0.18))
                                        .border_1()
                                        .border_color(tb.accent.alpha(0.5))
                                })
                                .hover(|el| el.bg(tb.control_hover))
                                .active(|el| el.bg(tb.control_active).opacity(0.78))
                                .on_click(cx.listener(|shell, _event, _window, cx| {
                                    shell.refresh(cx);
                                }))
                                .child(icon(
                                    Icon::Refresh,
                                    18.,
                                    if is_loading {
                                        tb.accent
                                    } else {
                                        tb.text_primary
                                    },
                                )),
                        )
                        .when(!left_buttons, |el| {
                            el.child(div().w(px(1.)).h(px(20.)).mr(px(SP_SM)).bg(tb.border))
                                .child(render_window_buttons(
                                    is_maximized,
                                    is_window_active,
                                    theme,
                                    tb,
                                    cx,
                                ))
                        }),
                ),
        )
        // YouTube-style 3px top loading slider pinned to the bottom edge of the masthead
        .when(is_loading, |el| {
            el.child(
                div()
                    .absolute()
                    .bottom(px(0.))
                    .left(px(0.))
                    .w_full()
                    .h(px(3.))
                    .bg(tb.accent.alpha(0.2))
                    .child(
                        div()
                            .h_full()
                            .w(relative(loading_progress.clamp(0.0, 1.0)))
                            .bg(tb.accent),
                    ),
            )
        })
}

#[cfg(target_os = "windows")]
fn restore_window(window: &gpui::Window) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    const SW_RESTORE: i32 = 9;
    unsafe extern "system" {
        fn ShowWindowAsync(hwnd: isize, cmd_show: i32) -> i32;
    }

    if let Ok(handle) = HasWindowHandle::window_handle(window) {
        if let RawWindowHandle::Win32(win32) = handle.as_raw() {
            // SAFETY: `win32.hwnd` is a valid non-null HWND for the lifetime of `window`.
            unsafe {
                ShowWindowAsync(win32.hwnd.get(), SW_RESTORE);
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn restore_window(window: &gpui::Window) {
    window.zoom_window();
}
