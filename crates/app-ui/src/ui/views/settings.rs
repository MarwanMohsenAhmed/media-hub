//! Redesigned responsive 5-section Settings view with unified typography,
//! animated pill switches, segmented controls, and SQLite persistence.

use std::time::Duration;

use core_types::{
    AppSettings, DoctorFixAction, DoctorSeverity, ManagedToolId, ToolProgressEvent,
    ToolUpdateStage, format_bytes, format_speed,
};
use gpui::{
    Animation, AnimationExt, AnyElement, Context, MouseButton, SharedString, Window, div,
    ease_in_out, prelude::*, pulsating_between, px, relative,
};

use crate::state::StorageGlobal;
use crate::theme::{
    RADIUS_MD, RADIUS_SM, SP_LG, SP_MD, SP_SM, SP_XL, TEXT_BASE, TEXT_SM, TEXT_XL, TEXT_XS,
    Theme,
};
use crate::ui::icons::{Icon, svg_icon};
use crate::ui::shell::AppShell;
use crate::updater::{AppUpdateState, CURRENT_APP_VERSION};

const FILENAME_TEMPLATES: &[&str] = &[
    "{title} [{quality}].{ext}",
    "{channel} - {title}.{ext}",
    "{title}.{ext}",
];

const VIDEO_QUALITIES: &[&str] = &["4K", "1440p", "1080p", "720p", "480p"];
const AUDIO_FORMATS: &[&str] = &["MP3 320kbps", "M4A", "Opus"];

/// Renders the complete 5-section Settings page inside the Main Stage,
/// switching between a balanced 2-column grid on wide viewports and a single stack when narrow.
pub fn render_settings_view(
    shell: &AppShell,
    theme: Theme,
    window: &Window,
    cx: &mut Context<AppShell>,
) -> impl IntoElement {
    let settings = shell.settings_snapshot(cx);
    let (bridge_status, bridge_testing, sidebar_collapsed, inspector_open) = {
        let nav = shell.nav.read(cx);
        (
            nav.bridge_status.clone(),
            nav.bridge_testing,
            nav.sidebar_collapsed,
            nav.inspector.is_open(),
        )
    };
    let db_path = StorageGlobal::global(cx).db_path();

    let viewport_w = window.viewport_size().width;
    let sidebar_w = if sidebar_collapsed { 64.0 } else { 228.0 };
    let inspector_w = if inspector_open { 340.0 } else { 0.0 };
    let stage_padding = if viewport_w < px(680.0) {
        SP_MD * 2.0
    } else {
        SP_XL * 2.0
    };
    let available_w = viewport_w - px(sidebar_w + inspector_w + stage_padding);
    let two_columns = available_w >= px(920.0);
    let col_w = if two_columns {
        (available_w - px(SP_LG)) * 0.5
    } else {
        available_w
    };
    let is_narrow = col_w < px(500.0);

    let body = if two_columns {
        div()
            .flex()
            .items_start()
            .w_full()
            .min_w_0()
            .gap(px(SP_LG))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(SP_LG))
                    .child(app_updates_section(shell, &settings, is_narrow, theme, cx))
            .child(appearance_section(&settings, is_narrow, theme, cx))
                    .child(performance_section(&settings, is_narrow, theme, cx))
                    .child(storage_section(
                        db_path,
                        &bridge_status,
                        bridge_testing,
                        is_narrow,
                        theme,
                        cx,
                    ))
                    .child(doctor_section(shell, is_narrow, theme, cx)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(SP_LG))
                    .child(app_updates_section(shell, &settings, is_narrow, theme, cx))
                    .child(downloads_section(shell, &settings, is_narrow, theme, cx))
                    .child(engine_section(shell, &settings, is_narrow, theme, cx)),
            )
            .into_any_element()
    } else {
        div()
            .flex()
            .flex_col()
            .w_full()
            .min_w_0()
            .gap(px(SP_LG))
            .child(app_updates_section(shell, &settings, is_narrow, theme, cx))
            .child(appearance_section(&settings, is_narrow, theme, cx))
            .child(downloads_section(shell, &settings, is_narrow, theme, cx))
            .child(performance_section(&settings, is_narrow, theme, cx))
            .child(engine_section(shell, &settings, is_narrow, theme, cx))
            .child(storage_section(
                db_path,
                &bridge_status,
                bridge_testing,
                is_narrow,
                theme,
                cx,
            ))
            .child(doctor_section(shell, is_narrow, theme, cx))
            .into_any_element()
    };

    div()
        .flex()
        .flex_col()
        .w_full()
        .when(!two_columns, |el| el.max_w(px(860.0)))
        .min_w_0()
        .gap(px(SP_LG))
        .pb(px(SP_XL))
        // Page Header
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
                        .flex_col()
                        .min_w_0()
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
                                .child("Preferences save automatically to local SQLite storage."),
                        ),
                )
                .child(action_button(
                    "btn-header-reset-settings",
                    "Reset Defaults",
                    Icon::Refresh,
                    true,
                    theme,
                    cx.listener(|this, _, _, cx| {
                        this.reset_settings_to_defaults(cx);
                    }),
                )),
        )
        .child(body)
}

