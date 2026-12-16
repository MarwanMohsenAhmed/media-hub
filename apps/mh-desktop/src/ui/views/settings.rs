//! Settings: 1-click toolchain setup with live progress & state
//! feedback, iOS spring toggle switches, iOS segmented controls,
//! download preferences, appearance/language, and maintenance.

use gpui::{
    AnyElement, Context, Div, FontWeight, MouseButton, Stateful, div, linear_color_stop,
    linear_gradient, prelude::*, px, relative,
};
use mh_downloader::types::{QualityPreset, format_bytes};
use mh_storage::types::StoredSettings;
use mh_tools::{ToolInfo, ToolKind};

use crate::state::ToolActionFeedback;
use crate::strings::{Language, Strings};
use crate::theme::{
    CanvasTheme, LogoStyle, RADIUS_LG, RADIUS_MD, SP_LG, SP_MD, SP_SM, SP_XS, ShellThemePreset,
    SidebarStyle, TEXT_2XL, TEXT_BASE, TEXT_LG, TEXT_SM, Theme, TopbarTheme, WindowButtonsStyle,
};
use crate::ui::components::ios_button::{
    ios_disclosure_button, ios_preset_card, ios_selection_pill, ios_sliding_segment,
    ios_sliding_segmented_track, ios_spring_pill, ios_switch,
};

fn wire_interactive(
    el: Stateful<Div>,
    key: impl Into<String>,
    cx: &mut Context<AppShell>,
) -> Stateful<Div> {
    let key = key.into();
    let hover_key = key.clone();
    let down_key = key.clone();
    let up_key = key.clone();
    let out_key = key;
    el.on_hover(cx.listener(move |shell, hovered, _, cx| {
        shell.spring_hover(&hover_key, *hovered, cx);
    }))
    .on_mouse_down(
        MouseButton::Left,
        cx.listener(move |shell, _, _, cx| shell.spring_press(&down_key, cx)),
    )
    .on_mouse_up(
        MouseButton::Left,
        cx.listener(move |shell, _, _, cx| shell.spring_release(&up_key, cx)),
    )
    .on_mouse_up_out(
        MouseButton::Left,
        cx.listener(move |shell, _, _, cx| shell.spring_release(&out_key, cx)),
    )
}

fn wire_hover(
    el: Stateful<Div>,
    key: impl Into<String>,
    cx: &mut Context<AppShell>,
) -> Stateful<Div> {
    let key = key.into();
    el.on_hover(cx.listener(move |shell, hovered, _, cx| {
        shell.spring_hover(&key, *hovered, cx);
    }))
}

fn spring_pill(
    shell: &AppShell,
    id: &'static str,
    label: String,
    primary: bool,
    busy: bool,
    theme: Theme,
    cx: &mut Context<AppShell>,
) -> Stateful<Div> {
    let hover_t = shell.button_hover_t(id);
    let press_t = shell.button_press_t(id);
    let el = ios_spring_pill(id, label, primary, busy, hover_t, press_t, theme);
    if busy {
        el
    } else {
        wire_interactive(el, id, cx)
    }
}
use crate::ui::icons::{Icon, icon};
use crate::ui::shell::{AppShell, open_path_in_os};

fn section(title: &'static str, theme: Theme, body: AnyElement) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(SP_MD))
        .p(px(20.))
        .rounded(px(RADIUS_LG))
        .bg(theme.elevated)
        .border_1()
        .border_color(theme.border)
        .child(
            div()
                .text_size(px(TEXT_LG))
                .font_weight(FontWeight::BOLD)
                .text_color(theme.text_primary)
                .child(title),
        )
        .child(body)
        .into_any_element()
}

fn label(text: &'static str, theme: Theme) -> AnyElement {
    div()
        .text_size(px(TEXT_BASE))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.text_primary)
        .child(text)
        .into_any_element()
}

