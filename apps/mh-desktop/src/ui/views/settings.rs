//! Settings: 1-click toolchain setup with live progress & state
//! feedback, iOS spring toggle switches, iOS segmented controls,
//! download preferences, appearance/language, and maintenance.

use gpui::{AnyElement, Context, FontWeight, div, prelude::*, px, relative};
use mh_downloader::types::{QualityPreset, format_bytes};
use mh_storage::types::StoredSettings;
use mh_tools::{ToolInfo, ToolKind};

use crate::state::ToolActionFeedback;
use crate::strings::{Language, Strings};
use crate::theme::{
    RADIUS_LG, RADIUS_MD, SP_LG, SP_MD, SP_SM, SP_XS, TEXT_2XL, TEXT_BASE, TEXT_LG, TEXT_SM, Theme,
};
use crate::ui::components::ios_button::{ios_pill, ios_segment, ios_segmented_track, ios_switch};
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
        .child(
            ios_pill(
                ("tool-install", kind as usize),
                button_label,
                button_primary,
                is_busy,
                theme,
            )
            .on_click(cx.listener(move |shell, _, _, cx| {
                shell.install_tool(kind, cx);
            })),
        )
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
                    ios_pill(
                        "install-missing",
                        strings.install_missing.to_string(),
                        true,
                        false,
                        theme,
                    )
                    .on_click(cx.listener(move |shell, _, _, cx| {
                        for kind in missing.clone() {
                            shell.install_tool(kind, cx);
                        }
                    }))
                    .into_any_element()
                }))
                .child(
                    ios_pill(
                        "recheck-tools",
                        if rechecking {
                            strings.checking.to_string()
                        } else {
                            strings.recheck.to_string()
                        },
                        false,
                        rechecking,
                        theme,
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
            ios_pill(
                ("preset-setting", idx),
                preset.label(),
                selected,
                false,
                theme,
            )
            .on_click(cx.listener(move |shell, _, _, cx| {
                shell.set_default_preset(preset.clone(), cx);
            }))
            .into_any_element()
        })
        .collect();
    let count_pills: Vec<AnyElement> = (1_u8..=5)
        .map(|count| {
            ios_pill(
                ("concurrent", usize::from(count)),
                count.to_string(),
                settings.max_concurrent_downloads == count,
                false,
                theme,
            )
            .on_click(cx.listener(move |shell, _, _, cx| {
                shell.set_max_concurrent(count, cx);
            }))
            .into_any_element()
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
        .child(div().flex().gap(px(SP_SM)).children(count_pills))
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
                    ios_pill(
                        "apply-folder",
                        strings.apply.to_string(),
                        true,
                        false,
                        theme,
                    )
                    .on_click(cx.listener(|shell, _, _, cx| {
                        let raw = shell.folder_input.read(cx).value().trim().to_string();
                        if !raw.is_empty() {
                            shell.apply_download_folder(raw.into(), cx);
                        }
                    })),
                )
                .child(
                    ios_pill(
                        "reset-folder",
                        strings.reset_default.to_string(),
                        false,
                        false,
                        theme,
                    )
                    .on_click(cx.listener(|shell, _, _, cx| {
                        shell.apply_download_folder(StoredSettings::default().download_dir, cx);
                    })),
                )
                .child(
                    ios_pill(
                        "open-folder-setting",
                        strings.open_folder.to_string(),
                        false,
                        false,
                        theme,
                    )
                    .on_click(cx.listener(move |_, _, _, _| open_path_in_os(&folder_dir))),
                ),
        )
        .into_any_element();

    let appearance_body = div()
        .flex()
        .flex_col()
        .gap(px(SP_MD))
        .child(label(strings.theme_label, theme))
        .child(
            div().flex().child(
                ios_segmented_track(theme)
                    .child(
                        ios_segment("theme-dark", strings.theme_dark, settings.dark_mode, theme)
                            .on_click(
                                cx.listener(|shell, _, _, cx| shell.set_theme_dark(true, cx)),
                            ),
                    )
                    .child(
                        ios_segment(
                            "theme-light",
                            strings.theme_light,
                            !settings.dark_mode,
                            theme,
                        )
                        .on_click(cx.listener(|shell, _, _, cx| shell.set_theme_dark(false, cx))),
                    ),
            ),
        )
        .child(label(strings.language_label, theme))
        .child(
            div().flex().child(
                ios_segmented_track(theme)
                    .child(
                        ios_segment("lang-en", "English", settings.language_code != "ar", theme)
                            .on_click(
                                cx.listener(|shell, _, _, cx| shell.set_language(Language::En, cx)),
                            ),
                    )
                    .child(
                        ios_segment("lang-ar", "العربية", settings.language_code == "ar", theme)
                            .on_click(
                                cx.listener(|shell, _, _, cx| shell.set_language(Language::Ar, cx)),
                            ),
                    ),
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
                    ios_pill(
                        "check-updates-now",
                        if updates_checking {
                            strings.checking.to_string()
                        } else {
                            strings.check_updates_now.to_string()
                        },
                        false,
                        updates_checking,
                        theme,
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
                ios_pill(
                    "clear-cache",
                    strings.clear_cache.to_string(),
                    false,
                    false,
                    theme,
                )
                .on_click(cx.listener(|shell, _, _, cx| shell.clear_thumb_cache(cx))),
            ),
        )
        .child(label(strings.search_history_label, theme))
        .child(
            div().flex().child(
                ios_pill(
                    "clear-search-history",
                    strings.clear_search_history.to_string(),
                    false,
                    false,
                    theme,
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
