//! Redesigned IDM-style Download Manager view with telemetry strip, media thumbnails,
//! responsive controls, and live progress/speed/ETA cards.

use std::path::Path;
use std::time::Duration;

use core_types::{DownloadStatus, DownloadTask, format_bytes, format_eta, format_speed};
use gpui::{
    Animation, AnimationExt, AnyElement, ClickEvent, Context, ElementId, FontWeight, MouseButton,
    SharedString, Window, div, prelude::*, pulsating_between, px, relative, rgba,
};

use crate::state::{DownloadFilter, ViewMode};
use crate::theme::{
    RADIUS_LG, RADIUS_MD, RADIUS_SM, SP_LG, SP_MD, SP_SM, SP_XS, TEXT_BASE, TEXT_LG, TEXT_SM,
    TEXT_XL, TEXT_XS, Theme,
};
use crate::ui::icons::{Icon, svg_icon};
use crate::ui::shell::AppShell;
use crate::ui::views::{
    ThumbRounding, VideoGridLayout, render_cached_thumbnail, render_cached_thumbnail_rounded,
    render_view_mode_toggle,
};

pub fn render_downloads_view(
    shell: &mut AppShell,
    theme: Theme,
    window: &Window,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let (all_tasks, agg_speed, active_count, queued_count) = {
        let dl_store = shell.downloads.read(cx);
        (
            dl_store.tasks.clone(),
            dl_store.aggregate_speed_bytes_per_sec(),
            dl_store.active_count(),
            dl_store.queued_count(),
        )
    };
    let filter = shell.download_filter;
    let is_narrow = window.viewport_size().width < px(760.0);

    let count_for = |f: DownloadFilter| -> usize {
        all_tasks.iter().filter(|t| matches_filter(t, f)).count()
    };

    let completed_count = count_for(DownloadFilter::Completed);
    let failed_count = count_for(DownloadFilter::Failed);

    let filtered: Vec<DownloadTask> = all_tasks
        .iter()
        .filter(|t| matches_filter(t, filter))
        .cloned()
        .collect();

    // Header + wrap-safe global action controls
    let header = div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(SP_MD))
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
                        .child("Download Manager"),
                )
                .child(
                    div()
                        .text_size(px(TEXT_SM))
                        .text_color(theme.text_secondary)
                        .child(format!(
                            "{} total task(s) · multi-threaded Range + auto-mux pipeline",
                            all_tasks.len()
                        )),
                ),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(SP_SM))
                .child(action_button(
                    "btn-dl-pause-all",
                    Some(Icon::Pause),
                    "Pause All",
                    theme,
                    false,
                    cx.listener(|this, _, _, cx| this.pause_all_downloads(cx)),
                ))
                .child(action_button(
                    "btn-dl-resume-all",
                    Some(Icon::Play),
                    "Resume All",
                    theme,
                    false,
                    cx.listener(|this, _, _, cx| this.resume_all_downloads(cx)),
                ))
                .child(action_button(
                    "btn-dl-clear-done",
                    Some(Icon::Trash),
                    "Clear Completed",
                    theme,
                    false,
                    cx.listener(|this, _, _, cx| this.clear_completed_downloads(cx)),
                ))
                .child(action_button(
                    "btn-dl-open-folder",
                    Some(Icon::Folder),
                    "Open Folder",
                    theme,
                    true,
                    cx.listener(|this, _, _, cx| this.open_downloads_folder(cx)),
                )),
        );

    // Telemetry KPI strip
    let telemetry_strip = div()
        .flex()
        .flex_wrap()
        .gap(px(SP_MD))
        .child(kpi_card(
            "Live Speed",
            format_speed(agg_speed),
            if agg_speed > 0 {
                theme.status_active
            } else {
                theme.text_primary
            },
            theme,
        ))
        .child(kpi_card(
            "Active / Queued",
            format!("{active_count} active · {queued_count} queued"),
            if active_count > 0 {
                theme.accent
            } else {
                theme.text_primary
            },
            theme,
        ))
        .child(kpi_card(
            "Completed",
            completed_count.to_string(),
            theme.text_primary,
            theme,
        ))
        .child(kpi_card(
            "Failed",
            failed_count.to_string(),
            if failed_count > 0 {
                theme.status_error
            } else {
                theme.text_muted
            },
            theme,
        ));

    // Filter pills row
    let mut filter_pills: Vec<AnyElement> = Vec::new();
    for f in DownloadFilter::ALL {
        let is_selected = filter == f;
        let cnt = count_for(f);
        filter_pills.push(
            div()
                .id(SharedString::from(format!("dl-filter-{:?}", f)))
                .px(px(12.0))
                .py(px(6.0))
                .rounded(px(999.0))
                .bg(if is_selected {
                    theme.accent
                } else {
                    theme.card_bg
                })
                .border_1()
                .border_color(if is_selected {
                    theme.accent
                } else {
                    theme.border
                })
                .hover(move |s| {
                    if is_selected {
                        s.bg(theme.accent_hover)
                    } else {
                        s.bg(theme.card_hover_bg)
                    }
                })
                .cursor_pointer()
                .text_size(px(TEXT_XS))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(if is_selected {
                    theme.accent_text
                } else {
                    theme.text_secondary
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.download_filter = f;
                        cx.notify();
                    }),
                )
                .child(format!("{} ({cnt})", f.label()))
                .into_any_element(),
        );
    }

    let filter_bar = div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(SP_SM))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(SP_SM))
                .children(filter_pills),
        )
        .child(render_view_mode_toggle(
            "dl",
            shell.downloads_view_mode,
            |this, next, cx| {
                this.downloads_view_mode = next;
                cx.notify();
            },
            cx,
        ));

    // Task rows / grid
    let body: AnyElement = if filtered.is_empty() {
        div()
            .p(px(28.0))
            .rounded(px(RADIUS_LG))
            .bg(theme.card_bg)
            .border_1()
            .border_color(theme.border)
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .text_size(px(TEXT_LG))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child(if all_tasks.is_empty() {
                        "No downloads yet"
                    } else {
                        "No downloads in this filter"
                    }),
            )
            .child(
                div()
                    .text_size(px(TEXT_SM))
                    .text_color(theme.text_secondary)
                    .child("Pick a video from Home, Search, or paste any direct .mp4 / .m3u8 URL into the Omni-Bar to start downloading."),
            )
            .into_any_element()
    } else {
        let meta: Vec<(Option<u64>, Option<String>)> = {
            let dl_store = shell.downloads.read(cx);
            filtered
                .iter()
                .map(|t| {
                    (
                        dl_store.eta_for(t.id),
                        dl_store.message_for(t.id).map(str::to_string),
                    )
                })
                .collect()
        };

        if shell.downloads_view_mode == ViewMode::Grid {
            let (sidebar_collapsed, inspector_open) = {
                let nav = shell.nav.read(cx);
                (nav.sidebar_collapsed, nav.inspector.is_open())
            };
            let layout =
                VideoGridLayout::from_window(window, sidebar_collapsed, inspector_open, 72.0);
            let pairs: Vec<(DownloadTask, (Option<u64>, Option<String>))> =
                filtered.into_iter().zip(meta).collect();
            let mut rows: Vec<AnyElement> = Vec::new();
            for chunk in pairs.chunks(layout.cols) {
                let mut cols: Vec<AnyElement> = Vec::with_capacity(layout.cols);
                for (task, (eta, status_msg)) in chunk {
                    cols.push(render_download_card(
                        shell,
                        DownloadItemProps {
                            task: task.clone(),
                            eta_secs: *eta,
                            status_msg: status_msg.clone(),
                            is_narrow,
                            theme,
                        },
                        layout.thumb_height,
                        cx,
                    ));
                }
                while cols.len() < layout.cols {
                    cols.push(div().flex_1().min_w_0().into_any_element());
                }
                rows.push(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .gap(px(layout.gap))
                        .children(cols)
                        .into_any_element(),
                );
            }
            div()
                .flex()
                .flex_col()
                .gap(px(layout.gap))
                .children(rows)
                .into_any_element()
        } else {
            let mut rows: Vec<AnyElement> = Vec::with_capacity(filtered.len());
            for (task, (eta, status_msg)) in filtered.into_iter().zip(meta) {
                rows.push(render_download_row(
                    shell,
                    DownloadItemProps {
                        task,
                        eta_secs: eta,
                        status_msg,
                        is_narrow,
                        theme,
                    },
                    cx,
                ));
            }
            div()
                .flex()
                .flex_col()
                .gap(px(SP_MD))
                .children(rows)
                .into_any_element()
        }
    };

    div()
        .flex()
        .flex_col()
        .gap(px(SP_LG))
        .child(header)
        .child(telemetry_strip)
        .child(filter_bar)
        .child(body)
        .into_any_element()
}

