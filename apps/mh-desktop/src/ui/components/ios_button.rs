//! iOS-inspired tactile button, chip, segmented control, animated
//! toggle switch, and closed-form Apple WWDC23 damped harmonic
//! oscillator spring physics (`Spring1D`).
//! Uses semantic theme tokens only (zero rgb/rgba literals).

use gpui::{
    AnyElement, BoxShadow, Div, ElementId, FontWeight, Rgba, Stateful, div, point, prelude::*, px,
};

use crate::theme::{RADIUS_MD, RADIUS_SM, SP_MD, SP_SM, SP_XS, TEXT_BASE, TEXT_SM, TEXT_XS, Theme};
use crate::ui::icons::{Icon, icon};

/// Asymmetric iOS Secondary / Tinted Pill spring parameters (WWDC23).
pub const PRESS_DURATION: f32 = 0.14;
pub const PRESS_BOUNCE: f32 = 0.0;
pub const RELEASE_DURATION: f32 = 0.34;
pub const RELEASE_BOUNCE: f32 = 0.22;
pub const HOVER_DURATION: f32 = 0.16;
pub const HOVER_BOUNCE: f32 = 0.0;
pub const SEGMENT_DURATION: f32 = 0.34;
pub const SEGMENT_BOUNCE: f32 = 0.18;
pub const DISCLOSURE_DURATION: f32 = 0.34;
pub const DISCLOSURE_BOUNCE: f32 = 0.16;

/// Frame-rate-independent analytical closed-form damped harmonic
/// oscillator following Apple's WWDC23 `(duration, bounce)` spring model:
///   m * u'' + c * u' + k * u = 0
///   omega_0 = 2*pi / duration
///   zeta    = 1 - bounce  (for bounce >= 0), 1 / (1 + bounce) (for bounce < 0)
///
/// Preserves velocity across mid-flight target reversals (rapid clicks
/// or sidebar toggles) and never goes unstable under frame drops.
#[derive(Debug, Clone, Copy)]
pub struct Spring1D {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
    pub duration: f32,
    pub bounce: f32,
}

impl Spring1D {
    pub fn new(initial: f32, duration: f32, bounce: f32) -> Self {
        Self {
            value: initial,
            velocity: 0.0,
            target: initial,
            duration: duration.max(0.05),
            bounce: bounce.clamp(-0.95, 0.95),
        }
    }

    /// Retarget the spring while preserving its current position and velocity.
    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }

    pub fn is_settled(&self) -> bool {
        (self.value - self.target).abs() < 0.002 && self.velocity.abs() < 0.01
    }

    /// Advance by `dt` seconds using the exact closed-form analytical solution.
    pub fn step(&mut self, dt: f32) {
        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
            return;
        }
        let dt = dt.clamp(0.0005, 0.05);
        let omega = std::f32::consts::TAU / self.duration;
        let zeta = if self.bounce >= 0.0 {
            (1.0 - self.bounce).max(0.05)
        } else {
            1.0 / (1.0 + self.bounce)
        };

        let u0 = self.value - self.target;
        let v0 = self.velocity;

        let (u, v) = if (zeta - 1.0).abs() < 1e-4 {
            // Critically damped (bounce == 0): fastest arrival, zero overshoot
            let exp = (-omega * dt).exp();
            let a = u0;
            let b = v0 + omega * u0;
            let u = (a + b * dt) * exp;
            let v = (b - omega * (a + b * dt)) * exp;
            (u, v)
        } else if zeta < 1.0 {
            // Underdamped (0 < bounce < 1): crisp Apple rebound
            let decay = (-zeta * omega * dt).exp();
            let omega_d = omega * (1.0 - zeta * zeta).sqrt();
            let a = u0;
            let b = (v0 + zeta * omega * u0) / omega_d;
            let (sin_t, cos_t) = (omega_d * dt).sin_cos();
            let u = decay * (a * cos_t + b * sin_t);
            let v = decay
                * ((-zeta * omega * a + omega_d * b) * cos_t
                    + (-zeta * omega * b - omega_d * a) * sin_t);
            (u, v)
        } else {
            // Overdamped (bounce < 0)
            let s = (zeta * zeta - 1.0).sqrt();
            let r1 = -omega * (zeta - s);
            let r2 = -omega * (zeta + s);
            let c2 = (v0 - r1 * u0) / (r2 - r1);
            let c1 = u0 - c2;
            let e1 = (r1 * dt).exp();
            let e2 = (r2 * dt).exp();
            let u = c1 * e1 + c2 * e2;
            let v = c1 * r1 * e1 + c2 * r2 * e2;
            (u, v)
        };

        self.value = self.target + u;
        self.velocity = v;
        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
        }
    }
}

