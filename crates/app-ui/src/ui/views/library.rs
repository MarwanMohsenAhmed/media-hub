//! Redesigned Local Library view with cached disk verification, storage summary,
//! sorting, Grid/List toggle, and 16:9 media cards.

use std::path::Path;

use core_types::{DownloadStatus, DownloadTask, format_bytes};
use gpui::{AnyElement, Context, MouseButton, SharedString, Window, div, prelude::*, px};

use crate::state::{LibraryFilter, LibrarySort, LibraryViewMode};
use crate::theme::{
    RADIUS_LG, RADIUS_MD, RADIUS_SM, SP_LG, SP_MD, SP_SM, SP_XS, TEXT_BASE, TEXT_LG, TEXT_SM,
    TEXT_XL, TEXT_XS, Theme,
};
use crate::ui::icons::{Icon, svg_icon};
use crate::ui::shell::AppShell;
use crate::ui::views::{ThumbRounding, VideoGridLayout, render_cached_thumbnail, render_cached_thumbnail_rounded};

pub fn render_library_view(
    shell: &mut AppShell,
    theme: Theme,
    window: &Window,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let completed: Vec<DownloadTask> = shell
        .downloads
        .read(cx)
        .tasks
        .iter()
        .filter(|t| matches!(t.status, DownloadStatus::Completed))
        .cloned()
        .collect();

    // Populate disk cache once per task ID to avoid per-frame fs::metadata calls.
    for task in &completed {
        shell.library_disk_cache.entry(task.id).or_insert_with(|| {
            let path = Path::new(&task.output_path);
            let exists = path.exists();
            let size = std::fs::metadata(path)
                .map(|m| m.len())
                .ok()
                .or(task.total_bytes)
                .unwrap_or(task.bytes_downloaded);
            (exists, size)
        });
    }

    let mut total_disk_bytes: u64 = 0;
    let mut video_count: usize = 0;
    let mut audio_count: usize = 0;
    for task in &completed {
        let (exists, size) = shell
            .library_disk_cache
            .get(&task.id)
            .copied()
            .unwrap_or((false, task.total_bytes.unwrap_or(task.bytes_downloaded)));
        if exists {
            total_disk_bytes = total_disk_bytes.saturating_add(size);
        }
        if is_audio_task(task) {
            audio_count += 1;
        } else {
            video_count += 1;
        }
    }

    let filter = shell.library_filter;
    let sort = shell.library_sort;
    let view_mode = shell.library_view_mode;

    let mut filtered: Vec<DownloadTask> = completed
        .iter()
        .filter(|t| match filter {
            LibraryFilter::All => true,
            LibraryFilter::Video => !is_audio_task(t),
            LibraryFilter::Audio => is_audio_task(t),
        })
        .cloned()
        .collect();

    match sort {
        LibrarySort::Newest => {
            // `tasks` is stored newest-first; keep natural order.
        }
        LibrarySort::Largest => {
            filtered.sort_by(|a, b| {
                let sa = shell
                    .library_disk_cache
                    .get(&a.id)
                    .map(|x| x.1)
                    .unwrap_or(0);
                let sb = shell
                    .library_disk_cache
                    .get(&b.id)
                    .map(|x| x.1)
                    .unwrap_or(0);
                sb.cmp(&sa)
            });
        }
        LibrarySort::Name => {
            filtered.sort_by(|a, b| {
                a.title
                    .to_ascii_lowercase()
                    .cmp(&b.title.to_ascii_lowercase())
            });
        }
    }

    // Header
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
                        .child("Local Library"),
                )
                .child(
                    div()
                        .text_size(px(TEXT_SM))
                        .text_color(theme.text_secondary)
                        .child(format!(
                            "{} file(s) · {} on disk · {} video · {} audio",
                            completed.len(),
                            format_bytes(total_disk_bytes),
                            video_count,
                            audio_count
                        )),
                ),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(SP_SM))
                .child(
                    div()
                        .id("btn-lib-refresh-disk")
                        .px(px(12.0))
                        .h(px(32.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap(px(6.0))
                        .rounded(px(RADIUS_SM))
                        .bg(theme.card_bg)
                        .border_1()
                        .border_color(theme.border)
                        .hover(move |s| s.bg(theme.card_hover_bg))
                        .cursor_pointer()
                        .text_size(px(TEXT_XS))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(theme.text_primary)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.library_disk_cache.clear();
                                cx.notify();
                            }),
                        )
                        .child(svg_icon(Icon::Refresh, 13.0, theme.text_primary))
                        .child("Re-scan Disk"),
                )
                .child(
                    div()
                        .id("btn-lib-open-folder")
                        .px(px(12.0))
                        .h(px(32.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap(px(6.0))
                        .rounded(px(RADIUS_SM))
                        .bg(theme.accent)
                        .hover(move |s| s.bg(theme.accent_hover))
                        .cursor_pointer()
                        .text_size(px(TEXT_XS))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(theme.accent_text)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| this.open_downloads_folder(cx)),
                        )
                        .child(svg_icon(Icon::Folder, 13.0, theme.accent_text))
                        .child("Open Folder"),
                ),
        );

    // Filter + Sort + View Mode toolbar
    let mut filter_pills: Vec<AnyElement> = Vec::new();
    for f in LibraryFilter::ALL {
        let is_selected = filter == f;
        let cnt = match f {
            LibraryFilter::All => completed.len(),
            LibraryFilter::Video => video_count,
            LibraryFilter::Audio => audio_count,
        };
        filter_pills.push(
            div()
                .id(SharedString::from(format!("lib-filter-{:?}", f)))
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
                        this.library_filter = f;
                        cx.notify();
                    }),
                )
                .child(format!("{} ({cnt})", f.label()))
                .into_any_element(),
        );
    }

    let mut sort_pills: Vec<AnyElement> = Vec::new();
    for s in LibrarySort::ALL {
        let is_selected = sort == s;
        sort_pills.push(
            div()
                .id(SharedString::from(format!("lib-sort-{:?}", s)))
                .px(px(10.0))
                .py(px(5.0))
                .rounded(px(RADIUS_SM))
                .bg(if is_selected {
                    theme.badge_bg
                } else {
                    theme.surface_bg
                })
                .border_1()
                .border_color(if is_selected {
                    theme.accent
                } else {
                    theme.border
                })
                .hover(move |st| st.bg(theme.card_hover_bg))
                .cursor_pointer()
                .text_size(px(TEXT_XS))
                .font_weight(if is_selected {
                    gpui::FontWeight::SEMIBOLD
                } else {
                    gpui::FontWeight::MEDIUM
                })
                .text_color(if is_selected {
                    theme.text_primary
                } else {
                    theme.text_secondary
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.library_sort = s;
                        cx.notify();
                    }),
                )
                .child(s.label())
                .into_any_element(),
        );
    }

    let view_toggle = div()
        .flex()
        .flex_row()
        .items_center()
        .p(px(2.0))
        .rounded(px(RADIUS_SM))
        .bg(theme.surface_bg)
        .border_1()
        .border_color(theme.border)
        .gap(px(2.0))
        .child(
            div()
                .id("lib-view-grid")
                .px(px(10.0))
                .py(px(4.0))
                .rounded(px(4.0))
                .bg(if view_mode == LibraryViewMode::Grid {
                    theme.accent
                } else {
                    gpui::transparent_black()
                })
                .cursor_pointer()
                .text_size(px(TEXT_XS))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(if view_mode == LibraryViewMode::Grid {
                    theme.accent_text
                } else {
                    theme.text_secondary
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.library_view_mode = LibraryViewMode::Grid;
                        cx.notify();
                    }),
                )
                .child("Grid"),
        )
        .child(
            div()
                .id("lib-view-list")
                .px(px(10.0))
                .py(px(4.0))
                .rounded(px(4.0))
                .bg(if view_mode == LibraryViewMode::List {
                    theme.accent
                } else {
                    gpui::transparent_black()
                })
                .cursor_pointer()
                .text_size(px(TEXT_XS))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(if view_mode == LibraryViewMode::List {
                    theme.accent_text
                } else {
                    theme.text_secondary
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.library_view_mode = LibraryViewMode::List;
                        cx.notify();
                    }),
                )
                .child("List"),
        );

    let toolbar = div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(SP_MD))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(SP_SM))
                .children(filter_pills),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(SP_SM))
                .children(sort_pills)
                .child(view_toggle),
        );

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
                    .child(if completed.is_empty() {
                        "Local Library is empty"
                    } else {
                        "No matching files in this filter"
                    }),
            )
            .child(
                div()
                    .text_size(px(TEXT_SM))
                    .text_color(theme.text_secondary)
                    .child("Completed downloads will appear here automatically with one-click Open File and Reveal in Folder actions."),
            )
            .into_any_element()
    } else if view_mode == LibraryViewMode::Grid {
        let (sidebar_collapsed, inspector_open) = {
            let nav = shell.nav.read(cx);
            (nav.sidebar_collapsed, nav.inspector.is_open())
        };
        let layout = VideoGridLayout::from_window(window, sidebar_collapsed, inspector_open, 72.0);
        let mut rows: Vec<AnyElement> = Vec::new();
        for (row_idx, chunk) in filtered.chunks(layout.cols).enumerate() {
            let mut cols: Vec<AnyElement> = Vec::with_capacity(layout.cols);
            for (offset, task) in chunk.iter().enumerate() {
                let idx = row_idx * layout.cols + offset;
                let (exists_on_disk, disk_size) = shell
                    .library_disk_cache
                    .get(&task.id)
                    .copied()
                    .unwrap_or((true, task.total_bytes.unwrap_or(task.bytes_downloaded)));
                cols.push(render_library_grid_card(
                    shell,
                    task.clone(),
                    idx,
                    exists_on_disk,
                    disk_size,
                    layout.thumb_height,
                    theme,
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
        let mut cards: Vec<AnyElement> = Vec::with_capacity(filtered.len());
        for (idx, task) in filtered.into_iter().enumerate() {
            let (exists_on_disk, disk_size) = shell
                .library_disk_cache
                .get(&task.id)
                .copied()
                .unwrap_or((true, task.total_bytes.unwrap_or(task.bytes_downloaded)));
            cards.push(render_library_list_card(
                shell,
                task,
                idx,
                exists_on_disk,
                disk_size,
                theme,
                cx,
            ));
        }
        div()
            .flex()
            .flex_col()
            .gap(px(SP_MD))
            .children(cards)
            .into_any_element()
    };

    div()
        .flex()
        .flex_col()
        .gap(px(SP_LG))
        .child(header)
        .child(toolbar)
        .child(body)
        .into_any_element()
}

fn is_audio_task(task: &DownloadTask) -> bool {
    if task.is_audio_only {
        return true;
    }
    let ext = Path::new(&task.output_path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "mp3" | "m4a" | "opus" | "ogg" | "wav" | "flac" | "aac"
    )
}

fn file_ext_badge(output_path: &str) -> String {
    Path::new(output_path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_uppercase())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "FILE".to_string())
}

#[allow(clippy::too_many_arguments)]
fn render_library_grid_card(
    shell: &mut AppShell,
    task: DownloadTask,
    idx: usize,
    exists_on_disk: bool,
    disk_size: u64,
    thumb_height: f32,
    theme: Theme,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let is_audio = is_audio_task(&task);
    let ext = file_ext_badge(&task.output_path);
    let size_badge = format_bytes(disk_size);
    let task_id = task.id;
    let task_play = task.clone();
    let task_play_thumb = task.clone();
    let open_path = task.output_path.clone();
    let reveal_path = task.output_path.clone();

    let thumb_inner = match task.thumbnail_url.as_deref() {
        Some(url) if !url.is_empty() => render_cached_thumbnail_rounded(
            shell,
            url,
            thumb_height,
            Some(size_badge),
            ThumbRounding::Top(RADIUS_MD - 1.0),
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
                if is_audio { Icon::Music } else { Icon::Play },
                30.0,
                theme.text_muted,
            ))
            .into_any_element(),
    };

    let thumb_box = div()
        .id(SharedString::from(format!("lib-grid-thumb-{idx}")))
        .relative()
        .w_full()
        .h(px(thumb_height))
        .overflow_hidden()
        .cursor_pointer()
        .when(exists_on_disk, |el| {
            el.on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| this.play_library_task(&task_play_thumb, cx)),
            )
        })
        .child(thumb_inner)
        .child(
            div()
                .absolute()
                .top(px(8.0))
                .left(px(8.0))
                .px(px(6.0))
                .py(px(2.0))
                .rounded(px(4.0))
                .bg(gpui::rgba(0x000000B8))
                .text_size(px(11.0))
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(gpui::rgb(0xFFFFFF))
                .child(ext),
        )
        .when(!exists_on_disk, |el| {
            el.child(
                div()
                    .absolute()
                    .top(px(8.0))
                    .right(px(8.0))
                    .px(px(6.0))
                    .py(px(2.0))
                    .rounded(px(4.0))
                    .bg(theme.status_warning)
                    .text_size(px(11.0))
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(gpui::rgb(0x111111))
                    .child("Missing"),
            )
        });

    div()
        .flex_1()
        .min_w_0()
        .rounded(px(RADIUS_MD))
        .bg(theme.card_bg)
        .border_1()
        .border_color(theme.border)
        .hover(move |s| s.border_color(theme.accent))
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(thumb_box)
        .child(
            div()
                .p(px(SP_MD))
                .flex()
                .flex_col()
                .gap(px(SP_SM))
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .truncate()
                        .text_size(px(TEXT_SM))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(theme.text_primary)
                        .child(task.title),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .truncate()
                                .text_size(px(TEXT_XS))
                                .text_color(theme.text_secondary)
                                .child(format!("{} · {}", task.format_label, format_bytes(disk_size))),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .when(exists_on_disk, |el| {
                            el.child(lib_action_btn(
                                SharedString::from(format!("lib-play-{idx}")),
                                Icon::Play,
                                "Play",
                                theme,
                                true,
                                cx.listener(move |this, _, _, cx| {
                                    this.play_library_task(&task_play, cx);
                                }),
                            ))
                            .child(lib_action_btn(
                                SharedString::from(format!("lib-ext-{idx}")),
                                Icon::ExternalLink,
                                "Ext",
                                theme,
                                false,
                                cx.listener(move |this, _, _, cx| {
                                    this.open_local_file(&open_path, cx);
                                }),
                            ))
                            .child(lib_action_btn(
                                SharedString::from(format!("lib-reveal-{idx}")),
                                Icon::Folder,
                                "Folder",
                                theme,
                                false,
                                cx.listener(move |this, _, _, cx| {
                                    this.reveal_in_folder(&reveal_path, cx);
                                }),
                            ))
                        })
                        .child(lib_action_btn(
                            SharedString::from(format!("lib-remove-{idx}")),
                            Icon::Trash,
                            "Remove",
                            theme,
                            false,
                            cx.listener(move |this, _, _, cx| {
                                this.library_disk_cache.remove(&task_id);
                                this.delete_persisted_download(task_id, cx);
                            }),
                        )),
                ),
        )
        .into_any_element()
}

