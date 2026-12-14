use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use core_player::PlaybackState;
use core_types::{AppRoute, InspectorMode, format_speed};
use gpui::{
    Animation, AnimationExt, Bounds, Context, FontWeight, MouseButton, MouseDownEvent, ObjectFit,
    Pixels, canvas, div, img, prelude::*, pulsating_between, px, relative, rgb,
};

use crate::theme::{RADIUS_LG, RADIUS_SM, SP_MD, SP_SM, TEXT_SM, TEXT_XS, Theme};
use crate::ui::icons::{Icon, svg_icon};
use crate::ui::pip_window::open_pip_window;
use crate::ui::shell::AppShell;

impl AppShell {
    pub(crate) fn render_bottom_bar(&self, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let nav = self.nav.read(cx);
        let in_watch_route = matches!(nav.route, AppRoute::Watch(_));
        let bridge_status = nav.bridge_status.clone();

        let dl = self.downloads.read(cx);
        let agg_speed = format_speed(dl.aggregate_speed_bytes_per_sec());
        let active_count = dl.active_count();
        let queued_count = dl.queued_or_active_count();

        let p = self.player.read(cx);
        let show_mini = !in_watch_route && p.is_loaded();

        if let Some(video) = show_mini.then(|| p.active_video.clone()).flatten() {
            let expand_id = video.id.clone();
            let expand_id_btn = video.id.clone();
            let is_playing = matches!(p.playback_state, PlaybackState::Playing);
            let is_buffering = matches!(p.playback_state, PlaybackState::Buffering);
            let frame_opt = p.current_frame.clone();
            let is_audio = p.is_audio_only;
            let is_pip_open = p.is_pip_open;
            let current_secs = p.current_secs;
            let dur = p.duration_secs.unwrap_or(0.0);
            let progress = if dur > 0.0 && dur.is_finite() {
                (current_secs / dur).clamp(0.0, 1.0) as f32
            } else {
                0.0
            };

            let mini_clock = {
                let fmt = |s: f64| {
                    let t = s.max(0.0).floor() as u64;
                    let m = t / 60;
                    let sec = t % 60;
                    format!("{m:02}:{sec:02}")
                };
                if dur > 0.0 {
                    format!("{} / {}", fmt(current_secs), fmt(dur))
                } else {
                    fmt(current_secs)
                }
            };

            let seek_bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
            let seek_bounds_paint = seek_bounds.clone();

            return div()
                .w_full()
                .flex_shrink_0()
                .px(px(SP_MD))
                .pb(px(SP_SM))
                .pt(px(4.0))
                .bg(theme.surface_bg)
                .child(
                    div()
                        .w_full()
                        .rounded(px(RADIUS_LG))
                        .bg(theme.card_bg)
                        .border_1()
                        .border_color(theme.border)
                        .overflow_hidden()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .id("mini-seek-track")
                                .group("mini-seek-grp")
                                .relative()
                                .w_full()
                                .h(px(6.0))
                                .bg(theme.surface_bg)
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                        let b = seek_bounds.get();
                                        let w = (b.size.width / px(1.0)).max(1.0);
                                        let rel_x = ((ev.position.x / px(1.0))
                                            - (b.origin.x / px(1.0)))
                                        .clamp(0.0, w);
                                        let frac = (rel_x / w) as f64;
                                        if let Some(d) = this.player.read(cx).duration_secs {
                                            if d > 0.0 {
                                                this.player
                                                    .update(cx, |p, cx| p.seek(d * frac, cx));
                                            }
                                        }
                                    }),
                                )
                                .child(
                                    div()
                                        .h(px(3.0))
                                        .group_hover("mini-seek-grp", |s| s.h(px(6.0)))
                                        .w(relative(progress))
                                        .bg(theme.accent),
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
                        .child(
                            div()
                                .h(px(60.0))
                                .px(px(SP_MD))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(SP_MD))
                                .child(
                                    div()
                                        .id("mini-expand-left")
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .items_center()
                                        .gap(px(SP_SM))
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            let id = expand_id.clone();
                                            this.nav.update(cx, |nav, cx| {
                                                nav.navigate(AppRoute::Watch(id), cx);
                                            });
                                        }))
                                        .child(
                                            div()
                                                .relative()
                                                .w(px(68.0))
                                                .h(px(40.0))
                                                .flex_shrink_0()
                                                .rounded(px(RADIUS_SM))
                                                .bg(rgb(0x06080E))
                                                .border_1()
                                                .border_color(theme.border)
                                                .overflow_hidden()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .child(if is_audio {
                                                    svg_icon(Icon::Music, 16.0, theme.accent)
                                                        .into_any_element()
                                                } else if let Some(frame) = frame_opt {
                                                    img(frame)
                                                        .size_full()
                                                        .object_fit(ObjectFit::Cover)
                                                        .into_any_element()
                                                } else {
                                                    svg_icon(Icon::Play, 14.0, theme.text_muted)
                                                        .into_any_element()
                                                }),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .flex_1()
                                                .min_w_0()
                                                .gap(px(2.0))
                                                .child(
                                                    div()
                                                        .truncate()
                                                        .text_size(px(TEXT_SM))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(theme.text_primary)
                                                        .child(video.title),
                                                )
                                                .child(
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(6.0))
                                                        .text_size(px(11.0))
                                                        .text_color(theme.text_muted)
                                                        .child({
                                                            let dot = div()
                                                                .w(px(6.0))
                                                                .h(px(6.0))
                                                                .rounded_full()
                                                                .bg(if is_buffering {
                                                                    theme.status_warning
                                                                } else if is_playing {
                                                                    theme.accent
                                                                } else {
                                                                    theme.text_muted
                                                                });
                                                            if is_playing || is_buffering {
                                                                dot.with_animation(
                                                                    "mini-live-dot",
                                                                    Animation::new(
                                                                        Duration::from_millis(1200),
                                                                    )
                                                                    .repeat()
                                                                    .with_easing(
                                                                        pulsating_between(
                                                                            0.35, 1.0,
                                                                        ),
                                                                    ),
                                                                    |dot, d| dot.opacity(d),
                                                                )
                                                                .into_any_element()
                                                            } else {
                                                                dot.into_any_element()
                                                            }
                                                        })
                                                        .child(if is_buffering {
                                                            "Buffering…".to_string()
                                                        } else {
                                                            mini_clock
                                                        }),
                                                ),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .px(px(6.0))
                                        .py(px(4.0))
                                        .rounded_full()
                                        .bg(theme.surface_bg)
                                        .border_1()
                                        .border_color(theme.border)
                                        .flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .child(
                                            div()
                                                .id("mini-back-10")
                                                .px(px(8.0))
                                                .h(px(28.0))
                                                .rounded_full()
                                                .hover(move |s| s.bg(theme.card_hover_bg))
                                                .flex()
                                                .items_center()
                                                .text_size(px(11.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(theme.text_secondary)
                                                .cursor_pointer()
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.player
                                                        .update(cx, |p, cx| p.seek_relative(-10.0, cx));
                                                }))
                                                .child("-10"),
                                        )
                                        .child(
                                            div()
                                                .id("mini-play-pause")
                                                .w(px(34.0))
                                                .h(px(34.0))
                                                .rounded_full()
                                                .bg(theme.accent)
                                                .hover(move |s| s.bg(theme.accent_hover))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .pl(px(if is_playing { 0.0 } else { 2.0 }))
                                                .cursor_pointer()
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.player
                                                        .update(cx, |p, cx| p.toggle_play_pause(cx));
                                                }))
                                                .child(svg_icon(
                                                    if is_playing {
                                                        Icon::Pause
                                                    } else {
                                                        Icon::Play
                                                    },
                                                    13.0,
                                                    theme.accent_text,
                                                )),
                                        )
                                        .child(
                                            div()
                                                .id("mini-fwd-10")
                                                .px(px(8.0))
                                                .h(px(28.0))
                                                .rounded_full()
                                                .hover(move |s| s.bg(theme.card_hover_bg))
                                                .flex()
                                                .items_center()
                                                .text_size(px(11.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(theme.text_secondary)
                                                .cursor_pointer()
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.player
                                                        .update(cx, |p, cx| p.seek_relative(10.0, cx));
                                                }))
                                                .child("+10"),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(self.render_speed_pill(
                                            agg_speed,
                                            active_count,
                                            queued_count,
                                            theme,
                                            cx,
                                        ))
                                        .child(
                                            div()
                                                .id("mini-pip")
                                                .w(px(30.0))
                                                .h(px(30.0))
                                                .rounded_full()
                                                .bg(theme.surface_bg)
                                                .border_1()
                                                .border_color(if is_pip_open {
                                                    theme.accent
                                                } else {
                                                    theme.border
                                                })
                                                .hover(move |s| s.bg(theme.card_hover_bg))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor_pointer()
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    open_pip_window(this, cx);
                                                }))
                                                .child(
                                                    div()
                                                        .relative()
                                                        .w(px(13.0))
                                                        .h(px(10.0))
                                                        .rounded(px(2.0))
                                                        .border_1()
                                                        .border_color(if is_pip_open {
                                                            theme.accent
                                                        } else {
                                                            theme.text_secondary
                                                        })
                                                        .child(
                                                            div()
                                                                .absolute()
                                                                .right(px(1.5))
                                                                .bottom(px(1.5))
                                                                .w(px(5.0))
                                                                .h(px(3.5))
                                                                .rounded(px(1.0))
                                                                .bg(if is_pip_open {
                                                                    theme.accent
                                                                } else {
                                                                    theme.text_secondary
                                                                }),
                                                        ),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .id("mini-expand-btn")
                                                .px(px(10.0))
                                                .h(px(30.0))
                                                .rounded_full()
                                                .bg(theme.surface_bg)
                                                .border_1()
                                                .border_color(theme.border)
                                                .hover(move |s| s.bg(theme.card_hover_bg))
                                                .flex()
                                                .items_center()
                                                .text_size(px(11.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(theme.text_primary)
                                                .cursor_pointer()
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    let id = expand_id_btn.clone();
                                                    this.nav.update(cx, |nav, cx| {
                                                        nav.navigate(AppRoute::Watch(id), cx);
                                                    });
                                                }))
                                                .child("Expand"),
                                        )
                                        .child(
                                            div()
                                                .id("mini-close")
                                                .w(px(30.0))
                                                .h(px(30.0))
                                                .rounded_full()
                                                .bg(theme.surface_bg)
                                                .border_1()
                                                .border_color(theme.border)
                                                .hover(move |s| s.bg(theme.card_hover_bg))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor_pointer()
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.player.update(cx, |p, cx| p.stop(cx));
                                                    this.nav
                                                        .update(cx, |nav, cx| nav.close_mini_player(cx));
                                                }))
                                                .child(svg_icon(
                                                    Icon::Close,
                                                    11.0,
                                                    theme.text_secondary,
                                                )),
                                        ),
                                ),
                        ),
                )
                .into_any_element()
        } else {
            div()
                .flex()
                .items_center()
                .justify_between()
                .h(px(32.0))
                .px(px(SP_MD))
                .bg(theme.surface_bg)
                .border_t_1()
                .border_color(theme.border)
                .flex_shrink_0()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(SP_SM))
                        .child(self.render_speed_pill(agg_speed, active_count, queued_count, theme, cx))
                        .child(
                            div()
                                .id("btn-status-open-folder")
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .px(px(8.0))
                                .py(px(2.0))
                                .rounded(px(4.0))
                                .hover(|s| s.bg(theme.card_bg))
                                .cursor_pointer()
                                .text_size(px(TEXT_XS))
                                .text_color(theme.text_secondary)
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| this.open_downloads_folder(cx)),
                                )
                                .child(svg_icon(Icon::Folder, 12.0, theme.text_secondary))
                                .child("Folder"),
                        ),
                )
                .child({
                    let update_pill = match &self.app_update {
                        crate::updater::AppUpdateState::Available(info) => {
                            Some((format!("Update v{}", info.version), false))
                        }
                        crate::updater::AppUpdateState::ReadyToRestart(_) => {
                            Some(("Restart to Update".to_string(), true))
                        }
                        _ => {
                            let n = self.outdated_tool_count();
                            (n > 0).then(|| (format!("{n} engine update(s)"), false))
                        }
                    };

                    div()
                        .flex()
                        .items_center()
                        .gap(px(SP_SM))
                        .when_some(update_pill, |el, (label, is_restart)| {
                            el.child(
                                div()
                                    .id("btn-status-update-pill")
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .px(px(8.0))
                                    .py(px(2.0))
                                    .rounded(px(999.0))
                                    .bg(theme.accent)
                                    .hover(|s| s.bg(theme.accent_hover))
                                    .cursor_pointer()
                                    .text_size(px(TEXT_XS))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.accent_text)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if is_restart {
                                            this.restart_after_update(cx);
                                        } else {
                                            this.nav.update(cx, |nav, cx| {
                                                nav.navigate(AppRoute::Settings, cx);
                                            });
                                        }
                                    }))
                                    .child(label),
                            )
                        })
                        .child(
                            div()
                                .id("btn-status-tokio-pill")
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .px(px(8.0))
                                .py(px(2.0))
                                .rounded(px(4.0))
                                .hover(|s| s.bg(theme.card_bg))
                                .cursor_pointer()
                                .text_size(px(TEXT_XS))
                                .text_color(theme.text_secondary)
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| this.trigger_tokio_smoke_test(cx)),
                                )
                                .child(
                                    div()
                                        .w(px(7.0))
                                        .h(px(7.0))
                                        .rounded(px(999.0))
                                        .bg(theme.status_active),
                                )
                                .child(bridge_status),
                        )
                })
                .into_any_element()
        }
    }

    pub(crate) fn render_speed_pill(
        &self,
        agg_speed: String,
        active_count: usize,
        queued_count: usize,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let label = if active_count > 0 {
            format!("{agg_speed} · {active_count} active")
        } else if queued_count > 0 {
            format!("Idle · {queued_count} queued")
        } else {
            "Idle · 0 active".to_string()
        };

        div()
            .id("btn-status-queue-pill")
            .flex()
            .items_center()
            .gap(px(6.0))
            .px(px(8.0))
            .py(px(2.0))
            .rounded(px(4.0))
            .hover(|s| s.bg(theme.card_bg))
            .cursor_pointer()
            .text_size(px(TEXT_XS))
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(theme.text_primary)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    let is_queue =
                        matches!(this.nav.read(cx).inspector, InspectorMode::QuickQueue);
                    this.nav.update(cx, |nav, cx| {
                        if is_queue {
                            nav.close_inspector(cx);
                        } else {
                            nav.set_inspector(InspectorMode::QuickQueue, cx);
                        }
                    });
                }),
            )
            .child(svg_icon(
                Icon::Download,
                12.0,
                if active_count > 0 {
                    theme.accent
                } else {
                    theme.text_secondary
                },
            ))
            .child(label)
    }
}