fn tool_card(
    shell: &AppShell,
    kind: ToolKind,
    info: &Option<ToolInfo>,
    theme: Theme,
    strings: Strings,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let ready = info.as_ref().is_some_and(ToolInfo::is_ready);
    let version = info
        .as_ref()
        .and_then(|info| info.version.clone())
        .unwrap_or_default();
    let source = if info.as_ref().is_some_and(|info| info.is_managed) {
        strings.source_managed
    } else {
        strings.source_system
    };
    let installing = shell.state.tool_installs.get(&kind).cloned();
    let is_busy = installing.is_some();
    let needs_approval = shell.pending_tool_approval == Some(kind);
    let feedback = shell.state.tool_feedback.get(&kind).cloned();
    let badge_color = if ready { theme.success } else { theme.error };

    let button_label = if is_busy {
        if ready {
            strings.updating.to_string()
        } else {
            strings.installing.to_string()
        }
    } else if needs_approval {
        strings.confirm_download.to_string()
    } else if ready {
        strings.update.to_string()
    } else {
        strings.install.to_string()
    };

    let button_primary = !ready || needs_approval || shell.state.tool_updates.contains_key(&kind);

    let feedback_chip = feedback.map(|fb| {
        let (text, color) = match fb {
            ToolActionFeedback::UpToDate => (strings.tool_up_to_date, theme.success),
            ToolActionFeedback::Installed => (strings.tool_installed, theme.success),
            ToolActionFeedback::Updated => (strings.tool_updated, theme.success),
            ToolActionFeedback::NeedsApproval => (strings.tool_approval_needed, theme.warning),
            ToolActionFeedback::Failed => (strings.tool_install_failed, theme.error),
        };
        div()
            .px(px(SP_SM))
            .py(px(4.))
            .rounded(px(RADIUS_MD))
            .bg(theme.card)
            .border_1()
            .border_color(color)
            .text_size(px(TEXT_SM))
            .font_weight(FontWeight::MEDIUM)
            .text_color(color)
            .child(text)
            .into_any_element()
    });

    div()
        .flex()
        .flex_col()
        .gap(px(SP_SM))
        .flex_1()
        .p(px(SP_MD))
        .rounded(px(RADIUS_MD))
        .bg(theme.surface)
        .border_1()
        .border_color(theme.border)
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(TEXT_BASE))
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme.text_primary)
                        .child(kind.display_name()),
                )
                .child(
                    div()
                        .px(px(SP_SM))
                        .py(px(2.))
                        .rounded(px(999.))
                        .bg(theme.card)
                        .text_size(px(TEXT_SM))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(badge_color)
                        .child(if ready {
                            strings.tool_ready
                        } else {
                            strings.tool_missing
                        }),
                ),
        )
        .child(
            div()
                .text_size(px(TEXT_SM))
                .text_color(theme.text_secondary)
                .child(match shell.state.tool_updates.get(&kind) {
                    Some(latest) => format!(
                        "{version} \u{b7} {source} \u{b7} {} {latest}",
                        strings.update_available
                    ),
                    None if ready => format!("{version} \u{b7} {source}"),
                    None => source.to_string(),
                }),
        )
        .children(installing.as_ref().map(|progress| {
            div()
                .flex()
                .flex_col()
                .gap(px(SP_XS))
                .child(
                    div()
                        .w_full()
                        .h(px(4.))
                        .rounded(px(999.))
                        .bg(theme.card)
                        .child(
                            div()
                                .h(px(4.))
                                .w(relative(progress.fraction.clamp(0.0, 1.0)))
                                .rounded(px(999.))
                                .bg(theme.primary),
                        ),
                )
                .child(
                    div()
                        .text_size(px(TEXT_SM))
                        .text_color(theme.text_secondary)
                        .child(progress.message.clone()),
                )
                .into_any_element()
        }))
        .children(feedback_chip)
        .child({
            let tool_btn_id = format!("tool-install-{}", kind as usize);
            let hover_t = shell.button_hover_t(&tool_btn_id);
            let press_t = shell.button_press_t(&tool_btn_id);
            let btn = ios_spring_pill(
                gpui::SharedString::from(tool_btn_id.clone()),
                button_label,
                button_primary,
                is_busy,
                hover_t,
                press_t,
                theme,
            )
            .on_click(cx.listener(move |shell, _, _, cx| {
                shell.install_tool(kind, cx);
            }));
            if is_busy {
                btn
            } else {
                wire_interactive(btn, tool_btn_id, cx)
            }
        })
        .into_any_element()
}