fn kpi_card(label: &'static str, value: String, value_color: gpui::Hsla, theme: Theme) -> AnyElement {
    div()
        .flex_1()
        .min_w(px(160.0))
        .px(px(SP_MD))
        .py(px(12.0))
        .rounded(px(RADIUS_MD))
        .bg(theme.card_bg)
        .border_1()
        .border_color(theme.border)
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .text_size(px(TEXT_XS))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(theme.text_muted)
                .child(label),
        )
        .child(
            div()
                .text_size(px(TEXT_BASE))
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(value_color)
                .child(value),
        )
        .into_any_element()
}

fn matches_filter(task: &DownloadTask, filter: DownloadFilter) -> bool {
    match filter {
        DownloadFilter::All => true,
        DownloadFilter::Active => matches!(
            task.status,
            DownloadStatus::Downloading | DownloadStatus::Muxing | DownloadStatus::Paused
        ),
        DownloadFilter::Queued => matches!(task.status, DownloadStatus::Queued),
        DownloadFilter::Completed => matches!(task.status, DownloadStatus::Completed),
        DownloadFilter::Failed => matches!(task.status, DownloadStatus::Failed(_)),
    }
}

pub struct DownloadItemProps {
    pub task: DownloadTask,
    pub eta_secs: Option<u64>,
    pub status_msg: Option<String>,
    pub is_narrow: bool,
    pub theme: Theme,
}

