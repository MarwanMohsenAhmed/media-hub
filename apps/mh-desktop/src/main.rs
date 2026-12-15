//! MediaHub desktop: thin GPUI composition root over the
//! standalone engines. Task 8.1 is foundation only: bootstrap
//! the Tokio bridge and engines, open a placeholder window.

mod bridge;
mod engines;
mod theme;
mod thumb_cache;
mod ui;

use bridge::TokioBridge;
use engines::Engines;
use gpui::{App, Bounds, Context, Window, WindowBounds, WindowOptions, div, prelude::*, px, size};
use theme::Theme;
use ui::text_input::{TextInput, TextInputEvent};

struct RootView {
    input: gpui::Entity<TextInput>,
    status: String,
}

impl RootView {
    fn new(cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| TextInput::new("Search or paste a link...", "", cx));
        cx.subscribe(&input, |view, _input, event, cx| {
            if let TextInputEvent::Submit(value) = event {
                view.status = format!("Submitted: {value}");
                cx.notify();
            }
        })
        .detach();
        Self {
            input,
            status: "MediaHub".to_string(),
        }
    }
}

impl Render for RootView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *Theme::global(cx);
        div()
            .flex()
            .flex_col()
            .gap(px(theme::SP_LG))
            .size_full()
            .justify_center()
            .items_center()
            .bg(theme.canvas_bg)
            .text_color(theme.text_primary)
            .child(
                div()
                    .text_size(px(theme::TEXT_XL))
                    .child(self.status.clone()),
            )
            .child(div().w(px(560.)).child(self.input.clone()))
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
        cx.set_global(Theme::dark());
        let bounds = Bounds::centered(None, size(px(1100.), px(720.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            |_, cx| cx.new(RootView::new),
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
