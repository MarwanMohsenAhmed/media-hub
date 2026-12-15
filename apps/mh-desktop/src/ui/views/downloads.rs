//! Downloads manager: filter tabs, live progress, and full
//! pause/resume/cancel/play/folder/remove controls. All queue
//! logic stays in mh-downloader; this view renders state and
//! calls AppShell controllers.

use gpui::{AnyElement, Context, ObjectFit, Rgba, div, img, prelude::*, px, relative};
use mh_downloader::types::{DownloadJob, JobStatus, format_bytes, format_speed};

use crate::state::DownloadTab;
use crate::strings::Strings;
use crate::theme::{
    RADIUS_MD, SP_LG, SP_MD, SP_SM, SP_XS, TEXT_BASE, TEXT_LG, TEXT_SM, TEXT_XL, Theme,
};
use crate::thumb_cache::ThumbState;
use crate::ui::icons::{Icon, icon};
use crate::ui::shell::{AppShell, open_path_in_os};

fn action_button(
    id: impl Into<gpui::ElementId>,
    icon_kind: Icon,
    label: &'static str,
    primary: bool,
    theme: Theme,
) -> gpui::Stateful<gpui::Div> {
    let (bg, fg) = if primary {
        (theme.primary, theme.on_primary)
    } else {
        (theme.card, theme.text_primary)
    };
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(SP_XS))
        .px(px(SP_MD))
        .py(px(SP_SM))
        .rounded(px(999.))
        .bg(bg)
        .cursor_pointer()
        .hover(move |style| {
            style.bg(if primary {
                theme.primary_hover
            } else {
                theme.card_hover
            })
        })
        .child(icon(icon_kind, 15., fg))
        .child(
            div()
                .text_size(px(TEXT_SM))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(fg)
                .child(label),
        )
}

fn status_color(status: JobStatus, theme: Theme) -> Rgba {
    match status {
        JobStatus::Downloading | JobStatus::Merging => theme.primary,
        JobStatus::Completed => theme.success,
        JobStatus::Failed => theme.error,
        JobStatus::Queued | JobStatus::Paused | JobStatus::Cancelled => theme.text_secondary,
    }
}

fn status_label(status: JobStatus, strings: Strings) -> &'static str {
    match status {
        JobStatus::Queued => strings.status_queued,
        JobStatus::Downloading => strings.status_downloading,
        JobStatus::Merging => strings.status_merging,
        JobStatus::Paused => strings.status_paused,
        JobStatus::Completed => strings.status_completed,
        JobStatus::Cancelled => strings.status_cancelled,
        JobStatus::Failed => strings.status_failed,
    }
}

fn telemetry(job: &DownloadJob, strings: Strings) -> String {
    match job.status {
        JobStatus::Downloading => strings.download_telemetry(
            job.progress.clamp(0.0, 1.0) * 100.0,
            &format_speed(job.speed_bps),
            &format_bytes(job.downloaded_bytes),
            &job.total_bytes
                .map(format_bytes)
                .unwrap_or_else(|| "-".to_string()),
            job.eta_secs.unwrap_or(0),
        ),
        JobStatus::Merging => strings.merging_message.to_string(),
        JobStatus::Failed => job
            .error
            .clone()
            .unwrap_or_else(|| strings.status_failed.to_string()),
        _ => status_label(job.status, strings).to_string(),
    }
}

