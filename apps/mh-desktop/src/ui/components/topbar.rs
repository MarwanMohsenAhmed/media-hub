//! 56px top bar: sidebar toggle, brand home button, smart
//! omni-bar with Go, and Refresh.

use gpui::{Context, Entity, div, prelude::*, px};

use crate::state::Route;
use crate::theme::{RADIUS_SM, SP_LG, SP_MD, SP_SM, TEXT_BASE, TEXT_LG, Theme};
use crate::ui::shell::AppShell;
use crate::ui::text_input::TextInput;

pub fn render_topbar(
    omnibar: Entity<TextInput>,
    theme: Theme,
    cx: &mut Context<AppShell>,
) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(px(SP_MD))
        .h(px(56.))
        .px(px(SP_LG))
        .bg(theme.surface_bg)
        .border_b_1()
        .border_color(theme.border)
        .child(
            div()
                .id("toggle-sidebar")
                .px(px(SP_SM))
                .py(px(SP_SM))
                .rounded(px(RADIUS_SM))
                .cursor_pointer()
                .hover(|el| el.bg(theme.card_hover_bg))
                .on_click(cx.listener(|shell, _event, _window, cx| {
                    shell.toggle_sidebar(cx);
                }))
                .child("☰"),
        )
        .child(
            div()
                .id("brand-home")
                .text_size(px(TEXT_LG))
                .text_color(theme.text_primary)
                .cursor_pointer()
                .on_click(cx.listener(|shell, _event, _window, cx| {
                    shell.navigate(Route::Home, cx);
                }))
                .child("MediaHub v3"),
        )
        .child(div().flex_1().child(omnibar))
        .child(
            div()
                .id("omnibar-go")
                .px(px(SP_LG))
                .py(px(SP_SM))
                .rounded(px(RADIUS_SM))
                .bg(theme.accent)
                .text_color(theme.accent_text)
                .text_size(px(TEXT_BASE))
                .cursor_pointer()
                .hover(|el| el.bg(theme.accent_hover))
                .on_click(cx.listener(|shell, _event, _window, cx| {
                    shell.submit_omnibar(cx);
                }))
                .child("Go"),
        )
        .child(
            div()
                .id("refresh")
                .px(px(SP_MD))
                .py(px(SP_SM))
                .rounded(px(RADIUS_SM))
                .text_color(theme.text_secondary)
                .cursor_pointer()
                .hover(|el| el.bg(theme.card_hover_bg))
                .on_click(cx.listener(|shell, _event, _window, cx| {
                    shell.refresh(cx);
                }))
                .child("Refresh"),
        )
}
