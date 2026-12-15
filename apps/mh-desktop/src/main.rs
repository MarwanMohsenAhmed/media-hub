//! MediaHub desktop: thin GPUI composition root over the
//! standalone engines with custom frameless Windows titlebar.

#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

mod bridge;
mod engines;
mod state;
mod strings;
mod theme;
mod thumb_cache;
mod ui;

use bridge::TokioBridge;
use engines::Engines;
use gpui::{
    App, Bounds, KeyBinding, TitlebarOptions, WindowBounds, WindowOptions, prelude::*, px, size,
};
use state::UiState;
use strings::{Language, Strings};
use theme::{Theme, ThemeMode};
use ui::shell::{AppShell, FocusOmniBar, OpenDownloads, ToggleSidebar};

fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        TokioBridge::init(cx);
        let (engines, bundle) = match TokioBridge::global(cx).block_on(Engines::build()) {
            Ok(pair) => pair,
            Err(error) => {
                eprintln!("MediaHub failed to start: {error:#}");
                std::process::exit(1);
            }
        };
        // Prune the thumbnail cache in the background (150 MiB).
        let thumbnails = engines.thumbnails.clone();
        TokioBridge::spawn_detached(cx, async move {
            let _ = thumbnails.prune_to_max_bytes(150 * 1024 * 1024).await;
        });
        let theme = if bundle.settings.dark_mode {
            Theme::dark()
        } else {
            Theme::from_mode(ThemeMode::Light)
        };
        let strings = Strings::for_language(Language::from_code(&bundle.settings.language_code));
        let app_title = strings.app_name;
        let state = UiState::from_startup(bundle);
        cx.set_global(engines);
        cx.set_global(theme);
        cx.set_global(strings);
        cx.bind_keys([
            KeyBinding::new("ctrl-l", FocusOmniBar, None),
            KeyBinding::new("ctrl-b", ToggleSidebar, None),
            KeyBinding::new("ctrl-j", OpenDownloads, None),
        ]);
        let bounds = Bounds::centered(None, size(px(1280.), px(820.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some(app_title.into()),
                    appears_transparent: true,
                    traffic_light_position: None,
                }),
                window_min_size: Some(size(px(860.), px(560.))),
                ..Default::default()
            },
            |_, cx| cx.new(|cx| AppShell::new(state, cx)),
        )
        .detach();
        cx.activate(true);
    });
}