fn clamped_progress(task: &DownloadTask) -> (f32, u32) {
    let raw = task.progress_ratio();
    let ratio = if raw.is_finite() {
        raw.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let pct = (ratio * 100.0).round() as u32;
    (ratio, pct)
}

fn short_file_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| !n.is_empty())
        .unwrap_or(path)
        .to_string()
}

fn build_telemetry(
    task: &DownloadTask,
    eta_secs: Option<u64>,
    status_msg: Option<&str>,
) -> Vec<String> {
    let size_text = match task.total_bytes {
        Some(total) if total > 0 => format!(
            "{} / {}",
            format_bytes(task.bytes_downloaded),
            format_bytes(total)
        ),
        _ => format_bytes(task.bytes_downloaded),
    };

    let mut parts = vec![size_text];
    if matches!(task.status, DownloadStatus::Downloading) {
        if task.speed_bytes_per_sec > 0 {
            parts.push(format_speed(task.speed_bytes_per_sec));
        }
        if let Some(eta) = eta_secs {
            parts.push(format!("ETA {}", format_eta(eta)));
        }
    } else if matches!(task.status, DownloadStatus::Muxing) {
        parts.push(
            status_msg
                .filter(|m| !m.is_empty())
                .unwrap_or("Muxing streams…")
                .to_string(),
        );
    } else if let Some(msg) = status_msg {
        if !msg.is_empty() && !matches!(task.status, DownloadStatus::Failed(_)) {
            parts.push(msg.to_string());
        }
    }
    parts
}

fn play_scrim_circle() -> impl IntoElement {
    div()
        .w(px(40.0))
        .h(px(40.0))
        .rounded_full()
        .bg(rgba(0x0B0E14CC))
        .border_1()
        .border_color(rgba(0xFFFFFF40))
        .flex()
        .items_center()
        .justify_center()
        .pl(px(2.0))
        .child(svg_icon(Icon::Play, 15.0, rgba(0xFFFFFFFF)))
}

