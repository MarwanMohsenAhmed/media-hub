//! First-Run Welcome, Required Engines Check & Interactive Tutorial Modal.

use core_types::{ManagedToolId, ToolUpdateStage};
use gpui::{AnyElement, Context, FontWeight, MouseButton, div, prelude::*, px, relative, rgba};

use crate::theme::{
    RADIUS_LG, RADIUS_MD, RADIUS_SM, SP_LG, SP_MD, SP_SM, TEXT_BASE, TEXT_LG, TEXT_SM, TEXT_XS,
    Theme,
};
use crate::ui::icons::{Icon, svg_icon};
use crate::ui::shell::AppShell;
use crate::updater::CURRENT_APP_VERSION;

impl AppShell {
    pub(crate) fn render_onboarding_modal(
        &self,
        step: u8,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let step_clamped = step.clamp(1, 3);
        let any_busy = self.any_tool_busy();

        let ytdlp_ok = self.engine_status.ytdlp_path.is_some();
        let ffmpeg_ok = self.ffmpeg_status.path.is_some();
        let deno_ok = self.engine_status.deno_path.is_some() || self.engine_status.js_runtime.is_some();
        let botguard_ok = self.engine_status.botguard_path.is_some();
        let missing_count = [ytdlp_ok, ffmpeg_ok, deno_ok, botguard_ok]
            .into_iter()
            .filter(|&ok| !ok)
            .count();

        let body = match step_clamped {
            1 => self.render_onboarding_step_engines(
                ytdlp_ok,
                ffmpeg_ok,
                deno_ok,
                botguard_ok,
                missing_count,
                any_busy,
                theme,
                cx,
            ),
            2 => render_onboarding_step_basics(theme),
            _ => render_onboarding_step_browser(theme),
        };

        div()
            .id("onboarding-backdrop")
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation())
            .absolute()
            .inset_0()
            .bg(rgba(0x05070BCC))
            .flex()
            .items_center()
            .justify_center()
            .p(px(SP_LG))
            .child(
                div()
                    .id("onboarding-card")
                    .w(px(640.0))
                    .max_w_full()
                    .rounded(px(RADIUS_LG))
                    .bg(theme.surface_bg)
                    .border_1()
                    .border_color(theme.border)
                    .shadow_lg()
                    .p(px(SP_LG))
                    .flex()
                    .flex_col()
                    .gap(px(SP_MD))
                    // Header: Brand + Step Indicator + Skip
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(SP_SM))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(10.0))
                                    .child(
                                        div()
                                            .w(px(28.0))
                                            .h(px(28.0))
                                            .rounded(px(8.0))
                                            .bg(theme.accent)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .pl(px(2.0))
                                            .child(svg_icon(Icon::Play, 13.0, theme.accent_text)),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .child(
                                                div()
                                                    .text_size(px(TEXT_LG))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(theme.text_primary)
                                                    .child(format!(
                                                        "Welcome to MediaHub v{CURRENT_APP_VERSION}"
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(TEXT_XS))
                                                    .text_color(theme.text_muted)
                                                    .child(format!("Quick Setup & Tour · Step {step_clamped} of 3")),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .id("btn-onboard-skip")
                                    .px(px(10.0))
                                    .py(px(5.0))
                                    .rounded(px(RADIUS_SM))
                                    .hover(|s| s.bg(theme.card_hover_bg))
                                    .cursor_pointer()
                                    .text_size(px(TEXT_XS))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme.text_muted)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.complete_onboarding(cx);
                                    }))
                                    .child("Skip Tour"),
                            ),
                    )
                    // Step progress dots
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .children((1..=3).map(|i| {
                                let active = i == step_clamped;
                                let done = i < step_clamped;
                                div()
                                    .h(px(4.0))
                                    .flex_1()
                                    .rounded_full()
                                    .bg(if active || done {
                                        theme.accent
                                    } else {
                                        theme.border
                                    })
                                    .opacity(if done { 0.55 } else { 1.0 })
                            })),
                    )
                    // Step body
                    .child(body)
                    // Footer navigation
                    .child(
                        div()
                            .pt(px(SP_SM))
                            .border_t_1()
                            .border_color(theme.border)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(if step_clamped > 1 {
                                div()
                                    .id("btn-onboard-back")
                                    .h(px(34.0))
                                    .px(px(14.0))
                                    .rounded(px(RADIUS_SM))
                                    .bg(theme.card_bg)
                                    .border_1()
                                    .border_color(theme.border)
                                    .hover(|s| s.bg(theme.card_hover_bg))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .text_size(px(TEXT_SM))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme.text_primary)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.onboarding_step = Some(step_clamped - 1);
                                        cx.notify();
                                    }))
                                    .child("← Back")
                                    .into_any_element()
                            } else {
                                div().into_any_element()
                            })
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(SP_SM))
                                    .when(step_clamped < 3, |el| {
                                        el.child(
                                            div()
                                                .id("btn-onboard-next")
                                                .h(px(34.0))
                                                .px(px(18.0))
                                                .rounded(px(RADIUS_SM))
                                                .bg(theme.accent)
                                                .hover(|s| s.bg(theme.accent_hover))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor_pointer()
                                                .text_size(px(TEXT_SM))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(theme.accent_text)
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.onboarding_step = Some(step_clamped + 1);
                                                    cx.notify();
                                                }))
                                                .child(if step_clamped == 1 && missing_count > 0 {
                                                    "Skip for Now →"
                                                } else {
                                                    "Next →"
                                                }),
                                        )
                                    })
                                    .when(step_clamped == 3, |el| {
                                        el.child(
                                            div()
                                                .id("btn-onboard-finish")
                                                .h(px(34.0))
                                                .px(px(20.0))
                                                .rounded(px(RADIUS_SM))
                                                .bg(theme.accent)
                                                .hover(|s| s.bg(theme.accent_hover))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor_pointer()
                                                .text_size(px(TEXT_SM))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(theme.accent_text)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.complete_onboarding(cx);
                                                }))
                                                .child("Get Started ✓"),
                                        )
                                    }),
                            ),
                    ),
            )
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_onboarding_step_engines(
        &self,
        ytdlp_ok: bool,
        ffmpeg_ok: bool,
        deno_ok: bool,
        botguard_ok: bool,
        missing_count: usize,
        any_busy: bool,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tools = [
            (
                ManagedToolId::Ffmpeg,
                "FFmpeg",
                "Required for native video playback & merging high-res video + audio.",
                ffmpeg_ok,
            ),
            (
                ManagedToolId::YtDlp,
                "yt-dlp",
                "Powers TikTok, Instagram, X & 1,000+ site extraction + YouTube recovery.",
                ytdlp_ok,
            ),
            (
                ManagedToolId::Deno,
                "Deno JS Runtime",
                "Solves YouTube signature challenges for full-speed unthrottled downloads.",
                deno_ok,
            ),
            (
                ManagedToolId::BotGuard,
                "BotGuard Helper",
                "Improves YouTube anonymous feed & stream reliability.",
                botguard_ok,
            ),
        ];

        div()
            .flex()
            .flex_col()
            .gap(px(SP_MD))
            .child(
                div()
                    .text_size(px(TEXT_SM))
                    .text_color(theme.text_secondary)
                    .child(if missing_count > 0 {
                        "MediaHub checked your system and found missing media engines. Would you like to download and install them automatically now?"
                    } else {
                        "All required media engines are installed and ready on your PC!"
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .children(tools.into_iter().map(|(id, name, desc, ok)| {
                        let prog = self.tool_progress.get(&id);
                        let is_active = prog.map(|p| p.is_active()).unwrap_or(false);
                        let ratio = prog.and_then(|p| match &p.stage {
                            ToolUpdateStage::Downloading {
                                downloaded_bytes,
                                total_bytes: Some(total),
                                ..
                            } if *total > 0 => Some((*downloaded_bytes as f32 / *total as f32).clamp(0.0, 1.0)),
                            _ => None,
                        });
                        let status_text = if let Some(p) = prog {
                            match &p.stage {
                                ToolUpdateStage::Downloading { .. } => {
                                    ratio.map(|r| format!("{}%", (r * 100.0).round() as u32))
                                        .unwrap_or_else(|| "Downloading...".to_string())
                                }
                                ToolUpdateStage::Extracting => "Extracting...".to_string(),
                                ToolUpdateStage::Verifying => "Verifying...".to_string(),
                                ToolUpdateStage::Completed { .. } | ToolUpdateStage::UpToDate { .. } => "Ready".to_string(),
                                ToolUpdateStage::Failed(_) => "Failed".to_string(),
                                ToolUpdateStage::CheckingVersion => "Checking...".to_string(),
                            }
                        } else if ok {
                            "Ready".to_string()
                        } else {
                            "Missing".to_string()
                        };

                        div()
                            .p(px(12.0))
                            .rounded(px(RADIUS_MD))
                            .bg(theme.card_bg)
                            .border_1()
                            .border_color(theme.border)
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .child(
                                                div()
                                                    .text_size(px(TEXT_SM))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(theme.text_primary)
                                                    .child(name),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(TEXT_XS))
                                                    .text_color(theme.text_muted)
                                                    .child(desc),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .px(px(8.0))
                                            .py(px(3.0))
                                            .rounded_full()
                                            .bg(theme.surface_bg)
                                            .border_1()
                                            .border_color(if ok {
                                                theme.status_active
                                            } else if is_active {
                                                theme.accent
                                            } else {
                                                theme.status_warning
                                            })
                                            .text_size(px(TEXT_XS))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(if ok {
                                                theme.status_active
                                            } else if is_active {
                                                theme.accent
                                            } else {
                                                theme.status_warning
                                            })
                                            .child(status_text),
                                    ),
                            )
                            .when_some(ratio.filter(|_| is_active), |el, r| {
                                el.child(
                                    div()
                                        .w_full()
                                        .h(px(4.0))
                                        .rounded_full()
                                        .bg(theme.surface_bg)
                                        .overflow_hidden()
                                        .child(
                                            div()
                                                .h_full()
                                                .w(relative(r.clamp(0.0, 1.0)))
                                                .bg(theme.accent),
                                        ),
                                )
                            })
                            .into_any_element()
                    })),
            )
            .when(missing_count > 0, |el| {
                el.child(
                    div()
                        .id("btn-onboard-install-missing")
                        .h(px(38.0))
                        .w_full()
                        .rounded(px(RADIUS_SM))
                        .bg(if any_busy {
                            theme.card_bg
                        } else {
                            theme.accent
                        })
                        .hover(move |s| {
                            if any_busy {
                                s
                            } else {
                                s.bg(theme.accent_hover)
                            }
                        })
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap(px(8.0))
                        .cursor_pointer()
                        .text_size(px(TEXT_SM))
                        .font_weight(FontWeight::BOLD)
                        .text_color(if any_busy {
                            theme.text_muted
                        } else {
                            theme.accent_text
                        })
                        .when(!any_busy, |b| {
                            b.on_click(cx.listener(|this, _, _, cx| {
                                this.install_missing_or_update_all_tools(cx);
                            }))
                        })
                        .child(svg_icon(
                            Icon::Download,
                            14.0,
                            if any_busy {
                                theme.text_muted
                            } else {
                                theme.accent_text
                            },
                        ))
                        .child(if any_busy {
                            "Downloading & Installing Missing Engines...".to_string()
                        } else {
                            format!("Download & Install {missing_count} Missing Engine(s)")
                        }),
                )
            })
            .into_any_element()
    }
}