fn job_row(
    shell: &mut AppShell,
    job: &DownloadJob,
    idx: usize,
    theme: Theme,
    strings: Strings,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let thumb: AnyElement = if job.thumbnail_url.trim().is_empty() {
        div()
            .w(px(96.))
            .h(px(54.))
            .rounded(px(RADIUS_MD))
            .bg(theme.thumb)
            .flex()
            .items_center()
            .justify_center()
            .child(icon(Icon::Download, 20., theme.text_muted))
            .into_any_element()
    } else {
        match shell
            .thumbs
            .update(cx, |cache, cx| cache.get_or_request(&job.thumbnail_url, cx))
        {
            ThumbState::Ready(path) => img(path)
                .w(px(96.))
                .h(px(54.))
                .rounded(px(RADIUS_MD))
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            _ => div()
                .w(px(96.))
                .h(px(54.))
                .rounded(px(RADIUS_MD))
                .bg(theme.thumb)
                .into_any_element(),
        }
    };

    let id = job.id.clone();
    let actions: Vec<AnyElement> = match job.status {
        JobStatus::Queued | JobStatus::Downloading | JobStatus::Merging => {
            let pause_id = id.clone();
            let cancel_id = id.clone();
            vec![
                action_button(("pause", idx), Icon::Pause, strings.pause, false, theme)
                    .on_click(cx.listener(move |shell, _, _, cx| {
                        shell.pause_download(pause_id.clone(), cx);
                    }))
                    .into_any_element(),
                action_button(("cancel", idx), Icon::Close, strings.cancel, false, theme)
                    .on_click(cx.listener(move |shell, _, _, cx| {
                        shell.cancel_download(cancel_id.clone(), cx);
                    }))
                    .into_any_element(),
            ]
        }
        JobStatus::Paused | JobStatus::Failed | JobStatus::Cancelled => {
            let resume_id = id.clone();
            let remove_id = id.clone();
            let label = if job.status == JobStatus::Failed {
                strings.retry_download
            } else {
                strings.resume
            };
            vec![
                action_button(("resume", idx), Icon::Play, label, true, theme)
                    .on_click(cx.listener(move |shell, _, _, cx| {
                        shell.resume_download(resume_id.clone(), cx);
                    }))
                    .into_any_element(),
                action_button(("remove", idx), Icon::Trash, strings.remove, false, theme)
                    .on_click(cx.listener(move |shell, _, _, cx| {
                        shell.remove_download(remove_id.clone(), cx);
                    }))
                    .into_any_element(),
            ]
        }
        JobStatus::Completed => {
            let remove_id = id.clone();
            let output_path = job.output_path.clone();
            let parent = output_path
                .as_ref()
                .and_then(|path| path.parent().map(|parent| parent.to_path_buf()));
            let mut buttons = Vec::new();
            if let Some(path) = output_path {
                buttons.push(
                    action_button(("play", idx), Icon::Play, strings.play, true, theme)
                        .on_click(cx.listener(move |_, _, _, _| open_path_in_os(&path)))
                        .into_any_element(),
                );
            }
            if let Some(folder) = parent {
                buttons.push(
                    action_button(
                        ("folder", idx),
                        Icon::Folder,
                        strings.open_folder,
                        false,
                        theme,
                    )
                    .on_click(cx.listener(move |_, _, _, _| open_path_in_os(&folder)))
                    .into_any_element(),
                );
            }
            buttons.push(
                action_button(("remove", idx), Icon::Trash, strings.remove, false, theme)
                    .on_click(cx.listener(move |shell, _, _, cx| {
                        shell.remove_download(remove_id.clone(), cx);
                    }))
                    .into_any_element(),
            );
            buttons
        }
    };

    let color = status_color(job.status, theme);
    div()
        .flex()
        .flex_col()
        .gap(px(SP_SM))
        .p(px(SP_MD))
        .rounded(px(RADIUS_MD))
        .bg(theme.surface)
        .border_1()
        .border_color(theme.border)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(SP_MD))
                .child(thumb)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(SP_XS))
                        .flex_1()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(SP_SM))
                                .child(
                                    div()
                                        .text_size(px(TEXT_BASE))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(theme.text_primary)
                                        .child(job.title.clone()),
                                )
                                .child(
                                    div()
                                        .px(px(SP_SM))
                                        .py(px(2.))
                                        .rounded(px(999.))
                                        .bg(theme.badge)
                                        .text_size(px(TEXT_SM))
                                        .text_color(theme.text_secondary)
                                        .child(job.preset.label()),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(TEXT_SM))
                                .text_color(color)
                                .child(telemetry(job, strings)),
                        ),
                )
                .child(div().flex().gap(px(SP_SM)).children(actions)),
        )
        .child(
            div()
                .w_full()
                .h(px(5.))
                .rounded(px(999.))
                .bg(theme.card)
                .child(
                    div()
                        .h(px(5.))
                        .w(relative(job.progress.clamp(0.0, 1.0)))
                        .rounded(px(999.))
                        .bg(color),
                ),
        )
        .into_any_element()
}