fn appearance_section(
    settings: &AppSettings,
    is_narrow: bool,
    theme: Theme,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    section_card(
        Icon::Sliders,
        "Appearance & Behavior",
        theme,
        vec![
            setting_row(
                "Color Theme",
                "Switch between Dark Mode and Light Mode.",
                is_narrow,
                theme,
                div()
                    .flex()
                    .items_center()
                    .flex_shrink_0()
                    .p(px(3.0))
                    .gap(px(3.0))
                    .rounded(px(RADIUS_SM + 2.0))
                    .bg(theme.surface_bg)
                    .border_1()
                    .border_color(theme.border)
                    .child(segmented_choice(
                        "set-theme-dark",
                        "Dark",
                        Icon::Moon,
                        settings.dark_mode,
                        theme,
                        cx.listener(|this, _, _, cx| {
                            this.apply_dark_mode(true, cx);
                        }),
                    ))
                    .child(segmented_choice(
                        "set-theme-light",
                        "Light",
                        Icon::Sun,
                        !settings.dark_mode,
                        theme,
                        cx.listener(|this, _, _, cx| {
                            this.apply_dark_mode(false, cx);
                        }),
                    ))
                    .into_any_element(),
            ),
            setting_row(
                "Clipboard Monitoring",
                "Detect copied media URLs automatically for quick routing.",
                is_narrow,
                theme,
                toggle_switch(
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
            setting_row(
                "One-Click Download",
                "Skip the Format Picker and queue immediately using your default quality.",
                is_narrow,
                theme,
                toggle_switch(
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
    )
    .into_any_element()
}

fn downloads_section(
    shell: &AppShell,
    settings: &AppSettings,
    is_narrow: bool,
    theme: Theme,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    section_card(
        Icon::Download,
        "Downloads & Output",
        theme,
        vec![
            // Download Folder Path + Apply Button
            stacked_setting_block(
                "Download Folder",
                "Destination directory for downloaded media files (created automatically if missing).",
                theme,
                div()
                    .flex()
                    .items_center()
                    .w_full()
                    .min_w_0()
                    .gap(px(SP_SM))
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_w_0()
                            .child(shell.download_dir_input.clone()),
                    )
                    .child(
                        div()
                            .id("btn-apply-download-dir")
                            .flex_shrink_0()
                            .px(px(SP_MD))
                            .h(px(34.0))
                            .flex()
                            .items_center()
                            .gap(px(6.0))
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
                            .child(svg_icon(Icon::Check, 13.0, theme.accent_text))
                            .child("Apply"),
                    )
                    .into_any_element(),
            ),
            // Filename Template Presets
            stacked_setting_block(
                "Filename Template",
                "Token pattern used when naming saved video and audio files.",
                theme,
                {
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
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(6.0))
                        .children(pills)
                        .into_any_element()
                },
            ),
            // Default Video Quality Selector
            setting_row(
                "Default Video Quality",
                "Preferred resolution for one-click downloads and picker defaults.",
                is_narrow,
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
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(6.0))
                        .children(pills)
                        .into_any_element()
                },
            ),
            // Default Audio Format Selector
            setting_row(
                "Default Audio Format",
                "Preferred container and bitrate for audio-only downloads.",
                is_narrow,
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
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(6.0))
                        .children(pills)
                        .into_any_element()
                },
            ),
            // Auto-Mux FFmpeg Toggle
            setting_row(
                "Auto-Mux Streams",
                "Merge adaptive DASH/HLS video and audio streams automatically with FFmpeg.",
                is_narrow,
                theme,
                toggle_switch(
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
    )
    .into_any_element()
}

fn performance_section(
    settings: &AppSettings,
    is_narrow: bool,
    theme: Theme,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    section_card(
        Icon::Cpu,
        "Performance",
        theme,
        vec![
            setting_row(
                "Concurrent Downloads",
                "Maximum simultaneous active jobs (1–8).",
                is_narrow,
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
                "Threads per Download",
                "Parallel HTTP range connections per active job (1–16).",
                is_narrow,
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
    )
    .into_any_element()
}

fn app_updates_section(
    shell: &AppShell,
    settings: &AppSettings,
    is_narrow: bool,
    theme: Theme,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let (status_desc, btn_label, is_primary, is_busy) = match &shell.app_update {
        AppUpdateState::Idle => (
            format!("Current version v{CURRENT_APP_VERSION}"),
            "Check for Updates".to_string(),
            false,
            false,
        ),
        AppUpdateState::Checking => (
            "Checking GitHub Releases...".to_string(),
            "Checking...".to_string(),
            false,
            true,
        ),
        AppUpdateState::UpToDate => (
            format!("Up to date (v{CURRENT_APP_VERSION})"),
            "Check Again".to_string(),
            false,
            false,
        ),
        AppUpdateState::Available(info) => (
            format!("Update available: v{} ({})", info.version, info.asset_name),
            format!("Update to v{}", info.version),
            true,
            false,
        ),
        AppUpdateState::Downloading {
            downloaded_bytes,
            total_bytes,
        } => {
            let pct = total_bytes
                .filter(|&t| t > 0)
                .map(|t| format!("{}%", ((*downloaded_bytes as f64 / t as f64) * 100.0).round() as u32))
                .unwrap_or_else(|| format!("{} KB", downloaded_bytes / 1024));
            (
                format!("Downloading app update ({pct})..."),
                "Downloading...".to_string(),
                true,
                true,
            )
        }
        AppUpdateState::ReadyToRestart(_) => (
            "Update downloaded and staged!".to_string(),
            "Restart & Apply".to_string(),
            true,
            false,
        ),
        AppUpdateState::Error(err) => (
            format!("Update check error: {err}"),
            "Retry Check".to_string(),
            false,
            false,
        ),
    };

    let mode = match &shell.app_update {
        AppUpdateState::Available(_) => 1,
        AppUpdateState::ReadyToRestart(_) => 2,
        _ => 0,
    };

    section_card(
        Icon::Refresh,
        "App Updates & Auto-Update",
        theme,
        vec![
            setting_row(
                "MediaHub Desktop",
                &status_desc,
                is_narrow,
                theme,
                div()
                    .id("btn-app-update-action")
                    .h(px(32.0))
                    .px(px(14.0))
                    .rounded(px(RADIUS_SM))
                    .bg(if is_primary {
                        theme.accent
                    } else {
                        theme.surface_bg
                    })
                    .border_1()
                    .border_color(if is_primary {
                        theme.accent
                    } else {
                        theme.border
                    })
                    .hover(move |s| {
                        s.bg(if is_primary {
                            theme.accent_hover
                        } else {
                            theme.card_hover_bg
                        })
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_size(px(TEXT_XS))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(if is_primary {
                        theme.accent_text
                    } else {
                        theme.text_primary
                    })
                    .when(!is_busy, |el| {
                        el.on_click(cx.listener(move |this, _, _, cx| match mode {
                            1 => this.install_app_update(cx),
                            2 => this.restart_after_update(cx),
                            _ => this.check_app_update(true, cx),
                        }))
                    })
                    .child(btn_label)
                    .into_any_element(),
            ),
            setting_row(
                "Auto-Check Updates on Startup",
                "Check GitHub Releases, yt-dlp, FFmpeg, Deno & BotGuard automatically on launch.",
                is_narrow,
                theme,
                toggle_switch(
                    "set-auto-check-updates",
                    settings.auto_check_updates,
                    theme,
                    cx.listener(|this, _, _, cx| {
                        this.mutate_and_save_settings(
                            |s| s.auto_check_updates = !s.auto_check_updates,
                            "Update preference saved",
                            cx,
                        );
                    }),
                )
                .into_any_element(),
            ),
            setting_row(
                "Auto-Update Media Engines",
                "Automatically update yt-dlp, Deno & BotGuard in the background when newer versions exist.",
                is_narrow,
                theme,
                toggle_switch(
                    "set-auto-update-tools",
                    settings.auto_update_tools,
                    theme,
                    cx.listener(|this, _, _, cx| {
                        this.mutate_and_save_settings(
                            |s| s.auto_update_tools = !s.auto_update_tools,
                            "Engine auto-update preference saved",
                            cx,
                        );
                    }),
                )
                .into_any_element(),
            ),
            setting_row(
                "Welcome & Setup Tour",
                "Replay the first-run engine check, app basics, and Universal Browser guide.",
                is_narrow,
                theme,
                div()
                    .id("btn-replay-onboarding")
                    .h(px(32.0))
                    .px(px(14.0))
                    .rounded(px(RADIUS_SM))
                    .bg(theme.surface_bg)
                    .border_1()
                    .border_color(theme.border)
                    .hover(move |s| s.bg(theme.card_hover_bg))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_size(px(TEXT_XS))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.onboarding_step = Some(1);
                        cx.notify();
                    }))
                    .child("Show Welcome Tour")
                    .into_any_element(),
            ),
        ],
    )
    .into_any_element()
}

fn engine_section(
    shell: &AppShell,
    settings: &AppSettings,
    is_narrow: bool,
    theme: Theme,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let any_busy = shell.any_tool_busy();

    let ytdlp_installed = shell.engine_status.ytdlp_path.is_some();
    let ytdlp_badge = match &shell.engine_status.ytdlp_version {
        Some(ver) if ytdlp_installed => format!("v{ver}"),
        _ if ytdlp_installed => "Installed".to_string(),
        _ => "Not Installed".to_string(),
    };

    let ffmpeg_installed = shell.ffmpeg_status.path.is_some();
    let ffmpeg_badge = match &shell.ffmpeg_status.version {
        Some(ver) if ffmpeg_installed => format!("v{ver}"),
        _ if ffmpeg_installed => "Installed".to_string(),
        _ => "Not Installed".to_string(),
    };

    let deno_installed = shell.engine_status.deno_path.is_some();
    let deno_badge = match (&shell.engine_status.deno_version, &shell.engine_status.js_runtime) {
        (Some(ver), _) if deno_installed => format!("v{ver}"),
        _ if deno_installed => "Installed".to_string(),
        (_, Some((name, _))) => format!("PATH ({name})"),
        _ => "Missing".to_string(),
    };

    let botguard_installed = shell.engine_status.botguard_path.is_some();
    let botguard_badge = match &shell.engine_status.botguard_version {
        Some(ver) if botguard_installed => ver.clone(),
        _ if botguard_installed => "Detected".to_string(),
        _ => "Not Found".to_string(),
    };

    let missing_count = [
        ytdlp_installed,
        ffmpeg_installed,
        deno_installed,
        botguard_installed,
    ]
    .into_iter()
    .filter(|&ok| !ok)
    .count();

    let batch_label = if shell.batch_updating_tools {
        "Updating All..."
    } else if missing_count > 0 {
        "Install Missing"
    } else {
        "Update All"
    };

    section_card(
        Icon::Globe,
        "Extraction Engine & Libraries",
        theme,
        vec![
            setting_row(
                "Automatic yt-dlp Fallback",
                "Browse fast via RustyPipe and escalate to yt-dlp -J for stream URLs & 403 recovery.",
                is_narrow,
                theme,
                toggle_switch(
                    "set-ytdlp-fallback",
                    settings.enable_ytdlp_fallback,
                    theme,
                    cx.listener(|this, _, _, cx| {
                        this.mutate_and_save_settings(
                            |s| s.enable_ytdlp_fallback = !s.enable_ytdlp_fallback,
                            "Settings saved",
                            cx,
                        );
                    }),
                )
                .into_any_element(),
            ),
            // Engine overview + batch & check-updates actions
            setting_row(
                "Managed Runtime Libraries",
                &format!(
                    "Stored in {} (RustyPipe Primary active).",
                    shell.engine_status.managed_bin_dir.display()
                ),
                is_narrow,
                theme,
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(SP_SM))
                    .child(status_badge("RustyPipe: Primary", true, theme))
                    .child(
                        div()
                            .id("btn-tools-check-updates")
                            .flex_shrink_0()
                            .px(px(SP_MD))
                            .h(px(32.0))
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .rounded(px(RADIUS_SM))
                            .bg(theme.surface_bg)
                            .border_1()
                            .border_color(theme.border)
                            .hover(move |s| {
                                if any_busy {
                                    s.bg(theme.surface_bg)
                                } else {
                                    s.bg(theme.card_hover_bg)
                                }
                            })
                            .cursor_pointer()
                            .text_size(px(TEXT_XS))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(if any_busy {
                                theme.text_muted
                            } else {
                                theme.text_primary
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.check_for_tool_updates(cx);
                                }),
                            )
                            .child(svg_icon(
                                Icon::Refresh,
                                12.0,
                                if any_busy {
                                    theme.text_muted
                                } else {
                                    theme.text_primary
                                },
                            ))
                            .child(if shell.checking_tool_updates {
                                "Checking..."
                            } else {
                                "Check Updates"
                            }),
                    )
                    .child(
                        div()
                            .id("btn-tools-batch-update")
                            .flex_shrink_0()
                            .px(px(SP_MD))
                            .h(px(32.0))
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .rounded(px(RADIUS_SM))
                            .bg(if any_busy {
                                theme.card_hover_bg
                            } else {
                                theme.accent
                            })
                            .hover(move |s| {
                                if any_busy {
                                    s.bg(theme.card_hover_bg)
                                } else {
                                    s.bg(theme.accent_hover)
                                }
                            })
                            .cursor_pointer()
                            .text_size(px(TEXT_XS))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(if any_busy {
                                theme.text_secondary
                            } else {
                                theme.accent_text
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.install_missing_or_update_all_tools(cx);
                                }),
                            )
                            .child(svg_icon(
                                if missing_count > 0 {
                                    Icon::Download
                                } else {
                                    Icon::Refresh
                                },
                                12.0,
                                if any_busy {
                                    theme.text_secondary
                                } else {
                                    theme.accent_text
                                },
                            ))
                            .child(batch_label),
                    )
                    .into_any_element(),
            ),
            render_library_row(
                ManagedToolId::YtDlp,
                "yt-dlp",
                "Stream extraction fallback & HTTP 403 recovery.",
                ytdlp_installed,
                shell.engine_status.ytdlp_is_managed,
                &ytdlp_badge,
                shell.engine_status.ytdlp_version.as_deref(),
                shell.latest_tool_versions.get(&ManagedToolId::YtDlp).map(String::as_str),
                shell.tool_progress.get(&ManagedToolId::YtDlp),
                shell.batch_updating_tools,
                is_narrow,
                theme,
                cx,
            ),
            render_library_row(
                ManagedToolId::Ffmpeg,
                "FFmpeg",
                "Muxes adaptive DASH video/audio, HLS remuxing, and MP3 conversion.",
                ffmpeg_installed,
                shell.ffmpeg_status.is_managed,
                &ffmpeg_badge,
                shell.ffmpeg_status.version.as_deref(),
                shell.latest_tool_versions.get(&ManagedToolId::Ffmpeg).map(String::as_str),
                shell.tool_progress.get(&ManagedToolId::Ffmpeg),
                shell.batch_updating_tools,
                is_narrow,
                theme,
                cx,
            ),
            render_library_row(
                ManagedToolId::Deno,
                "Deno (JS Runtime)",
                "Solves YouTube n-challenges for full-speed yt-dlp stream extraction.",
                deno_installed,
                shell.engine_status.deno_is_managed,
                &deno_badge,
                shell.engine_status.deno_version.as_deref(),
                shell.latest_tool_versions.get(&ManagedToolId::Deno).map(String::as_str),
                shell.tool_progress.get(&ManagedToolId::Deno),
                shell.batch_updating_tools,
                is_narrow,
                theme,
                cx,
            ),
            render_library_row(
                ManagedToolId::BotGuard,
                "rustypipe-botguard",
                "Generates PO tokens for native Rust RustyPipe extraction.",
                botguard_installed,
                shell.engine_status.botguard_is_managed,
                &botguard_badge,
                shell.engine_status.botguard_version.as_deref(),
                shell.latest_tool_versions.get(&ManagedToolId::BotGuard).map(String::as_str),
                shell.tool_progress.get(&ManagedToolId::BotGuard),
                shell.batch_updating_tools,
                is_narrow,
                theme,
                cx,
            ),
        ],
    )
    .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_library_row(
    tool: ManagedToolId,
    title: &'static str,
    description: &'static str,
    installed: bool,
    is_managed: bool,
    badge_text: &str,
    local_version: Option<&str>,
    remote_version: Option<&str>,
    progress: Option<&ToolProgressEvent>,
    batch_busy: bool,
    is_narrow: bool,
    theme: Theme,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let is_active = progress.map(ToolProgressEvent::is_active).unwrap_or(false);
    let disabled = is_active || batch_busy;

    let update_available = if installed {
        match (local_version, remote_version) {
            (Some(l), Some(r)) => !core_youtube::versions_match(l, r) && !r.starts_with(l),
            _ => false,
        }
    } else {
        false
    };

    let btn_label = if is_active {
        match progress.map(|p| &p.stage) {
            Some(ToolUpdateStage::CheckingVersion) => "Checking...",
            Some(ToolUpdateStage::Downloading { .. }) => "Downloading...",
            Some(ToolUpdateStage::Extracting) => "Extracting...",
            Some(ToolUpdateStage::Verifying) => "Verifying...",
            _ => "Working...",
        }
    } else if is_managed || installed {
        "Update"
    } else {
        "Install"
    };

    let btn_id = SharedString::from(format!("btn-tool-{}", title));

    let header_row = setting_row(
        title,
        description,
        is_narrow,
        theme,
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(SP_SM))
            .child(status_badge(
                badge_text,
                installed || badge_text.starts_with("PATH"),
                theme,
            ))
            .when(update_available, |el| {
                let tag = remote_version.unwrap_or("new");
                el.child(
                    div()
                        .px(px(8.0))
                        .py(px(4.0))
                        .rounded(px(999.0))
                        .bg(theme.surface_bg)
                        .border_1()
                        .border_color(theme.status_warning)
                        .text_size(px(TEXT_XS))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(theme.status_warning)
                        .child(format!("Update {tag}")),
                )
            })
            .child(
                div()
                    .id(btn_id)
                    .flex_shrink_0()
                    .px(px(SP_MD))
                    .h(px(30.0))
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .rounded(px(RADIUS_SM))
                    .bg(if disabled {
                        theme.card_hover_bg
                    } else if !is_managed && !installed || update_available {
                        theme.accent
                    } else {
                        theme.surface_bg
                    })
                    .border_1()
                    .border_color(if disabled || ((is_managed || installed) && !update_available) {
                        theme.border
                    } else {
                        theme.accent
                    })
                    .hover(move |s| {
                        if disabled {
                            s.bg(theme.card_hover_bg)
                        } else if !is_managed && !installed || update_available {
                            s.bg(theme.accent_hover)
                        } else {
                            s.bg(theme.card_hover_bg)
                        }
                    })
                    .cursor_pointer()
                    .text_size(px(TEXT_XS))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(if disabled {
                        theme.text_muted
                    } else if !is_managed && !installed || update_available {
                        theme.accent_text
                    } else {
                        theme.text_primary
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.install_or_update_tool(tool, cx);
                        }),
                    )
                    .child(svg_icon(
                        if is_managed || installed {
                            Icon::Refresh
                        } else {
                            Icon::Download
                        },
                        12.0,
                        if disabled {
                            theme.text_muted
                        } else if !is_managed && !installed || update_available {
                            theme.accent_text
                        } else {
                            theme.text_primary
                        },
                    ))
                    .child(btn_label),
            )
            .into_any_element(),
    );

    let mut wrapper = div().flex().flex_col().w_full().min_w_0().gap(px(SP_SM)).child(header_row);

    if let Some(ev) = progress {
        wrapper = wrapper.child(render_tool_progress_strip(ev, theme));
    }

    wrapper.into_any_element()
}

