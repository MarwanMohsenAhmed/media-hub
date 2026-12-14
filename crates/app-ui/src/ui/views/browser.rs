//! Universal Multi-Tab Browser View with Speed Dial, WebView2/WKWebView host, and Live Sniffer trigger.

use core_types::InspectorMode;
use gpui::{
    AnyElement, Bounds, Context, FontWeight, Pixels, SharedString, Window, canvas, div,
    prelude::*, px,
};

use crate::browser_host::ViewportRect;
use crate::theme::{
    RADIUS_LG, RADIUS_MD, RADIUS_SM, SP_LG, SP_MD, SP_SM, TEXT_BASE, TEXT_LG, TEXT_SM, TEXT_XS,
    Theme,
};
use crate::ui::icons::{Icon, svg_icon};
use crate::ui::shell::AppShell;

struct SpeedDialSite {
    id: &'static str,
    name: &'static str,
    subtitle: &'static str,
    url: &'static str,
    badge: &'static str,
}

const SPEED_DIAL_SITES: &[SpeedDialSite] = &[
    SpeedDialSite {
        id: "sd-tiktok",
        name: "TikTok",
        subtitle: "Short-form clips & live streams",
        url: "https://www.tiktok.com",
        badge: "TT",
    },
    SpeedDialSite {
        id: "sd-instagram",
        name: "Instagram",
        subtitle: "Reels, stories & video posts",
        url: "https://www.instagram.com",
        badge: "IG",
    },
    SpeedDialSite {
        id: "sd-x",
        name: "X / Twitter",
        subtitle: "Posts, spaces & embedded media",
        url: "https://x.com",
        badge: "X",
    },
    SpeedDialSite {
        id: "sd-facebook",
        name: "Facebook",
        subtitle: "Watch, Reels & public videos",
        url: "https://www.facebook.com/watch",
        badge: "FB",
    },
    SpeedDialSite {
        id: "sd-reddit",
        name: "Reddit",
        subtitle: "v.redd.it & community clips",
        url: "https://www.reddit.com",
        badge: "RD",
    },
    SpeedDialSite {
        id: "sd-twitch",
        name: "Twitch",
        subtitle: "VODs, clips & HLS livestreams",
        url: "https://www.twitch.tv",
        badge: "TW",
    },
    SpeedDialSite {
        id: "sd-vimeo",
        name: "Vimeo",
        subtitle: "HD & 4K creator showcases",
        url: "https://vimeo.com/watch",
        badge: "VM",
    },
    SpeedDialSite {
        id: "sd-dailymotion",
        name: "Dailymotion",
        subtitle: "Global video channels & HLS",
        url: "https://www.dailymotion.com",
        badge: "DM",
    },
];

