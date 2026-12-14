//! MediaHub desktop: thin GPUI composition root over the
//! standalone engines. Task 8.1 is foundation only: bootstrap
//! the Tokio bridge and engines, open a placeholder window.

mod bridge;
mod engines;

use bridge::TokioBridge;
use engines::Engines;
use gpui::{
    App, Bounds, Context, Window, WindowBounds, WindowOptions, div, prelude::*, px, rgb, size,
};

struct RootView;

impl Render for RootView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .size_full()
            .justify_center()
            .items_center()
            .bg(rgb(0x111111))
            .text_xl()
            .text_color(rgb(0xffffff))
            .child("MediaHub")
    }
}

fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        TokioBridge::init(cx);
        let engines = match TokioBridge::global(cx).block_on(Engines::build()) {
            Ok(engines) => engines,
            Err(error) => {
                eprintln!("MediaHub failed to start: {error:#}");
                std::process::exit(1);
            }
        };
        cx.set_global(engines);
        let bounds = Bounds::centered(None, size(px(1100.), px(720.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            |_, cx| cx.new(|_| RootView),
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