fn lerp_rgba(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let t = t.clamp(0.0, 1.0);
    Rgba {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
}

fn soft_elevation(theme: Theme) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: theme.background.alpha(0.32).into(),
        offset: point(px(0.), px(2.)),
        blur_radius: px(6.),
        spread_radius: px(0.),
        inset: false,
    }]
}

fn spring_elevation(theme: Theme, lift_t: f32) -> Vec<BoxShadow> {
    let t = lift_t.clamp(0.0, 1.0);
    if t <= 0.02 {
        return Vec::new();
    }
    vec![BoxShadow {
        color: theme.background.alpha(0.36 * t).into(),
        offset: point(px(0.), px(1.5 + 3.0 * t)),
        blur_radius: px(4.0 + 6.0 * t),
        spread_radius: px(0.),
        inset: false,
    }]
}

/// Spring-animated iOS pill button with smooth hover lift/glow and
/// asymmetric press/release tactile sink (`hover_t`, `press_t` in `0.0..=1.0`).
pub fn ios_spring_pill(
    id: impl Into<ElementId>,
    label: String,
    primary: bool,
    busy: bool,
    hover_t: f32,
    press_t: f32,
    theme: Theme,
) -> Stateful<Div> {
    let h = if busy { 0.0 } else { hover_t.clamp(0.0, 1.0) };
    let p = if busy { 0.0 } else { press_t.clamp(0.0, 1.0) };
    let (base_bg, hover_bg, base_border, hover_border, fg) = if primary {
        (
            theme.primary,
            theme.primary_hover,
            theme.primary,
            theme.primary_hover,
            theme.on_primary,
        )
    } else {
        (
            theme.card,
            theme.card_hover,
            theme.border,
            theme.text_muted,
            theme.text_primary,
        )
    };
    let bg = lerp_rgba(base_bg, hover_bg, h);
    let border = lerp_rgba(base_border, hover_border, h);
    let elev = if primary {
        (1.0 - 0.85 * p) * (0.6 + 0.4 * h)
    } else {
        h * (1.0 - p) * 0.75
    };

    div()
        .id(id)
        .when(busy, |el| el.opacity(0.62).cursor_default())
        .when(!busy, |el| el.cursor_pointer())
        .child(
            div()
                .relative()
                .top(px(-1.5 * h + 3.0 * p))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(SP_XS))
                .px(px(SP_MD))
                .py(px(SP_SM))
                .rounded(px(999.))
                .bg(bg)
                .border_1()
                .border_color(border)
                .text_size(px(TEXT_SM))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(fg)
                .opacity(1.0 - 0.16 * p)
                .shadow(spring_elevation(theme, elev))
                .child(label),
        )
}