fn render_tool_progress_strip(ev: &ToolProgressEvent, theme: Theme) -> AnyElement {
    match &ev.stage {
        ToolUpdateStage::Failed(err) => div()
            .w_full()
            .px(px(SP_SM))
            .py(px(6.0))
            .rounded(px(RADIUS_SM))
            .bg(theme.surface_bg)
            .border_1()
            .border_color(theme.status_error)
            .text_size(px(TEXT_XS))
            .text_color(theme.status_error)
            .child(format!("Error: {err}"))
            .into_any_element(),
        ToolUpdateStage::UpToDate { version } => {
            let ver = version.as_deref().unwrap_or("latest");
            div()
                .w_full()
                .text_size(px(TEXT_XS))
                .text_color(theme.status_active)
                .child(format!("Already up to date ({ver})"))
                .into_any_element()
        }
        ToolUpdateStage::Completed { version } => {
            let ver = version.as_deref().unwrap_or("ready");
            div()
                .w_full()
                .text_size(px(TEXT_XS))
                .text_color(theme.status_active)
                .child(format!("Installed & verified ({ver})"))
                .into_any_element()
        }
        active_stage => {
            let status_text = match active_stage {
                ToolUpdateStage::CheckingVersion => "Checking latest release...".to_string(),
                ToolUpdateStage::Downloading {
                    downloaded_bytes,
                    total_bytes: Some(total),
                    speed_bytes_per_sec,
                } if *total > 0 => {
                    let pct = ((*downloaded_bytes as f64 / *total as f64) * 100.0).round() as u32;
                    let mut parts = vec![
                        format!("{pct}%"),
                        format!("{} / {}", format_bytes(*downloaded_bytes), format_bytes(*total)),
                    ];
                    if *speed_bytes_per_sec > 0 {
                        parts.push(format_speed(*speed_bytes_per_sec));
                    }
                    parts.join("  ·  ")
                }
                ToolUpdateStage::Downloading {
                    downloaded_bytes,
                    speed_bytes_per_sec,
                    ..
                } => {
                    if *speed_bytes_per_sec > 0 {
                        format!(
                            "Downloading {}  ·  {}",
                            format_bytes(*downloaded_bytes),
                            format_speed(*speed_bytes_per_sec)
                        )
                    } else {
                        format!("Downloading {}...", format_bytes(*downloaded_bytes))
                    }
                }
                ToolUpdateStage::Extracting => "Extracting archive...".to_string(),
                ToolUpdateStage::Verifying => "Verifying binary...".to_string(),
                _ => String::new(),
            };

            let bar_fill = match ev.progress_ratio() {
                Some(ratio) => div()
                    .h_full()
                    .w(relative(ratio))
                    .rounded(px(999.0))
                    .bg(theme.accent)
                    .into_any_element(),
                None => {
                    let pulse_id = SharedString::from(format!("tool-pulse-{:?}", ev.tool));
                    div()
                        .h_full()
                        .w(relative(0.45))
                        .rounded(px(999.0))
                        .bg(theme.accent)
                        .with_animation(
                            pulse_id,
                            Animation::new(Duration::from_millis(900))
                                .repeat()
                                .with_easing(pulsating_between(0.35, 0.95)),
                            |el, delta| el.opacity(delta),
                        )
                        .into_any_element()
                }
            };

            div()
                .flex()
                .flex_col()
                .w_full()
                .gap(px(5.0))
                .child(
                    div()
                        .text_size(px(TEXT_XS))
                        .text_color(theme.text_secondary)
                        .child(status_text),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(6.0))
                        .rounded(px(999.0))
                        .bg(theme.surface_bg)
                        .overflow_hidden()
                        .child(bar_fill),
                )
                .into_any_element()
        }
    }
}

