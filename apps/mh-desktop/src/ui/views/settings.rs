//! Settings: 1-click toolchain setup, download preferences,
//! appearance/language, and maintenance. Every change saves
//! immediately through AppShell controllers.

use gpui::{AnyElement, Context, FontWeight, div, prelude::*, px, relative};
use mh_downloader::types::{QualityPreset, format_bytes};
use mh_storage::types::StoredSettings;
use mh_tools::{ToolInfo, ToolKind};

use crate::strings::{Language, Strings};
use crate::theme::{
    RADIUS_LG, RADIUS_MD, SP_LG, SP_MD, SP_SM, TEXT_2XL, TEXT_BASE, TEXT_LG, TEXT_SM, Theme,
};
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

fn pill(
    id: impl Into<gpui::ElementId>,
    label: String,
    selected: bool,
    theme: Theme,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .px(px(SP_MD))
        .py(px(SP_SM))
        .rounded(px(999.))
        .bg(if selected { theme.primary } else { theme.card })
        .text_size(px(TEXT_SM))
        .font_weight(FontWeight::SEMIBOLD)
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
        .child(label)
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
    let badge_color = if ready { theme.success } else { theme.error };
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
                .gap(px(SP_SM))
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
        .child(
            pill(
                ("tool-install", kind as usize),
                if ready {
                    strings.update.to_string()
                } else {
                    strings.install.to_string()
                },
                !ready,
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
    let engines_body = div()
        .flex()
        .flex_col()
        .gap(px(SP_MD))
        .child(
            div()
                .flex()
                .gap(px(SP_SM))
                .children((!missing.is_empty()).then(|| {
                    pill(
                        "install-missing",
                        strings.install_missing.to_string(),
                        true,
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
                    pill("recheck-tools", strings.recheck.to_string(), false, theme)
                        .on_click(cx.listener(|shell, _, _, cx| shell.refresh_toolchain(cx))),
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
            pill(("preset-setting", idx), preset.label(), selected, theme)
                .on_click(cx.listener(move |shell, _, _, cx| {
                    shell.set_default_preset(preset.clone(), cx);
                }))
                .into_any_element()
        })
        .collect();
    let count_pills: Vec<AnyElement> = (1_u8..=5)
        .map(|count| {
            pill(
                ("concurrent", usize::from(count)),
                count.to_string(),
                settings.max_concurrent_downloads == count,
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
                    pill("apply-folder", strings.apply.to_string(), true, theme).on_click(
                        cx.listener(|shell, _, _, cx| {
                            let raw = shell.folder_input.read(cx).value().trim().to_string();
                            if !raw.is_empty() {
                                shell.apply_download_folder(raw.into(), cx);
                            }
                        }),
                    ),
                )
                .child(
                    pill(
                        "reset-folder",
                        strings.reset_default.to_string(),
                        false,
                        theme,
                    )
                    .on_click(cx.listener(|shell, _, _, cx| {
                        shell.apply_download_folder(StoredSettings::default().download_dir, cx);
                    })),
                )
                .child(
                    pill(
                        "open-folder-setting",
                        strings.open_folder.to_string(),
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
            div()
                .flex()
                .gap(px(SP_SM))
                .child(
                    pill(
                        "theme-dark",
                        strings.theme_dark.to_string(),
                        settings.dark_mode,
                        theme,
                    )
                    .on_click(cx.listener(|shell, _, _, cx| shell.set_theme_dark(true, cx))),
                )
                .child(
                    pill(
                        "theme-light",
                        strings.theme_light.to_string(),
                        !settings.dark_mode,
                        theme,
                    )
                    .on_click(cx.listener(|shell, _, _, cx| shell.set_theme_dark(false, cx))),
                ),
        )
        .child(label(strings.language_label, theme))
        .child(
            div()
                .flex()
                .gap(px(SP_SM))
                .child(
                    pill(
                        "lang-en",
                        "English".to_string(),
                        settings.language_code != "ar",
                        theme,
                    )
                    .on_click(cx.listener(|shell, _, _, cx| shell.set_language(Language::En, cx))),
                )
                .child(
                    pill(
                        "lang-ar",
                        "العربية".to_string(),
                        settings.language_code == "ar",
                        theme,
                    )
                    .on_click(cx.listener(|shell, _, _, cx| shell.set_language(Language::Ar, cx))),
                ),
        )
        .into_any_element();

    let toggle_row = |id: &'static str,
                      text: &'static str,
                      enabled: bool,
                      on_toggle: fn(&mut AppShell, bool, &mut Context<AppShell>),
                      cx: &mut Context<AppShell>|
     -> AnyElement {
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(label(text, theme))
            .child(
                div()
                    .flex()
                    .gap(px(SP_SM))
                    .children([true, false].map(|value| {
                        pill(
                            (id, value as usize),
                            if value {
                                strings.on_label.to_string()
                            } else {
                                strings.off_label.to_string()
                            },
                            enabled == value,
                            theme,
                        )
                        .on_click(cx.listener(move |shell, _, _, cx| on_toggle(shell, value, cx)))
                        .into_any_element()
                    })),
            )
            .into_any_element()
    };
    let updates_body = div()
        .flex()
        .flex_col()
        .gap(px(SP_MD))
        .child(toggle_row(
            "check-updates",
            strings.check_updates_label,
            settings.check_tool_updates,
            AppShell::set_check_tool_updates,
            cx,
        ))
        .child(toggle_row(
            "auto-ytdlp",
            strings.auto_update_ytdlp_label,
            settings.auto_update_ytdlp,
            AppShell::set_auto_update_ytdlp,
            cx,
        ))
        .child(
            div().flex().child(
                pill(
                    "check-updates-now",
                    strings.check_updates_now.to_string(),
                    false,
                    theme,
                )
                .on_click(cx.listener(|shell, _, _, cx| shell.check_tool_updates(cx))),
            ),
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
                pill("clear-cache", strings.clear_cache.to_string(), false, theme)
                    .on_click(cx.listener(|shell, _, _, cx| shell.clear_thumb_cache(cx))),
            ),
        )
        .child(label(strings.search_history_label, theme))
        .child(
            div().flex().child(
                pill(
                    "clear-search-history",
                    strings.clear_search_history.to_string(),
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
