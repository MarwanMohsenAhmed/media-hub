use std::time::Duration;

use core_types::AppRoute;
use gpui::{
    Animation, AnimationExt, Context, Focusable, MouseButton, Window, div, ease_in_out,
    prelude::*, pulsating_between, px,
};

use crate::theme::{SP_MD, TEXT_XS, Theme, ThemeMode};
use crate::ui::icons::{Icon, svg_icon};
use crate::ui::shell::AppShell;

impl AppShell {
    pub(crate) fn render_omni_bar(
        &self,
        theme: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let nav = self.nav.read(cx);
        let is_browser = matches!(nav.route, AppRoute::Browser);
        let is_dark = matches!(nav.theme_mode, ThemeMode::Dark);
        let sidebar_open = !nav.sidebar_collapsed;
        let theme_label = if is_dark { "Light" } else { "Dark" };

        // Responsive tiers based on live window width
        let viewport_w = window.viewport_size().width;
        let is_compact = viewport_w < px(560.0);
        let is_wide = viewport_w >= px(880.0);

        // Drives the search capsule + submit pill highlight animation
        let has_query = !self.omni_input.read(cx).value().trim().is_empty();
        let is_focused = self.omni_input.read(cx).focus_handle(cx).is_focused(window);

        let bar_h = if is_compact { px(44.0) } else { px(48.0) };
        let bar_px = if is_compact {
            px(8.0)
        } else if is_wide {
            px(SP_MD)
        } else {
            px(12.0)
        };
        let bar_gap = if is_compact {
            px(6.0)
        } else if is_wide {
            px(SP_MD)
        } else {
            px(10.0)
        };

        div()
            .flex()
            .items_center()
            .justify_between()
            .h(bar_h)
            .w_full()
            .px(bar_px)
            .gap(bar_gap)
            .bg(theme.surface_bg)
            .border_b_1()
            .border_color(theme.border)
            .flex_shrink_0()
            .overflow_hidden()
            // LEFT: Animated geometric sidebar toggle
            .child(
                div()
                    .id("btn-sidebar-toggle")
                    .flex_shrink_0()
                    .w(px(32.0))
                    .h(px(32.0))
                    .rounded(px(8.0))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(3.5))
                    .cursor_pointer()
                    .hover(move |s| s.bg(theme.card_hover_bg))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.nav.update(cx, |nav, cx| nav.toggle_sidebar(cx));
                        }),
                    )
                    .child(Self::animated_bar("sb-bar-1", sidebar_open, 14.0, 14.0, theme))
                    .child(Self::animated_bar("sb-bar-2", sidebar_open, 14.0, 10.0, theme))
                    .child(Self::animated_bar("sb-bar-3", sidebar_open, 10.0, 14.0, theme)),
            )
            // CENTER: Responsive unified search / URL capsule
            .child(self.render_search_capsule(
                theme,
                has_query,
                is_focused,
                is_wide,
                is_compact,
                cx,
            ))
            // RIGHT: Responsive utility controls
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_shrink_0()
                    .gap(px(4.0))
                    .child(self.render_browser_toggle(theme, is_browser, is_compact, cx))
                    .child(self.render_theme_switch(theme, is_dark, is_wide, theme_label, cx)),
            )
    }

    fn render_search_capsule(
        &self,
        theme: Theme,
        has_query: bool,
        _is_focused: bool,
        is_wide: bool,
        is_compact: bool,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let border_active: gpui::Hsla = theme.accent.into();
        let card_idle: gpui::Hsla = theme.card_hover_bg.into();

        let submit_btn = div()
            .id("btn-omni-go")
            .flex_shrink_0()
            .w(px(28.0))
            .h(px(26.0))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(6.0))
            .cursor_pointer()
            .text_color(if has_query {
                theme.accent_text
            } else {
                theme.text_muted
            })
            .hover(move |s| {
                s.bg(if has_query {
                    theme.accent_hover
                } else {
                    theme.border
                })
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    let val = this.omni_input.read(cx).value().to_string();
                    this.route_raw_input(&val, cx);
                }),
            )
            .child(svg_icon(
                Icon::ArrowRight,
                14.0,
                if has_query {
                    theme.accent_text
                } else {
                    theme.text_muted
                },
            ));

        // Animate submit pill only when activating (avoids red flash on cold startup)
        let submit_el = if has_query {
            submit_btn
                .with_animation(
                    ("omni-go-active", 1usize),
                    Animation::new(Duration::from_millis(180)).with_easing(ease_in_out),
                    move |el, delta| el.bg(Self::lerp_color(card_idle, border_active, delta)),
                )
                .into_any_element()
        } else {
            submit_btn.bg(theme.card_hover_bg).into_any_element()
        };

        // Dedicated compact container holding ONLY Paste + Go right beside the search input
        let actions_container = div()
            .flex_shrink_0()
            .h(px(34.0))
            .px(px(4.0))
            .flex()
            .items_center()
            .gap(px(4.0))
            .rounded(px(8.0))
            .bg(theme.card_bg)
            .border_1()
            .border_color(theme.border)
            .child(
                div()
                    .id("btn-quick-paste")
                    .flex_shrink_0()
                    .h(px(26.0))
                    .px(if is_wide { px(8.0) } else { px(6.0) })
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(5.0))
                    .rounded(px(6.0))
                    .cursor_pointer()
                    .text_size(px(TEXT_XS))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(theme.text_secondary)
                    .hover(move |s| s.bg(theme.card_hover_bg).text_color(theme.text_primary))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            this.trigger_quick_paste(window, cx);
                        }),
                    )
                    .child(svg_icon(Icon::Clipboard, 13.0, theme.text_secondary))
                    .when(is_wide, |el| el.child("Paste")),
            )
            .child(div().flex_shrink_0().w(px(1.0)).h(px(16.0)).bg(theme.border))
            .child(submit_el);

        div()
            .flex()
            .items_center()
            .flex_1()
            .min_w_0() // Critical: lets the search bar shrink cleanly without overflowing
            .max_w(if is_wide { px(640.0) } else { px(560.0) })
            .gap(if is_compact { px(4.0) } else { px(6.0) })
            .child(self.omni_input.clone())
            .child(actions_container)
            .into_any_element()
    }

    fn render_browser_toggle(
        &self,
        theme: Theme,
        is_browser: bool,
        is_compact: bool,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let dot_el = if is_browser {
            // Gentle breathing dot while Browser view is live (opacity-only: zero layout cost)
            div()
                .w(px(6.0))
                .h(px(6.0))
                .rounded_full()
                .bg(theme.accent)
                .with_animation(
                    "browser-live-dot",
                    Animation::new(Duration::from_millis(1800))
                        .repeat()
                        .with_easing(pulsating_between(0.35, 1.0)),
                    |el, delta| el.opacity(delta),
                )
                .into_any_element()
        } else {
            div()
                .w(px(6.0))
                .h(px(6.0))
                .rounded_full()
                .bg(theme.text_muted)
                .into_any_element()
        };

        let btn = div()
            .id("btn-quick-browser")
            .h(px(30.0))
            .px(if is_compact { px(8.0) } else { px(10.0) })
            .flex()
            .items_center()
            .justify_center()
            .gap(px(6.0))
            .rounded(px(8.0))
            .border_1()
            .hover(move |s| s.bg(theme.card_hover_bg).text_color(theme.text_primary))
            .cursor_pointer()
            .text_size(px(TEXT_XS))
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(if is_browser {
                theme.text_primary
            } else {
                theme.text_secondary
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    let next = if matches!(this.nav.read(cx).route, AppRoute::Browser) {
                        AppRoute::Home
                    } else {
                        AppRoute::Browser
                    };
                    this.nav.update(cx, |nav, cx| nav.navigate(next, cx));
                }),
            )
            .child(dot_el)
            .child(svg_icon(
                Icon::Globe,
                13.0,
                if is_browser {
                    theme.text_primary
                } else {
                    theme.text_secondary
                },
            ))
            .when(!is_compact, |el| el.child("Browser"));

        if is_browser {
            let transparent: gpui::Hsla = gpui::transparent_black();
            let active_bg: gpui::Hsla = theme.card_bg.into();
            let active_border: gpui::Hsla = theme.border.into();

            btn.with_animation(
                ("browser-pill-on", 1usize),
                Animation::new(Duration::from_millis(180)).with_easing(ease_in_out),
                move |el, delta| {
                    el.bg(Self::lerp_color(transparent, active_bg, delta))
                        .border_color(Self::lerp_color(transparent, active_border, delta))
                },
            )
            .into_any_element()
        } else {
            btn.bg(gpui::transparent_black())
                .border_color(gpui::transparent_black())
                .into_any_element()
        }
    }

    fn render_theme_switch(
        &self,
        theme: Theme,
        is_dark: bool,
        is_wide: bool,
        theme_label: &'static str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let knob_from = if is_dark { 0.0 } else { 10.0 };
        let knob_to = if is_dark { 10.0 } else { 0.0 };

        div()
            .id("btn-theme-toggle")
            .h(px(30.0))
            .px(if is_wide { px(10.0) } else { px(6.0) })
            .flex()
            .items_center()
            .gap(px(7.0))
            .rounded(px(8.0))
            .hover(move |s| s.bg(theme.card_hover_bg).text_color(theme.text_primary))
            .cursor_pointer()
            .text_size(px(TEXT_XS))
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(theme.text_secondary)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.toggle_theme(cx);
                }),
            )
            // Mini animated sliding pill switch
            .child(
                div()
                    .w(px(24.0))
                    .h(px(14.0))
                    .p(px(2.0))
                    .rounded_full()
                    .bg(theme.canvas_bg)
                    .border_1()
                    .border_color(theme.border)
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .w(px(8.0))
                            .h(px(8.0))
                            .rounded_full()
                            .bg(if is_dark {
                                theme.text_secondary
                            } else {
                                theme.accent
                            })
                            .with_animation(
                                ("theme-knob-slide", is_dark as usize),
                                Animation::new(Duration::from_millis(180)).with_easing(ease_in_out),
                                move |el, delta| {
                                    let x = knob_from + (knob_to - knob_from) * delta;
                                    el.ml(px(x))
                                },
                            ),
                    ),
            )
            .when(is_wide, |el| {
            el.child(svg_icon(
                if is_dark { Icon::Sun } else { Icon::Moon },
                12.0,
                theme.text_secondary,
            ))
            .child(theme_label)
        })
    }

    fn animated_bar(
        id: &'static str,
        sidebar_open: bool,
        open_w: f32,
        closed_w: f32,
        theme: Theme,
    ) -> impl IntoElement {
        let from_w = if sidebar_open { closed_w } else { open_w };
        let to_w = if sidebar_open { open_w } else { closed_w };

        div()
            .h(px(1.5))
            .rounded_full()
            .bg(theme.text_secondary)
            .with_animation(
                (id, sidebar_open as usize),
                Animation::new(Duration::from_millis(160)).with_easing(ease_in_out),
                move |el, delta| el.w(px(from_w + (to_w - from_w) * delta)),
            )
    }

    fn lerp_color(from: gpui::Hsla, to: gpui::Hsla, t: f32) -> gpui::Rgba {
        let a = from.to_rgb();
        let b = to.to_rgb();
        let t = t.clamp(0.0, 1.0);
        gpui::Rgba {
            r: a.r + (b.r - a.r) * t,
            g: a.g + (b.g - a.g) * t,
            b: a.b + (b.b - a.b) * t,
            a: a.a + (b.a - a.a) * t,
        }
    }
}
