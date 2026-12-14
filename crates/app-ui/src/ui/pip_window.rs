//! Floating Picture-in-Picture (PiP) secondary GPUI window — Full-Bleed Hover Glass HUD.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use core_player::PlaybackState;
use core_types::AppRoute;
use gpui::{
    Animation, AnimationExt, App, Bounds, Context, Entity, FontWeight, MouseButton, MouseDownEvent,
    ObjectFit, Pixels, Window, WindowBounds, WindowOptions, canvas, div, img, prelude::*,
    pulsating_between, px, relative, rgb, rgba, size,
};

use crate::player_store::PlayerStoreEntity;
use crate::state::NavStoreEntity;
use crate::theme::{TEXT_XS, Theme};
use crate::ui::icons::{Icon, svg_icon};
use crate::ui::shell::AppShell;

pub struct PipWindowView {
    player: PlayerStoreEntity,
    nav: NavStoreEntity,
}

impl PipWindowView {
    pub fn new(
        player: PlayerStoreEntity,
        nav: NavStoreEntity,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&player, |_, _, cx| cx.notify()).detach();
        Self { player, nav }
    }
}

fn glyph_return_watch(color: impl Into<gpui::Hsla>) -> impl IntoElement {
    let col: gpui::Hsla = color.into();
    div()
        .relative()
        .w(px(13.0))
        .h(px(10.0))
        .rounded(px(2.0))
        .border_1()
        .border_color(col)
        .child(
            div()
                .absolute()
                .left(px(1.5))
                .top(px(1.5))
                .w(px(5.0))
                .h(px(3.5))
                .rounded(px(1.0))
                .bg(col),
        )
}