pub fn render(shell: &mut AppShell, cx: &mut Context<AppShell>) -> AnyElement {
    let theme = *Theme::global(cx);
    let strings = *Strings::global(cx);
    let active = shell
        .state
        .downloads
        .iter()
        .filter(|job| {
            matches!(
                job.status,
                JobStatus::Queued | JobStatus::Downloading | JobStatus::Merging
            )
        })
        .count();
    let completed = shell
        .state
        .downloads
        .iter()
        .filter(|job| job.status == JobStatus::Completed)
        .count();
    let tabs = [
        (
            DownloadTab::All,
            strings.tab_all,
            shell.state.downloads.len(),
        ),
        (DownloadTab::Active, strings.tab_active, active),
        (DownloadTab::Completed, strings.tab_completed, completed),
    ];
    let tab_pills: Vec<AnyElement> = tabs
        .into_iter()
        .enumerate()
        .map(|(idx, (tab, label, count))| {
            let selected = shell.state.download_tab == tab;
            div()
                .id(("download-tab", idx))
                .px(px(SP_MD))
                .py(px(SP_SM))
                .rounded(px(999.))
                .bg(if selected { theme.primary } else { theme.card })
                .text_size(px(TEXT_SM))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(if selected {
                    theme.on_primary
                } else {
                    theme.text_primary
                })
                .cursor_pointer()
                .hover(move |style| {
                    style.bg(if selected {
                        theme.primary_hover
                    } else {
                        theme.card_hover
                    })
                })
                .on_click(cx.listener(move |shell, _, _, cx| {
                    shell.state.download_tab = tab;
                    cx.notify();
                }))
                .child(strings.tab_count(label, count))
                .into_any_element()
        })
        .collect();

    let download_dir = shell.state.settings.download_dir.clone();
    let visible: Vec<DownloadJob> = shell
        .state
        .downloads
        .iter()
        .filter(|job| match shell.state.download_tab {
            DownloadTab::All => true,
            DownloadTab::Active => matches!(
                job.status,
                JobStatus::Queued | JobStatus::Downloading | JobStatus::Merging
            ),
            DownloadTab::Completed => job.status == JobStatus::Completed,
        })
        .cloned()
        .collect();
    let rows: Vec<AnyElement> = visible
        .iter()
        .enumerate()
        .map(|(idx, job)| job_row(shell, job, idx, theme, strings, cx))
        .collect();

    div()
        .flex()
        .flex_col()
        .gap(px(SP_LG))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(TEXT_XL))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(theme.text_primary)
                        .child(strings.downloads_title),
                )
                .child(
                    action_button(
                        "open-downloads-folder",
                        Icon::Folder,
                        strings.open_downloads_folder,
                        false,
                        theme,
                    )
                    .on_click(cx.listener(move |_, _, _, _| open_path_in_os(&download_dir))),
                ),
        )
        .child(div().flex().gap(px(SP_SM)).children(tab_pills))
        .children(if rows.is_empty() {
            Some(
                div()
                    .p(px(SP_LG))
                    .rounded(px(RADIUS_MD))
                    .bg(theme.card)
                    .border_1()
                    .border_color(theme.border)
                    .text_size(px(TEXT_LG))
                    .text_color(theme.text_secondary)
                    .child(strings.downloads_empty)
                    .into_any_element(),
            )
        } else {
            None
        })
        .child(div().flex().flex_col().gap(px(SP_MD)).children(rows))
        .into_any_element()
}