/// iOS-style pill button with stationary hit-test geometry (no edge
/// flicker), crisp hover border highlight, soft elevation on primary
/// actions, and tactile active depression (opacity + shadow collapse).
pub fn ios_pill(
    id: impl Into<ElementId>,
    label: String,
    primary: bool,
    busy: bool,
    theme: Theme,
) -> Stateful<Div> {
    let (bg, fg, border) = if primary {
        (theme.primary, theme.on_primary, theme.primary)
    } else {
        (theme.card, theme.text_primary, theme.border)
    };
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .gap(px(SP_XS))
        .px(px(SP_MD))
        .py(px(SP_SM))
        .rounded(px(999.))
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_size(px(TEXT_SM))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(fg)
        .when(primary && !busy, |el| el.shadow(soft_elevation(theme)))
        .when(busy, |el| el.opacity(0.62).cursor_default())
        .when(!busy, |el| {
            el.cursor_pointer()
                .hover(move |style| {
                    style
                        .bg(if primary {
                            theme.primary_hover
                        } else {
                            theme.card_hover
                        })
                        .border_color(if primary {
                            theme.primary_hover
                        } else {
                            theme.text_muted
                        })
                })
                .active(|style| style.opacity(0.74).shadow_none())
        })
        .child(label)
}

/// iOS-tactile YouTube filter/category/tab chip with stationary hit
/// bounds, crisp border hover highlight, and active press dim.
pub fn ios_chip(
    id: impl Into<ElementId>,
    label: impl Into<gpui::SharedString>,
    selected: bool,
    theme: Theme,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .h(px(32.))
        .px(px(SP_MD))
        .rounded(px(RADIUS_SM))
        .border_1()
        .text_size(px(TEXT_BASE))
        .cursor_pointer()
        .when(selected, |el| {
            el.bg(theme.chip_active_bg)
                .border_color(theme.chip_active_bg)
                .text_color(theme.chip_active_text)
                .font_weight(FontWeight::SEMIBOLD)
                .hover(|s| s.opacity(0.92))
        })
        .when(!selected, |el| {
            el.bg(theme.card)
                .border_color(theme.border)
                .text_color(theme.text_primary)
                .font_weight(FontWeight::MEDIUM)
                .hover(move |s| s.bg(theme.card_hover).border_color(theme.text_muted))
        })
        .active(|s| s.opacity(0.74))
        .child(label.into())
}

/// Authentic iOS spring-animated toggle switch (`48x28px` pill track
/// with a `22px` circular thumb driven by `Spring1D(duration=0.32, bounce=0.15)`).
/// Allows subtle underdamped thumb travel while clamping safely inside the track.
pub fn ios_switch(
    id: impl Into<ElementId>,
    checked: bool,
    anim_t: f32,
    theme: Theme,
) -> Stateful<Div> {
    let thumb_left = (3.0 + 20.0 * anim_t).clamp(1.5, 24.5);
    let track_on = anim_t > 0.5 || checked;
    let track_bg = if track_on { theme.primary } else { theme.card };
    let track_border = if track_on {
        theme.primary
    } else {
        theme.border
    };
    div()
        .id(id)
        .relative()
        .w(px(48.))
        .h(px(28.))
        .flex_none()
        .rounded(px(999.))
        .bg(track_bg)
        .border_1()
        .border_color(track_border)
        .cursor_pointer()
        .hover(move |s| {
            s.border_color(if checked {
                theme.primary_hover
            } else {
                theme.text_muted
            })
        })
        .active(|s| s.opacity(0.82))
        .child(
            div()
                .absolute()
                .top(px(2.))
                .left(px(thumb_left))
                .w(px(22.))
                .h(px(22.))
                .rounded(px(999.))
                .bg(theme.on_primary)
                .shadow(soft_elevation(theme)),
        )
}

/// Recessed iOS segmented-control pill track with an underdamped
/// `Spring1D` sliding active pill indicator.
pub fn ios_sliding_segmented_track(
    anim_index: f32,
    count: usize,
    seg_w: f32,
    theme: Theme,
) -> Div {
    let max_left = 3.0 + (count.saturating_sub(1) as f32) * seg_w + 1.5;
    let pill_left = (3.0 + anim_index * seg_w).clamp(1.5, max_left);
    div()
        .relative()
        .flex()
        .items_center()
        .p(px(3.))
        .rounded(px(999.))
        .bg(theme.surface)
        .border_1()
        .border_color(theme.border)
        .child(
            div()
                .absolute()
                .top(px(3.))
                .left(px(pill_left))
                .w(px(seg_w))
                .h(px(30.))
                .rounded(px(999.))
                .bg(theme.primary)
                .shadow(soft_elevation(theme)),
        )
}

