//! Full interactive, sectioned Settings view with live SQLite persistence.

use gpui::{Context, MouseButton, SharedString, div, prelude::*, px};

use crate::state::StorageGlobal;
use crate::theme::{
    RADIUS_MD, RADIUS_SM, SP_LG, SP_MD, SP_SM, SP_XS, TEXT_BASE, TEXT_SM, TEXT_XL, TEXT_XS, Theme,
};
use crate::ui::shell::AppShell;

const FILENAME_TEMPLATES: &[&str] = &[
    "{title} [{quality}].{ext}",
    "{channel} - {title}.{ext}",
    "{title}.{ext}",
];

const VIDEO_QUALITIES: &[&str] = &["4K", "1440p", "1080p", "720p", "480p"];
const AUDIO_FORMATS: &[&str] = &["MP3 320kbps", "M4A", "Opus"];

/// Renders the complete 4-section Settings page inside the Main Stage.
pub fn render_settings_view(
    shell: &AppShell,
    theme: Theme,
    cx: &mut Context<AppShell>,
) -> impl IntoElement {
    let settings = shell.settings_snapshot(cx);
    let nav = shell.nav.read(cx);
    let bridge_status = nav.bridge_status.clone();
    let bridge_testing = nav.bridge_testing;
    let db_path = StorageGlobal::global(cx).db_path();

    div()
        .flex()
        .flex_col()
        .gap(px(SP_LG))
        .max_w(px(820.0))
        .pb(px(SP_LG))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(px(TEXT_XL))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(theme.text_primary)
                        .child("Settings"),
                )
                .child(
                    div()
                        .text_size(px(TEXT_SM))
                        .text_color(theme.text_secondary)
                        .child("All preferences save asynchronously to local SQLite storage."),
                ),
        )
        // ============================================================
        // Section 1 — Appearance & Behavior
        // ============================================================
        .child(
            section_card(
                "Appearance & Behavior",
                theme,
                vec![
                    // Theme Selector
                    setting_row(
                        "Appearance Theme",
                        "Switch between YouTube-inspired Dark Mode and Light Mode.",
                        theme,
                        div()
                            .flex()
                            .gap(px(SP_SM))
                            .child(pill_choice(
                                "set-theme-dark",
                                "Dark",
                                settings.dark_mode,
                                theme,
                                cx.listener(|this, _, _, cx| {
                                    this.apply_dark_mode(true, cx);
                                }),
                            ))
                            .child(pill_choice(
                                "set-theme-light",
                                "Light",
                                !settings.dark_mode,
                                theme,
                                cx.listener(|this, _, _, cx| {
                                    this.apply_dark_mode(false, cx);
                                }),
                            ))
                            .into_any_element(),
                    ),
                    // Clipboard Monitoring Toggle
                    setting_row(
                        "Clipboard Monitoring",
                        "Detect copied media URLs automatically for quick routing.",
                        theme,
                        toggle_button(
                            "set-clipboard-monitor",
                            settings.clipboard_monitor,
                            theme,
                            cx.listener(|this, _, _, cx| {
                                this.mutate_and_save_settings(
                                    |s| s.clipboard_monitor = !s.clipboard_monitor,
                                    "Settings saved",
                                    cx,
                                );
                            }),
                        )
                        .into_any_element(),
                    ),
                    // One-Click Quick Download Toggle
                    setting_row(
                        "One-Click Quick Download",
                        "Skip the Format Picker and immediately queue downloads using default quality.",
                        theme,
                        toggle_button(
                            "set-one-click-dl",
                            settings.one_click_download,
                            theme,
                            cx.listener(|this, _, _, cx| {
                                this.mutate_and_save_settings(
                                    |s| s.one_click_download = !s.one_click_download,
                                    "Settings saved",
                                    cx,
                                );
                            }),
                        )
                        .into_any_element(),
                    ),
                ],
            ),
        )
        // ============================================================
        // Section 2 — Downloads & Output
        // ============================================================
        .child(
            section_card(
                "Downloads & Output",
                theme,
                vec![
                    // Download Folder Path + Apply Button
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(SP_SM))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(TEXT_BASE))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(theme.text_primary)
                                        .child("Download Folder"),
                                )
                                .child(
                                    div()
                                        .text_size(px(TEXT_XS))
                                        .text_color(theme.text_secondary)
                                        .child("Destination directory for downloaded media files (created automatically if missing)."),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(SP_SM))
                                .child(shell.download_dir_input.clone())
                                .child(
                                    div()
                                        .id("btn-apply-download-dir")
                                        .px(px(SP_MD))
                                        .h(px(34.0))
                                        .flex()
                                        .items_center()
                                        .rounded(px(RADIUS_SM))
                                        .bg(theme.accent)
                                        .hover(|s| s.bg(theme.accent_hover))
                                        .cursor_pointer()
                                        .text_size(px(TEXT_SM))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(theme.accent_text)
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                this.apply_download_dir_from_input(cx);
                                            }),
                                        )
                                        .child("Apply Path"),
                                ),
                        )
                        .into_any_element(),
                    // Filename Template Presets
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(SP_SM))
                        .child(
                            div()
                                .text_size(px(TEXT_BASE))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(theme.text_primary)
                                .child("Filename Template"),
                        )
                        .child({
                            let mut pills = Vec::with_capacity(FILENAME_TEMPLATES.len());
                            for (i, tmpl) in FILENAME_TEMPLATES.iter().enumerate() {
                                let t_str = (*tmpl).to_string();
                                let selected = settings.filename_template == *tmpl;
                                pills.push(pill_choice(
                                    SharedString::from(format!("set-tmpl-{i}")),
                                    *tmpl,
                                    selected,
                                    theme,
                                    cx.listener(move |this, _, _, cx| {
                                        let next = t_str.clone();
                                        this.mutate_and_save_settings(
                                            move |s| s.filename_template = next,
                                            "Settings saved",
                                            cx,
                                        );
                                    }),
                                ));
                            }
                            div().flex().flex_wrap().gap(px(SP_SM)).children(pills)
                        })
                        .into_any_element(),
                    // Default Video Quality Selector
                    setting_row(
                        "Default Video Quality",
                        "Preferred resolution for one-click and Format Picker defaults.",
                        theme,
                        {
                            let mut pills = Vec::with_capacity(VIDEO_QUALITIES.len());
                            for (i, q) in VIDEO_QUALITIES.iter().enumerate() {
                                let q_str = (*q).to_string();
                                let selected = settings.default_video_quality == *q;
                                pills.push(pill_choice(
                                    SharedString::from(format!("set-vq-{i}")),
                                    *q,
                                    selected,
                                    theme,
                                    cx.listener(move |this, _, _, cx| {
                                        let next = q_str.clone();
                                        this.mutate_and_save_settings(
                                            move |s| s.default_video_quality = next,
                                            "Settings saved",
                                            cx,
                                        );
                                    }),
                                ));
                            }
                            div().flex().flex_wrap().gap(px(6.0)).children(pills).into_any_element()
                        },
                    ),
                    // Default Audio Format Selector
                    setting_row(
                        "Default Audio Format",
                        "Preferred container/bitrate for audio-only downloads.",
                        theme,
                        {
                            let mut pills = Vec::with_capacity(AUDIO_FORMATS.len());
                            for (i, fmt) in AUDIO_FORMATS.iter().enumerate() {
                                let f_str = (*fmt).to_string();
                                let selected = settings.default_audio_format == *fmt;
                                pills.push(pill_choice(
                                    SharedString::from(format!("set-af-{i}")),
                                    *fmt,
                                    selected,
                                    theme,
                                    cx.listener(move |this, _, _, cx| {
                                        let next = f_str.clone();
                                        this.mutate_and_save_settings(
                                            move |s| s.default_audio_format = next,
                                            "Settings saved",
                                            cx,
                                        );
                                    }),
                                ));
                            }
                            div().flex().flex_wrap().gap(px(6.0)).children(pills).into_any_element()
                        },
                    ),
                    // Auto-Mux FFmpeg Toggle
                    setting_row(
                        "Auto-Mux Video + Audio with FFmpeg",
                        "Automatically merge adaptive DASH/HLS video and audio streams after download.",
                        theme,
                        toggle_button(
                            "set-auto-mux",
                            settings.auto_mux_ffmpeg,
                            theme,
                            cx.listener(|this, _, _, cx| {
                                this.mutate_and_save_settings(
                                    |s| s.auto_mux_ffmpeg = !s.auto_mux_ffmpeg,
                                    "Settings saved",
                                    cx,
                                );
                            }),
                        )
                        .into_any_element(),
                    ),
                ],
            ),
        )
        // ============================================================
        // Section 3 — Performance
        // ============================================================
        .child(
            section_card(
                "Performance",
                theme,
                vec![
                    setting_row(
                        "Max Concurrent Downloads",
                        "Maximum number of simultaneous download jobs (1–8).",
                        theme,
                        stepper_control(
                            "set-conc",
                            settings.max_concurrent_downloads,
                            1,
                            8,
                            theme,
                            cx.listener(|this, _, _, cx| {
                                this.mutate_and_save_settings(
                                    |s| {
                                        s.max_concurrent_downloads =
                                            s.max_concurrent_downloads.saturating_sub(1).clamp(1, 8);
                                    },
                                    "Settings saved",
                                    cx,
                                );
                            }),
                            cx.listener(|this, _, _, cx| {
                                this.mutate_and_save_settings(
                                    |s| {
                                        s.max_concurrent_downloads =
                                            s.max_concurrent_downloads.saturating_add(1).clamp(1, 8);
                                    },
                                    "Settings saved",
                                    cx,
                                );
                            }),
                        )
                        .into_any_element(),
                    ),
                    setting_row(
                        "Max Threads per Download",
                        "Parallel HTTP range connections per active job (1–16).",
                        theme,
                        stepper_control(
                            "set-threads",
                            settings.max_threads_per_download,
                            1,
                            16,
                            theme,
                            cx.listener(|this, _, _, cx| {
                                this.mutate_and_save_settings(
                                    |s| {
                                        s.max_threads_per_download =
                                            s.max_threads_per_download.saturating_sub(1).clamp(1, 16);
                                    },
                                    "Settings saved",
                                    cx,
                                );
                            }),
                            cx.listener(|this, _, _, cx| {
                                this.mutate_and_save_settings(
                                    |s| {
                                        s.max_threads_per_download =
                                            s.max_threads_per_download.saturating_add(1).clamp(1, 16);
                                    },
                                    "Settings saved",
                                    cx,
                                );
                            }),
                        )
                        .into_any_element(),
                    ),
                ],
            ),
        )
        // ============================================================
        // Section 4 — Storage & Maintenance
        // ============================================================
        .child(
            section_card(
                "Storage & Maintenance",
                theme,
                vec![
                    // SQLite Database Path (read-only muted text)
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(px(TEXT_SM))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(theme.text_primary)
                                .child("SQLite Database Path"),
                        )
                        .child(
                            div()
                                .px(px(SP_MD))
                                .py(px(SP_SM))
                                .rounded(px(RADIUS_SM))
                                .bg(theme.surface_bg)
                                .border_1()
                                .border_color(theme.border)
                                .text_size(px(TEXT_XS))
                                .text_color(theme.text_muted)
                                .child(db_path),
                        )
                        .into_any_element(),
                    // Maintenance Buttons Row
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(SP_SM))
                        .pt(px(SP_XS))
                        .child(action_button(
                            "btn-maint-clear-completed",
                            "Clear Completed Downloads",
                            false,
                            theme,
                            cx.listener(|this, _, _, cx| {
                                this.clear_completed_downloads(cx);
                            }),
                        ))
                        .child(action_button(
                            "btn-maint-clear-history",
                            "Clear Watch History",
                            false,
                            theme,
                            cx.listener(|this, _, _, cx| {
                                this.clear_watch_history(cx);
                            }),
                        ))
                        .child(action_button(
                            "btn-maint-reset-settings",
                            "Reset Settings to Defaults",
                            true,
                            theme,
                            cx.listener(|this, _, _, cx| {
                                this.reset_settings_to_defaults(cx);
                            }),
                        ))
                        .into_any_element(),
                    // Tokio Bridge Diagnostics (carried forward from Phase 1)
                    setting_row(
                        "Tokio-to-GPUI Async Bridge",
                        &bridge_status,
                        theme,
                        action_button(
                            "btn-settings-tokio-test",
                            if bridge_testing {
                                "Running..."
                            } else {
                                "Run 300ms Async Test"
                            },
                            false,
                            theme,
                            cx.listener(|this, _, _, cx| {
                                this.trigger_tokio_smoke_test(cx);
                            }),
                        )
                        .into_any_element(),
                    ),
                ],
            ),
        )
}