fn render_onboarding_step_basics(theme: Theme) -> AnyElement {
    let cards = [
        (
            Icon::Search,
            "1. Smart Omni-Bar",
            "Type to search YouTube, or paste any YouTube, TikTok, Instagram, X, or direct .mp4 / .m3u8 URL at the top.",
        ),
        (
            Icon::Play,
            "2. Native Cinema Player",
            "Watch with the Floating Glass HUD, switch qualities on the fly, pop out a Picture-in-Picture window, or go Fullscreen.",
        ),
        (
            Icon::Download,
            "3. Multi-Threaded Downloads",
            "Downloads run in parallel byte-range chunks with automatic FFmpeg muxing, Pause/Resume, and Local Library playback.",
        ),
    ];

    div()
        .flex()
        .flex_col()
        .gap(px(SP_SM))
        .child(
            div()
                .text_size(px(TEXT_SM))
                .text_color(theme.text_secondary)
                .child("Here is how to get the most out of MediaHub:"),
        )
        .children(cards.into_iter().map(|(icon, title, desc)| {
            div()
                .p(px(14.0))
                .rounded(px(RADIUS_MD))
                .bg(theme.card_bg)
                .border_1()
                .border_color(theme.border)
                .flex()
                .items_start()
                .gap(px(12.0))
                .child(
                    div()
                        .w(px(34.0))
                        .h(px(34.0))
                        .rounded(px(RADIUS_SM))
                        .bg(theme.badge_bg)
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_shrink_0()
                        .child(svg_icon(icon, 16.0, theme.accent)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .child(
                            div()
                                .text_size(px(TEXT_BASE))
                                .font_weight(FontWeight::BOLD)
                                .text_color(theme.text_primary)
                                .child(title),
                        )
                        .child(
                            div()
                                .text_size(px(TEXT_XS))
                                .text_color(theme.text_secondary)
                                .child(desc),
                        ),
                )
        }))
        .into_any_element()
}

fn render_onboarding_step_browser(theme: Theme) -> AnyElement {
    let steps = [
        (
            "Step 1 · Open Universal Browser",
            "Click 'Universal Browser' in the sidebar (or paste any website link in the top Omni-Bar) and pick TikTok, Instagram, X, Twitch, or any site.",
        ),
        (
            "Step 2 · Use 'Extract Page' for Full Qualities",
            "On any video post (TikTok, Instagram Reels, X, Reddit), click 'Extract Page' in the browser toolbar to open the Format Picker with resolutions & audio.",
        ),
        (
            "Step 3 · Live Media Sniffer (HLS / MP4)",
            "When a video plays inside the browser, MediaHub sniffs streams automatically. Click 'Detected Media (N)' to preview or download any intercepted stream.",
        ),
    ];

    div()
        .flex()
        .flex_col()
        .gap(px(SP_SM))
        .child(
            div()
                .text_size(px(TEXT_SM))
                .text_color(theme.text_secondary)
                .child("How to browse & download from 1,000+ websites:"),
        )
        .children(steps.into_iter().map(|(title, desc)| {
            div()
                .p(px(14.0))
                .rounded(px(RADIUS_MD))
                .bg(theme.card_bg)
                .border_1()
                .border_color(theme.border)
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(px(TEXT_BASE))
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme.text_primary)
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(TEXT_XS))
                        .text_color(theme.text_secondary)
                        .child(desc),
                )
        }))
        .into_any_element()
}
