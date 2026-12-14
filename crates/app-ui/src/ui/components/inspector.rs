use core_types::{
    AppRoute, DetectedMediaType, DownloadStatus, InspectorMode, MediaPlatform, StreamFormat,
    VideoItem, format_bytes, format_eta, format_speed,
};
use gpui::{Context, MouseButton, SharedString, div, prelude::*, px, relative};

use crate::state::LoadState;
use crate::theme::{RADIUS_MD, RADIUS_SM, SP_LG, SP_MD, SP_SM, SP_XS, TEXT_BASE, TEXT_SM, TEXT_XS, Theme};
use crate::ui::icons::{Icon, svg_icon};
use crate::ui::shell::{AppShell, FormatTab};
use crate::ui::views::{render_cached_thumbnail, render_error_card};

impl AppShell {
    pub(crate) fn render_inspector_drawer(
        &mut self,
        mode: &InspectorMode,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let header_title = match mode {
            InspectorMode::FormatPicker(_) => "Format Picker",
            InspectorMode::MediaSniffer => "Media Sniffer",
            InspectorMode::QuickQueue => "Quick Queue",
            InspectorMode::Closed => "",
        };

        div()
            .flex()
            .flex_col()
            .w(px(340.0))
            .flex_shrink_0()
            .bg(theme.surface_bg)
            .border_l_1()
            .border_color(theme.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .h(px(48.0))
                    .px(px(SP_LG))
                    .border_b_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .text_size(px(TEXT_BASE))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(theme.text_primary)
                            .child(header_title),
                    )
                    .child(
                        div()
                            .id("btn-close-inspector")
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .px(px(8.0))
                            .py(px(4.0))
                            .rounded(px(RADIUS_SM))
                            .bg(theme.card_bg)
                            .hover(|s| s.bg(theme.card_hover_bg))
                            .cursor_pointer()
                            .text_size(px(TEXT_XS))
                            .text_color(theme.text_secondary)
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.nav.update(cx, |nav, cx| nav.close_inspector(cx));
                                }),
                            )
                            .child(svg_icon(Icon::Close, 11.0, theme.text_secondary))
                            .child("Esc"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .child(
                        div()
                            .id("inspector-scroll")
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_h_0()
                            .min_w_0()
                            .overflow_y_scroll()
                            .track_scroll(&self.inspector_scroll)
                            .p(px(SP_LG))
                            .gap(px(SP_MD))
                            .child(match mode {
                                InspectorMode::FormatPicker(video) => {
                                    self.render_format_picker(video, theme, cx).into_any_element()
                                }
                                InspectorMode::MediaSniffer => {
                                    self.render_media_sniffer(theme, cx).into_any_element()
                                }
                                InspectorMode::QuickQueue => {
                                    self.render_quick_queue(theme, cx).into_any_element()
                                }
                                InspectorMode::Closed => div().into_any_element(),
                            }),
                    )
                    .child(self.render_vertical_scrollbar(
                        "inspector-scrollbar",
                        self.inspector_scroll.clone(),
                        theme,
                        cx,
                    )),
            )
    }

    pub(crate) fn render_format_picker(
        &mut self,
        video: &VideoItem,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let is_video_tab = self.format_tab == FormatTab::Video;
        let (picker_state, picker_details) = {
            let feed = self.feed.read(cx);
            let matches_video = feed.picker_video_id.as_deref() == Some(video.id.as_str());
            if matches_video {
                (feed.picker_state.clone(), feed.picker_details.clone())
            } else {
                (LoadState::Idle, None)
            }
        };

        let all_formats: Vec<StreamFormat> = picker_details
            .as_ref()
            .map(|d| d.formats.clone())
            .unwrap_or_default();

        let filtered_formats: Vec<StreamFormat> = all_formats
            .iter()
            .filter(|f| f.is_audio_only == !is_video_tab)
            .cloned()
            .collect();

        let active_video = picker_details
            .as_ref()
            .map(|d| d.item.clone())
            .unwrap_or_else(|| video.clone());

        let selected_fmt = all_formats
            .iter()
            .find(|f| f.format_id == self.selected_format_id)
            .or_else(|| filtered_formats.first())
            .or_else(|| all_formats.first())
            .cloned();

        let thumb_el = render_cached_thumbnail(
            self,
            &active_video.thumbnail_url,
            152.0,
            Some(active_video.formatted_duration()),
            cx,
        );

        let all_for_video_tab = all_formats.clone();
        let all_for_audio_tab = all_formats.clone();

        let mut content = div()
            .flex()
            .flex_col()
            .gap(px(SP_MD))
            .child(
                div()
                    .w_full()
                    .rounded(px(RADIUS_MD))
                    .overflow_hidden()
                    .border_1()
                    .border_color(theme.border)
                    .child(thumb_el),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(SP_XS))
                    .child(
                        div()
                            .text_size(px(TEXT_XS))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(theme.text_secondary)
                            .child("OUTPUT TITLE"),
                    )
                    .child(self.picker_title_input.clone()),
            )
            .child(
                div()
                    .flex()
                    .gap(px(SP_SM))
                    .child(
                        div()
                            .id("tab-video")
                            .flex_1()
                            .h(px(32.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(RADIUS_SM))
                            .bg(if is_video_tab {
                                theme.accent
                            } else {
                                theme.card_bg
                            })
                            .cursor_pointer()
                            .text_size(px(TEXT_SM))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(if is_video_tab {
                                theme.accent_text
                            } else {
                                theme.text_secondary
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.format_tab = FormatTab::Video;
                                    if let Some(f) =
                                        all_for_video_tab.iter().find(|f| !f.is_audio_only)
                                    {
                                        this.selected_format_id = f.format_id.clone();
                                    }
                                    cx.notify();
                                }),
                            )
                            .child("Video"),
                    )
                    .child(
                        div()
                            .id("tab-audio")
                            .flex_1()
                            .h(px(32.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(RADIUS_SM))
                            .bg(if !is_video_tab {
                                theme.accent
                            } else {
                                theme.card_bg
                            })
                            .cursor_pointer()
                            .text_size(px(TEXT_SM))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(if !is_video_tab {
                                theme.accent_text
                            } else {
                                theme.text_secondary
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.format_tab = FormatTab::Audio;
                                    if let Some(f) =
                                        all_for_audio_tab.iter().find(|f| f.is_audio_only)
                                    {
                                        this.selected_format_id = f.format_id.clone();
                                    }
                                    cx.notify();
                                }),
                            )
                            .child("Audio Only"),
                    ),
            );

        // Live format list / loading / error state
        let formats_section = match picker_state {
            LoadState::Loading => div()
                .p(px(SP_MD))
                .rounded(px(RADIUS_SM))
                .bg(theme.card_bg)
                .border_1()
                .border_color(theme.border)
                .text_size(px(TEXT_SM))
                .text_color(theme.text_secondary)
                .child(if video.platform == MediaPlatform::YouTube {
                    "Extracting live YouTube stream formats via RustyPipe..."
                } else {
                    "Extracting stream formats via yt-dlp..."
                })
                .into_any_element(),
            LoadState::Error(err) => {
                let vid_retry = video.id.clone();
                render_error_card(
                    "Format extraction failed",
                    err,
                    "picker-retry-btn",
                    move |this, cx| this.load_picker_details(vid_retry.clone(), true, cx),
                    cx,
                )
            }
            _ if filtered_formats.is_empty() => div()
                .p(px(SP_MD))
                .rounded(px(RADIUS_SM))
                .bg(theme.card_bg)
                .border_1()
                .border_color(theme.border)
                .text_size(px(TEXT_XS))
                .text_color(theme.text_muted)
                .child(if video.platform == MediaPlatform::YouTube {
                    "No streams available for this tab (YouTube may require BotGuard/PO token for this video). You can still queue using default settings."
                } else {
                    "Direct stream URL ready to queue."
                })
                .into_any_element(),
            _ => {
                let mut rows = Vec::with_capacity(filtered_formats.len());
                for (i, fmt) in filtered_formats.into_iter().enumerate() {
                    let is_selected = selected_fmt
                        .as_ref()
                        .map(|s| s.format_id == fmt.format_id)
                        .unwrap_or(false);
                    let fmt_id = fmt.format_id.clone();
                    let codec_info = fmt
                        .codec
                        .clone()
                        .unwrap_or_else(|| fmt.container.clone());

                    let mut title_row = div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(px(TEXT_SM + 1.0))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(theme.text_primary)
                                .child(format!("{} · {}", fmt.label, fmt.container)),
                        );

                    if fmt.needs_muxing {
                        title_row = title_row.child(
                            div()
                                .px(px(5.0))
                                .py(px(1.0))
                                .rounded(px(4.0))
                                .bg(theme.badge_bg)
                                .text_size(px(10.0))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(theme.status_warning)
                                .child("Mux"),
                        );
                    }

                    rows.push(
                        div()
                            .id(SharedString::from(format!("fmt-row-{i}")))
                            .flex()
                            .items_center()
                            .justify_between()
                            .p(px(SP_MD))
                            .rounded(px(RADIUS_SM))
                            .bg(if is_selected {
                                theme.card_hover_bg
                            } else {
                                theme.card_bg
                            })
                            .border_1()
                            .border_color(if is_selected {
                                theme.accent
                            } else {
                                theme.border
                            })
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.selected_format_id = fmt_id.clone();
                                    cx.notify();
                                }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(title_row)
                                    .child(
                                        div()
                                            .text_size(px(TEXT_XS))
                                            .text_color(theme.text_secondary)
                                            .child(format!(
                                                "{codec_info} · {}",
                                                if fmt.needs_muxing {
                                                    "Adaptive + Best Audio"
                                                } else {
                                                    "Direct stream"
                                                }
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(TEXT_XS))
                                    .text_color(theme.text_secondary)
                                    .child(fmt.formatted_size()),
                            ),
                    );
                }

                div()
                    .flex()
                    .flex_col()
                    .gap(px(SP_SM))
                    .children(rows)
                    .into_any_element()
            }
        };

        content = content.child(formats_section);

        let source_url_now = active_video.source_url.clone();
        let source_url_queue = active_video.source_url.clone();
        let fmt_now = selected_fmt.clone();
        let fmt_queue = selected_fmt;

        content.child(
            div()
                .flex()
                .flex_row()
                .gap(px(SP_SM))
                .child(
                    div()
                        .id("btn-download-now")
                        .flex_1()
                        .h(px(38.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(RADIUS_SM))
                        .bg(theme.accent)
                        .hover(|s| s.bg(theme.accent_hover))
                        .cursor_pointer()
                        .text_size(px(TEXT_SM))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(theme.accent_text)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                let custom_title =
                                    this.picker_title_input.read(cx).value().to_string();
                                let title = if custom_title.trim().is_empty() {
                                    "Untitled Media".to_string()
                                } else {
                                    custom_title
                                };
                                if let Some(f) = &fmt_now {
                                    let ext = f.container.to_ascii_lowercase();
                                    this.enqueue_live_download(
                                        title,
                                        "",
                                        source_url_now.clone(),
                                        format!("{} · {}", f.label, f.container),
                                        &f.label,
                                        &ext,
                                        f.filesize_bytes,
                                        f.video_url.clone(),
                                        f.audio_url.clone(),
                                        f.headers.clone(),
                                        None,
                                        None,
                                        f.is_audio_only,
                                        f.needs_muxing,
                                        Some(DetectedMediaType::Mp4),
                                        cx,
                                    );
                                } else {
                                    let is_hls = source_url_now.to_ascii_lowercase().contains(".m3u8");
                                    this.enqueue_live_download(
                                        title,
                                        "",
                                        source_url_now.clone(),
                                        if is_hls { "HLS · MP4".into() } else { "Direct · MP4".into() },
                                        "direct",
                                        "mp4",
                                        None,
                                        Some(source_url_now.clone()),
                                        None,
                                        Vec::new(),
                                        None,
                                        None,
                                        false,
                                        false,
                                        Some(if is_hls { DetectedMediaType::Hls } else { DetectedMediaType::Mp4 }),
                                        cx,
                                    );
                                }
                                this.nav.update(cx, |nav, cx| {
                                    nav.set_inspector(InspectorMode::QuickQueue, cx);
                                });
                            }),
                        )
                        .child("Download Now"),
                )
                .child(
                    div()
                        .id("btn-add-to-queue")
                        .px(px(12.0))
                        .h(px(38.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(RADIUS_SM))
                        .bg(theme.card_bg)
                        .border_1()
                        .border_color(theme.border)
                        .hover(|s| s.bg(theme.card_hover_bg))
                        .cursor_pointer()
                        .text_size(px(TEXT_SM))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(theme.text_primary)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                let custom_title =
                                    this.picker_title_input.read(cx).value().to_string();
                                let title = if custom_title.trim().is_empty() {
                                    "Untitled Media".to_string()
                                } else {
                                    custom_title
                                };
                                if let Some(f) = &fmt_queue {
                                    let ext = f.container.to_ascii_lowercase();
                                    this.enqueue_live_download(
                                        title,
                                        "",
                                        source_url_queue.clone(),
                                        format!("{} · {}", f.label, f.container),
                                        &f.label,
                                        &ext,
                                        f.filesize_bytes,
                                        f.video_url.clone(),
                                        f.audio_url.clone(),
                                        f.headers.clone(),
                                        None,
                                        None,
                                        f.is_audio_only,
                                        f.needs_muxing,
                                        Some(DetectedMediaType::Mp4),
                                        cx,
                                    );
                                } else {
                                    let is_hls = source_url_queue.to_ascii_lowercase().contains(".m3u8");
                                    this.enqueue_live_download(
                                        title,
                                        "",
                                        source_url_queue.clone(),
                                        if is_hls { "HLS · MP4".into() } else { "Direct · MP4".into() },
                                        "direct",
                                        "mp4",
                                        None,
                                        Some(source_url_queue.clone()),
                                        None,
                                        Vec::new(),
                                        None,
                                        None,
                                        false,
                                        false,
                                        Some(if is_hls { DetectedMediaType::Hls } else { DetectedMediaType::Mp4 }),
                                        cx,
                                    );
                                }
                            }),
                        )
                        .child("+ Queue"),
                ),
        )
    }

    pub(crate) fn render_media_sniffer(&self, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let (active_url, active_filter, total_count, items) = {
            let b = self.browser.read(cx);
            let url = b
                .active_tab()
                .map(|t| t.url.clone())
                .unwrap_or_else(|| "about:blank".to_string());
            let total = b.detected_for_active().len();
            let filtered = b.filtered_detected_for_active();
            (url, b.sniffer_filter, total, filtered)
        };
        let is_real_url = !active_url.trim().is_empty() && active_url != "about:blank";
        let filters = [
            crate::browser_store::SnifferFilter::All,
            crate::browser_store::SnifferFilter::Video,
            crate::browser_store::SnifferFilter::Streams,
            crate::browser_store::SnifferFilter::Audio,
        ];

        div()
            .flex()
            .flex_col()
            .gap(px(SP_MD))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(SP_SM))
                    .child(
                        div()
                            .text_size(px(TEXT_XS))
                            .text_color(theme.text_secondary)
                            .child(format!("{total_count} stream(s) on active tab")),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .when(is_real_url, |el| {
                                let u = active_url.clone();
                                el.child(
                                    div()
                                        .id("btn-sniffer-extract-ytdlp")
                                        .px(px(8.0))
                                        .py(px(4.0))
                                        .rounded(px(RADIUS_SM))
                                        .bg(theme.card_bg)
                                        .border_1()
                                        .border_color(theme.border)
                                        .hover(|s| s.bg(theme.card_hover_bg))
                                        .cursor_pointer()
                                        .text_size(px(TEXT_XS))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(theme.accent)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.extract_universal_url_into_picker(u.clone(), cx);
                                        }))
                                        .child("Extract (yt-dlp)"),
                                )
                            })
                            .child(
                                div()
                                    .id("btn-sniffer-clear")
                                    .px(px(8.0))
                                    .py(px(4.0))
                                    .rounded(px(RADIUS_SM))
                                    .bg(theme.card_bg)
                                    .border_1()
                                    .border_color(theme.border)
                                    .hover(|s| s.bg(theme.card_hover_bg))
                                    .cursor_pointer()
                                    .text_size(px(TEXT_XS))
                                    .text_color(theme.text_secondary)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.browser.update(cx, |b, cx| b.clear_detected_active(cx));
                                    }))
                                    .child("Clear"),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.0))
                    .children(filters.into_iter().map(|f| {
                        let active = f == active_filter;
                        div()
                            .id(SharedString::from(format!("sniffer-filter-{}", f.label())))
                            .px(px(8.0))
                            .py(px(4.0))
                            .rounded(px(RADIUS_SM))
                            .bg(if active { theme.accent } else { theme.card_bg })
                            .border_1()
                            .border_color(if active { theme.accent } else { theme.border })
                            .cursor_pointer()
                            .text_size(px(TEXT_XS))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(if active {
                                theme.accent_text
                            } else {
                                theme.text_secondary
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.browser.update(cx, |b, cx| b.set_sniffer_filter(f, cx));
                            }))
                            .child(f.label())
                            .into_any_element()
                    })),
            )
            .when(items.is_empty(), |el| {
                el.child(
                    div()
                        .p(px(SP_MD))
                        .rounded(px(RADIUS_MD))
                        .bg(theme.card_bg)
                        .border_1()
                        .border_color(theme.border)
                        .text_size(px(TEXT_SM))
                        .text_color(theme.text_muted)
                        .child("No streams sniffed on this tab yet. Play a video in the browser or click 'Extract (yt-dlp)'."),
                )
            })
            .children(items.into_iter().enumerate().map(|(i, media)| {
                let media_dl = media.clone();
                let media_play = media.clone();
                let domain_hint = url::Url::parse(&media.url)
                    .ok()
                    .map(|u| format!("{}{}", u.host_str().unwrap_or(""), u.path()))
                    .unwrap_or_else(|| media.url.clone());

                div()
                    .flex()
                    .flex_col()
                    .gap(px(SP_SM))
                    .p(px(SP_MD))
                    .rounded(px(RADIUS_MD))
                    .bg(theme.card_bg)
                    .border_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .px(px(6.0))
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .bg(theme.badge_bg)
                                    .text_size(px(TEXT_XS))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(theme.status_active)
                                    .child(media.media_type.badge()),
                            )
                            .when_some(media.quality_hint.clone(), |el, q| {
                                el.child(
                                    div()
                                        .px(px(6.0))
                                        .py(px(2.0))
                                        .rounded(px(4.0))
                                        .bg(theme.surface_bg)
                                        .border_1()
                                        .border_color(theme.border)
                                        .text_size(px(TEXT_XS))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(theme.text_primary)
                                        .child(q),
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(TEXT_SM + 1.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(theme.text_primary)
                            .truncate()
                            .child(media.title_hint.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(TEXT_XS))
                            .text_color(theme.text_muted)
                            .truncate()
                            .child(domain_hint),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .id(SharedString::from(format!("btn-sniff-dl-{i}")))
                                    .flex_1()
                                    .h(px(30.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(RADIUS_SM))
                                    .bg(theme.accent)
                                    .hover(|s| s.bg(theme.accent_hover))
                                    .cursor_pointer()
                                    .text_size(px(TEXT_SM))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(theme.accent_text)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.enqueue_detected_media(&media_dl, cx);
                                    }))
                                    .child("Download"),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("btn-sniff-play-{i}")))
                                    .h(px(30.0))
                                    .px(px(12.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(RADIUS_SM))
                                    .bg(theme.surface_bg)
                                    .border_1()
                                    .border_color(theme.border)
                                    .hover(|s| s.bg(theme.card_hover_bg))
                                    .cursor_pointer()
                                    .text_size(px(TEXT_SM))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(theme.text_primary)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.play_detected_media(&media_play, cx);
                                    }))
                                    .child("Play"),
                            ),
                    )
            }))
    }

    #[allow(dead_code)]
    fn render_media_sniffer_legacy(&self, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap(px(SP_MD))
            .child(
                div()
                    .text_size(px(TEXT_SM))
                    .text_color(theme.text_secondary)
                    .child("Intercepted network streams (clicking Download queues and persists to SQLite):"),
            )
            .children(self.detected_media.iter().enumerate().map(|(i, media)| {
                let media_clone = media.clone();

                div()
                    .flex()
                    .flex_col()
                    .gap(px(SP_SM))
                    .p(px(SP_MD))
                    .rounded(px(RADIUS_MD))
                    .bg(theme.card_bg)
                    .border_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .px(px(6.0))
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .bg(theme.badge_bg)
                                    .text_size(px(TEXT_XS))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(theme.status_active)
                                    .child(media.media_type.badge()),
                            )
                            .child(
                                div()
                                    .text_size(px(TEXT_XS))
                                    .text_color(theme.text_secondary)
                                    .child(
                                        media
                                            .size_bytes
                                            .map(format_bytes)
                                            .unwrap_or_else(|| "Stream".to_string()),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(TEXT_SM + 1.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(theme.text_primary)
                            .child(media.title_hint.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(TEXT_XS))
                            .text_color(theme.text_muted)
                            .child(media.quality_hint.clone().unwrap_or_default()),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("btn-sniff-dl-{i}")))
                            .h(px(30.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(RADIUS_SM))
                            .bg(theme.accent)
                            .hover(|s| s.bg(theme.accent_hover))
                            .cursor_pointer()
                            .text_size(px(TEXT_SM))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(theme.accent_text)
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.enqueue_detected_media(&media_clone, cx);
                                }),
                            )
                            .child("Add to Queue"),
                    )
            }))
    }

    pub(crate) fn render_quick_queue(&self, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let dl_store = self.downloads.read(cx);
        let tasks = dl_store.tasks.clone();
        let etas = dl_store.eta_secs.clone();

        div()
            .flex()
            .flex_col()
            .gap(px(SP_SM))
            .child(if tasks.is_empty() {
                div()
                    .p(px(SP_MD))
                    .rounded(px(RADIUS_SM))
                    .bg(theme.card_bg)
                    .border_1()
                    .border_color(theme.border)
                    .text_size(px(TEXT_SM))
                    .text_color(theme.text_secondary)
                    .child("Queue is empty. Add a download from Home or Media Sniffer.")
                    .into_any_element()
            } else {
                let mut items: Vec<gpui::AnyElement> = Vec::new();
                for (idx, task) in tasks.into_iter().take(12).enumerate() {
                    let ratio = task.progress_ratio();
                    let pct = (ratio * 100.0).round() as u32;
                    let task_id = task.id;
                    let eta_text = etas
                        .get(&task_id)
                        .map(|s| format!(" · ETA {}", format_eta(*s)))
                        .unwrap_or_default();
                    let bar_color = match task.status {
                        DownloadStatus::Downloading | DownloadStatus::Completed => {
                            theme.status_active
                        }
                        DownloadStatus::Muxing | DownloadStatus::Paused => theme.status_warning,
                        DownloadStatus::Failed(_) => theme.status_error,
                        DownloadStatus::Queued => theme.text_muted,
                    };

                    let toggle_btn: Option<gpui::AnyElement> = match task.status {
                        DownloadStatus::Downloading | DownloadStatus::Queued => Some(
                            div()
                                .id(SharedString::from(format!("qq-pause-{idx}")))
                                .flex()
                            .items_center()
                            .gap(px(4.0))
                            .px(px(8.0))
                                .py(px(2.0))
                                .rounded(px(4.0))
                                .bg(theme.surface_bg)
                                .hover(move |s| s.bg(theme.card_hover_bg))
                                .cursor_pointer()
                                .text_size(px(11.0))
                                .text_color(theme.text_primary)
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        this.pause_download(task_id, cx);
                                    }),
                                )
                                .child("Pause")
                                .into_any_element(),
                        ),
                        DownloadStatus::Paused | DownloadStatus::Failed(_) => Some(
                            div()
                                .id(SharedString::from(format!("qq-resume-{idx}")))
                                .flex()
                            .items_center()
                            .gap(px(4.0))
                            .px(px(8.0))
                                .py(px(2.0))
                                .rounded(px(4.0))
                                .bg(theme.accent)
                                .hover(move |s| s.bg(theme.accent_hover))
                                .cursor_pointer()
                                .text_size(px(11.0))
                                .text_color(theme.accent_text)
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        this.resume_download(task_id, cx);
                                    }),
                                )
                                .child(if matches!(task.status, DownloadStatus::Paused) {
                                    "Resume"
                                } else {
                                    "Retry"
                                })
                                .into_any_element(),
                        ),
                        _ => None,
                    };

                    let mut card = div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .p(px(SP_MD))
                        .rounded(px(RADIUS_SM))
                        .bg(theme.card_bg)
                        .border_1()
                        .border_color(theme.border)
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
                                .w_full()
                                .h(px(5.0))
                                .rounded(px(999.0))
                                .bg(theme.surface_bg)
                                .overflow_hidden()
                                .child(div().h_full().w(relative(ratio)).bg(bar_color)),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap(px(SP_SM))
                                .min_w_0()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .truncate()
                                        .text_size(px(TEXT_XS))
                                        .text_color(if matches!(task.status, DownloadStatus::Failed(_)) {
                                            theme.status_error
                                        } else {
                                            theme.text_secondary
                                        })
                                        .child(format!("{} · {pct}%{eta_text}", task.status.label())),
                                )
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .text_size(px(TEXT_XS))
                                        .text_color(theme.text_secondary)
                                        .child(if task.speed_bytes_per_sec > 0 {
                                            format_speed(task.speed_bytes_per_sec)
                                        } else {
                                            task.format_label
                                        }),
                                ),
                        );

                    if let Some(btn) = toggle_btn {
                        card = card.child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_end()
                                .gap(px(6.0))
                                .child(btn),
                        );
                    }

                    items.push(card.into_any_element());
                }

                div()
                    .flex()
                    .flex_col()
                    .gap(px(SP_SM))
                    .children(items)
                    .into_any_element()
            })
            .child(
                div()
                    .id("btn-open-all-downloads")
                    .mt(px(SP_SM))
                    .h(px(32.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(RADIUS_SM))
                    .bg(theme.card_bg)
                    .border_1()
                    .border_color(theme.border)
                    .hover(|s| s.bg(theme.card_hover_bg))
                    .cursor_pointer()
                    .text_size(px(TEXT_SM))
                    .text_color(theme.text_primary)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.nav
                                .update(cx, |nav, cx| nav.navigate(AppRoute::Downloads, cx));
                        }),
                    )
                    .child("Open Full Downloads View →"),
            )
    }

    // --- Zone 5: Persistent Bottom Bar (32px Status Bar / 68px Mini-Player) ---

}