fn storage_section(
    db_path: String,
    bridge_status: &str,
    bridge_testing: bool,
    is_narrow: bool,
    theme: Theme,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    section_card(
        Icon::Database,
        "Storage & Maintenance",
        theme,
        vec![
            // SQLite Database Path
            stacked_setting_block(
                "SQLite Database",
                "Local file storing your downloads, library, subscriptions, and settings.",
                theme,
                div()
                    .w_full()
                    .min_w_0()
                    .overflow_hidden()
                    .px(px(SP_MD))
                    .py(px(SP_SM))
                    .rounded(px(RADIUS_SM))
                    .bg(theme.surface_bg)
                    .border_1()
                    .border_color(theme.border)
                    .text_size(px(TEXT_XS))
                    .text_color(theme.text_muted)
                    .child(db_path)
                    .into_any_element(),
            ),
            // Maintenance Buttons
            setting_row(
                "Local Data Cleanup",
                "Clear completed download entries or wipe local watch history.",
                is_narrow,
                theme,
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(SP_SM))
                    .child(action_button(
                        "btn-maint-clear-completed",
                        "Clear Downloads",
                        Icon::Trash,
                        false,
                        theme,
                        cx.listener(|this, _, _, cx| {
                            this.clear_completed_downloads(cx);
                        }),
                    ))
                    .child(action_button(
                        "btn-maint-clear-history",
                        "Clear History",
                        Icon::Trash,
                        false,
                        theme,
                        cx.listener(|this, _, _, cx| {
                            this.clear_watch_history(cx);
                        }),
                    ))
                    .into_any_element(),
            ),
            // Runtime Diagnostics
            setting_row(
                "Runtime Diagnostics",
                bridge_status,
                is_narrow,
                theme,
                action_button(
                    "btn-settings-tokio-test",
                    if bridge_testing {
                        "Running..."
                    } else {
                        "Run Async Test"
                    },
                    Icon::Refresh,
                    false,
                    theme,
                    cx.listener(|this, _, _, cx| {
                        this.trigger_tokio_smoke_test(cx);
                    }),
                )
                .into_any_element(),
            ),
        ],
    )
    .into_any_element()
}

