//! 60px top bar: sidebar toggle, gradient brand mark, centered
//! pill omni-bar with Go, and Refresh. One icon style throughout.

use gpui::{
    BoxShadow, Context, Entity, FontWeight, div, linear_color_stop, linear_gradient, prelude::*, px,
};

use crate::state::Route;
use crate::strings::Strings;
use crate::theme::{RADIUS_MD, RADIUS_SM, SP_LG, SP_MD, SP_SM, TEXT_BASE, TEXT_LG, TEXT_SM, Theme};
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
    theme: Theme,
    cx: &mut Context<AppShell>,
) -> impl IntoElement {
    let strings = *Strings::global(cx);
    div()
        .flex()
        .items_center()
        .gap(px(SP_LG))
        .h(px(60.))
        .px(px(SP_LG))
        .bg(theme.surface)
        .border_b_1()
        .border_color(theme.border)
        .child(
            div()
                .id("toggle-sidebar")
                .p(px(SP_SM))
                .rounded(px(RADIUS_SM))
                .cursor_pointer()
                .hover(|el| el.bg(theme.card_hover))
                .on_click(cx.listener(|shell, _event, _window, cx| {
                    shell.toggle_sidebar(cx);
                }))
                .child(icon(Icon::Menu, 20., theme.text_secondary)),
        )
        .child(
            div()
                .id("brand-home")
                .flex()
                .items_center()
                .gap(px(SP_MD))
                .cursor_pointer()
                .on_click(cx.listener(|shell, _event, _window, cx| {
                    shell.navigate(Route::Home, cx);
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .w(px(34.))
                        .h(px(34.))
                        .rounded(px(RADIUS_MD))
                        .bg(brand_gradient(theme))
                        .shadow(vec![
                            BoxShadow::new(px(0.), px(4.), theme.primary.alpha(0.35).into())
                                .blur_radius(px(12.)),
                        ])
                        .child(icon(Icon::Play, 18., theme.on_primary)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_size(px(TEXT_LG))
                                .font_weight(FontWeight::BOLD)
                                .text_color(theme.text_primary)
                                .child(strings.app_name),
                        )
                        .child(
                            div()
                                .text_size(px(TEXT_SM))
                                .text_color(theme.text_muted)
                                .child(strings.app_tagline),
                        ),
                ),
        )
        .child(
            div().flex_1().flex().justify_center().child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(SP_SM))
                    .w(px(640.))
                    .max_w_full()
                    .child(icon(Icon::Search, 18., theme.text_muted))
                    .child(div().flex_1().child(omnibar))
                    .child(
                        div()
                            .id("omnibar-go")
                            .px(px(SP_LG))
                            .py(px(SP_MD))
                            .rounded(px(999.))
                            .bg(brand_gradient(theme))
                            .text_color(theme.on_primary)
                            .text_size(px(TEXT_BASE))
                            .font_weight(FontWeight::SEMIBOLD)
                            .cursor_pointer()
                            .hover(|el| el.opacity(0.9))
                            .active(|el| el.opacity(0.8))
                            .on_click(cx.listener(|shell, _event, _window, cx| {
                                shell.submit_omnibar(cx);
                            }))
                            .child(strings.omnibar_go),
                    ),
            ),
        )
        .child(
            div()
                .id("refresh")
                .flex()
                .items_center()
                .gap(px(SP_SM))
                .px(px(SP_MD))
                .py(px(SP_SM))
                .rounded(px(999.))
                .text_color(theme.text_secondary)
                .text_size(px(TEXT_BASE))
                .cursor_pointer()
                .hover(|el| el.bg(theme.card_hover))
                .on_click(cx.listener(|shell, _event, _window, cx| {
                    shell.refresh(cx);
                }))
                .child(icon(Icon::Refresh, 18., theme.text_secondary))
                .child(strings.refresh),
        )
}