fn card_action_btn(
    id: impl Into<ElementId>,
    icon: Icon,
    label: Option<&'static str>,
    primary: bool,
    theme: Theme,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let fg = if primary {
        theme.accent_text
    } else {
        theme.text_secondary
    };

    div()
        .id(id)
        .h(px(28.0))
        .px(px(if label.is_some() { 10.0 } else { 8.0 }))
        .rounded(px(RADIUS_SM))
        .bg(if primary {
            theme.accent
        } else {
            theme.surface_bg
        })
        .border_1()
        .border_color(if primary { theme.accent } else { theme.border })
        .hover(move |s| {
            s.bg(if primary {
                theme.accent_hover
            } else {
                theme.badge_bg
            })
            .text_color(if primary {
                theme.accent_text
            } else {
                theme.text_primary
            })
        })
        .flex()
        .items_center()
        .justify_center()
        .gap(px(5.0))
        .text_size(px(11.0))
        .font_weight(if primary {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .text_color(fg)
        .cursor_pointer()
        .on_click(on_click)
        .child(svg_icon(icon, 12.0, fg))
        .when_some(label, |el, text| el.child(text))
        .into_any_element()
}

pub fn render_download_row(
    shell: &mut AppShell,
    props: DownloadItemProps,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let DownloadItemProps {
        task,
        eta_secs,
        status_msg,
        is_narrow,
        theme,
    } = props;

    let task_id = task.id;
    let (ratio, pct) = clamped_progress(&task);
    let is_downloading = matches!(task.status, DownloadStatus::Downloading);
    let is_muxing = matches!(task.status, DownloadStatus::Muxing);
    let is_completed = matches!(task.status, DownloadStatus::Completed);
    let is_failed = matches!(task.status, DownloadStatus::Failed(_));

    let status_color = match task.status {
        DownloadStatus::Downloading => theme.accent,
        DownloadStatus::Completed => theme.status_active,
        DownloadStatus::Muxing => theme.status_warning,
        DownloadStatus::Paused | DownloadStatus::Queued => theme.text_muted,
        DownloadStatus::Failed(_) => theme.status_error,
    };

    let status_label = if is_failed {
        "Failed".to_string()
    } else {
        task.status.label()
    };

    let failed_reason = match &task.status {
        DownloadStatus::Failed(reason) => Some(reason.clone()),
        _ => None,
    };

    let telemetry = build_telemetry(&task, eta_secs, status_msg.as_deref()).join("  ·  ");
    let file_name = short_file_name(&task.output_path);
    let completed_thumb_path = is_completed.then(|| task.output_path.clone());
    let completed_title_path = is_completed.then(|| task.output_path.clone());

    let mut row_actions: Vec<AnyElement> = Vec::new();
    match task.status {
        DownloadStatus::Downloading | DownloadStatus::Queued => {
            row_actions.push(row_btn(
                SharedString::from(format!("dl-pause-{task_id}")),
                Some(Icon::Pause),
                "Pause",
                theme,
                false,
                cx.listener(move |this, _, _, cx| this.pause_download(task_id, cx)),
            ));
        }
        DownloadStatus::Paused => {
            row_actions.push(row_btn(
                SharedString::from(format!("dl-resume-{task_id}")),
                Some(Icon::Play),
                "Resume",
                theme,
                true,
                cx.listener(move |this, _, _, cx| this.resume_download(task_id, cx)),
            ));
        }
        DownloadStatus::Failed(_) => {
            row_actions.push(row_btn(
                SharedString::from(format!("dl-retry-{task_id}")),
                Some(Icon::Refresh),
                "Retry",
                theme,
                true,
                cx.listener(move |this, _, _, cx| this.resume_download(task_id, cx)),
            ));
        }
        DownloadStatus::Completed => {
            let out_open = task.output_path.clone();
            let out_reveal = task.output_path.clone();
            row_actions.push(row_btn(
                SharedString::from(format!("dl-open-{task_id}")),
                Some(Icon::Play),
                "Open",
                theme,
                true,
                cx.listener(move |this, _, _, cx| this.open_local_file(&out_open, cx)),
            ));
            row_actions.push(row_btn(
                SharedString::from(format!("dl-reveal-{task_id}")),
                Some(Icon::Folder),
                "Folder",
                theme,
                false,
                cx.listener(move |this, _, _, cx| this.reveal_in_folder(&out_reveal, cx)),
            ));
        }
        DownloadStatus::Muxing => {}
    }

    row_actions.push(row_btn(
        SharedString::from(format!("dl-remove-{task_id}")),
        Some(Icon::Trash),
        if is_completed { "Remove" } else { "Cancel" },
        theme,
        false,
        cx.listener(move |this, _, _, cx| this.delete_persisted_download(task_id, cx)),
    ));

    let thumb_w = if is_narrow { 88.0 } else { 116.0 };
    let thumb_h = if is_narrow { 50.0 } else { 65.0 };
    let thumb_inner = match task.thumbnail_url.as_deref() {
        Some(url) if !url.is_empty() => render_cached_thumbnail(shell, url, thumb_h, None, cx),
        _ => div()
            .size_full()
            .bg(theme.thumb_bg)
            .border_1()
            .border_color(theme.border)
            .flex()
            .items_center()
            .justify_center()
            .child(svg_icon(
                if task.is_audio_only {
                    Icon::Music
                } else {
                    Icon::Download
                },
                20.0,
                theme.text_muted,
            ))
            .into_any_element(),
    };

    let thumb_el = div()
        .id(ElementId::Name(format!("dl-row-thumb-{task_id}").into()))
        .w(px(thumb_w))
        .h(px(thumb_h))
        .flex_shrink_0()
        .rounded(px(RADIUS_SM))
        .overflow_hidden()
        .child(thumb_inner)
        .when_some(completed_thumb_path, |el, path| {
            el.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| {
                this.open_local_file(&path, cx);
            }))
        });

    let progress_fill = if is_muxing {
        div()
            .h_full()
            .w_full()
            .rounded(px(999.0))
            .bg(status_color)
            .with_animation(
                ElementId::Name(format!("dl-row-mux-{task_id}").into()),
                Animation::new(Duration::from_millis(1100))
                    .repeat()
                    .with_easing(pulsating_between(0.35, 1.0)),
                |el, delta| el.opacity(delta),
            )
            .into_any_element()
    } else {
        div()
            .h_full()
            .rounded(px(999.0))
            .w(relative(ratio))
            .bg(status_color)
            .into_any_element()
    };

    div()
        .id(ElementId::Name(format!("dl-row-{task_id}").into()))
        .p(px(SP_MD))
        .rounded(px(RADIUS_MD))
        .bg(theme.card_bg)
        .border_1()
        .border_color(theme.border)
        .hover(move |s| s.bg(theme.card_hover_bg))
        .flex()
        .flex_row()
        .items_start()
        .gap(px(SP_MD))
        .child(thumb_el)
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(px(SP_SM))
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
                                .flex_col()
                                .gap(px(4.0))
                                .min_w_0()
                                .flex_1()
                                .child(
                                    div()
                                        .id(ElementId::Name(format!("dl-row-title-{task_id}").into()))
                                        .min_w_0()
                                        .overflow_hidden()
                                        .truncate()
                                        .text_size(px(TEXT_BASE))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme.text_primary)
                                        .when_some(completed_title_path, |el, path| {
                                            el.cursor_pointer()
                                                .hover(move |s| s.text_color(theme.accent))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.open_local_file(&path, cx);
                                                }))
                                        })
                                        .child(task.title),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .px(px(7.0))
                                                .py(px(2.0))
                                                .rounded(px(999.0))
                                                .bg(theme.badge_bg)
                                                .flex()
                                                .items_center()
                                                .gap(px(5.0))
                                                .text_size(px(TEXT_XS))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(status_color)
                                                .when(is_downloading || is_muxing, |el| {
                                                    el.child(
                                                        div()
                                                            .w(px(6.0))
                                                            .h(px(6.0))
                                                            .rounded_full()
                                                            .bg(status_color)
                                                            .with_animation(
                                                                ElementId::Name(
                                                                    format!("dl-row-dot-{task_id}")
                                                                        .into(),
                                                                ),
                                                                Animation::new(
                                                                    Duration::from_millis(1200),
                                                                )
                                                                .repeat()
                                                                .with_easing(pulsating_between(
                                                                    0.35, 1.0,
                                                                )),
                                                                |dot, delta| dot.opacity(delta),
                                                            ),
                                                    )
                                                })
                                                .child(status_label),
                                        )
                                        .child(
                                            div()
                                                .px(px(7.0))
                                                .py(px(2.0))
                                                .rounded(px(4.0))
                                                .bg(theme.surface_bg)
                                                .border_1()
                                                .border_color(theme.border)
                                                .text_size(px(TEXT_XS))
                                                .text_color(theme.text_secondary)
                                                .child(task.format_label),
                                        )
                                        .when(is_downloading && task.active_threads > 0, |el| {
                                            el.child(
                                                div()
                                                    .px(px(6.0))
                                                    .py(px(2.0))
                                                    .rounded(px(4.0))
                                                    .bg(theme.surface_bg)
                                                    .text_size(px(TEXT_XS))
                                                    .text_color(theme.text_muted)
                                                    .child(format!(
                                                        "{} threads",
                                                        task.active_threads
                                                    )),
                                            )
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .flex_shrink_0()
                                .items_center()
                                .gap(px(SP_XS))
                                .children(row_actions),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(SP_SM))
                        .child(
                            div()
                                .flex_1()
                                .h(px(7.0))
                                .rounded(px(999.0))
                                .bg(theme.surface_bg)
                                .overflow_hidden()
                                .child(progress_fill),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .min_w(px(34.0))
                                .text_right()
                                .text_size(px(TEXT_XS))
                                .font_weight(FontWeight::BOLD)
                                .text_color(status_color)
                                .child(if is_muxing {
                                    "MUX".to_string()
                                } else {
                                    format!("{pct}%")
                                }),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(SP_MD))
                        .child(
                            div()
                                .truncate()
                                .text_size(px(TEXT_XS))
                                .text_color(theme.text_secondary)
                                .child(telemetry),
                        )
                        .when(!is_narrow, |el| {
                            el.child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_right()
                                    .overflow_hidden()
                                    .truncate()
                                    .text_size(px(11.0))
                                    .text_color(theme.text_muted)
                                    .child(file_name),
                            )
                        }),
                )
                .when_some(failed_reason, |el, reason| {
                    el.child(
                        div()
                            .max_h(px(54.0))
                            .overflow_hidden()
                            .px(px(8.0))
                            .py(px(5.0))
                            .rounded(px(RADIUS_SM))
                            .bg(theme.surface_bg)
                            .border_1()
                            .border_color(theme.status_error)
                            .text_size(px(TEXT_XS))
                            .line_height(px(16.0))
                            .text_color(theme.status_error)
                            .child(reason),
                    )
                }),
        )
        .into_any_element()
}