impl Render for PipWindowView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *Theme::global(cx);
        let p = self.player.read(cx);
        let is_playing = matches!(p.playback_state, PlaybackState::Playing);
        let is_buffering = matches!(p.playback_state, PlaybackState::Buffering);
        let title = p
            .active_video
            .as_ref()
            .map(|v| v.title.clone())
            .unwrap_or_else(|| "Picture-in-Picture".to_string());
        let video_id = p
            .active_video
            .as_ref()
            .map(|v| v.id.clone())
            .unwrap_or_default();
        let frame_opt = p.current_frame.clone();
        let is_audio = p.is_audio_only;
        let dur = p.duration_secs.unwrap_or(0.0);
        let progress = if dur > 0.0 && dur.is_finite() {
            (p.current_secs / dur).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };

        let hud_pinned = !is_playing || is_audio;
        let seek_bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
        let seek_bounds_paint = seek_bounds.clone();

        div()
            .id("pip-root")
            .group("pip-stage")
            .relative()
            .size_full()
            .bg(rgb(0x04060A))
            .overflow_hidden()
            .child(if is_audio {
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .w(px(48.0))
                            .h(px(48.0))
                            .rounded_full()
                            .bg(rgba(0xFFFFFF12))
                            .border_1()
                            .border_color(theme.accent)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(svg_icon(Icon::Music, 22.0, theme.accent)),
                    )
                    .child(
                        div()
                            .max_w(px(320.0))
                            .truncate()
                            .text_size(px(TEXT_XS))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgba(0xFFFFFFDD))
                            .child(title.clone()),
                    )
                    .into_any_element()
            } else if let Some(frame) = frame_opt {
                img(frame)
                    .size_full()
                    .object_fit(ObjectFit::Contain)
                    .into_any_element()
            } else {
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(8.0))
                    .text_size(px(TEXT_XS))
                    .text_color(rgba(0xFFFFFFBB))
                    .child(
                        div()
                            .w(px(7.0))
                            .h(px(7.0))
                            .rounded_full()
                            .bg(theme.accent)
                            .with_animation(
                                "pip-buf-dot",
                                Animation::new(Duration::from_millis(900))
                                    .repeat()
                                    .with_easing(pulsating_between(0.25, 1.0)),
                                |el, delta| el.opacity(delta),
                            ),
                    )
                    .child("Buffering stream…")
                    .into_any_element()
            })
            .child(
                div()
                    .id("pip-canvas")
                    .absolute()
                    .inset_0()
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.player.update(cx, |p, cx| p.toggle_play_pause(cx));
                    })),
            )
            .child(
                div()
                    .id("pip-top-hud")
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .absolute()
                    .top(px(10.0))
                    .left(px(10.0))
                    .right(px(10.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .opacity(if hud_pinned { 1.0 } else { 0.0 })
                    .group_hover("pip-stage", |s| s.opacity(1.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .px(px(10.0))
                            .py(px(4.0))
                            .rounded_full()
                            .bg(rgba(0x090C12CC))
                            .border_1()
                            .border_color(rgba(0xFFFFFF18))
                            .truncate()
                            .text_size(px(11.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgba(0xFFFFFFEE))
                            .child(title),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .id("pip-return-watch")
                                    .w(px(28.0))
                                    .h(px(28.0))
                                    .rounded_full()
                                    .bg(rgba(0x090C12CC))
                                    .border_1()
                                    .border_color(rgba(0xFFFFFF1C))
                                    .hover(|s| s.bg(rgba(0xFFFFFF26)))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if !video_id.is_empty() {
                                            let vid = video_id.clone();
                                            this.nav.update(cx, |nav, cx| {
                                                nav.navigate(AppRoute::Watch(vid), cx);
                                            });
                                        }
                                        this.player.update(cx, |p, cx| p.set_pip_open(false, cx));
                                        window.remove_window();
                                    }))
                                    .child(glyph_return_watch(rgb(0xFFFFFF))),
                            )
                            .child(
                                div()
                                    .id("pip-close")
                                    .w(px(28.0))
                                    .h(px(28.0))
                                    .rounded_full()
                                    .bg(rgba(0x090C12CC))
                                    .border_1()
                                    .border_color(rgba(0xFFFFFF1C))
                                    .hover(|s| s.bg(rgba(0xE11D48CC)))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.player.update(cx, |p, cx| p.set_pip_open(false, cx));
                                        window.remove_window();
                                    }))
                                    .child(svg_icon(Icon::Close, 11.0, rgb(0xFFFFFF))),
                            ),
                    ),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom(px(16.0))
                    .flex()
                    .justify_center()
                    .opacity(if hud_pinned { 1.0 } else { 0.0 })
                    .group_hover("pip-stage", |s| s.opacity(1.0))
                    .child(
                        div()
                            .id("pip-bottom-hud")
                            .occlude()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(|_, _, cx| cx.stop_propagation())
                            .px(px(10.0))
                            .py(px(5.0))
                            .rounded_full()
                            .bg(rgba(0x090C12D4))
                            .border_1()
                            .border_color(rgba(0xFFFFFF1E))
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .id("pip-back-10")
                                    .px(px(7.0))
                                    .py(px(3.0))
                                    .rounded_full()
                                    .hover(|s| s.bg(rgba(0xFFFFFF1E)))
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgba(0xFFFFFFCC))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.player.update(cx, |p, cx| p.seek_relative(-10.0, cx));
                                    }))
                                    .child("-10"),
                            )
                            .child(
                                div()
                                    .id("pip-play-pause")
                                    .w(px(32.0))
                                    .h(px(32.0))
                                    .rounded_full()
                                    .bg(theme.accent)
                                    .hover(move |s| s.bg(theme.accent_hover))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .pl(px(if is_playing { 0.0 } else { 2.0 }))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.player.update(cx, |p, cx| p.toggle_play_pause(cx));
                                    }))
                                    .child(svg_icon(
                                        if is_playing { Icon::Pause } else { Icon::Play },
                                        13.0,
                                        theme.accent_text,
                                    )),
                            )
                            .child(
                                div()
                                    .id("pip-fwd-10")
                                    .px(px(7.0))
                                    .py(px(3.0))
                                    .rounded_full()
                                    .hover(|s| s.bg(rgba(0xFFFFFF1E)))
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgba(0xFFFFFFCC))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.player.update(cx, |p, cx| p.seek_relative(10.0, cx));
                                    }))
                                    .child("+10"),
                            )
                            .when(is_buffering, |el| {
                                el.child(
                                    div()
                                        .w(px(6.0))
                                        .h(px(6.0))
                                        .rounded_full()
                                        .bg(theme.status_warning),
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .id("pip-seek-edge")
                    .occlude()
                    .group("pip-seek-grp")
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(px(10.0))
                    .flex()
                    .items_end()
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            let b = seek_bounds.get();
                            let w = (b.size.width / px(1.0)).max(1.0);
                            let rel_x =
                                ((ev.position.x / px(1.0)) - (b.origin.x / px(1.0))).clamp(0.0, w);
                            let frac = (rel_x / w) as f64;
                            if let Some(d) = this.player.read(cx).duration_secs {
                                if d > 0.0 {
                                    this.player.update(cx, |p, cx| p.seek(d * frac, cx));
                                }
                            }
                        }),
                    )
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .w_full()
                            .h(px(3.0))
                            .group_hover("pip-seek-grp", |s| s.h(px(6.0)))
                            .bg(rgba(0xFFFFFF24))
                            .child(div().h_full().w(relative(progress)).bg(theme.accent)),
                    )
                    .child(
                        canvas(
                            move |_b, _w, _cx| {},
                            move |bounds, _, _, _| {
                                seek_bounds_paint.set(bounds);
                            },
                        )
                        .absolute()
                        .inset_0(),
                    ),
            )
    }
}

/// Opens a compact `440x250` floating Picture-in-Picture GPUI window bound to `PlayerStore`.
pub fn open_pip_window(shell: &mut AppShell, cx: &mut Context<AppShell>) {
    if shell.player.read(cx).is_pip_open {
        return;
    }
    let player_entity = shell.player.clone();
    let nav_entity = shell.nav.clone();
    shell.player.update(cx, |p, cx| p.set_pip_open(true, cx));

    let bounds = Bounds::centered(None, size(px(440.0), px(250.0)), cx);
    let player_on_release = player_entity.clone();
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            is_minimizable: true,
            is_resizable: true,
            is_movable: true,
            ..Default::default()
        },
        move |_window, cx| {
            let pip: Entity<PipWindowView> =
                cx.new(|cx| PipWindowView::new(player_entity.clone(), nav_entity.clone(), cx));
            cx.observe_release(&pip, move |_, cx: &mut App| {
                player_on_release.update(cx, |p, cx| p.set_pip_open(false, cx));
            })
            .detach();
            pip
        },
    )
    .detach_and_log_err(cx);
}