pub fn render_browser_view(
    shell: &mut AppShell,
    theme: Theme,
    window: &Window,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let (tabs, active_tab_id, active_tab) = {
        let b = shell.browser.read(cx);
        (
            b.tabs.clone(),
            b.active_tab_id.clone(),
            b.active_tab().cloned(),
        )
    };

    let active_url = active_tab
        .as_ref()
        .map(|t| t.url.clone())
        .unwrap_or_else(|| "about:blank".to_string());
    let is_speed_dial = active_tab
        .as_ref()
        .map(|t| t.is_speed_dial())
        .unwrap_or(true);
    let detected_count = active_tab.as_ref().map(|t| t.detected_count).unwrap_or(0);
    let is_sniffer_open = matches!(
        shell.nav.read(cx).inspector,
        InspectorMode::MediaSniffer
    );
    let backend_supported = shell
        .browser_host
        .try_borrow()
        .map(|h| h.is_supported())
        .unwrap_or(true);

    let tab_strip = div()
        .flex()
        .items_center()
        .gap(px(6.0))
        .px(px(SP_MD))
        .py(px(6.0))
        .bg(theme.surface_bg)
        .border_b_1()
        .border_color(theme.border)
        .overflow_x_hidden()
        .children(tabs.into_iter().map(|tab| {
            let is_active = tab.id == active_tab_id;
            let tid_select = tab.id.clone();
            let tid_close = tab.id.clone();

            div()
                .id(SharedString::from(format!("browser-tab-{}", tab.id)))
                .h(px(30.0))
                .max_w(px(210.0))
                .pl(px(10.0))
                .pr(px(6.0))
                .rounded(px(RADIUS_SM))
                .bg(if is_active {
                    theme.card_bg
                } else {
                    theme.canvas_bg
                })
                .border_1()
                .border_color(if is_active {
                    theme.accent
                } else {
                    theme.border
                })
                .hover(|s| s.bg(theme.card_hover_bg))
                .flex()
                .items_center()
                .gap(px(6.0))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.browser_select_tab(&tid_select, cx);
                }))
                .when(tab.detected_count > 0, |el| {
                    el.child(
                        div()
                            .w(px(6.0))
                            .h(px(6.0))
                            .rounded_full()
                            .bg(theme.status_active)
                            .flex_shrink_0(),
                    )
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(TEXT_XS))
                        .font_weight(if is_active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(if is_active {
                            theme.text_primary
                        } else {
                            theme.text_secondary
                        })
                        .child(tab.title),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("browser-tab-close-{}", tab.id)))
                        .w(px(18.0))
                        .h(px(18.0))
                        .rounded(px(4.0))
                        .hover(|s| s.bg(theme.border))
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_shrink_0()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.browser_close_tab(&tid_close, cx);
                        }))
                        .child(svg_icon(Icon::Close, 10.0, theme.text_muted)),
                )
                .into_any_element()
        }))
        .child(
            div()
                .id("browser-new-tab")
                .w(px(28.0))
                .h(px(28.0))
                .rounded(px(RADIUS_SM))
                .bg(theme.canvas_bg)
                .border_1()
                .border_color(theme.border)
                .hover(|s| s.bg(theme.card_hover_bg))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .text_size(px(TEXT_SM))
                .font_weight(FontWeight::BOLD)
                .text_color(theme.text_primary)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.browser_open_url("about:blank", true, cx);
                }))
                .child("+"),
        );

    let toolbar = div()
        .flex()
        .items_center()
        .gap(px(SP_SM))
        .px(px(SP_MD))
        .py(px(8.0))
        .bg(theme.surface_bg)
        .border_b_1()
        .border_color(theme.border)
        .child(
            div()
                .id("browser-back")
                .w(px(30.0))
                .h(px(30.0))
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
                .text_color(theme.text_primary)
                .on_click(cx.listener(|this, _, _, cx| this.browser_go_back(cx)))
                .child("←"),
        )
        .child(
            div()
                .id("browser-fwd")
                .w(px(30.0))
                .h(px(30.0))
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
                .text_color(theme.text_primary)
                .on_click(cx.listener(|this, _, _, cx| this.browser_go_forward(cx)))
                .child("→"),
        )
        .child(
            div()
                .id("browser-reload")
                .w(px(30.0))
                .h(px(30.0))
                .rounded(px(RADIUS_SM))
                .bg(theme.card_bg)
                .border_1()
                .border_color(theme.border)
                .hover(|s| s.bg(theme.card_hover_bg))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .on_click(cx.listener(|this, _, _, cx| this.browser_reload(cx)))
                .child(svg_icon(Icon::Refresh, 13.0, theme.text_primary)),
        )
        .child(
            div()
                .id("browser-home")
                .w(px(30.0))
                .h(px(30.0))
                .rounded(px(RADIUS_SM))
                .bg(theme.card_bg)
                .border_1()
                .border_color(theme.border)
                .hover(|s| s.bg(theme.card_hover_bg))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.browser_navigate_active("about:blank", cx);
                }))
                .child(svg_icon(Icon::Home, 13.0, theme.text_primary)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .h(px(32.0))
                .px(px(10.0))
                .rounded(px(RADIUS_SM))
                .bg(theme.canvas_bg)
                .border_1()
                .border_color(theme.border)
                .flex()
                .items_center()
                .child(shell.browser_addr_input.clone()),
        )
        .when(!is_speed_dial, |el| {
            let extract_url = active_url.clone();
            el.child(
                div()
                    .id("browser-extract-page")
                    .h(px(32.0))
                    .px(px(12.0))
                    .rounded(px(RADIUS_SM))
                    .bg(theme.card_bg)
                    .border_1()
                    .border_color(theme.border)
                    .hover(|s| s.bg(theme.card_hover_bg))
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .cursor_pointer()
                    .text_size(px(TEXT_XS))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.extract_universal_url_into_picker(extract_url.clone(), cx);
                    }))
                    .child(svg_icon(Icon::Download, 12.0, theme.accent))
                    .child("Extract Page"),
            )
        })
        .child(
            div()
                .id("btn-browser-toggle-sniffer")
                .h(px(32.0))
                .px(px(12.0))
                .rounded(px(RADIUS_SM))
                .bg(if detected_count > 0 || is_sniffer_open {
                    theme.accent
                } else {
                    theme.card_bg
                })
                .border_1()
                .border_color(if detected_count > 0 || is_sniffer_open {
                    theme.accent
                } else {
                    theme.border
                })
                .hover(|s| {
                    if detected_count > 0 || is_sniffer_open {
                        s.bg(theme.accent_hover)
                    } else {
                        s.bg(theme.card_hover_bg)
                    }
                })
                .flex()
                .items_center()
                .gap(px(6.0))
                .cursor_pointer()
                .text_size(px(TEXT_XS))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if detected_count > 0 || is_sniffer_open {
                    theme.accent_text
                } else {
                    theme.text_primary
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.nav.update(cx, |nav, cx| {
                        let next = if matches!(nav.inspector, InspectorMode::MediaSniffer) {
                            InspectorMode::Closed
                        } else {
                            InspectorMode::MediaSniffer
                        };
                        nav.set_inspector(next, cx);
                    });
                }))
                .child(format!("Detected Media ({detected_count})")),
        );

    let viewport = if is_speed_dial {
        div()
            .id("browser-speed-dial")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p(px(SP_LG * 1.5))
            .flex()
            .flex_col()
            .gap(px(SP_LG))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(px(TEXT_LG))
                            .font_weight(FontWeight::BOLD)
                            .text_color(theme.text_primary)
                            .child("Universal Browser & Media Sniffer"),
                    )
                    .child(
                        div()
                            .text_size(px(TEXT_SM))
                            .text_color(theme.text_secondary)
                            .child("Browse any site with zero-CA network & DOM sniffing, or click Extract Page to pull streams via yt-dlp."),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(SP_MD))
                    .children(SPEED_DIAL_SITES.iter().map(|site| {
                        let target_url = site.url;
                        div()
                            .id(site.id)
                            .w(px(230.0))
                            .p(px(SP_MD))
                            .rounded(px(RADIUS_LG))
                            .bg(theme.card_bg)
                            .border_1()
                            .border_color(theme.border)
                            .hover(|s| s.bg(theme.card_hover_bg).border_color(theme.accent))
                            .flex()
                            .items_center()
                            .gap(px(SP_MD))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.browser_navigate_active(target_url, cx);
                            }))
                            .child(
                                div()
                                    .w(px(40.0))
                                    .h(px(40.0))
                                    .rounded(px(RADIUS_MD))
                                    .bg(theme.badge_bg)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(TEXT_SM))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme.accent)
                                    .child(site.badge),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .text_size(px(TEXT_BASE))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.text_primary)
                                            .child(site.name),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(TEXT_XS))
                                            .text_color(theme.text_muted)
                                            .child(site.subtitle),
                                    ),
                            )
                            .into_any_element()
                    })),
            )
            .into_any_element()
    } else {
        let host_rc = shell.browser_host.clone();
        let bounds_cell = shell.browser_viewport_bounds.clone();
        let tab_id_for_canvas = active_tab_id.clone();
        let url_for_canvas = active_url.clone();

        div()
            .id("browser-webview-host")
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .bg(theme.canvas_bg)
            .flex()
            .items_center()
            .justify_center()
            .when(!backend_supported, |el| {
                el.child(
                    div()
                        .max_w(px(480.0))
                        .p(px(SP_LG))
                        .rounded(px(RADIUS_LG))
                        .bg(theme.card_bg)
                        .border_1()
                        .border_color(theme.border)
                        .flex()
                        .flex_col()
                        .gap(px(SP_SM))
                        .child(
                            div()
                                .text_size(px(TEXT_BASE))
                                .font_weight(FontWeight::BOLD)
                                .text_color(theme.text_primary)
                                .child("Embedded WebView unavailable on this target"),
                        )
                        .child(
                            div()
                                .text_size(px(TEXT_SM))
                                .text_color(theme.text_secondary)
                                .child("Build on Windows (WebView2), macOS (WKWebView), or enable `--features linux-webview` with webkit2gtk-4.1. You can still click 'Extract Page' above to download via yt-dlp."),
                        ),
                )
            })
            .child(
                canvas(
                    move |_b, _w, _cx| {},
                    move |bounds: Bounds<Pixels>, _, window, _cx| {
                        let rect = ViewportRect {
                            x: (bounds.origin.x / px(1.0)) as f64,
                            y: (bounds.origin.y / px(1.0)) as f64,
                            width: (bounds.size.width / px(1.0)) as f64,
                            height: (bounds.size.height / px(1.0)) as f64,
                        };
                        bounds_cell.set(Some(rect));
                        if let Ok(mut host) = host_rc.try_borrow_mut() {
                            host.sync_viewport(
                                window,
                                Some(&tab_id_for_canvas),
                                Some(&url_for_canvas),
                                Some(rect),
                                true,
                            );
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
            .into_any_element()
    };

    let _ = window;
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .w_full()
        .bg(theme.canvas_bg)
        .child(tab_strip)
        .child(toolbar)
        .child(viewport)
        .into_any_element()
}
