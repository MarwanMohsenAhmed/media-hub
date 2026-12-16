//! 56px YouTube-style masthead fused with a custom Windows 11
//! frameless titlebar: drag zones, hamburger toggle, MediaHub
//! brand mark, YouTube split-pill search bar, circular refresh,
//! working Minimize / Maximize-Restore / Close controls, and
//! YouTube's animated top loading progress slider.

use gpui::{AnyElement, BoxShadow, Context, Entity, FontWeight, WindowControlArea, div, prelude::*, px, relative};

use crate::state::Route;
use crate::strings::Strings;
use crate::theme::{
    LogoStyle, RADIUS_SM, SP_LG, SP_MD, SP_SM, TEXT_LG, Theme, TopbarPalette, WindowButtonsStyle,
};
use crate::ui::icons::{Icon, icon};
use crate::ui::shell::AppShell;
use crate::ui::text_input::TextInput;

fn render_brand_badge(theme: Theme, _tb: TopbarPalette) -> AnyElement {
    let lp = theme.logo_palette();
    match theme.logo_style {
        LogoStyle::Default => div()
            .flex()
            .items_center()
            .justify_center()
            .w(px(30.))
            .h(px(22.))
            .rounded(px(RADIUS_SM))
            .bg(lp.bg)
            .shadow(vec![
                BoxShadow::new(px(0.), px(2.), lp.shadow.into()).blur_radius(px(8.)),
            ])
            .child(icon(Icon::Play, 13., lp.fg))
            .into_any_element(),
        LogoStyle::MacOS => div()
            .flex()
            .items_center()
            .justify_center()
            .w(px(26.))
            .h(px(26.))
            .rounded(px(7.))
            .bg(lp.bg)
            .border_1()
            .border_color(lp.border)
            .shadow(vec![
                BoxShadow::new(px(0.), px(2.), lp.shadow.into()).blur_radius(px(8.)),
            ])
            .child(icon(Icon::Play, 12., lp.fg))
            .into_any_element(),
        LogoStyle::ClassicMac => div()
            .flex()
            .items_center()
            .justify_center()
            .w(px(28.))
            .h(px(24.))
            .rounded(px(12.))
            .bg(lp.bg)
            .border_1()
            .border_color(lp.border)
            .child(icon(Icon::Play, 12., lp.fg))
            .into_any_element(),
        LogoStyle::Win11 | LogoStyle::WinXP | LogoStyle::Win98 => {
            let (w, h, r, tile_r, gap) = match theme.logo_style {
                LogoStyle::Win11 => (24., 24., 5., 1.5, 2.0),
                LogoStyle::WinXP => (26., 24., 5., 1.0, 2.0),
                _ => (24., 22., 2., 0.0, 1.5),
            };
            let tile_size = if theme.logo_style == LogoStyle::Win98 {
                6.0
            } else {
                7.0
            };
            div()
                .flex()
                .flex_col()
                .justify_center()
                .items_center()
                .gap(px(gap))
                .w(px(w))
                .h(px(h))
                .rounded(px(r))
                .bg(lp.bg)
                .border_1()
                .border_color(lp.border)
                .child(
                    div()
                        .flex()
                        .gap(px(gap))
                        .child(div().w(px(tile_size)).h(px(tile_size)).rounded(px(tile_r)).bg(lp.tile_tl))
                        .child(div().w(px(tile_size)).h(px(tile_size)).rounded(px(tile_r)).bg(lp.tile_tr)),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(gap))
                        .child(div().w(px(tile_size)).h(px(tile_size)).rounded(px(tile_r)).bg(lp.tile_bl))
                        .child(div().w(px(tile_size)).h(px(tile_size)).rounded(px(tile_r)).bg(lp.tile_br)),
                )
                .into_any_element()
        }
        LogoStyle::Ubuntu => div()
            .flex()
            .items_center()
            .justify_center()
            .w(px(26.))
            .h(px(26.))
            .rounded(px(999.))
            .bg(lp.bg)
            .border_1()
            .border_color(lp.border)
            .child(icon(Icon::Play, 12., lp.fg))
            .into_any_element(),
        LogoStyle::Minimal => div()
            .flex()
            .items_center()
            .justify_center()
            .w(px(24.))
            .h(px(24.))
            .rounded(px(999.))
            .border_1()
            .border_color(lp.border)
            .child(icon(Icon::Play, 11., lp.fg))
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
    let wp = theme.window_buttons_palette(is_window_active);
    match theme.window_buttons {
        WindowButtonsStyle::MacOS | WindowButtonsStyle::ClassicMac => {
            let size = if theme.window_buttons == WindowButtonsStyle::ClassicMac {
                14.
            } else {
                13.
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
                        .bg(wp.close_bg)
                        .border_1()
                        .border_color(wp.traffic_border)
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
                                .child(icon(Icon::WindowClose, 8., wp.close_fg)),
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
                        .bg(wp.min_bg)
                        .border_1()
                        .border_color(wp.traffic_border)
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
                                .child(icon(Icon::WindowMinimize, 8., wp.min_fg)),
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
                        .bg(wp.max_bg)
                        .border_1()
                        .border_color(wp.traffic_border)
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
                                .child(icon(Icon::Plus, 8., wp.max_fg)),
                        ),
                )
                .into_any_element()
        }
        WindowButtonsStyle::Win98 | WindowButtonsStyle::WinXP | WindowButtonsStyle::Ubuntu => {
            let (w, h, r, gap, icon_sz) = match theme.window_buttons {
                WindowButtonsStyle::Win98 => (22., 20., 1., 3., 11.),
                WindowButtonsStyle::WinXP => (26., 24., 4., 4., 12.),
                _ => (24., 24., 999., 6., 11.),
            };
            div()
                .flex()
                .items_center()
                .gap(px(gap))
                .pr(px(SP_SM))
                .child(
                    div()
                        .id("win-minimize")
                        .flex()
                        .items_center()
                        .justify_center()
                        .w(px(w))
                        .h(px(h))
                        .rounded(px(r))
                        .bg(wp.min_bg)
                        .border_1()
                        .border_color(wp.min_border)
                        .cursor_pointer()
                        .hover(move |el| el.bg(wp.min_hover))
                        .active(move |el| el.bg(wp.min_active))
                        .on_click(cx.listener(|_, _event, window, _| {
                            window.minimize_window();
                        }))
                        .child(icon(Icon::WindowMinimize, icon_sz, wp.min_fg)),
                )
                .child(
                    div()
                        .id("win-maximize")
                        .flex()
                        .items_center()
                        .justify_center()
                        .w(px(w))
                        .h(px(h))
                        .rounded(px(r))
                        .bg(wp.max_bg)
                        .border_1()
                        .border_color(wp.max_border)
                        .cursor_pointer()
                        .hover(move |el| el.bg(wp.max_hover))
                        .active(move |el| el.bg(wp.max_active))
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
                            icon_sz,
                            wp.max_fg,
                        )),
                )
                .child(
                    div()
                        .id("win-close")
                        .flex()
                        .items_center()
                        .justify_center()
                        .w(px(w))
                        .h(px(h))
                        .rounded(px(r))
                        .bg(wp.close_bg)
                        .border_1()
                        .border_color(wp.close_border)
                        .cursor_pointer()
                        .hover(move |el| el.bg(wp.close_hover))
                        .active(move |el| el.bg(wp.close_active))
                        .on_click(cx.listener(|_, _event, window, _| {
                            window.remove_window();
                        }))
                        .child(icon(Icon::WindowClose, icon_sz, wp.close_fg)),
                )
                .into_any_element()
        }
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