fn section_card(
    title: &'static str,
    theme: Theme,
    rows: Vec<gpui::AnyElement>,
) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(SP_MD))
        .p(px(SP_LG))
        .rounded(px(RADIUS_MD))
        .bg(theme.card_bg)
        .border_1()
        .border_color(theme.border)
        .child(
            div()
                .pb(px(SP_SM))
                .border_b_1()
                .border_color(theme.border)
                .text_size(px(TEXT_BASE))
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(theme.text_primary)
                .child(title),
        )
        .children(rows)
}

fn setting_row(
    title: &str,
    description: &str,
    theme: Theme,
    control: gpui::AnyElement,
) -> gpui::AnyElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(SP_LG))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(TEXT_SM + 1.0))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(theme.text_primary)
                        .child(title.to_string()),
                )
                .child(
                    div()
                        .text_size(px(TEXT_XS))
                        .text_color(theme.text_secondary)
                        .child(description.to_string()),
                ),
        )
        .child(control)
        .into_any_element()
}

fn pill_choice(
    id: impl Into<SharedString>,
    label: &str,
    selected: bool,
    theme: Theme,
    on_click: impl Fn(&gpui::MouseDownEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id.into())
        .px(px(SP_MD))
        .h(px(30.0))
        .flex()
        .items_center()
        .rounded(px(RADIUS_SM))
        .bg(if selected {
            theme.accent
        } else {
            theme.surface_bg
        })
        .border_1()
        .border_color(if selected { theme.accent } else { theme.border })
        .hover(|s| {
            s.bg(if selected {
                theme.accent_hover
            } else {
                theme.card_hover_bg
            })
        })
        .cursor_pointer()
        .text_size(px(TEXT_XS + 1.0))
        .font_weight(if selected {
            gpui::FontWeight::SEMIBOLD
        } else {
            gpui::FontWeight::NORMAL
        })
        .text_color(if selected {
            theme.accent_text
        } else {
            theme.text_primary
        })
        .on_mouse_down(MouseButton::Left, on_click)
        .child(label.to_string())
}