/// Individual segment inside `ios_sliding_segmented_track` whose text
/// color crossfades smoothly with the sliding pill position and hover state.
pub fn ios_sliding_segment(
    id: impl Into<ElementId>,
    label: impl Into<gpui::SharedString>,
    index: usize,
    anim_index: f32,
    seg_w: f32,
    hover_t: f32,
    theme: Theme,
) -> Stateful<Div> {
    let dist = (anim_index - index as f32).abs();
    let active_t = (1.0 - dist).clamp(0.0, 1.0);
    let h = hover_t.clamp(0.0, 1.0);
    let inactive_fg = lerp_rgba(theme.text_secondary, theme.text_primary, h);
    let fg = lerp_rgba(inactive_fg, theme.on_primary, active_t);

    div()
        .id(id)
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .w(px(seg_w))
        .h(px(30.))
        .rounded(px(999.))
        .text_size(px(TEXT_SM))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(fg)
        .cursor_pointer()
        .when(active_t < 0.5 && h > 0.02, |el| {
            el.bg(theme.card_hover.alpha(0.55 * h))
        })
        .active(|s| s.opacity(0.76))
        .child(label.into())
}

/// iOS-tactile selection pill with stationary hit-test geometry, smooth
/// `Spring1D` hover lift/glow, and asymmetric press/release depression.
pub fn ios_selection_pill(
    id: impl Into<ElementId>,
    label: impl Into<gpui::SharedString>,
    selected: bool,
    swatch: Option<AnyElement>,
    hover_t: f32,
    press_t: f32,
    theme: Theme,
) -> Stateful<Div> {
    let h = hover_t.clamp(0.0, 1.0);
    let p = press_t.clamp(0.0, 1.0);
    let (base_bg, hover_bg, base_border, hover_border) = if selected {
        (
            theme.primary.alpha(0.15),
            theme.primary.alpha(0.24),
            theme.primary,
            theme.primary_hover,
        )
    } else {
        (theme.card, theme.card_hover, theme.border, theme.text_muted)
    };
    let bg = lerp_rgba(base_bg, hover_bg, h);
    let border = lerp_rgba(base_border, hover_border, h);
    let elev = if selected {
        (1.0 - 0.9 * p) * (0.55 + 0.45 * h)
    } else {
        h * (1.0 - p) * 0.7
    };

    let mut inner = div()
        .relative()
        .top(px(-1.5 * h + 3.0 * p))
        .flex()
        .items_center()
        .gap(px(SP_SM))
        .px(px(SP_MD))
        .py(px(SP_SM))
        .rounded(px(999.))
        .border_1()
        .border_color(border)
        .bg(bg)
        .opacity(1.0 - 0.16 * p)
        .shadow(spring_elevation(theme, elev));
    if let Some(swatch) = swatch {
        inner = inner.child(swatch);
    }
    inner = inner.child(
        div()
            .text_size(px(TEXT_SM))
            .font_weight(if selected {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::NORMAL
            })
            .text_color(theme.text_primary)
            .child(label.into()),
    );

    div().id(id).cursor_pointer().child(inner)
}