fn doctor_section(
    shell: &AppShell,
    is_narrow: bool,
    theme: Theme,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let running = shell.doctor_running;

    let summary_text = if running {
        "Inspecting libraries, directories, SQLite storage, and network...".to_string()
    } else if let Some(ref report) = shell.doctor_report {
        format!(
            "{} passed  ·  {} warning(s)  ·  {} failed",
            report.pass_count, report.warn_count, report.fail_count
        )
    } else {
        "Run diagnostics to verify libraries, writable paths, database, and network.".to_string()
    };

    let mut rows: Vec<AnyElement> = vec![setting_row(
        "Health Checkup",
        &summary_text,
        is_narrow,
        theme,
        action_button(
            "btn-run-doctor",
            if running { "Running..." } else { "Run Doctor" },
            Icon::ShieldCheck,
            true,
            theme,
            cx.listener(|this, _, _, cx| {
                this.run_doctor(cx);
            }),
        )
        .into_any_element(),
    )];

    if let Some(ref report) = shell.doctor_report {
        for check in &report.checks {
            let (badge_label, badge_color) = match check.status {
                DoctorSeverity::Pass => ("PASS", theme.status_active),
                DoctorSeverity::Warn => ("WARN", theme.status_warning),
                DoctorSeverity::Fail => ("FAIL", theme.status_error),
            };

            let fix_action = check.fix_action;
            let fix_label = match fix_action {
                DoctorFixAction::None => None,
                DoctorFixAction::InstallTool(_) => Some("Install"),
                DoctorFixAction::CreateDownloadDir => Some("Create"),
                DoctorFixAction::CleanStaleParts => Some("Clean"),
            };

            let mut right = div()
                .flex()
                .items_center()
                .gap(px(SP_SM))
                .child(
                    div()
                        .px(px(8.0))
                        .py(px(3.0))
                        .rounded(px(999.0))
                        .bg(theme.surface_bg)
                        .border_1()
                        .border_color(badge_color)
                        .text_size(px(TEXT_XS))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(badge_color)
                        .child(badge_label),
                );

            if let Some(label) = fix_label {
                let fix_id = SharedString::from(format!("btn-doc-fix-{}", check.id));
                right = right.child(
                    div()
                        .id(fix_id)
                        .flex_shrink_0()
                        .px(px(SP_SM + 2.0))
                        .h(px(26.0))
                        .flex()
                        .items_center()
                        .rounded(px(RADIUS_SM))
                        .bg(theme.accent)
                        .hover(|s| s.bg(theme.accent_hover))
                        .cursor_pointer()
                        .text_size(px(TEXT_XS))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(theme.accent_text)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.apply_doctor_fix(fix_action, cx);
                            }),
                        )
                        .child(label),
                );
            }

            let desc = match &check.detail {
                Some(d) => format!("{} — {}", check.summary, d),
                None => check.summary.clone(),
            };

            rows.push(setting_row(
                check.title,
                &desc,
                is_narrow,
                theme,
                right.into_any_element(),
            ));
        }
    }

    section_card(Icon::ShieldCheck, "System Doctor", theme, rows).into_any_element()
}

