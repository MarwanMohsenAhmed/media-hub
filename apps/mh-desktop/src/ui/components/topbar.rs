//! 56px YouTube-style masthead fused with a custom Windows 11
//! frameless titlebar: drag zones, hamburger toggle, MediaHub
//! brand mark, YouTube split-pill search bar, circular refresh,
//! working Minimize / Maximize-Restore / Close controls, and
//! YouTube's animated top loading progress slider.

use gpui::{
    BoxShadow, Context, Entity, FontWeight, WindowControlArea, div, linear_color_stop,
    linear_gradient, prelude::*, px, relative,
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
    loading_progress: f32,
    theme: Theme,
    cx: &mut Context<AppShell>,
) -> impl IntoElement {
    let strings = *Strings::global(cx);
    let is_loading = loading_progress > 0.0;
    let has_query = !omnibar.read(cx).value().trim().is_empty();
    let omnibar_for_clear = omnibar.clone();

    div()
        .relative()
        .flex()
        .flex_col()
        .w_full()
        .bg(theme.surface)
        .border_b_1()
        .border_color(theme.border)
        .child(
            div()
                .flex()
                .items_center()
                .w_full()
                .h(px(56.))
                .pl(px(SP_MD))
                // Left cluster: hamburger + YouTube-style brand mark
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(SP_MD))
                        .flex_none()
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
                                .active(|el| el.bg(theme.border).opacity(0.8))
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
                                .px(px(SP_SM))
                                .py(px(6.))
                                .rounded(px(RADIUS_SM))
                                .cursor_pointer()
                                .hover(|el| el.bg(theme.card))
                                .active(|el| el.opacity(0.78))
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
                                            BoxShadow::new(
                                                px(0.),
                                                px(2.),
                                                theme.primary.alpha(0.3).into(),
                                            )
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
                        .child(div().flex_1().child(omnibar))
                        .children(has_query.then(|| {
                            div()
                                .id("omnibar-clear")
                                .flex()
                                .items_center()
                                .justify_center()
                                .w(px(36.))
                                .h(px(40.))
                                .bg(theme.input)
                                .border_t_1()
                                .border_b_1()
                                .border_color(theme.border)
                                .cursor_pointer()
                                .hover(|el| el.bg(theme.card_hover))
                                .on_click(cx.listener(move |_shell, _event, _window, cx| {
                                    omnibar_for_clear.update(cx, |input, cx| input.clear(cx));
                                }))
                                .child(icon(Icon::Close, 16., theme.text_primary))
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
                                .rounded_r(px(999.))
                                .bg(theme.card)
                                .border_t_1()
                                .border_b_1()
                                .border_r_1()
                                .border_color(theme.border)
                                .cursor_pointer()
                                .hover(|el| el.bg(theme.card_hover).border_color(theme.text_muted))
                                .active(|el| el.bg(theme.border).opacity(0.8))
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
                // Right cluster: circular refresh + working Windows caption controls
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
                                .when(is_loading, |el| {
                                    el.bg(theme.primary.alpha(0.18))
                                        .border_1()
                                        .border_color(theme.primary.alpha(0.5))
                                })
                                .hover(|el| el.bg(theme.card_hover))
                                .active(|el| el.bg(theme.border).opacity(0.78))
                                .on_click(cx.listener(|shell, _event, _window, cx| {
                                    shell.refresh(cx);
                                }))
                                .child(icon(
                                    Icon::Refresh,
                                    18.,
                                    if is_loading {
                                        theme.primary
                                    } else {
                                        theme.text_primary
                                    },
                                )),
                        )
                        .child(div().w(px(1.)).h(px(20.)).mr(px(SP_SM)).bg(theme.border))
                        // Windows caption controls handled directly via GPUI on_click
                        // (without WindowControlArea::Min/Max/Close, which intercepts
                        // WM_NCHITTEST on Windows and blocks/swallows clicks).
                        .child(
                            div()
                                .id("win-minimize")
                                .flex()
                                .items_center()
                                .justify_center()
                                .w(px(46.))
                                .h_full()
                                .cursor_pointer()
                                .hover(|el| el.bg(theme.card_hover))
                                .active(|el| el.bg(theme.border).opacity(0.8))
                                .on_click(cx.listener(|_, _event, window, _| {
                                    window.minimize_window();
                                }))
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
                                .hover(|el| el.bg(theme.card_hover))
                                .active(|el| el.bg(theme.border).opacity(0.8))
                                .on_click(cx.listener(|_, _event, window, cx| {
                                    window.zoom_window();
                                    cx.notify();
                                }))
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
                                .hover(move |el| el.bg(theme.window_close_hover))
                                .active(|el| el.opacity(0.8))
                                .on_click(cx.listener(|_, _event, window, _| {
                                    window.remove_window();
                                }))
                                .child(icon(Icon::WindowClose, 14., theme.text_primary)),
                        ),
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
                    .bg(theme.primary.alpha(0.15))
                    .child(
                        div()
                            .h_full()
                            .w(relative(loading_progress.clamp(0.0, 1.0)))
                            .bg(brand_gradient(theme)),
                    ),
            )
        })
}