pub fn render_download_card(
    shell: &mut AppShell,
    props: DownloadItemProps,
    thumb_height: f32,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let DownloadItemProps {
        task,
        eta_secs,
        status_msg,
        theme,
        ..
    } = props;

    let task_id = task.id;
    let (ratio, pct) = clamped_progress(&task);
    let is_downloading = matches!(task.status, DownloadStatus::Downloading);
    let is_muxing = matches!(task.status, DownloadStatus::Muxing);
    let is_completed = matches!(task.status, DownloadStatus::Completed);
    let is_failed = matches!(task.status, DownloadStatus::Failed(_));

    let status_color = match task.status {
        DownloadStatus::Downloading => theme.accent,
        DownloadStatus::Completed => theme.status_active,
        DownloadStatus::Muxing => theme.status_warning,
        DownloadStatus::Paused | DownloadStatus::Queued => theme.text_muted,
        DownloadStatus::Failed(_) => theme.status_error,
    };

    let status_label = if is_failed {
        "Failed".to_string()
    } else {
        task.status.label()
    };

    let failed_reason = match &task.status {
        DownloadStatus::Failed(reason) => Some(reason.clone()),
        _ => None,
    };

    let telemetry = if is_completed {
        let size = format_bytes(task.total_bytes.unwrap_or(task.bytes_downloaded));
        format!("{}  ·  {}", size, short_file_name(&task.output_path))
    } else {
        build_telemetry(&task, eta_secs, status_msg.as_deref()).join("  ·  ")
    };

    let completed_thumb_path = is_completed.then(|| task.output_path.clone());
    let completed_title_path = is_completed.then(|| task.output_path.clone());
    let thumb_group: SharedString = format!("dl-card-thumb-grp-{task_id}").into();

    let thumb_media = match task.thumbnail_url.as_deref() {
        Some(url) if !url.is_empty() => render_cached_thumbnail_rounded(
            shell,
            url,
            thumb_height,
            None,
            ThumbRounding::Top(RADIUS_LG - 1.0),
            cx,
        ),
        _ => div()
            .w_full()
            .h(px(thumb_height))
            .bg(theme.thumb_bg)
            .flex()
            .items_center()
            .justify_center()
            .child(svg_icon(
                if task.is_audio_only {
                    Icon::Music
                } else {
                    Icon::Download
                },
                28.0,
                theme.text_muted,
            ))
            .into_any_element(),
    };

    let thumb_header = div()
        .id(ElementId::Name(format!("dl-card-thumb-{task_id}").into()))
        .group(thumb_group.clone())
        .relative()
        .w_full()
        .overflow_hidden()
        .child(thumb_media)
        .child(
            div()
                .absolute()
                .top(px(8.0))
                .left(px(8.0))
                .px(px(8.0))
                .py(px(3.0))
                .rounded(px(999.0))
                .bg(rgba(0x0B0E14CC))
                .border_1()
                .border_color(rgba(0xFFFFFF22))
                .flex()
                .items_center()
                .gap(px(5.0))
                .text_size(px(11.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(status_color)
                .child(if is_downloading || is_muxing {
                    div()
                        .w(px(6.0))
                        .h(px(6.0))
                        .rounded_full()
                        .bg(status_color)
                        .with_animation(
                            ElementId::Name(format!("dl-card-dot-{task_id}").into()),
                            Animation::new(Duration::from_millis(1200))
                                .repeat()
                                .with_easing(pulsating_between(0.35, 1.0)),
                            |dot, delta| dot.opacity(delta),
                        )
                        .into_any_element()
                } else {
                    div()
                        .w(px(6.0))
                        .h(px(6.0))
                        .rounded_full()
                        .bg(status_color)
                        .into_any_element()
                })
                .child(status_label),
        )
        .child(
            div()
                .absolute()
                .top(px(8.0))
                .right(px(8.0))
                .px(px(7.0))
                .py(px(3.0))
                .rounded(px(4.0))
                .bg(rgba(0x0B0E14CC))
                .border_1()
                .border_color(rgba(0xFFFFFF22))
                .text_size(px(11.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgba(0xFFFFFFEE))
                .child(task.format_label),
        )
        .when_some(completed_thumb_path, |el, path| {
            el.cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_local_file(&path, cx);
                }))
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .bg(rgba(0x0B0E1455))
                        .flex()
                        .items_center()
                        .justify_center()
                        .opacity(0.0)
                        .group_hover(thumb_group, |s| s.opacity(1.0))
                        .child(play_scrim_circle()),
                )
        });

    let progress_fill = if is_muxing {
        div()
            .h_full()
            .w_full()
            .rounded(px(999.0))
            .bg(status_color)
            .with_animation(
                ElementId::Name(format!("dl-card-mux-{task_id}").into()),
                Animation::new(Duration::from_millis(1100))
                    .repeat()
                    .with_easing(pulsating_between(0.35, 1.0)),
                |el, delta| el.opacity(delta),
            )
            .into_any_element()
    } else {
        div()
            .h_full()
            .rounded(px(999.0))
            .w(relative(ratio))
            .bg(status_color)
            .into_any_element()
    };

    let mut footer_left: Vec<AnyElement> = Vec::new();
    match task.status {
        DownloadStatus::Downloading | DownloadStatus::Queued => {
            footer_left.push(card_action_btn(
                ElementId::Name(format!("dl-card-pause-{task_id}").into()),
                Icon::Pause,
                Some("Pause"),
                false,
                theme,
                cx.listener(move |this, _, _, cx| this.pause_download(task_id, cx)),
            ));
        }
        DownloadStatus::Paused => {
            footer_left.push(card_action_btn(
                ElementId::Name(format!("dl-card-resume-{task_id}").into()),
                Icon::Play,
                Some("Resume"),
                true,
                theme,
                cx.listener(move |this, _, _, cx| this.resume_download(task_id, cx)),
            ));
        }
        DownloadStatus::Failed(_) => {
            footer_left.push(card_action_btn(
                ElementId::Name(format!("dl-card-retry-{task_id}").into()),
                Icon::Refresh,
                Some("Retry"),
                true,
                theme,
                cx.listener(move |this, _, _, cx| this.resume_download(task_id, cx)),
            ));
        }
        DownloadStatus::Completed => {
            let out_open = task.output_path.clone();
            let out_reveal = task.output_path.clone();
            footer_left.push(card_action_btn(
                ElementId::Name(format!("dl-card-open-{task_id}").into()),
                Icon::Play,
                Some("Open"),
                true,
                theme,
                cx.listener(move |this, _, _, cx| this.open_local_file(&out_open, cx)),
            ));
            footer_left.push(card_action_btn(
                ElementId::Name(format!("dl-card-folder-{task_id}").into()),
                Icon::Folder,
                None,
                false,
                theme,
                cx.listener(move |this, _, _, cx| this.reveal_in_folder(&out_reveal, cx)),
            ));
        }
        DownloadStatus::Muxing => {}
    }

    let remove_btn = card_action_btn(
        ElementId::Name(format!("dl-card-remove-{task_id}").into()),
        Icon::Trash,
        None,
        false,
        theme,
        cx.listener(move |this, _, _, cx| this.delete_persisted_download(task_id, cx)),
    );

    div()
        .id(ElementId::Name(format!("dl-card-{task_id}").into()))
        .flex_1()
        .min_w_0()
        .rounded(px(RADIUS_LG))
        .bg(theme.card_bg)
        .border_1()
        .border_color(theme.border)
        .hover(move |s| s.border_color(theme.accent).bg(theme.card_hover_bg))
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(thumb_header)
        .child(
            div()
                .p(px(SP_MD))
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .id(ElementId::Name(format!("dl-card-title-{task_id}").into()))
                        .h(px(36.0))
                        .overflow_hidden()
                        .text_size(px(TEXT_SM + 1.0))
                        .line_height(px(18.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_primary)
                        .when_some(completed_title_path, |el, path| {
                            el.cursor_pointer()
                                .hover(move |s| s.text_color(theme.accent))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.open_local_file(&path, cx);
                                }))
                        })
                        .child(task.title),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(SP_SM))
                        .child(
                            div()
                                .flex_1()
                                .h(px(5.0))
                                .rounded(px(999.0))
                                .bg(theme.surface_bg)
                                .overflow_hidden()
                                .child(progress_fill),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(11.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(status_color)
                                .child(if is_muxing {
                                    "MUX".to_string()
                                } else {
                                    format!("{pct}%")
                                }),
                        ),
                )
                .child(match failed_reason {
                    Some(reason) => div()
                        .max_h(px(34.0))
                        .overflow_hidden()
                        .px(px(7.0))
                        .py(px(3.0))
                        .rounded(px(RADIUS_SM))
                        .bg(theme.surface_bg)
                        .border_1()
                        .border_color(theme.status_error)
                        .text_size(px(11.0))
                        .line_height(px(14.0))
                        .text_color(theme.status_error)
                        .child(reason)
                        .into_any_element(),
                    None => div()
                        .truncate()
                        .text_size(px(11.0))
                        .text_color(theme.text_secondary)
                        .child(telemetry)
                        .into_any_element(),
                })
                .child(
                    div()
                        .pt(px(2.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .children(footer_left),
                        )
                        .child(remove_btn),
                ),
        )
        .into_any_element()
}