fn section_card(
    icon: Icon,
    title: &'static str,
    theme: Theme,
    rows: Vec<AnyElement>,
) -> impl IntoElement {
    let mut card = div()
        .flex()
        .flex_col()
        .w_full()
        .min_w_0()
        .rounded(px(RADIUS_MD))
        .bg(theme.card_bg)
        .border_1()
        .border_color(theme.border)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(SP_SM))
                .px(px(SP_LG))
                .py(px(SP_MD))
                .border_b_1()
                .border_color(theme.border)
                .child(svg_icon(icon, 15.0, theme.accent))
                .child(
                    div()
                        .text_size(px(TEXT_BASE))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(theme.text_primary)
                        .child(title),
                ),
        );

    let total = rows.len();
    let mut body = div().flex().flex_col().w_full().min_w_0().px(px(SP_LG));
    for (idx, row) in rows.into_iter().enumerate() {
        let is_last = idx + 1 == total;
        body = body.child(
            div()
                .w_full()
                .min_w_0()
                .py(px(SP_MD))
                .when(!is_last, |el| el.border_b_1().border_color(theme.border))
                .child(row),
        );
    }

    card = card.child(body);
    card
}

fn setting_row(
    title: &str,
    description: &str,
    is_narrow: bool,
    theme: Theme,
    control: AnyElement,
) -> AnyElement {
    let label_block = div()
        .flex()
        .flex_col()
        .min_w_0()
        .when(!is_narrow, |el| el.flex_1())
        .gap(px(3.0))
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
        );

    let container = if is_narrow {
        div()
            .flex()
            .flex_col()
            .items_start()
            .w_full()
            .min_w_0()
            .gap(px(SP_SM))
    } else {
        div()
            .flex()
            .items_center()
            .justify_between()
            .w_full()
            .min_w_0()
            .gap(px(SP_LG))
    };

    container
        .child(label_block)
        .child(
            div()
                .flex()
                .items_center()
                .flex_shrink_0()
                .max_w_full()
                .child(control),
        )
        .into_any_element()
}