fn toggle_button(
    id: &'static str,
    enabled: bool,
    theme: Theme,
    on_click: impl Fn(&gpui::MouseDownEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .px(px(SP_MD))
        .h(px(30.0))
        .flex()
        .items_center()
        .gap(px(6.0))
        .rounded(px(999.0))
        .bg(if enabled {
            theme.status_active
        } else {
            theme.surface_bg
        })
        .border_1()
        .border_color(if enabled {
            theme.status_active
        } else {
            theme.border
        })
        .cursor_pointer()
        .text_size(px(TEXT_XS))
        .font_weight(gpui::FontWeight::BOLD)
        .text_color(if enabled {
            theme.accent_text
        } else {
            theme.text_secondary
        })
        .on_mouse_down(MouseButton::Left, on_click)
        .child(if enabled { "ON" } else { "OFF" })
}

#[allow(clippy::too_many_arguments)]
fn stepper_control(
    id_prefix: &'static str,
    value: u8,
    min: u8,
    max: u8,
    theme: Theme,
    on_dec: impl Fn(&gpui::MouseDownEvent, &mut gpui::Window, &mut gpui::App) + 'static,
    on_inc: impl Fn(&gpui::MouseDownEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(px(SP_SM))
        .child(
            div()
                .id(SharedString::from(format!("{id_prefix}-dec")))
                .w(px(30.0))
                .h(px(30.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(RADIUS_SM))
                .bg(theme.surface_bg)
                .border_1()
                .border_color(theme.border)
                .hover(|s| s.bg(theme.card_hover_bg))
                .cursor_pointer()
                .text_size(px(TEXT_BASE))
                .text_color(if value <= min {
                    theme.text_muted
                } else {
                    theme.text_primary
                })
                .on_mouse_down(MouseButton::Left, on_dec)
                .child("−"),
        )
        .child(
            div()
                .w(px(34.0))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(TEXT_BASE))
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(theme.text_primary)
                .child(value.to_string()),
        )
        .child(
            div()
                .id(SharedString::from(format!("{id_prefix}-inc")))
                .w(px(30.0))
                .h(px(30.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(RADIUS_SM))
                .bg(theme.surface_bg)
                .border_1()
                .border_color(theme.border)
                .hover(|s| s.bg(theme.card_hover_bg))
                .cursor_pointer()
                .text_size(px(TEXT_BASE))
                .text_color(if value >= max {
                    theme.text_muted
                } else {
                    theme.text_primary
                })
                .on_mouse_down(MouseButton::Left, on_inc)
                .child("+"),
        )
}

fn action_button(
    id: &'static str,
    label: &str,
    destructive: bool,
    theme: Theme,
    on_click: impl Fn(&gpui::MouseDownEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .px(px(SP_MD))
        .h(px(32.0))
        .flex()
        .items_center()
        .rounded(px(RADIUS_SM))
        .bg(theme.surface_bg)
        .border_1()
        .border_color(if destructive {
            theme.status_error
        } else {
            theme.border
        })
        .hover(|s| s.bg(theme.card_hover_bg))
        .cursor_pointer()
        .text_size(px(TEXT_SM))
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(if destructive {
            theme.status_error
        } else {
            theme.text_primary
        })
        .on_mouse_down(MouseButton::Left, on_click)
        .child(label.to_string())
}
