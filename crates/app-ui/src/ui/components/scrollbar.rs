use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    Bounds, Context, Corners, CursorStyle, MouseButton, MouseDownEvent, Pixels, ScrollHandle,
    canvas, div, point, prelude::*, px, size,
};

use crate::theme::Theme;
use crate::ui::shell::AppShell;

const TRACK_WIDTH: f32 = 12.0;
const THUMB_WIDTH: f32 = 6.0;
const MIN_THUMB_HEIGHT: f32 = 28.0;
const TRACK_PADDING_Y: f32 = 4.0;

/// Active scrollbar thumb drag state stored on `AppShell`.
#[derive(Clone)]
pub struct ScrollbarDrag {
    pub handle: ScrollHandle,
    pub start_mouse_y: f32,
    pub start_scroll_y: f32,
    pub track_travel: f32,
    pub max_offset_y: f32,
}

impl AppShell {
    /// Renders a reusable, interactive vertical scrollbar bound to `handle`.
    ///
    /// Reads live `ScrollHandle` geometry at paint time via `canvas` so wheel-scrolling
    /// updates the thumb immediately at 60/120fps, and supports click-to-jump + thumb drag.
    pub(crate) fn render_vertical_scrollbar(
        &self,
        id: &'static str,
        handle: ScrollHandle,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let track_bounds_cell = Rc::new(Cell::new(Bounds::<Pixels>::default()));
        let track_bounds_paint = track_bounds_cell.clone();
        let handle_paint = handle.clone();
        let handle_click = handle.clone();

        let is_dragging = self.scrollbar_drag.is_some();
        let thumb_color: gpui::Hsla = if is_dragging {
            theme.text_secondary.into()
        } else {
            theme.text_muted.into()
        };
        let track_hover_bg = theme.card_hover_bg;

        div()
            .id(id)
            .w(px(TRACK_WIDTH))
            .h_full()
            .flex_shrink_0()
            .py(px(TRACK_PADDING_Y))
            .cursor(CursorStyle::PointingHand)
            .hover(move |s| s.bg(track_hover_bg))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, _window, cx| {
                    let max_y = (handle_click.max_offset().y / px(1.0)).max(0.0);
                    if max_y <= 1.0 {
                        return;
                    }

                    let track_bounds = track_bounds_cell.get();
                    let track_top = track_bounds.origin.y / px(1.0);
                    let track_h = (track_bounds.size.height / px(1.0)).max(1.0);
                    let viewport_h = (handle_click.bounds().size.height / px(1.0)).max(track_h);
                    let total_h = viewport_h + max_y;
                    let thumb_h = ((viewport_h / total_h) * track_h).clamp(MIN_THUMB_HEIGHT, track_h);
                    let track_travel = (track_h - thumb_h).max(1.0);

                    let cur_offset = handle_click.offset();
                    let scroll_y = (-(cur_offset.y / px(1.0))).clamp(0.0, max_y);
                    let thumb_top = track_top + (scroll_y / max_y) * track_travel;
                    let mouse_y = ev.position.y / px(1.0);

                    let start_scroll_y = if mouse_y >= thumb_top && mouse_y <= thumb_top + thumb_h {
                        scroll_y
                    } else {
                        let target_thumb_y =
                            (mouse_y - track_top - thumb_h * 0.5).clamp(0.0, track_travel);
                        let target_scroll_y = (target_thumb_y / track_travel) * max_y;
                        handle_click.set_offset(point(cur_offset.x, px(-target_scroll_y)));
                        target_scroll_y
                    };

                    this.scrollbar_drag = Some(ScrollbarDrag {
                        handle: handle_click.clone(),
                        start_mouse_y: mouse_y,
                        start_scroll_y,
                        track_travel,
                        max_offset_y: max_y,
                    });
                    cx.notify();
                }),
            )
            .child(
                canvas(
                    move |_bounds, _window, _cx| {},
                    move |bounds, _, window, _cx| {
                        track_bounds_paint.set(bounds);

                        let max_y = (handle_paint.max_offset().y / px(1.0)).max(0.0);
                        if max_y <= 1.0 {
                            return;
                        }

                        let track_h = (bounds.size.height / px(1.0)).max(1.0);
                        let viewport_h = (handle_paint.bounds().size.height / px(1.0)).max(track_h);
                        let total_h = viewport_h + max_y;
                        let thumb_h =
                            ((viewport_h / total_h) * track_h).clamp(MIN_THUMB_HEIGHT, track_h);
                        let track_travel = (track_h - thumb_h).max(0.0);

                        let scroll_y = (-(handle_paint.offset().y / px(1.0))).clamp(0.0, max_y);
                        let thumb_y =
                            (bounds.origin.y / px(1.0)) + (scroll_y / max_y) * track_travel;
                        let thumb_x = (bounds.origin.x / px(1.0))
                            + ((bounds.size.width / px(1.0)) - THUMB_WIDTH) * 0.5;

                        window.paint_quad(
                            gpui::fill(
                                Bounds::new(
                                    point(px(thumb_x), px(thumb_y)),
                                    size(px(THUMB_WIDTH), px(thumb_h)),
                                ),
                                thumb_color.opacity(0.55),
                            )
                            .corner_radii(Corners::all(px(THUMB_WIDTH * 0.5))),
                        );
                    },
                )
                .size_full(),
            )
    }
}
