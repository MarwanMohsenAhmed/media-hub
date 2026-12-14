use gpui::{Context, Window, div, prelude::*, px};

use crate::theme::{TEXT_XS, Theme};
use crate::ui::icons::{Icon, svg_icon};
use crate::ui::shell::AppShell;

impl AppShell {
    // --- Zone 0: Custom Frameless Window Titlebar (34px) ---

    pub(crate) fn render_titlebar(
        &self,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let route_title = self.nav.read(cx).route.title();
        let is_maximized = window.is_maximized();
        let show_route = window.viewport_size().width >= px(520.0);

        div()
            .h(px(34.0))
            .w_full()
            .bg(theme.canvas_bg)
            .border_b_1()
            .border_color(theme.border)
            .flex()
            .items_center()
            .justify_between()
            .pl(px(12.0))
            .pr(px(0.0))
            .flex_shrink_0()
            // Draggable left + center strip
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .h_full()
                    .gap(px(8.0))
                    .window_control_area(gpui::WindowControlArea::Drag)
                    .child(
                        div()
                            .flex_shrink_0()
                            .w(px(18.0))
                            .h(px(18.0))
                            .rounded(px(5.0))
                            .bg(theme.accent)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(svg_icon(Icon::Play, 10.0, theme.accent_text)),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(TEXT_XS))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(theme.text_primary)
                            .child("MediaHub"),
                    )
                    .when(show_route, |el| {
                        el.child(div().flex_shrink_0().w(px(1.0)).h(px(12.0)).bg(theme.border))
                            .child(
                                div()
                                    .text_size(px(TEXT_XS))
                                    .text_color(theme.text_muted)
                                    .child(route_title),
                            )
                    }),
            )
            // Right cluster: Windows caption controls (46px wide, full height, crisp SVG icons)
            .child(
                div()
                    .flex()
                    .items_center()
                    .h_full()
                    .child(
                        div()
                            .id("win-minimize")
                            .w(px(46.0))
                            .h_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .text_color(theme.text_secondary)
                            .hover(move |s| s.bg(theme.card_hover_bg).text_color(theme.text_primary))
                            .active(move |s| s.bg(theme.border))
                            .child(svg_icon(Icon::Minimize, 12.0, theme.text_secondary))
                            .on_click(|_ev, window: &mut Window, _cx| {
                                window.minimize_window();
                            }),
                    )
                    .child(
                        div()
                            .id("win-maximize")
                            .w(px(46.0))
                            .h_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .text_color(theme.text_secondary)
                            .hover(move |s| s.bg(theme.card_hover_bg).text_color(theme.text_primary))
                            .active(move |s| s.bg(theme.border))
                            .child(svg_icon(
                                if is_maximized {
                                    Icon::Restore
                                } else {
                                    Icon::Maximize
                                },
                                12.0,
                                theme.text_secondary,
                            ))
                            .on_click(|_ev, window: &mut Window, _cx| {
                                toggle_maximize_window(window);
                            }),
                    )
                    .child(
                        div()
                            .id("win-close")
                            .w(px(46.0))
                            .h_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .text_color(theme.text_secondary)
                            .hover(|s| s.bg(gpui::rgb(0xC42B1C)).text_color(gpui::rgb(0xFFFFFF)))
                            .active(|s| s.bg(gpui::rgb(0xB32719)).text_color(gpui::rgb(0xFFFFFF)))
                            .child(svg_icon(Icon::Close, 12.0, theme.text_secondary))
                            .on_click(|_ev, _window: &mut Window, cx| {
                                cx.quit();
                            }),
                    ),
            )
    }
}

/// Work around `gpui_platform_windows` `Window::zoom()` unconditionally calling `SW_MAXIMIZE`
/// without checking `is_maximized()` to unmaximize back to windowed placement.
fn toggle_maximize_window(window: &mut Window) {
    if !window.is_maximized() {
        window.zoom_window();
        return;
    }

    #[cfg(target_os = "windows")]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};

        const SW_RESTORE: i32 = 9;
        unsafe extern "system" {
            fn ShowWindowAsync(hwnd: *mut core::ffi::c_void, n_cmd_show: i32) -> i32;
        }

        if let Ok(handle) = window.window_handle() {
            if let RawWindowHandle::Win32(win32) = handle.as_raw() {
                unsafe {
                    ShowWindowAsync(win32.hwnd.get() as *mut core::ffi::c_void, SW_RESTORE);
                }
                window.refresh();
                return;
            }
        }
    }

    window.zoom_window();
}