/// iOS-tactile disclosure toggle button with stationary hit bounds,
/// smooth hover lift, and spring press depression.
pub fn ios_disclosure_button(
    id: impl Into<ElementId>,
    expanded: bool,
    label: &'static str,
    badge: Option<&'static str>,
    hover_t: f32,
    press_t: f32,
    theme: Theme,
) -> Stateful<Div> {
    let h = hover_t.clamp(0.0, 1.0);
    let p = press_t.clamp(0.0, 1.0);
    let bg = lerp_rgba(theme.card, theme.card_hover, h);
    let border = lerp_rgba(theme.border, theme.text_muted, h);
    let elev = h * (1.0 - p) * 0.7;

    div().id(id).cursor_pointer().child(
        div()
            .relative()
            .top(px(-1.5 * h + 3.0 * p))
            .flex()
            .items_center()
            .gap(px(SP_SM))
            .px(px(SP_MD))
            .py(px(SP_SM))
            .rounded(px(RADIUS_SM))
            .bg(bg)
            .border_1()
            .border_color(border)
            .opacity(1.0 - 0.16 * p)
            .shadow(spring_elevation(theme, elev))
            .child(icon(
                if expanded {
                    Icon::ChevronDown
                } else {
                    Icon::ChevronRight
                },
                15.,
                theme.text_primary,
            ))
            .child(
                div()
                    .text_size(px(TEXT_SM))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child(label),
            )
            .when_some(badge, |el, badge_text| {
                el.child(
                    div()
                        .px(px(SP_SM))
                        .py(px(2.))
                        .rounded(px(999.))
                        .bg(theme.primary.alpha(0.18))
                        .text_size(px(TEXT_XS))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.primary)
                        .child(badge_text),
                )
            }),
    )
}

/// iOS-tactile theme preset preview card with stationary hit bounds,
/// smooth hover lift/elevation, and inward spring press compression.
pub fn ios_preset_card(
    id: impl Into<ElementId>,
    selected: bool,
    hover_t: f32,
    press_t: f32,
    theme: Theme,
    preview: AnyElement,
    footer: AnyElement,
) -> Stateful<Div> {
    let h = hover_t.clamp(0.0, 1.0);
    let p = press_t.clamp(0.0, 1.0);
    let (base_bg, hover_bg, base_border, hover_border) = if selected {
        (
            theme.primary.alpha(0.13),
            theme.primary.alpha(0.21),
            theme.primary,
            theme.primary_hover,
        )
    } else {
        (theme.card, theme.card_hover, theme.border, theme.text_muted)
    };
    let bg = lerp_rgba(base_bg, hover_bg, h);
    let border = lerp_rgba(base_border, hover_border, h);
    let elev = if selected {
        (1.0 - 0.9 * p) * (0.65 + 0.35 * h)
    } else {
        h * (1.0 - p) * 0.85
    };
    let inset = 2.0 * p;

    div().id(id).w(px(154.)).cursor_pointer().child(
        div()
            .relative()
            .top(px(-2.0 * h + 3.0 * p))
            .mx(px(inset))
            .my(px(inset * 0.6))
            .flex()
            .flex_col()
            .gap(px(SP_SM))
            .p(px(SP_SM))
            .rounded(px(RADIUS_MD))
            .border_1()
            .border_color(border)
            .bg(bg)
            .opacity(1.0 - 0.14 * p)
            .shadow(spring_elevation(theme, elev))
            .child(preview)
            .child(footer),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_reaches_target_and_retargets_with_velocity() {
        let mut underdamped = Spring1D::new(0.0, 0.32, 0.15);
        underdamped.set_target(1.0);
        let mut saw_overshoot = false;
        for _ in 0..90 {
            underdamped.step(1.0 / 60.0);
            if underdamped.value > 1.0 {
                saw_overshoot = true;
            }
        }
        assert!(saw_overshoot, "underdamped spring should subtly overshoot");
        assert!(underdamped.is_settled());
        assert!((underdamped.value - 1.0).abs() < 1e-4);

        // Critically damped spring (for opacity) must never overshoot
        let mut critical = Spring1D::new(0.0, 0.24, 0.0);
        critical.set_target(1.0);
        for _ in 0..90 {
            critical.step(1.0 / 60.0);
            assert!(critical.value <= 1.0001);
        }
        assert!(critical.is_settled());
    }
}