fn action_button(
    id: &'static str,
    icon: Option<Icon>,
    label: &'static str,
    theme: Theme,
    primary: bool,
    on_click: impl Fn(&gpui::MouseDownEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let fg = if primary {
        theme.accent_text
    } else {
        theme.text_primary
    };
    div()
        .id(id)
        .px(px(12.0))
        .h(px(32.0))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.0))
        .rounded(px(RADIUS_SM))
        .bg(if primary { theme.accent } else { theme.card_bg })
        .border_1()
        .border_color(if primary { theme.accent } else { theme.border })
        .hover(move |s| {
            if primary {
                s.bg(theme.accent_hover)
            } else {
                s.bg(theme.card_hover_bg)
            }
        })
        .cursor_pointer()
        .text_size(px(TEXT_XS))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(fg)
        .on_mouse_down(MouseButton::Left, on_click)
        .when_some(icon, |el, ic| el.child(svg_icon(ic, 13.0, fg)))
        .child(label)
        .into_any_element()
}

fn row_btn(
    id: SharedString,
    icon: Option<Icon>,
    label: &'static str,
    theme: Theme,
    primary: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let fg = if primary {
        theme.accent_text
    } else {
        theme.text_primary
    };
    div()
        .id(id)
        .px(px(10.0))
        .h(px(28.0))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(5.0))
        .rounded(px(RADIUS_SM))
        .bg(if primary {
            theme.accent
        } else {
            theme.surface_bg
        })
        .border_1()
        .border_color(if primary { theme.accent } else { theme.border })
        .hover(move |s| {
            if primary {
                s.bg(theme.accent_hover)
            } else {
                s.bg(theme.card_hover_bg)
            }
        })
        .cursor_pointer()
        .text_size(px(TEXT_XS))
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(fg)
        .on_click(on_click)
        .when_some(icon, |el, ic| el.child(svg_icon(ic, 12.0, fg)))
        .child(label)
        .into_any_element()
}