fn render_library_list_card(
    shell: &mut AppShell,
    task: DownloadTask,
    idx: usize,
    exists_on_disk: bool,
    disk_size: u64,
    theme: Theme,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let is_audio = is_audio_task(&task);
    let task_id = task.id;
    let task_play = task.clone();
    let open_path = task.output_path.clone();
    let reveal_path = task.output_path.clone();

    let thumb_el = match task.thumbnail_url.as_deref() {
        Some(url) if !url.is_empty() => div()
            .w(px(108.0))
            .h(px(61.0))
            .flex_shrink_0()
            .rounded(px(RADIUS_SM))
            .overflow_hidden()
            .child(render_cached_thumbnail(shell, url, 61.0, None, cx))
            .into_any_element(),
        _ => div()
            .w(px(108.0))
            .h(px(61.0))
            .flex_shrink_0()
            .rounded(px(RADIUS_SM))
            .bg(theme.thumb_bg)
            .border_1()
            .border_color(theme.border)
            .flex()
            .items_center()
            .justify_center()
            .child(svg_icon(
                if is_audio { Icon::Music } else { Icon::Play },
                20.0,
                theme.text_muted,
            ))
            .into_any_element(),
    };

    div()
        .p(px(SP_MD))
        .rounded(px(RADIUS_MD))
        .bg(theme.card_bg)
        .border_1()
        .border_color(theme.border)
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(SP_MD))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(SP_MD))
                .min_w_0()
                .flex_1()
                .child(thumb_el)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .min_w_0()
                        .flex_1()
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .truncate()
                                .text_size(px(TEXT_BASE))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(theme.text_primary)
                                .child(task.title),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(SP_SM))
                                .child(
                                    div()
                                        .px(px(6.0))
                                        .py(px(2.0))
                                        .rounded(px(4.0))
                                        .bg(theme.badge_bg)
                                        .text_size(px(TEXT_XS))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(if is_audio {
                                            theme.status_warning
                                        } else {
                                            theme.status_active
                                        })
                                        .child(file_ext_badge(&task.output_path)),
                                )
                                .child(
                                    div()
                                        .text_size(px(TEXT_XS))
                                        .text_color(theme.text_secondary)
                                        .child(format!(
                                            "{}  ·  {}",
                                            task.format_label,
                                            format_bytes(disk_size)
                                        )),
                                )
                                .when(!exists_on_disk, |el| {
                                    el.child(
                                        div()
                                            .px(px(6.0))
                                            .py(px(2.0))
                                            .rounded(px(4.0))
                                            .bg(theme.surface_bg)
                                            .text_size(px(TEXT_XS))
                                            .text_color(theme.status_warning)
                                            .child("Missing on disk"),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .truncate()
                                .text_size(px(11.0))
                                .text_color(theme.text_muted)
                                .child(task.output_path),
                        ),
                ),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .flex_shrink_0()
                .items_center()
                .gap(px(SP_XS))
                .when(exists_on_disk, |el| {
                    el.child(lib_action_btn(
                        SharedString::from(format!("lib-list-play-{idx}")),
                        Icon::Play,
                        "Play",
                        theme,
                        true,
                        cx.listener(move |this, _, _, cx| {
                            this.play_library_task(&task_play, cx);
                        }),
                    ))
                    .child(lib_action_btn(
                        SharedString::from(format!("lib-list-open-{idx}")),
                        Icon::ExternalLink,
                        "Open Externally",
                        theme,
                        false,
                        cx.listener(move |this, _, _, cx| this.open_local_file(&open_path, cx)),
                    ))
                    .child(lib_action_btn(
                        SharedString::from(format!("lib-list-reveal-{idx}")),
                        Icon::Folder,
                        "Reveal",
                        theme,
                        false,
                        cx.listener(move |this, _, _, cx| {
                            this.reveal_in_folder(&reveal_path, cx);
                        }),
                    ))
                })
                .child(lib_action_btn(
                    SharedString::from(format!("lib-list-remove-{idx}")),
                    Icon::Trash,
                    "Remove",
                    theme,
                    false,
                    cx.listener(move |this, _, _, cx| {
                        this.library_disk_cache.remove(&task_id);
                        this.delete_persisted_download(task_id, cx);
                    }),
                )),
        )
        .into_any_element()
}

fn lib_action_btn(
    id: SharedString,
    icon: Icon,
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
        .px(px(9.0))
        .h(px(27.0))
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
        .on_mouse_down(MouseButton::Left, on_click)
        .child(svg_icon(icon, 11.0, fg))
        .child(label)
        .into_any_element()
}