fn stacked_setting_block(
    title: &str,
    description: &str,
    theme: Theme,
    control: AnyElement,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .w_full()
        .min_w_0()
        .gap(px(SP_SM))
        .child(
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .gap(px(3.0))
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

fn segmented_choice(
    id: &'static str,
    label: &str,
    icon: Icon,
    selected: bool,
    theme: Theme,
    on_click: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .px(px(10.0))
        .h(px(26.0))
        .flex()
        .items_center()
        .gap(px(5.0))
        .rounded(px(RADIUS_SM - 1.0))
        .bg(if selected {
            theme.accent
        } else {
            gpui::transparent_black()
        })
        .hover(move |s| {
            if selected {
                s.bg(theme.accent_hover)
            } else {
                s.bg(theme.card_hover_bg)
            }
        })
        .cursor_pointer()
        .text_size(px(TEXT_XS + 1.0))
        .font_weight(if selected {
            gpui::FontWeight::SEMIBOLD
        } else {
            gpui::FontWeight::MEDIUM
        })
        .text_color(if selected {
            theme.accent_text
        } else {
            theme.text_secondary
        })
        .on_mouse_down(MouseButton::Left, on_click)
        .child(svg_icon(
            icon,
            12.0,
            if selected {
                theme.accent_text
            } else {
                theme.text_secondary
            },
        ))
        .child(label.to_string())
}

fn pill_choice(
    id: impl Into<SharedString>,
    label: &str,
    selected: bool,
    theme: Theme,
    on_click: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id.into())
        .flex_shrink_0()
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
        .hover(move |s| {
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

fn toggle_switch(
    id: &'static str,
    enabled: bool,
    theme: Theme,
    on_click: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let knob_from = if enabled { 0.0 } else { 16.0 };
    let knob_to = if enabled { 16.0 } else { 0.0 };

    div()
        .id(id)
        .flex_shrink_0()
        .w(px(38.0))
        .h(px(22.0))
        .p(px(2.0))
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
        .flex()
        .items_center()
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, on_click)
        .child(
            div()
                .w(px(16.0))
                .h(px(16.0))
                .rounded(px(999.0))
                .bg(if enabled {
                    theme.accent_text
                } else {
                    theme.text_secondary
                })
                .with_animation(
                    SharedString::from(format!("{id}-knob-{}", enabled as u8)),
                    Animation::new(Duration::from_millis(180)).with_easing(ease_in_out),
                    move |el, delta| {
                        let x = knob_from + (knob_to - knob_from) * delta;
                        el.ml(px(x))
                    },
                ),
        )
}

#[allow(clippy::too_many_arguments)]
fn stepper_control(
    id_prefix: &'static str,
    value: u8,
    min: u8,
    max: u8,
    theme: Theme,
    on_dec: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut gpui::App) + 'static,
    on_inc: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .flex_shrink_0()
        .h(px(32.0))
        .rounded(px(RADIUS_SM))
        .bg(theme.surface_bg)
        .border_1()
        .border_color(theme.border)
        .overflow_hidden()
        .child(
            div()
                .id(SharedString::from(format!("{id_prefix}-dec")))
                .w(px(32.0))
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .hover(|s| s.bg(theme.card_hover_bg))
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, on_dec)
                .child(svg_icon(
                    Icon::Minus,
                    12.0,
                    if value <= min {
                        theme.text_muted
                    } else {
                        theme.text_primary
                    },
                )),
        )
        .child(div().w(px(1.0)).h_full().bg(theme.border))
        .child(
            div()
                .w(px(38.0))
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(TEXT_SM + 1.0))
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(theme.text_primary)
                .child(value.to_string()),
        )
        .child(div().w(px(1.0)).h_full().bg(theme.border))
        .child(
            div()
                .id(SharedString::from(format!("{id_prefix}-inc")))
                .w(px(32.0))
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .hover(|s| s.bg(theme.card_hover_bg))
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, on_inc)
                .child(svg_icon(
                    Icon::Plus,
                    12.0,
                    if value >= max {
                        theme.text_muted
                    } else {
                        theme.text_primary
                    },
                )),
        )
}

fn status_badge(label: &str, ok: bool, theme: Theme) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(px(6.0))
        .px(px(10.0))
        .py(px(5.0))
        .rounded(px(RADIUS_SM))
        .bg(theme.surface_bg)
        .border_1()
        .border_color(theme.border)
        .child(
            div()
                .w(px(7.0))
                .h(px(7.0))
                .rounded(px(999.0))
                .bg(if ok {
                    theme.status_active
                } else {
                    theme.text_muted
                }),
        )
        .child(
            div()
                .text_size(px(TEXT_XS))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(if ok {
                    theme.text_primary
                } else {
                    theme.text_muted
                })
                .child(label.to_string()),
        )
}

fn action_button(
    id: &'static str,
    label: &str,
    icon: Icon,
    destructive: bool,
    theme: Theme,
    on_click: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .flex_shrink_0()
        .px(px(SP_MD))
        .h(px(32.0))
        .flex()
        .items_center()
        .gap(px(6.0))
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
        .child(svg_icon(
            icon,
            13.0,
            if destructive {
                theme.status_error
            } else {
                theme.text_secondary
            },
        ))
        .child(label.to_string())
}
