//! Full Watch View — YouTube 2050 Floating Glass Cinema HUD.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use core_player::PlaybackState;
use core_types::{MediaPlatform, VideoItem};
use gpui::{
    Animation, AnimationExt, AnyElement, Bounds, ClickEvent, Context, ElementId, FontWeight,
    MouseButton, MouseDownEvent, ObjectFit, Pixels, SharedString, Window, canvas, div, img,
    prelude::*, pulsating_between, px, relative, rgb, rgba, transparent_black,
};

use crate::state::LoadState;
use crate::theme::{
    RADIUS_LG, RADIUS_MD, RADIUS_SM, SP_LG, SP_MD, SP_SM, TEXT_BASE, TEXT_SM, TEXT_XL, TEXT_XS,
    Theme,
};
use crate::ui::icons::{Icon, svg_icon};
use crate::ui::pip_window::open_pip_window;
use crate::ui::shell::AppShell;
use crate::ui::views::{ThumbRounding, ThumbnailState, render_cached_thumbnail_rounded, render_error_card};

const SPEED_STEPS: [f32; 5] = [0.5, 1.0, 1.25, 1.5, 2.0];

fn format_clock(secs: f64) -> String {
    let total = secs.max(0.0).floor() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

fn next_speed(current: f32) -> f32 {
    let idx = SPEED_STEPS
        .iter()
        .position(|&s| (s - current).abs() < 0.05)
        .unwrap_or(1);
    SPEED_STEPS[(idx + 1) % SPEED_STEPS.len()]
}

fn format_speed_pill(speed: f32) -> String {
    if (speed - 1.0).abs() < 0.05 {
        "1x".to_string()
    } else {
        format!("{speed}x")
    }
}

fn glyph_volume(muted: bool, volume: f32, color: impl Into<gpui::Hsla>) -> AnyElement {
    let col: gpui::Hsla = color.into();
    let lvl = if muted { 0.0 } else { volume.clamp(0.0, 1.0) };
    let bar = |h: f32, lit: bool| {
        div()
            .w(px(2.0))
            .h(px(h))
            .rounded(px(999.0))
            .bg(col)
            .opacity(if lit { 1.0 } else { 0.25 })
    };

    div()
        .flex()
        .items_end()
        .gap(px(2.0))
        .h(px(12.0))
        .child(bar(4.5, !muted && lvl > 0.01))
        .child(bar(7.5, !muted && lvl > 0.30))
        .child(bar(10.5, !muted && lvl > 0.65))
        .into_any_element()
}

fn glyph_theater(active: bool, color: impl Into<gpui::Hsla>) -> AnyElement {
    let col: gpui::Hsla = color.into();
    div()
        .w(px(15.0))
        .h(px(10.0))
        .rounded(px(2.5))
        .border_1()
        .border_color(col)
        .p(px(2.0))
        .flex()
        .items_center()
        .justify_center()
        .when(active, |el| {
            el.child(div().size_full().rounded(px(1.0)).bg(col).opacity(0.45))
        })
        .into_any_element()
}

fn glyph_pip(active: bool, color: impl Into<gpui::Hsla>) -> AnyElement {
    let col: gpui::Hsla = color.into();
    div()
        .relative()
        .w(px(15.0))
        .h(px(11.0))
        .rounded(px(2.5))
        .border_1()
        .border_color(col)
        .child(
            div()
                .absolute()
                .right(px(1.5))
                .bottom(px(1.5))
                .w(px(6.0))
                .h(px(4.5))
                .rounded(px(1.5))
                .bg(col)
                .opacity(if active { 1.0 } else { 0.85 }),
        )
        .into_any_element()
}

fn glyph_fullscreen(active: bool, color: impl Into<gpui::Hsla>) -> AnyElement {
    let col: gpui::Hsla = color.into();
    let arm = px(4.5);
    let inset = if active { px(2.5) } else { px(0.5) };
    div()
        .relative()
        .w(px(14.0))
        .h(px(12.0))
        .child(
            div()
                .absolute()
                .top(inset)
                .left(inset)
                .w(arm)
                .h(arm)
                .border_t_2()
                .border_l_2()
                .border_color(col),
        )
        .child(
            div()
                .absolute()
                .top(inset)
                .right(inset)
                .w(arm)
                .h(arm)
                .border_t_2()
                .border_r_2()
                .border_color(col),
        )
        .child(
            div()
                .absolute()
                .bottom(inset)
                .left(inset)
                .w(arm)
                .h(arm)
                .border_b_2()
                .border_l_2()
                .border_color(col),
        )
        .child(
            div()
                .absolute()
                .bottom(inset)
                .right(inset)
                .w(arm)
                .h(arm)
                .border_b_2()
                .border_r_2()
                .border_color(col),
        )
        .into_any_element()
}

fn hud_icon_btn(
    id: &'static str,
    active: bool,
    theme: Theme,
    icon: AnyElement,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .w(px(32.0))
        .h(px(32.0))
        .rounded_full()
        .bg(if active {
            gpui::Hsla::from(rgba(0xFFFFFF22))
        } else {
            transparent_black()
        })
        .border_1()
        .border_color(if active {
            theme.accent
        } else {
            transparent_black()
        })
        .hover(|s| s.bg(rgba(0xFFFFFF1C)))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .on_click(on_click)
        .child(icon)
        .into_any_element()
}

fn hud_chip_btn(
    id: &'static str,
    label: String,
    active: bool,
    theme: Theme,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .h(px(28.0))
        .px(px(10.0))
        .rounded_full()
        .bg(if active {
            rgba(0xFFFFFF22)
        } else {
            rgba(0xFFFFFF0D)
        })
        .border_1()
        .border_color(if active {
            theme.accent
        } else {
            gpui::Hsla::from(rgba(0xFFFFFF18))
        })
        .hover(|s| s.bg(rgba(0xFFFFFF24)))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(11.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(if active {
            rgb(0xFFFFFF)
        } else {
            rgba(0xFFFFFFCC)
        })
        .cursor_pointer()
        .on_click(on_click)
        .child(label)
        .into_any_element()
}

fn audio_visualizer_bars(id_prefix: &'static str, playing: bool, theme: Theme) -> impl IntoElement {
    let specs: [(f32, u64); 5] = [
        (14.0, 520),
        (24.0, 680),
        (30.0, 440),
        (20.0, 740),
        (12.0, 590),
    ];

    div()
        .flex()
        .items_end()
        .gap(px(4.0))
        .h(px(32.0))
        .children(specs.into_iter().enumerate().map(|(i, (max_h, ms))| {
            if playing {
                div()
                    .w(px(4.0))
                    .rounded_full()
                    .bg(theme.accent)
                    .with_animation(
                        ElementId::Name(format!("{id_prefix}-eq-{i}").into()),
                        Animation::new(Duration::from_millis(ms))
                            .repeat()
                            .with_easing(pulsating_between(0.28, 1.0)),
                        move |el, delta| el.h(px(max_h * delta)).opacity(0.55 + 0.45 * delta),
                    )
                    .into_any_element()
            } else {
                div()
                    .w(px(4.0))
                    .h(px(6.0))
                    .rounded_full()
                    .bg(rgba(0xFFFFFF44))
                    .into_any_element()
            }
        }))
}

pub fn render_watch_view(
    shell: &mut AppShell,
    video_id: &str,
    theme: Theme,
    window: &Window,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let (watch_state, details_opt) = {
        let feed = shell.feed.read(cx);
        (feed.watch_state.clone(), feed.watch_details.clone())
    };

    let (
        player_video,
        formats,
        active_format_id,
        active_quality,
        is_audio_only,
        playback_state,
        current_secs,
        duration_secs,
        volume,
        is_muted,
        speed,
        is_theater,
        is_pip_open,
        quality_menu_open,
        status_message,
        frame_opt,
    ) = {
        let p = shell.player.read(cx);
        (
            p.active_video.clone(),
            p.formats.clone(),
            p.active_format_id.clone(),
            p.active_quality.clone(),
            p.is_audio_only,
            p.playback_state.clone(),
            p.current_secs,
            p.duration_secs,
            p.volume,
            p.is_muted,
            p.speed,
            p.is_theater_mode,
            p.is_pip_open,
            p.quality_menu_open,
            p.status_message.clone(),
            p.current_frame.clone(),
        )
    };

    let video = player_video
        .filter(|v| v.id == video_id || video_id == "local-media" || video_id == "direct-media")
        .or_else(|| {
            details_opt
                .as_ref()
                .filter(|d| d.item.id == video_id)
                .map(|d| d.item.clone())
        })
        .or_else(|| {
            shell
                .feed
                .read(cx)
                .home_videos
                .iter()
                .find(|v| v.id == video_id)
                .cloned()
        })
        .or_else(|| shell.nav.read(cx).mini_player_video.clone())
        .unwrap_or_else(|| VideoItem {
            id: video_id.to_string(),
            title: format!("YouTube Video ({video_id})"),
            channel_name: "YouTube".to_string(),
            channel_id: String::new(),
            thumbnail_url: format!("https://i.ytimg.com/vi/{video_id}/hqdefault.jpg"),
            duration_secs: 0,
            views_text: "Loading...".to_string(),
            published_text: String::new(),
            source_url: format!("https://www.youtube.com/watch?v={video_id}"),
            platform: MediaPlatform::YouTube,
        });

    let is_subbed = shell.library.read(cx).is_subscribed(&video.channel_id);
    let in_watch_later = shell.library.read(cx).is_in_watch_later(&video.id);
    let is_playing = matches!(playback_state, PlaybackState::Playing);
    let is_buffering = matches!(playback_state, PlaybackState::Buffering);
    let is_ended = matches!(playback_state, PlaybackState::Ended);
    let vp_size = window.viewport_size();
    let is_fullscreen = window.is_fullscreen();
    let is_wide = vp_size.width >= px(1020.0);
    let vp_w = vp_size.width / px(1.0);
    let vp_h = vp_size.height / px(1.0);

    let video_for_sub = video.clone();
    let video_for_wl = video.clone();
    let video_for_picker = video.clone();
    let chan_id = video.channel_id.clone();

    let est_player_w = if is_theater || !is_wide {
        (vp_w - 280.0).max(360.0)
    } else {
        (vp_w - 640.0).max(360.0)
    };
    let canvas_h = if is_theater {
        (est_player_w * 9.0 / 16.0).clamp(420.0, (vp_h * 0.78).max(420.0))
    } else {
        (est_player_w * 9.0 / 16.0).clamp(320.0, (vp_h * 0.70).max(340.0))
    };

    let thumb_state = if !video.thumbnail_url.is_empty() {
        Some(
            shell
                .thumbs
                .update(cx, |cache, cx| cache.get_or_request(&video.thumbnail_url, cx)),
        )
    } else {
        None
    };

    let thumb_fallback = match thumb_state {
        Some(ThumbnailState::Ready(path)) => div()
            .size_full()
            .bg(rgb(0x000000))
            .flex()
            .items_center()
            .justify_center()
            .child(img(path).size_full().object_fit(ObjectFit::Contain))
            .into_any_element(),
        _ => div()
            .size_full()
            .bg(rgb(0x07090E))
            .flex()
            .items_center()
            .justify_center()
            .child(svg_icon(
                if is_audio_only {
                    Icon::Music
                } else {
                    Icon::Play
                },
                44.0,
                rgba(0xFFFFFF40),
            ))
            .into_any_element(),
    };

    let media_layer = if is_audio_only {
        div()
            .relative()
            .size_full()
            .bg(rgb(0x07090F))
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .child(div().size_full().opacity(0.22).child(thumb_fallback))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .bg(rgba(0x05070C99))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(14.0))
                    .pb(px(44.0))
                    .child(
                        div()
                            .w(px(76.0))
                            .h(px(76.0))
                            .rounded_full()
                            .bg(rgba(0x0D121DCC))
                            .border_1()
                            .border_color(if is_playing {
                                theme.accent
                            } else {
                                gpui::Hsla::from(rgba(0xFFFFFF24))
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(svg_icon(Icon::Music, 28.0, theme.accent)),
                    )
                    .child(audio_visualizer_bars("watch-audio", is_playing, theme))
                    .child(
                        div()
                            .px(px(12.0))
                            .py(px(4.0))
                            .rounded_full()
                            .bg(rgba(0xFFFFFF10))
                            .border_1()
                            .border_color(rgba(0xFFFFFF1A))
                            .text_size(px(11.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgba(0xFFFFFFCC))
                            .child(if is_playing {
                                "Spatial Audio Stream"
                            } else {
                                "Audio Paused"
                            }),
                    ),
            )
            .into_any_element()
    } else if let Some(frame) = frame_opt.clone() {
        div()
            .size_full()
            .bg(rgb(0x000000))
            .flex()
            .items_center()
            .justify_center()
            .child(img(frame).size_full().object_fit(ObjectFit::Contain))
            .into_any_element()
    } else {
        thumb_fallback
    };

    let is_loading_details = matches!(watch_state, LoadState::Loading);
    let has_frame = frame_opt.is_some();
    let prep_label = if is_loading_details {
        "Fetching video streams…".to_string()
    } else if let Some(msg) = status_message.clone() {
        msg
    } else if !active_quality.is_empty() {
        format!("Preparing {active_quality} stream…")
    } else {
        "Buffering stream…".to_string()
    };

    let center_overlay = if is_loading_details || is_buffering {
        Some(
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(10.0))
                .px(px(20.0))
                .py(px(12.0))
                .rounded(px(16.0))
                .bg(rgba(0x090C12E0))
                .border_1()
                .border_color(if has_frame {
                    theme.accent
                } else {
                    gpui::Hsla::from(rgba(0xFFFFFF28))
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(9.0))
                        .text_size(px(TEXT_XS))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(0xFFFFFF))
                        .child(
                            div()
                                .w(px(8.0))
                                .h(px(8.0))
                                .rounded_full()
                                .bg(theme.accent)
                                .with_animation(
                                    "watch-buf-dot",
                                    Animation::new(Duration::from_millis(850))
                                        .repeat()
                                        .with_easing(pulsating_between(0.25, 1.0)),
                                    |el, delta| el.opacity(delta),
                                ),
                        )
                        .child(prep_label),
                )
                .when(!has_frame, |el| {
                    el.child(
                        div()
                            .w(px(180.0))
                            .h(px(4.0))
                            .rounded_full()
                            .bg(rgba(0xFFFFFF18))
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_full()
                                    .rounded_full()
                                    .bg(theme.accent)
                                    .with_animation(
                                        "watch-prep-skel",
                                        Animation::new(Duration::from_millis(1200))
                                            .repeat()
                                            .with_easing(pulsating_between(0.18, 0.92)),
                                        |bar, delta| bar.w(relative(delta)),
                                    ),
                            ),
                    )
                })
                .into_any_element(),
        )
    } else {
        match &playback_state {
            PlaybackState::Error(err) => Some(
                div()
                    .max_w(px(420.0))
                    .px(px(16.0))
                    .py(px(10.0))
                    .rounded(px(RADIUS_MD))
                    .bg(rgba(0x16090CE6))
                    .border_1()
                    .border_color(theme.status_error)
                    .text_size(px(TEXT_XS))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(0xFFFFFF))
                    .child(format!("Playback error: {err}"))
                    .into_any_element(),
            ),
            PlaybackState::Ended => Some(
                div()
                    .px(px(18.0))
                    .py(px(10.0))
                    .rounded_full()
                    .bg(rgba(0x090C12DD))
                    .border_1()
                    .border_color(theme.status_active)
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .text_size(px(TEXT_SM))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(0xFFFFFF))
                    .child(svg_icon(Icon::Refresh, 14.0, theme.status_active))
                    .child("Replay")
                    .into_any_element(),
            ),
            PlaybackState::Playing => None,
            _ if !is_audio_only => Some(
                div()
                    .w(px(64.0))
                    .h(px(64.0))
                    .rounded_full()
                    .bg(rgba(0x090C12CC))
                    .border_1()
                    .border_color(rgba(0xFFFFFF33))
                    .flex()
                    .items_center()
                    .justify_center()
                    .pl(px(3.0))
                    .child(svg_icon(Icon::Play, 24.0, rgb(0xFFFFFF)))
                    .into_any_element(),
            ),
            _ => None,
        }
    };

    let dur = duration_secs.unwrap_or(0.0);
    let progress_ratio = if dur > 0.0 && dur.is_finite() {
        (current_secs / dur).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    let seek_bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
    let seek_bounds_paint = seek_bounds.clone();

    let seek_bar = div()
        .id("watch-seek-bar")
        .group("watch-seek-grp")
        .relative()
        .w_full()
        .h(px(18.0))
        .flex()
        .items_center()
        .cursor_pointer()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                let b = seek_bounds.get();
                let w = (b.size.width / px(1.0)).max(1.0);
                let rel_x = ((ev.position.x / px(1.0)) - (b.origin.x / px(1.0))).clamp(0.0, w);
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
                .h(px(4.0))
                .group_hover("watch-seek-grp", |s| s.h(px(7.0)))
                .rounded_full()
                .bg(rgba(0xFFFFFF2E))
                .overflow_hidden()
                .child(
                    div()
                        .h_full()
                        .rounded_full()
                        .w(relative(progress_ratio))
                        .bg(theme.accent),
                ),
        )
        .child(
            div()
                .absolute()
                .left(relative(progress_ratio))
                .ml(px(-6.0))
                .w(px(12.0))
                .h(px(12.0))
                .rounded_full()
                .bg(rgb(0xFFFFFF))
                .border_2()
                .border_color(theme.accent)
                .opacity(if !is_playing { 1.0 } else { 0.0 })
                .group_hover("watch-seek-grp", |s| s.opacity(1.0)),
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
        );

    let vol_ratio = if is_muted { 0.0 } else { volume.clamp(0.0, 1.0) };
    let vol_bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
    let vol_bounds_paint = vol_bounds.clone();

    let volume_bar = div()
        .id("watch-volume-bar")
        .group("watch-vol-grp")
        .relative()
        .w(px(68.0))
        .h(px(18.0))
        .flex()
        .items_center()
        .cursor_pointer()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                let b = vol_bounds.get();
                let w = (b.size.width / px(1.0)).max(1.0);
                let rel_x = ((ev.position.x / px(1.0)) - (b.origin.x / px(1.0))).clamp(0.0, w);
                let v = (rel_x / w).clamp(0.0, 1.0);
                this.player.update(cx, |p, cx| p.set_volume(v, cx));
            }),
        )
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(
            div()
                .w_full()
                .h(px(4.0))
                .group_hover("watch-vol-grp", |s| s.h(px(6.0)))
                .rounded_full()
                .bg(rgba(0xFFFFFF2A))
                .overflow_hidden()
                .child(
                    div()
                        .h_full()
                        .rounded_full()
                        .w(relative(vol_ratio))
                        .bg(rgb(0xFFFFFF)),
                ),
        )
        .child(
            div()
                .absolute()
                .left(relative(vol_ratio))
                .ml(px(-5.0))
                .w(px(10.0))
                .h(px(10.0))
                .rounded_full()
                .bg(rgb(0xFFFFFF))
                .opacity(0.0)
                .group_hover("watch-vol-grp", |s| s.opacity(1.0)),
        )
        .child(
            canvas(
                move |_b, _w, _cx| {},
                move |bounds, _, _, _| {
                    vol_bounds_paint.set(bounds);
                },
            )
            .absolute()
            .inset_0(),
        );

    let video_formats: Vec<_> = formats
        .iter()
        .filter(|f| !f.is_audio_only && f.video_url.is_some())
        .collect();
    let audio_formats: Vec<_> = formats
        .iter()
        .filter(|f| f.is_audio_only && (f.audio_url.is_some() || f.video_url.is_some()))
        .collect();
    let total_qualities = video_formats.len() + audio_formats.len();

    let mut quality_menu_items: Vec<AnyElement> = Vec::new();
    for f in video_formats {
        let fid = f.format_id.clone();
        let lbl = f.label.clone();
        let active = active_format_id == f.format_id
            || (!active_quality.is_empty() && active_quality == f.label);
        let meta = if let Some(fps) = f.fps {
            format!("{} · {}fps", f.container.to_uppercase(), fps)
        } else {
            f.container.to_uppercase()
        };
        quality_menu_items.push(
            div()
                .id(SharedString::from(format!("watch-qm-{}", f.format_id)))
                .w_full()
                .px(px(10.0))
                .py(px(6.0))
                .rounded(px(8.0))
                .bg(if active {
                    gpui::Hsla::from(rgba(0xFFFFFF18))
                } else {
                    transparent_black()
                })
                .hover(|s| s.bg(rgba(0xFFFFFF1C)))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    let saved_lbl = lbl.clone();
                    this.player.update(cx, |p, cx| p.switch_quality(&fid, cx));
                    this.mutate_and_save_settings(
                        move |s| s.default_video_quality = saved_lbl,
                        "Preferred quality saved",
                        cx,
                    );
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(7.0))
                        .child(
                            div()
                                .w(px(6.0))
                                .h(px(6.0))
                                .rounded_full()
                                .bg(if active {
                                    theme.accent
                                } else {
                                    transparent_black()
                                }),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .font_weight(if active {
                                    FontWeight::BOLD
                                } else {
                                    FontWeight::MEDIUM
                                })
                                .text_color(if active {
                                    rgb(0xFFFFFF)
                                } else {
                                    rgba(0xFFFFFFDD)
                                })
                                .child(f.label.clone()),
                        ),
                )
                .child(
                    div()
                        .text_size(px(10.0))
                        .text_color(rgba(0xFFFFFF77))
                        .child(meta),
                )
                .into_any_element(),
        );
    }

    if !audio_formats.is_empty() {
        quality_menu_items.push(
            div()
                .w_full()
                .px(px(10.0))
                .pt(px(6.0))
                .pb(px(2.0))
                .border_t_1()
                .border_color(rgba(0xFFFFFF14))
                .text_size(px(10.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgba(0xFFFFFF66))
                .child("AUDIO ONLY")
                .into_any_element(),
        );
        for f in audio_formats {
            let fid = f.format_id.clone();
            let active = active_format_id == f.format_id;
            let meta = f.container.to_uppercase();
            quality_menu_items.push(
                div()
                    .id(SharedString::from(format!("watch-qm-aud-{}", f.format_id)))
                    .w_full()
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded(px(8.0))
                    .bg(if active {
                        gpui::Hsla::from(rgba(0xFFFFFF18))
                    } else {
                        transparent_black()
                    })
                    .hover(|s| s.bg(rgba(0xFFFFFF1C)))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.player.update(cx, |p, cx| p.switch_quality(&fid, cx));
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(7.0))
                            .child(
                                div()
                                    .w(px(6.0))
                                    .h(px(6.0))
                                    .rounded_full()
                                    .bg(if active {
                                        theme.accent
                                    } else {
                                        transparent_black()
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(if active {
                                        FontWeight::BOLD
                                    } else {
                                        FontWeight::MEDIUM
                                    })
                                    .text_color(if active {
                                        rgb(0xFFFFFF)
                                    } else {
                                        rgba(0xFFFFFFDD)
                                    })
                                    .child(f.label.clone()),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(10.0))
                            .text_color(rgba(0xFFFFFF77))
                            .child(meta),
                    )
                    .into_any_element(),
            );
        }
    }

    let hud_always_visible = !is_playing || is_audio_only || quality_menu_open;
    let next_sp = next_speed(speed);
    let speed_modified = (speed - 1.0).abs() >= 0.05;

    let top_hud = div()
        .id("watch-top-hud")
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(|_, _, cx| cx.stop_propagation())
        .absolute()
        .top(px(14.0))
        .left(px(14.0))
        .right(px(14.0))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(SP_SM))
        .opacity(if hud_always_visible { 1.0 } else { 0.0 })
        .group_hover("watch-cinema-stage", |s| s.opacity(1.0))
        .child(
            div()
                .px(px(10.0))
                .py(px(5.0))
                .rounded_full()
                .bg(rgba(0x090C12BF))
                .border_1()
                .border_color(rgba(0xFFFFFF18))
                .flex()
                .items_center()
                .gap(px(7.0))
                .max_w(px(380.0))
                .child(
                    div()
                        .w(px(6.0))
                        .h(px(6.0))
                        .rounded_full()
                        .bg(if is_playing {
                            theme.accent
                        } else if is_buffering {
                            theme.status_warning
                        } else {
                            gpui::Hsla::from(rgba(0xFFFFFF66))
                        }),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(11.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgba(0xFFFFFFEE))
                        .child(video.title.clone()),
                ),
        )
        .when(!active_quality.is_empty(), |el| {
            el.child(
                div()
                    .px(px(10.0))
                    .py(px(4.0))
                    .rounded_full()
                    .bg(rgba(0x090C12CC))
                    .border_1()
                    .border_color(rgba(0xFFFFFF18))
                    .text_size(px(11.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgba(0xFFFFFFDD))
                    .child(active_quality.clone()),
            )
        });

    let bottom_hud = div()
        .id("watch-bottom-hud")
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(|_, _, cx| cx.stop_propagation())
        .absolute()
        .left(px(14.0))
        .right(px(14.0))
        .bottom(px(14.0))
        .px(px(14.0))
        .pt(px(8.0))
        .pb(px(10.0))
        .rounded(px(16.0))
        .bg(rgba(0x090C12D4))
        .border_1()
        .border_color(rgba(0xFFFFFF1C))
        .flex()
        .flex_col()
        .gap(px(6.0))
        .opacity(if hud_always_visible { 1.0 } else { 0.0 })
        .group_hover("watch-cinema-stage", |s| s.opacity(1.0))
        .child(seek_bar)
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(SP_SM))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .id("watch-play-pause")
                                .w(px(36.0))
                                .h(px(36.0))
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
                                    if is_playing {
                                        Icon::Pause
                                    } else if is_ended {
                                        Icon::Refresh
                                    } else {
                                        Icon::Play
                                    },
                                    14.0,
                                    theme.accent_text,
                                )),
                        )
                        .child(hud_chip_btn(
                            "watch-back-10",
                            "-10".to_string(),
                            false,
                            theme,
                            cx.listener(|this, _, _, cx| {
                                this.player.update(cx, |p, cx| p.seek_relative(-10.0, cx));
                            }),
                        ))
                        .child(hud_chip_btn(
                            "watch-fwd-10",
                            "+10".to_string(),
                            false,
                            theme,
                            cx.listener(|this, _, _, cx| {
                                this.player.update(cx, |p, cx| p.seek_relative(10.0, cx));
                            }),
                        ))
                        .child(
                            div()
                                .px(px(8.0))
                                .py(px(4.0))
                                .rounded_full()
                                .bg(rgba(0xFFFFFF0A))
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .text_size(px(11.0))
                                .child(
                                    div()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(0xFFFFFF))
                                        .child(format_clock(current_secs)),
                                )
                                .child(div().text_color(rgba(0xFFFFFF55)).child("/"))
                                .child(
                                    div()
                                        .text_color(rgba(0xFFFFFF99))
                                        .child(if dur > 0.0 {
                                            format_clock(dur)
                                        } else {
                                            "--:--".to_string()
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .pl(px(4.0))
                                .pr(px(10.0))
                                .h(px(32.0))
                                .rounded_full()
                                .bg(rgba(0xFFFFFF0A))
                                .border_1()
                                .border_color(rgba(0xFFFFFF12))
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(hud_icon_btn(
                                    "watch-mute",
                                    is_muted,
                                    theme,
                                    glyph_volume(
                                        is_muted,
                                        volume,
                                        if is_muted {
                                            theme.status_error
                                        } else {
                                            rgb(0xFFFFFF).into()
                                        },
                                    ),
                                    cx.listener(|this, _, _, cx| {
                                        this.player.update(cx, |p, cx| p.toggle_mute(cx));
                                    }),
                                ))
                                .child(volume_bar),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .id("watch-speed-cycle")
                                .h(px(28.0))
                                .px(px(10.0))
                                .rounded_full()
                                .bg(if speed_modified {
                                    rgba(0xFFFFFF22)
                                } else {
                                    rgba(0xFFFFFF0D)
                                })
                                .border_1()
                                .border_color(if speed_modified {
                                    theme.accent
                                } else {
                                    gpui::Hsla::from(rgba(0xFFFFFF18))
                                })
                                .hover(|s| s.bg(rgba(0xFFFFFF24)))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(11.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(if speed_modified {
                                    rgb(0xFFFFFF)
                                } else {
                                    rgba(0xFFFFFFCC)
                                })
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.player.update(cx, |p, cx| p.set_speed(next_sp, cx));
                                }))
                                .on_mouse_down(
                                    MouseButton::Right,
                                    cx.listener(|this, _, _, cx| {
                                        this.player.update(cx, |p, cx| p.set_speed(1.0, cx));
                                    }),
                                )
                                .child(format_speed_pill(speed)),
                        )
                        .when(total_qualities > 0, |el| {
                            let q_label = if active_quality.is_empty() {
                                "Quality ▾".to_string()
                            } else {
                                format!("{active_quality} ▾")
                            };
                            el.child(hud_chip_btn(
                                "watch-quality-trigger",
                                q_label,
                                quality_menu_open,
                                theme,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.player.update(cx, |p, cx| p.toggle_quality_menu(cx));
                                }),
                            ))
                        })
                        .child(hud_icon_btn(
                            "watch-theater",
                            is_theater,
                            theme,
                            glyph_theater(
                                is_theater,
                                if is_theater {
                                    theme.accent
                                } else {
                                    rgb(0xFFFFFF).into()
                                },
                            ),
                            cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.player.update(cx, |p, cx| p.toggle_theater_mode(cx));
                            }),
                        ))
                        .child(hud_icon_btn(
                            "watch-pip",
                            is_pip_open,
                            theme,
                            glyph_pip(
                                is_pip_open,
                                if is_pip_open {
                                    theme.accent
                                } else {
                                    rgb(0xFFFFFF).into()
                                },
                            ),
                            cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                open_pip_window(this, cx);
                            }),
                        ))
                        .child(hud_icon_btn(
                            "watch-fullscreen",
                            is_fullscreen,
                            theme,
                            glyph_fullscreen(
                                is_fullscreen,
                                if is_fullscreen {
                                    theme.accent
                                } else {
                                    rgb(0xFFFFFF).into()
                                },
                            ),
                            cx.listener(|_this, _, window, cx| {
                                cx.stop_propagation();
                                window.toggle_fullscreen();
                            }),
                        )),
                ),
        );

    let ambient_progress_line = div()
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .h(px(2.5))
        .bg(rgba(0xFFFFFF18))
        .opacity(if hud_always_visible { 0.0 } else { 0.9 })
        .group_hover("watch-cinema-stage", |s| s.opacity(0.0))
        .child(div().h_full().w(relative(progress_ratio)).bg(theme.accent));

    let quality_popover = if quality_menu_open && !quality_menu_items.is_empty() {
        Some(
            div()
                .id("watch-quality-popover")
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(|_, _, cx| cx.stop_propagation())
                .absolute()
                .right(px(14.0))
                .bottom(px(94.0))
                .w(px(236.0))
                .p(px(8.0))
                .rounded(px(14.0))
                .bg(rgba(0x090C12EE))
                .border_1()
                .border_color(rgba(0xFFFFFF22))
                .shadow_lg()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .px(px(8.0))
                        .py(px(4.0))
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(11.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgb(0xFFFFFF))
                                .child("Stream Quality"),
                        )
                        .child(
                            div()
                                .text_size(px(10.0))
                                .text_color(rgba(0xFFFFFF77))
                                .child(format!("{total_qualities} formats")),
                        ),
                )
                .child(
                    div()
                        .id("watch-quality-list")
                        .max_h(px(260.0))
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .children(quality_menu_items),
                ),
        )
    } else {
        None
    };

    let mut player_card = div()
        .id("watch-cinema-stage")
        .group("watch-cinema-stage")
        .relative()
        .w_full()
        .bg(rgb(0x000000))
        .overflow_hidden();

    if is_fullscreen {
        player_card = player_card.size_full();
    } else {
        player_card = player_card
            .h(px(canvas_h))
            .rounded(px(RADIUS_LG))
            .border_1()
            .border_color(rgba(0xFFFFFF1A));
    }

    let player_card = player_card
        .child(media_layer)
        .child(
            div()
                .id("watch-video-canvas")
                .absolute()
                .inset_0()
                .cursor_pointer()
                .on_click(cx.listener(|this, _, _, cx| {
                    if this.player.read(cx).quality_menu_open {
                        this.player.update(cx, |p, cx| p.close_quality_menu(cx));
                    } else {
                        this.player.update(cx, |p, cx| p.toggle_play_pause(cx));
                    }
                }))
                .when_some(center_overlay, |el, overlay| {
                    el.flex().items_center().justify_center().child(overlay)
                }),
        )
        .child(ambient_progress_line)
        .child(top_hud)
        .child(bottom_hud)
        .when_some(quality_popover, |el, pop| el.child(pop));

    if is_fullscreen {
        return player_card.into_any_element();
    }

    let metadata_card = div()
        .p(px(SP_LG))
        .rounded(px(RADIUS_LG))
        .bg(theme.card_bg)
        .border_1()
        .border_color(theme.border)
        .flex()
        .flex_col()
        .gap(px(SP_MD))
        .child(
            div()
                .text_size(px(TEXT_XL))
                .font_weight(FontWeight::BOLD)
                .text_color(theme.text_primary)
                .child(video.title.clone()),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(SP_MD))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(SP_SM))
                        .child({
                            let cid_click = chan_id.clone();
                            let cname = video.channel_name.clone();
                            if !cid_click.is_empty() {
                                div()
                                    .id("watch-open-channel")
                                    .text_size(px(TEXT_SM))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.accent)
                                    .hover(move |s| s.text_color(theme.accent_hover))
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.open_channel(cid_click.clone(), cx);
                                    }))
                                    .child(cname)
                                    .into_any_element()
                            } else {
                                div()
                                    .text_size(px(TEXT_SM))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_secondary)
                                    .child(cname)
                                    .into_any_element()
                            }
                        })
                        .child(
                            div()
                                .text_size(px(TEXT_XS))
                                .text_color(theme.text_muted)
                                .child(format!(
                                    "{} · {}",
                                    video.views_text,
                                    if !active_quality.is_empty() {
                                        active_quality.clone()
                                    } else {
                                        video.formatted_duration()
                                    }
                                )),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(SP_SM))
                        .when(!video.channel_id.is_empty(), |el| {
                            el.child(
                                div()
                                    .id("btn-watch-subscribe")
                                    .px(px(12.0))
                                    .h(px(32.0))
                                    .flex()
                                    .items_center()
                                    .rounded(px(RADIUS_SM))
                                    .bg(if is_subbed {
                                        theme.badge_bg
                                    } else {
                                        theme.surface_bg
                                    })
                                    .border_1()
                                    .border_color(if is_subbed {
                                        theme.accent
                                    } else {
                                        theme.border
                                    })
                                    .hover(move |s| s.bg(theme.card_hover_bg))
                                    .cursor_pointer()
                                    .text_size(px(TEXT_XS))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(if is_subbed {
                                        theme.accent
                                    } else {
                                        theme.text_primary
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.toggle_subscription(&video_for_sub, cx);
                                    }))
                                    .child(if is_subbed {
                                        "✓ Subscribed"
                                    } else {
                                        "+ Subscribe"
                                    }),
                            )
                        })
                        .child(
                            div()
                                .id("btn-watch-later")
                                .px(px(12.0))
                                .h(px(32.0))
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .rounded(px(RADIUS_SM))
                                .bg(if in_watch_later {
                                    theme.badge_bg
                                } else {
                                    theme.surface_bg
                                })
                                .border_1()
                                .border_color(if in_watch_later {
                                    theme.accent
                                } else {
                                    theme.border
                                })
                                .hover(move |s| s.bg(theme.card_hover_bg))
                                .cursor_pointer()
                                .text_size(px(TEXT_XS))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(if in_watch_later {
                                    theme.accent
                                } else {
                                    theme.text_primary
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.toggle_watch_later(video_for_wl.clone(), cx);
                                }))
                                .child(svg_icon(
                                    Icon::Bookmark,
                                    12.0,
                                    if in_watch_later {
                                        theme.accent
                                    } else {
                                        theme.text_secondary
                                    },
                                ))
                                .child(if in_watch_later { "Saved" } else { "Watch Later" }),
                        )
                        .child(
                            div()
                                .id("btn-watch-download")
                                .px(px(14.0))
                                .h(px(32.0))
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .rounded(px(RADIUS_SM))
                                .bg(theme.accent)
                                .hover(move |s| s.bg(theme.accent_hover))
                                .cursor_pointer()
                                .text_size(px(TEXT_XS))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.accent_text)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.open_format_picker(video_for_picker.clone(), cx);
                                }))
                                .child(svg_icon(Icon::Download, 12.0, theme.accent_text))
                                .child("Download"),
                        ),
                ),
        )
        .when_some(details_opt.as_ref(), |el, d| {
            let desc: String = d.description.chars().take(600).collect();
            el.when(!desc.trim().is_empty(), |el| {
                el.child(
                    div()
                        .p(px(SP_MD))
                        .rounded(px(RADIUS_MD))
                        .bg(theme.surface_bg)
                        .border_1()
                        .border_color(theme.border)
                        .text_size(px(TEXT_XS))
                        .line_height(px(18.0))
                        .text_color(theme.text_secondary)
                        .child(desc),
                )
            })
        });

    let err_banner = if let LoadState::Error(ref err) = watch_state {
        let vid_retry = video_id.to_string();
        Some(render_error_card(
            "Failed to load YouTube streams",
            err.clone(),
            "watch-retry-btn",
            move |this, cx| this.load_watch_details(vid_retry.clone(), true, cx),
            cx,
        ))
    } else {
        None
    };

    // Related Videos list
    let related = details_opt
        .as_ref()
        .map(|d| d.related.clone())
        .unwrap_or_default();
    let related_cards: Vec<AnyElement> = related
        .into_iter()
        .take(12)
        .enumerate()
        .map(|(idx, rel)| {
            let v_open = rel.clone();
            let thumb = render_cached_thumbnail_rounded(
                shell,
                &rel.thumbnail_url,
                64.0,
                Some(rel.formatted_duration()),
                ThumbRounding::All(RADIUS_SM),
                cx,
            );
            div()
                .id(SharedString::from(format!("watch-rel-{idx}")))
                .p(px(8.0))
                .rounded(px(RADIUS_MD))
                .bg(theme.card_bg)
                .border_1()
                .border_color(theme.border)
                .hover(move |s| s.border_color(theme.accent).bg(theme.card_hover_bg))
                .cursor_pointer()
                .flex()
                .flex_row()
                .gap(px(SP_SM))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_watch_video(v_open.clone(), cx);
                }))
                .child(
                    div()
                        .w(px(114.0))
                        .h(px(64.0))
                        .flex_shrink_0()
                        .rounded(px(RADIUS_SM))
                        .overflow_hidden()
                        .child(thumb),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .min_w_0()
                        .flex_1()
                        .child(
                            div()
                                .h(px(32.0))
                                .overflow_hidden()
                                .text_size(px(TEXT_XS))
                                .line_height(px(16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text_primary)
                                .child(rel.title),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(px(11.0))
                                .text_color(theme.text_muted)
                                .child(rel.channel_name),
                        ),
                )
                .into_any_element()
        })
        .collect();

    let related_panel = div()
        .flex()
        .flex_col()
        .gap(px(SP_SM))
        .child(
            div()
                .text_size(px(TEXT_BASE))
                .font_weight(FontWeight::BOLD)
                .text_color(theme.text_primary)
                .child("Related Videos"),
        )
        .child(if related_cards.is_empty() {
            div()
                .p(px(SP_MD))
                .rounded(px(RADIUS_MD))
                .bg(theme.card_bg)
                .border_1()
                .border_color(theme.border)
                .text_size(px(TEXT_XS))
                .text_color(theme.text_muted)
                .child(if matches!(watch_state, LoadState::Loading) {
                    "Loading related videos..."
                } else {
                    "No related videos available."
                })
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .gap(px(SP_SM))
                .children(related_cards)
                .into_any_element()
        });

    if !is_theater && is_wide {
        div()
            .flex()
            .flex_row()
            .items_start()
            .gap(px(SP_LG))
            .w_full()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(SP_MD))
                    .child(player_card)
                    .when_some(err_banner, |el, b| el.child(b))
                    .child(metadata_card),
            )
            .child(div().w(px(330.0)).flex_shrink_0().child(related_panel))
            .into_any_element()
    } else {
        div()
            .flex()
            .flex_col()
            .gap(px(SP_MD))
            .w_full()
            .child(player_card)
            .when_some(err_banner, |el, b| el.child(b))
            .child(metadata_card)
            .child(related_panel)
            .into_any_element()
    }
}