pub fn render(shell: &mut AppShell, cx: &mut Context<AppShell>) -> AnyElement {
    let theme = *Theme::global(cx);
    let strings = *Strings::global(cx);
    let settings = shell.state.settings.clone();

    let tools = [
        (ToolKind::YtDlp, &shell.state.toolchain.ytdlp),
        (ToolKind::Ffmpeg, &shell.state.toolchain.ffmpeg),
        (ToolKind::Deno, &shell.state.toolchain.deno),
    ];
    let missing: Vec<ToolKind> = tools
        .iter()
        .filter(|(_, info)| !info.as_ref().is_some_and(ToolInfo::is_ready))
        .map(|(kind, _)| *kind)
        .collect();
    let tool_cards: Vec<AnyElement> = tools
        .into_iter()
        .map(|(kind, info)| tool_card(shell, kind, info, theme, strings, cx))
        .collect();
    let rechecking = shell.state.toolchain_checking;
    let engines_body = div()
        .flex()
        .flex_col()
        .gap(px(SP_MD))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(SP_SM))
                .children((!missing.is_empty()).then(|| {
                    spring_pill(
                        shell,
                        "install-missing",
                        strings.install_missing.to_string(),
                        true,
                        false,
                        theme,
                        cx,
                    )
                    .on_click(cx.listener(move |shell, _, _, cx| {
                        for kind in missing.clone() {
                            shell.install_tool(kind, cx);
                        }
                    }))
                    .into_any_element()
                }))
                .child(
                    spring_pill(
                        shell,
                        "recheck-tools",
                        if rechecking {
                            strings.checking.to_string()
                        } else {
                            strings.recheck.to_string()
                        },
                        false,
                        rechecking,
                        theme,
                        cx,
                    )
                    .on_click(cx.listener(|shell, _, _, cx| shell.refresh_toolchain(true, cx))),
                ),
        )
        .child(div().flex().gap(px(SP_MD)).children(tool_cards))
        .into_any_element();

    let preset_pills: Vec<AnyElement> = QualityPreset::QUICK_PRESETS
        .iter()
        .enumerate()
        .map(|(idx, preset)| {
            let preset = preset.clone();
            let selected = settings.default_preset == preset.key();
            let pill_id = format!("preset-setting-{idx}");
            let hover_t = shell.button_hover_t(&pill_id);
            let press_t = shell.button_press_t(&pill_id);
            let el = ios_selection_pill(
                gpui::SharedString::from(pill_id.clone()),
                preset.label(),
                selected,
                None,
                hover_t,
                press_t,
                theme,
            )
            .on_click(cx.listener(move |shell, _, _, cx| {
                shell.set_default_preset(preset.clone(), cx);
            }));
            wire_interactive(el, pill_id, cx).into_any_element()
        })
        .collect();
    let conc_anim = shell.state.seg_concurrent_spring.value;
    let count_segments: Vec<AnyElement> = (1_u8..=5)
        .enumerate()
        .map(|(idx, count)| {
            let seg_id = format!("concurrent-{count}");
            let hover_t = shell.button_hover_t(&seg_id);
            let el = ios_sliding_segment(
                gpui::SharedString::from(seg_id.clone()),
                count.to_string(),
                idx,
                conc_anim,
                44.0,
                hover_t,
                theme,
            )
            .on_click(cx.listener(move |shell, _, _, cx| {
                shell.set_max_concurrent(count, cx);
            }));
            wire_hover(el, seg_id, cx).into_any_element()
        })
        .collect();
    let folder_dir = settings.download_dir.clone();
    let downloads_body = div()
        .flex()
        .flex_col()
        .gap(px(SP_MD))
        .child(label(strings.default_quality, theme))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(SP_SM))
                .children(preset_pills),
        )
        .child(label(strings.simultaneous, theme))
        .child(
            div().flex().child(
                ios_sliding_segmented_track(conc_anim, 5, 44.0, theme).children(count_segments),
            ),
        )
        .child(label(strings.download_folder, theme))
        .child(
            div()
                .text_size(px(TEXT_SM))
                .text_color(theme.text_secondary)
                .child(settings.download_dir.display().to_string()),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(SP_SM))
                .child(div().flex_1().child(shell.folder_input.clone()))
                .child(
                    spring_pill(
                        shell,
                        "apply-folder",
                        strings.apply.to_string(),
                        true,
                        false,
                        theme,
                        cx,
                    )
                    .on_click(cx.listener(|shell, _, _, cx| {
                        let raw = shell.folder_input.read(cx).value().trim().to_string();
                        if !raw.is_empty() {
                            shell.apply_download_folder(raw.into(), cx);
                        }
                    })),
                )
                .child(
                    spring_pill(
                        shell,
                        "reset-folder",
                        strings.reset_default.to_string(),
                        false,
                        false,
                        theme,
                        cx,
                    )
                    .on_click(cx.listener(|shell, _, _, cx| {
                        shell.apply_download_folder(StoredSettings::default().download_dir, cx);
                    })),
                )
                .child(
                    spring_pill(
                        shell,
                        "open-folder-setting",
                        strings.open_folder.to_string(),
                        false,
                        false,
                        theme,
                        cx,
                    )
                    .on_click(cx.listener(move |_, _, _, _| open_path_in_os(&folder_dir))),
                ),
        )
        .into_any_element();

    let active_canvas = CanvasTheme::from_key(&settings.canvas_theme);
    let active_topbar = TopbarTheme::from_key(&settings.topbar_theme);
    let active_logo = LogoStyle::from_key(&settings.logo_style);
    let active_sidebar = SidebarStyle::from_key(&settings.sidebar_style);
    let active_buttons = WindowButtonsStyle::from_key(&settings.window_buttons_style);
    let active_preset = ShellThemePreset::detect(
        active_canvas,
        active_topbar,
        active_logo,
        active_sidebar,
        active_buttons,
    );
    let customize_expanded = shell.state.appearance_customize_expanded;
    let custom_t = shell.state.customize_spring.value;

    let choice_pill = |id: String,
                       name: &'static str,
                       is_selected: bool,
                       swatch: Option<AnyElement>,
                       hover_t: f32,
                       press_t: f32,
                       cx: &mut Context<AppShell>| {
        let el = ios_selection_pill(id.clone(), name, is_selected, swatch, hover_t, press_t, theme);
        wire_interactive(el, id, cx)
    };

    let preset_cards = ShellThemePreset::ALL
        .into_iter()
        .map(|preset| {
            let (canvas, topbar, _logo, sidebar, buttons) = preset.parts();
            let (canvas_bg, canvas_primary) = theme.canvas_swatch(canvas);
            let tb_pal = theme.topbar_palette_for(topbar);
            let sb_pal = theme.sidebar_palette_for(sidebar);
            let (close_dot, min_dot, max_dot) = theme.window_buttons_preview(buttons);
            let left_buttons = buttons.is_left_side();
            let is_selected = active_preset == Some(preset);
            let name = strings.preset_name(preset);
            let search_r = if tb_pal.search_radius > 10.0 { 999.0 } else { 2.0 };
            let card_id = format!("shell-preset-{}", canvas.key());
            let hover_t = shell.button_hover_t(&card_id);
            let press_t = shell.button_press_t(&card_id);

            let preview = div()
                .flex()
                .flex_col()
                .w_full()
                .h(px(62.))
                .rounded(px(6.))
                .overflow_hidden()
                .border_1()
                .border_color(tb_pal.border)
                .bg(canvas_bg)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .h(px(15.))
                        .px(px(6.))
                        .bg(tb_pal.background)
                        .border_b_1()
                        .border_color(tb_pal.border)
                        .child(if left_buttons {
                            div()
                                .flex()
                                .items_center()
                                .gap(px(3.))
                                .child(div().w(px(4.)).h(px(4.)).rounded(px(999.)).bg(close_dot))
                                .child(div().w(px(4.)).h(px(4.)).rounded(px(999.)).bg(min_dot))
                                .child(div().w(px(4.)).h(px(4.)).rounded(px(999.)).bg(max_dot))
                                .into_any_element()
                        } else {
                            div()
                                .w(px(7.))
                                .h(px(5.))
                                .rounded(px(1.5))
                                .bg(canvas_primary)
                                .into_any_element()
                        })
                        .child(
                            div()
                                .w(px(44.))
                                .h(px(6.))
                                .rounded(px(search_r))
                                .bg(tb_pal.input_bg)
                                .border_1()
                                .border_color(tb_pal.input_border),
                        )
                        .child(if left_buttons {
                            div().w(px(14.)).into_any_element()
                        } else {
                            div()
                                .flex()
                                .items_center()
                                .gap(px(2.))
                                .child(div().w(px(4.)).h(px(4.)).rounded(px(1.)).bg(tb_pal.text_muted))
                                .child(div().w(px(4.)).h(px(4.)).rounded(px(1.)).bg(tb_pal.text_muted))
                                .child(div().w(px(4.)).h(px(4.)).rounded(px(1.)).bg(close_dot))
                                .into_any_element()
                        }),
                )
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(3.))
                                .w(px(30.))
                                .h_full()
                                .p(px(4.))
                                .bg(sb_pal.background)
                                .border_r_1()
                                .border_color(sb_pal.border)
                                .child(div().h(px(6.)).rounded(px(2.)).bg(sb_pal.active_bg))
                                .child(div().h(px(4.)).rounded(px(2.)).bg(sb_pal.hover_bg))
                                .child(div().h(px(4.)).rounded(px(2.)).bg(sb_pal.hover_bg)),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(4.))
                                .flex_1()
                                .p(px(5.))
                                .child(
                                    div()
                                        .w(px(32.))
                                        .h(px(5.))
                                        .rounded(px(999.))
                                        .bg(canvas_primary),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .gap(px(4.))
                                        .flex_1()
                                        .child(
                                            div()
                                                .flex_1()
                                                .rounded(px(3.))
                                                .bg(tb_pal.control_bg.alpha(0.5)),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .rounded(px(3.))
                                                .bg(tb_pal.control_bg.alpha(0.5)),
                                        ),
                                ),
                        ),
                )
                .into_any_element();

            let footer = div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(4.))
                .child(
                    div()
                        .text_size(px(TEXT_SM))
                        .font_weight(if is_selected {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(theme.text_primary)
                        .child(name),
                )
                .when(is_selected, |el| {
                    el.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .w(px(16.))
                            .h(px(16.))
                            .rounded(px(999.))
                            .bg(theme.primary)
                            .child(icon(Icon::Check, 11., theme.on_primary)),
                    )
                })
                .into_any_element();

            let card = ios_preset_card(
                card_id.clone(),
                is_selected,
                hover_t,
                press_t,
                theme,
                preview,
                footer,
            )
            .on_click(cx.listener(move |shell, _, _, cx| shell.apply_shell_preset(preset, cx)));
            wire_interactive(card, card_id, cx)
        })
        .collect::<Vec<_>>();

    let canvas_options = CanvasTheme::ALL.into_iter().map(|variant| {
        let (bg, primary) = theme.canvas_swatch(variant);
        let name = match variant {
            CanvasTheme::Default => strings.topbar_default,
            CanvasTheme::MacOS => strings.style_macos,
            CanvasTheme::ClassicMac => strings.style_classic_mac,
            CanvasTheme::Win11 => strings.style_win11,
            CanvasTheme::WinXP => strings.style_winxp,
            CanvasTheme::Win98 => strings.style_win98,
            CanvasTheme::Ubuntu => strings.style_ubuntu,
            CanvasTheme::Oled => strings.style_oled,
            CanvasTheme::Nord => strings.style_nord,
            CanvasTheme::Catppuccin => strings.style_catppuccin,
        };
        let dot = div()
            .w(px(16.))
            .h(px(16.))
            .rounded(px(999.))
            .bg(linear_gradient(
                135.,
                linear_color_stop(bg, 0.),
                linear_color_stop(primary, 1.),
            ))
            .border_1()
            .border_color(theme.border)
            .into_any_element();
        let pill_id = format!("canvas-theme-{}", variant.key());
        let hover_t = shell.button_hover_t(&pill_id);
        let press_t = shell.button_press_t(&pill_id);
        choice_pill(
            pill_id,
            name,
            active_canvas == variant,
            Some(dot),
            hover_t,
            press_t,
            cx,
        )
        .on_click(cx.listener(move |shell, _, _, cx| shell.set_canvas_theme(variant, cx)))
    })
    .collect::<Vec<_>>();

    let topbar_options = TopbarTheme::ALL.into_iter().map(|variant| {
        let palette = theme.topbar_palette_for(variant);
        let name = match variant {
            TopbarTheme::Default => strings.topbar_default,
            TopbarTheme::MacOS => strings.style_macos,
            TopbarTheme::ClassicMac => strings.style_classic_mac,
            TopbarTheme::Win11 => strings.style_win11,
            TopbarTheme::WinXP => strings.style_winxp,
            TopbarTheme::Win98 => strings.style_win98,
            TopbarTheme::Ubuntu => strings.style_ubuntu,
            TopbarTheme::Oled => strings.style_oled,
            TopbarTheme::Nord => strings.style_nord,
            TopbarTheme::Catppuccin => strings.style_catppuccin,
            TopbarTheme::Midnight => strings.topbar_midnight,
            TopbarTheme::Sunset => strings.topbar_sunset,
            TopbarTheme::Ocean => strings.topbar_ocean,
            TopbarTheme::Forest => strings.topbar_forest,
            TopbarTheme::Amethyst => strings.topbar_amethyst,
        };
        let swatch = linear_gradient(
            135.,
            linear_color_stop(palette.swatch, 0.),
            linear_color_stop(palette.swatch_end, 1.),
        );
        let dot = div()
            .w(px(16.))
            .h(px(16.))
            .rounded(px(999.))
            .bg(swatch)
            .border_1()
            .border_color(palette.border)
            .into_any_element();
        let pill_id = format!("topbar-theme-{}", variant.key());
        let hover_t = shell.button_hover_t(&pill_id);
        let press_t = shell.button_press_t(&pill_id);
        choice_pill(
            pill_id,
            name,
            active_topbar == variant,
            Some(dot),
            hover_t,
            press_t,
            cx,
        )
        .on_click(cx.listener(move |shell, _, _, cx| shell.set_topbar_theme(variant, cx)))
    })
    .collect::<Vec<_>>();

    let logo_options = LogoStyle::ALL.into_iter().map(|style| {
        let name = match style {
            LogoStyle::Default => strings.topbar_default,
            LogoStyle::MacOS => strings.style_macos,
            LogoStyle::ClassicMac => strings.style_classic_mac,
            LogoStyle::Win11 => strings.style_win11,
            LogoStyle::WinXP => strings.style_winxp,
            LogoStyle::Win98 => strings.style_win98,
            LogoStyle::Ubuntu => strings.style_ubuntu,
            LogoStyle::Minimal => strings.style_minimal,
        };
        let pill_id = format!("logo-style-{}", style.key());
        let hover_t = shell.button_hover_t(&pill_id);
        let press_t = shell.button_press_t(&pill_id);
        choice_pill(
            pill_id,
            name,
            active_logo == style,
            None,
            hover_t,
            press_t,
            cx,
        )
        .on_click(cx.listener(move |shell, _, _, cx| shell.set_logo_style(style, cx)))
    })
    .collect::<Vec<_>>();

    let sidebar_options = SidebarStyle::ALL.into_iter().map(|style| {
        let palette = theme.sidebar_palette_for(style);
        let name = match style {
            SidebarStyle::Default => strings.topbar_default,
            SidebarStyle::MacOS => strings.style_macos,
            SidebarStyle::ClassicMac => strings.style_classic_mac,
            SidebarStyle::Win11 => strings.style_win11,
            SidebarStyle::WinXP => strings.style_winxp,
            SidebarStyle::Win98 => strings.style_win98,
            SidebarStyle::Ubuntu => strings.style_ubuntu,
            SidebarStyle::Oled => strings.style_oled,
            SidebarStyle::Nord => strings.style_nord,
            SidebarStyle::Catppuccin => strings.style_catppuccin,
        };
        let dot = div()
            .w(px(16.))
            .h(px(16.))
            .rounded(px(4.))
            .bg(palette.swatch)
            .border_1()
            .border_color(palette.indicator)
            .into_any_element();
        let pill_id = format!("sidebar-style-{}", style.key());
        let hover_t = shell.button_hover_t(&pill_id);
        let press_t = shell.button_press_t(&pill_id);
        choice_pill(
            pill_id,
            name,
            active_sidebar == style,
            Some(dot),
            hover_t,
            press_t,
            cx,
        )
        .on_click(cx.listener(move |shell, _, _, cx| shell.set_sidebar_style(style, cx)))
    })
    .collect::<Vec<_>>();

    let window_button_options = WindowButtonsStyle::ALL.into_iter().map(|style| {
        let name = match style {
            WindowButtonsStyle::Win11 => strings.style_win11,
            WindowButtonsStyle::MacOS => strings.style_macos,
            WindowButtonsStyle::ClassicMac => strings.style_classic_mac,
            WindowButtonsStyle::WinXP => strings.style_winxp,
            WindowButtonsStyle::Win98 => strings.style_win98,
            WindowButtonsStyle::Ubuntu => strings.style_ubuntu,
        };
        let pill_id = format!("win-buttons-{}", style.key());
        let hover_t = shell.button_hover_t(&pill_id);
        let press_t = shell.button_press_t(&pill_id);
        choice_pill(
            pill_id,
            name,
            active_buttons == style,
            None,
            hover_t,
            press_t,
            cx,
        )
        .on_click(cx.listener(move |shell, _, _, cx| shell.set_window_buttons(style, cx)))
    })
    .collect::<Vec<_>>();

    let customize_hover_t = shell.button_hover_t("toggle-customize-appearance");
    let customize_press_t = shell.button_press_t("toggle-customize-appearance");
    let customize_btn = wire_interactive(
        ios_disclosure_button(
            "toggle-customize-appearance",
            customize_expanded,
            strings.customize_parts,
            active_preset.is_none().then_some(strings.custom_theme_badge),
            customize_hover_t,
            customize_press_t,
            theme,
        )
        .on_click(cx.listener(|shell, _, _, cx| {
            shell.toggle_appearance_customize(cx);
        })),
        "toggle-customize-appearance",
        cx,
    );

    let theme_seg_anim = shell.state.seg_theme_spring.value;
    let theme_seg_dark = wire_hover(
        ios_sliding_segment(
            "theme-dark",
            strings.theme_dark,
            0,
            theme_seg_anim,
            96.0,
            shell.button_hover_t("theme-dark"),
            theme,
        )
        .on_click(cx.listener(|shell, _, _, cx| shell.set_theme_dark(true, cx))),
        "theme-dark",
        cx,
    );
    let theme_seg_light = wire_hover(
        ios_sliding_segment(
            "theme-light",
            strings.theme_light,
            1,
            theme_seg_anim,
            96.0,
            shell.button_hover_t("theme-light"),
            theme,
        )
        .on_click(cx.listener(|shell, _, _, cx| shell.set_theme_dark(false, cx))),
        "theme-light",
        cx,
    );

    let lang_seg_anim = shell.state.seg_lang_spring.value;
    let lang_seg_en = wire_hover(
        ios_sliding_segment(
            "lang-en",
            "English",
            0,
            lang_seg_anim,
            96.0,
            shell.button_hover_t("lang-en"),
            theme,
        )
        .on_click(cx.listener(|shell, _, _, cx| shell.set_language(Language::En, cx))),
        "lang-en",
        cx,
    );
    let lang_seg_ar = wire_hover(
        ios_sliding_segment(
            "lang-ar",
            "العربية",
            1,
            lang_seg_anim,
            96.0,
            shell.button_hover_t("lang-ar"),
            theme,
        )
        .on_click(cx.listener(|shell, _, _, cx| shell.set_language(Language::Ar, cx))),
        "lang-ar",
        cx,
    );

    let appearance_body = div()
        .flex()
        .flex_col()
        .gap(px(SP_MD))
        .child(label(strings.theme_label, theme))
        .child(
            div().flex().child(
                ios_sliding_segmented_track(theme_seg_anim, 2, 96.0, theme)
                    .child(theme_seg_dark)
                    .child(theme_seg_light),
            ),
        )
        .child(label(strings.theme_preset_label, theme))
        .child(div().flex().flex_wrap().gap(px(SP_SM)).children(preset_cards))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .flex_wrap()
                .gap(px(SP_SM))
                .pt(px(SP_XS))
                .child(customize_btn)
                .child(
                    spring_pill(
                        shell,
                        "reset-theme-defaults",
                        strings.reset_default.to_string(),
                        false,
                        false,
                        theme,
                        cx,
                    )
                    .on_click(cx.listener(|shell, _, _, cx| shell.reset_theme_defaults(cx))),
                ),
        )
        .when(custom_t > 0.02, |el| {
            el.child(
                div()
                    .opacity(custom_t.clamp(0.0, 1.0))
                    .flex()
                    .flex_col()
                    .gap(px(SP_MD))
                    .p(px(SP_MD))
                    .rounded(px(RADIUS_MD))
                    .bg(theme.surface)
                    .border_1()
                    .border_color(theme.border)
                    .child(label(strings.canvas_theme_label, theme))
                    .child(div().flex().flex_wrap().gap(px(SP_SM)).children(canvas_options))
                    .child(label(strings.topbar_theme_label, theme))
                    .child(div().flex().flex_wrap().gap(px(SP_SM)).children(topbar_options))
                    .child(label(strings.logo_style_label, theme))
                    .child(div().flex().flex_wrap().gap(px(SP_SM)).children(logo_options))
                    .child(label(strings.sidebar_style_label, theme))
                    .child(div().flex().flex_wrap().gap(px(SP_SM)).children(sidebar_options))
                    .child(label(strings.window_buttons_label, theme))
                    .child(div().flex().flex_wrap().gap(px(SP_SM)).children(window_button_options)),
            )
        })
        .child(label(strings.language_label, theme))
        .child(
            div().flex().child(
                ios_sliding_segmented_track(lang_seg_anim, 2, 96.0, theme)
                    .child(lang_seg_en)
                    .child(lang_seg_ar),
            ),
        )
        .into_any_element();

    let check_anim = shell.state.switch_check_updates_spring.value;
    let auto_anim = shell.state.switch_auto_ytdlp_spring.value;
    let updates_checking = shell.state.updates_checking;
    let updates_last = shell.state.updates_last_result.clone();
    let updates_body = div()
        .flex()
        .flex_col()
        .gap(px(SP_MD))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(label(strings.check_updates_label, theme))
                .child(
                    ios_switch(
                        "switch-check-updates",
                        settings.check_tool_updates,
                        check_anim,
                        theme,
                    )
                    .on_click(cx.listener(move |shell, _, _, cx| {
                        shell.set_check_tool_updates(!settings.check_tool_updates, cx);
                    })),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(label(strings.auto_update_ytdlp_label, theme))
                .child(
                    ios_switch(
                        "switch-auto-ytdlp",
                        settings.auto_update_ytdlp,
                        auto_anim,
                        theme,
                    )
                    .on_click(cx.listener(move |shell, _, _, cx| {
                        shell.set_auto_update_ytdlp(!settings.auto_update_ytdlp, cx);
                    })),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(SP_MD))
                .child(
                    spring_pill(
                        shell,
                        "check-updates-now",
                        if updates_checking {
                            strings.checking.to_string()
                        } else {
                            strings.check_updates_now.to_string()
                        },
                        false,
                        updates_checking,
                        theme,
                        cx,
                    )
                    .on_click(cx.listener(|shell, _, _, cx| shell.check_tool_updates(true, cx))),
                )
                .children(updates_last.map(|result| {
                    div()
                        .text_size(px(TEXT_SM))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.text_secondary)
                        .child(result)
                        .into_any_element()
                })),
        )
        .into_any_element();

    let maintenance_body = div()
        .flex()
        .flex_col()
        .gap(px(SP_MD))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(label(strings.thumb_cache, theme))
                .child(
                    div()
                        .text_size(px(TEXT_SM))
                        .text_color(theme.text_secondary)
                        .child(format_bytes(shell.state.thumb_cache_bytes)),
                ),
        )
        .child(
            div().flex().child(
                spring_pill(
                    shell,
                    "clear-cache",
                    strings.clear_cache.to_string(),
                    false,
                    false,
                    theme,
                    cx,
                )
                .on_click(cx.listener(|shell, _, _, cx| shell.clear_thumb_cache(cx))),
            ),
        )
        .child(label(strings.search_history_label, theme))
        .child(
            div().flex().child(
                spring_pill(
                    shell,
                    "clear-search-history",
                    strings.clear_search_history.to_string(),
                    false,
                    false,
                    theme,
                    cx,
                )
                .on_click(cx.listener(|shell, _, _, cx| shell.clear_search_history(cx))),
            ),
        )
        .into_any_element();

    div()
        .flex()
        .flex_col()
        .gap(px(SP_LG))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(SP_SM))
                .child(icon(Icon::Settings, 24., theme.primary))
                .child(
                    div()
                        .text_size(px(TEXT_2XL))
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme.text_primary)
                        .child(strings.settings_title),
                ),
        )
        .child(section(strings.section_engines, theme, engines_body))
        .child(section(strings.updates_section, theme, updates_body))
        .child(section(strings.section_downloads, theme, downloads_body))
        .child(section(strings.section_appearance, theme, appearance_body))
        .child(section(
            strings.section_maintenance,
            theme,
            maintenance_body,
        ))
        .into_any_element()
}
