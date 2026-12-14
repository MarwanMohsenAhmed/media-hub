use std::time::Duration;

use core_types::AppRoute;
use gpui::{
    Animation, AnimationExt, AnyElement, Context, ElementId, FontWeight, MouseButton, div,
    prelude::*, pulsating_between, px, transparent_black,
};

use crate::theme::{RADIUS_SM, SP_MD, SP_SM, SP_XS, TEXT_SM, TEXT_XS, Theme};
use crate::ui::icons::{Icon, svg_icon};
use crate::ui::shell::AppShell;

const SIDEBAR_WIDTH_EXPANDED: f32 = 228.0;
const SIDEBAR_WIDTH_COLLAPSED: f32 = 64.0;
const NAV_ITEM_HEIGHT: f32 = 36.0;

const SIDEBAR_TRANSITION_MS: u64 = 200;
const LABEL_ENTER_MS: u64 = 180;
const PILL_ENTER_MS: u64 = 180;
const PULSE_CYCLE_MS: u64 = 1400;

/// Smooth deceleration curve kept strictly within `0.0..=1.0` for GPUI easing assertions.
fn ease_out_cubic(t: f32) -> f32 {
    let inv = 1.0 - t.clamp(0.0, 1.0);
    1.0 - inv * inv * inv
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BadgeTone {
    /// Subtle pill for passive library counts (Subscriptions, Watch Later).
    Muted,
    /// High-contrast pulsing accent pill for active/queued activity (Downloads).
    Accent,
}

struct NavBadge {
    text: String,
    tone: BadgeTone,
}

struct NavItemSpec {
    id: &'static str,
    icon: Icon,
    label: &'static str,
    route: AppRoute,
    badge: Option<NavBadge>,
}

impl NavItemSpec {
    fn new(id: &'static str, icon: Icon, label: &'static str, route: AppRoute) -> Self {
        Self {
            id,
            icon,
            label,
            route,
            badge: None,
        }
    }

    fn with_count(mut self, count: usize, tone: BadgeTone) -> Self {
        if count > 0 {
            let text = if count > 99 {
                "99+".to_string()
            } else {
                count.to_string()
            };
            self.badge = Some(NavBadge { text, tone });
        }
        self
    }
}

impl AppShell {
    // --- Zone 2: Collapsible Primary Navigation Sidebar (228px / 64px) ---

    pub(crate) fn render_sidebar(&self, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let nav = self.nav.read(cx);
        let collapsed = nav.sidebar_collapsed;
        let current_route = nav.route.clone();

        let dl_badge_count = self.downloads.read(cx).queued_or_active_count();
        let wl_count = self.library.read(cx).watch_later.len();
        let sub_count = self.library.read(cx).subscriptions.len();

        let (start_w, end_w) = if collapsed {
            (SIDEBAR_WIDTH_EXPANDED, SIDEBAR_WIDTH_COLLAPSED)
        } else {
            (SIDEBAR_WIDTH_COLLAPSED, SIDEBAR_WIDTH_EXPANDED)
        };

        let content_items = vec![
            NavItemSpec::new("nav-home", Icon::Home, "Home", AppRoute::Home),
            NavItemSpec::new(
                "nav-subs",
                Icon::Subscriptions,
                "Subscriptions",
                AppRoute::Subscriptions,
            )
            .with_count(sub_count, BadgeTone::Muted),
            NavItemSpec::new(
                "nav-wl",
                Icon::Clock,
                "Watch Later",
                AppRoute::WatchLater,
            )
            .with_count(wl_count, BadgeTone::Muted),
        ]
        .into_iter()
        .map(|item| self.render_nav_item(item, &current_route, collapsed, theme, cx))
        .collect();

        let browse_items = vec![NavItemSpec::new(
            "nav-browser",
            Icon::Globe,
            "Universal Browser",
            AppRoute::Browser,
        )]
        .into_iter()
        .map(|item| self.render_nav_item(item, &current_route, collapsed, theme, cx))
        .collect();

        let file_items = vec![
            NavItemSpec::new(
                "nav-downloads",
                Icon::Download,
                "Downloads",
                AppRoute::Downloads,
            )
            .with_count(dl_badge_count, BadgeTone::Accent),
            NavItemSpec::new(
                "nav-library",
                Icon::Folder,
                "Local Library",
                AppRoute::Library,
            ),
        ]
        .into_iter()
        .map(|item| self.render_nav_item(item, &current_route, collapsed, theme, cx))
        .collect();

        let settings_item = self.render_nav_item(
            NavItemSpec::new("nav-settings", Icon::Settings, "Settings", AppRoute::Settings),
            &current_route,
            collapsed,
            theme,
            cx,
        );

        let width_anim_id = if collapsed {
            "sidebar-width-collapse"
        } else {
            "sidebar-width-expand"
        };

        div()
            .flex()
            .flex_col()
            .justify_between()
            .flex_shrink_0()
            .overflow_hidden()
            .bg(theme.surface_bg)
            .border_r_1()
            .border_color(theme.border)
            .py(px(SP_MD))
            .px(px(SP_SM))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(if collapsed { SP_SM } else { SP_MD + 4.0 }))
                    .child(self.render_sidebar_section(
                        "CONTENT",
                        false,
                        collapsed,
                        theme,
                        content_items,
                    ))
                    .child(self.render_sidebar_section(
                        "ALL SITES",
                        true,
                        collapsed,
                        theme,
                        browse_items,
                    ))
                    .child(self.render_sidebar_section(
                        "FILES",
                        true,
                        collapsed,
                        theme,
                        file_items,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(SP_XS))
                    .pt(px(SP_SM))
                    .border_t_1()
                    .border_color(theme.border)
                    .child(settings_item)
                    .child(self.render_collapse_toggle(collapsed, theme, cx)),
            )
            .with_animation(
                width_anim_id,
                Animation::new(Duration::from_millis(SIDEBAR_TRANSITION_MS))
                    .with_easing(ease_out_cubic),
                move |el, delta| {
                    let w = start_w + (end_w - start_w) * delta;
                    el.w(px(w))
                },
            )
    }

    pub(crate) fn render_sidebar_section(
        &self,
        title: &'static str,
        show_collapsed_divider: bool,
        collapsed: bool,
        theme: Theme,
        items: Vec<AnyElement>,
    ) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap(px(SP_XS))
            .when(!collapsed, |el| {
                let header_id = ElementId::Name(format!("sidebar-sec-{title}").into());
                el.child(
                    div()
                        .px(px(SP_SM))
                        .pb(px(2.0))
                        .whitespace_nowrap()
                        .text_size(px(TEXT_XS))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_muted)
                        .child(title)
                        .with_animation(
                            header_id,
                            Animation::new(Duration::from_millis(LABEL_ENTER_MS))
                                .with_easing(ease_out_cubic),
                            |el, delta| el.opacity(delta).ml(px((1.0 - delta) * -4.0)),
                        ),
                )
            })
            .when(collapsed && show_collapsed_divider, |el| {
                let divider_id = ElementId::Name(format!("sidebar-div-{title}").into());
                el.child(
                    div()
                        .flex()
                        .justify_center()
                        .pb(px(4.0))
                        .child(div().w(px(24.0)).h(px(1.0)).bg(theme.border))
                        .with_animation(
                            divider_id,
                            Animation::new(Duration::from_millis(150)).with_easing(ease_out_cubic),
                            |el, delta| el.opacity(delta),
                        ),
                )
            })
            .children(items)
    }

    fn render_nav_item(
        &self,
        item: NavItemSpec,
        current_route: &AppRoute,
        collapsed: bool,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let item_id = item.id;
        let active = *current_route == item.route;
        let target = item.route;
        let collapsed_dot_tone = item.badge.as_ref().map(|b| b.tone);

        div()
            .id(item_id)
            .relative()
            .flex()
            .items_center()
            .when(collapsed, |el| el.justify_center())
            .when(!collapsed, |el| el.justify_between().px(px(SP_SM)))
            .h(px(NAV_ITEM_HEIGHT))
            .rounded(px(RADIUS_SM))
            .border_1()
            .border_color(if active {
                theme.border
            } else {
                transparent_black()
            })
            .bg(if active {
                theme.card_bg
            } else {
                transparent_black()
            })
            .hover(|s| {
                s.bg(if active {
                    theme.card_bg
                } else {
                    theme.card_hover_bg
                })
            })
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    let route = target.clone();
                    this.nav.update(cx, |nav, cx| nav.navigate(route, cx));
                }),
            )
            // Left active indicator pill (expands vertically from center on route switch)
            .when(active, |el| {
                let pill_id = ElementId::Name(format!("nav-pill-{item_id}").into());
                el.child(
                    div()
                        .absolute()
                        .left(px(0.0))
                        .w(px(3.0))
                        .rounded(px(999.0))
                        .bg(theme.accent)
                        .with_animation(
                            pill_id,
                            Animation::new(Duration::from_millis(PILL_ENTER_MS))
                                .with_easing(ease_out_cubic),
                            |el, delta| {
                                let inset = 8.0 + (1.0 - delta) * 7.0;
                                el.top(px(inset)).bottom(px(inset)).opacity(delta)
                            },
                        ),
                )
            })
            // Icon + label
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(SP_SM))
                    .min_w_0()
                    .child(
                        div()
                            .relative()
                            .flex()
                            .items_center()
                            .justify_center()
                            .flex_shrink_0()
                            .w(px(26.0))
                            .h(px(26.0))
                            .rounded(px(6.0))
                            .bg(if active {
                                theme.accent
                            } else {
                                theme.badge_bg
                            })
                            .child(svg_icon(
                                item.icon,
                                15.0,
                                if active {
                                    theme.accent_text
                                } else {
                                    theme.text_secondary
                                },
                            ))
                            // Collapsed status dot (pulses when live activity is running)
                            .when(collapsed, |el| {
                                el.when_some(collapsed_dot_tone, |el, tone| {
                                    let dot_id = ElementId::Name(format!("nav-dot-{item_id}").into());
                                    let dot_anim = match tone {
                                        BadgeTone::Accent => {
                                            Animation::new(Duration::from_millis(PULSE_CYCLE_MS))
                                                .repeat()
                                                .with_easing(pulsating_between(0.55, 1.0))
                                        }
                                        BadgeTone::Muted => {
                                            Animation::new(Duration::from_millis(160))
                                                .with_easing(ease_out_cubic)
                                        }
                                    };

                                    el.child(
                                        div()
                                            .absolute()
                                            .top(px(-2.0))
                                            .right(px(-2.0))
                                            .w(px(8.0))
                                            .h(px(8.0))
                                            .rounded(px(999.0))
                                            .border_1()
                                            .border_color(theme.surface_bg)
                                            .bg(match tone {
                                                BadgeTone::Accent => theme.accent,
                                                BadgeTone::Muted => theme.text_muted,
                                            })
                                            .with_animation(dot_id, dot_anim, |el, delta| {
                                                el.opacity(delta)
                                            }),
                                    )
                                })
                            }),
                    )
                    .when(!collapsed, |el| {
                        let label_id = ElementId::Name(format!("nav-label-{item_id}").into());
                        el.child(
                            div()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_size(px(TEXT_SM))
                                .font_weight(if active {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::MEDIUM
                                })
                                .text_color(if active {
                                    theme.text_primary
                                } else {
                                    theme.text_secondary
                                })
                                .child(item.label)
                                .with_animation(
                                    label_id,
                                    Animation::new(Duration::from_millis(LABEL_ENTER_MS))
                                        .with_easing(ease_out_cubic),
                                    |el, delta| el.opacity(delta).ml(px((1.0 - delta) * -6.0)),
                                ),
                        )
                    }),
            )
            // Expanded count badge
            .when(!collapsed, |el| {
                el.when_some(item.badge, |el, badge| {
                    let (bg, fg) = match badge.tone {
                        BadgeTone::Accent => (theme.accent, theme.accent_text),
                        BadgeTone::Muted => (
                            theme.badge_bg,
                            if active {
                                theme.text_primary
                            } else {
                                theme.text_secondary
                            },
                        ),
                    };

                    let badge_id = ElementId::Name(format!("nav-badge-{item_id}").into());
                    let badge_anim = match badge.tone {
                        BadgeTone::Accent => Animation::new(Duration::from_millis(PULSE_CYCLE_MS))
                            .repeat()
                            .with_easing(pulsating_between(0.72, 1.0)),
                        BadgeTone::Muted => {
                            Animation::new(Duration::from_millis(160)).with_easing(ease_out_cubic)
                        }
                    };

                    el.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .flex_shrink_0()
                            .min_w(px(20.0))
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded(px(999.0))
                            .bg(bg)
                            .text_size(px(TEXT_XS))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(fg)
                            .child(badge.text)
                            .with_animation(badge_id, badge_anim, |el, delta| el.opacity(delta)),
                    )
                })
            })
            .into_any_element()
    }

    fn render_collapse_toggle(
        &self,
        collapsed: bool,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .id("nav-sidebar-toggle")
            .flex()
            .items_center()
            .when(collapsed, |el| el.justify_center())
            .when(!collapsed, |el| el.justify_between().px(px(SP_SM)))
            .h(px(30.0))
            .rounded(px(RADIUS_SM))
            .text_size(px(TEXT_XS))
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme.text_muted)
            .hover(|s| s.bg(theme.card_hover_bg).text_color(theme.text_primary))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.nav.update(cx, |nav, cx| {
                        nav.sidebar_collapsed = !nav.sidebar_collapsed;
                        cx.notify();
                    });
                }),
            )
            .when(!collapsed, |el| {
                el.child(
                    div()
                        .whitespace_nowrap()
                        .child("Collapse")
                        .with_animation(
                            "sidebar-collapse-label",
                            Animation::new(Duration::from_millis(160)).with_easing(ease_out_cubic),
                            |el, delta| el.opacity(delta),
                        ),
                )
            })
            .child(svg_icon(
                if collapsed {
                    Icon::ChevronRight
                } else {
                    Icon::ChevronLeft
                },
                14.0,
                theme.text_muted,
            ))
    }
}
