//! Design tokens: spacing, radius, typography, and the Dark and
//! Light palettes every screen shares. Colors live here only, so
//! a palette change is one edit, never a hunt through screens.

#![allow(dead_code)]

use gpui::{App, Global, Rgba, rgb};

pub const SP_XS: f32 = 4.0;
pub const SP_SM: f32 = 8.0;
pub const SP_MD: f32 = 12.0;
pub const SP_LG: f32 = 16.0;
pub const SP_XL: f32 = 24.0;

pub const RADIUS_XS: f32 = 4.0;
pub const RADIUS_SM: f32 = 8.0;
pub const RADIUS_MD: f32 = 10.0;
pub const RADIUS_LG: f32 = 12.0;

/// YouTube-matched type scale (Roboto / Segoe UI).
pub const TEXT_2XS: f32 = 11.0;
pub const TEXT_XS: f32 = 12.0;
pub const TEXT_SM: f32 = 13.0;
pub const TEXT_BASE: f32 = 14.0;
pub const TEXT_MD: f32 = 15.0;
pub const TEXT_LG: f32 = 18.0;
pub const TEXT_XL: f32 = 20.0;
pub const TEXT_2XL: f32 = 24.0;

/// Native UI font matching YouTube's clean sans-serif hierarchy
/// while rendering both Latin and Arabic crisply on Windows.
#[cfg(target_os = "windows")]
pub const FONT_UI: &str = "Segoe UI";
#[cfg(not(target_os = "windows"))]
pub const FONT_UI: &str = "Roboto";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    Dark,
    Light,
}

/// One complete palette. YouTube-authentic neutral surfaces paired
/// with MediaHub's coral + amber brand identity.
#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub mode: ThemeMode,
    /// Main canvas (#0f0f0f in dark, #ffffff in light).
    pub background: Rgba,
    /// Masthead & sidebar surface (seamless with canvas like YouTube).
    pub surface: Rgba,
    /// Elevated panels (settings sections, download rows, hero card).
    pub elevated: Rgba,
    /// Chips, secondary pills, description box (#272727 / #f2f2f2).
    pub card: Rgba,
    /// Hover fill for chips, sidebar rows, and icon buttons.
    pub card_hover: Rgba,
    /// Search bar & text input well (#121212 / #ffffff).
    pub input: Rgba,
    /// Hairline borders and dividers (#303030 / #d9d9d9).
    pub border: Rgba,
    /// Brand/action color (coral).
    pub primary: Rgba,
    pub primary_hover: Rgba,
    /// Supporting color for secondary emphasis (slate).
    pub secondary: Rgba,
    /// Highlight color (amber), gradient partner of primary.
    pub accent: Rgba,
    pub accent_end: Rgba,
    pub on_primary: Rgba,
    /// High-contrast YouTube active chip / subscribe pill.
    pub chip_active_bg: Rgba,
    pub chip_active_text: Rgba,
    /// Native Windows caption close button hover red.
    pub window_close_hover: Rgba,
    pub success: Rgba,
    pub warning: Rgba,
    pub error: Rgba,
    pub text_primary: Rgba,
    pub text_secondary: Rgba,
    pub text_muted: Rgba,
    pub badge: Rgba,
    pub thumb: Rgba,
}

impl Global for Theme {}

impl Default for Theme {
    fn default() -> Self {
        Self::dark()
    }
}

impl Theme {
    pub fn dark() -> Self {
        Self {
            mode: ThemeMode::Dark,
            background: rgb(0x0f0f0f),
            surface: rgb(0x0f0f0f),
            elevated: rgb(0x181818),
            card: rgb(0x272727),
            card_hover: rgb(0x3f3f3f),
            input: rgb(0x121212),
            border: rgb(0x303030),
            primary: rgb(0xff4d2e),
            primary_hover: rgb(0xff6a4d),
            secondary: rgb(0x3ea6ff),
            accent: rgb(0xff8a00),
            accent_end: rgb(0xffb020),
            on_primary: rgb(0xffffff),
            chip_active_bg: rgb(0xf1f1f1),
            chip_active_text: rgb(0x0f0f0f),
            window_close_hover: rgb(0xe81123),
            success: rgb(0x2ba640),
            warning: rgb(0xf59e0b),
            error: rgb(0xef4444),
            text_primary: rgb(0xf1f1f1),
            text_secondary: rgb(0xaaaaaa),
            text_muted: rgb(0x717171),
            badge: rgb(0x272727),
            thumb: rgb(0x212121),
        }
    }

    pub fn light() -> Self {
        Self {
            mode: ThemeMode::Light,
            background: rgb(0xffffff),
            surface: rgb(0xffffff),
            elevated: rgb(0xf9f9f9),
            card: rgb(0xf2f2f2),
            card_hover: rgb(0xe5e5e5),
            input: rgb(0xffffff),
            border: rgb(0xd9d9d9),
            primary: rgb(0xe63e1e),
            primary_hover: rgb(0xff4d2e),
            secondary: rgb(0x065fd4),
            accent: rgb(0xd97706),
            accent_end: rgb(0xf59e0b),
            on_primary: rgb(0xffffff),
            chip_active_bg: rgb(0x0f0f0f),
            chip_active_text: rgb(0xffffff),
            window_close_hover: rgb(0xe81123),
            success: rgb(0x15803d),
            warning: rgb(0xb45309),
            error: rgb(0xdc2626),
            text_primary: rgb(0x0f0f0f),
            text_secondary: rgb(0x606060),
            text_muted: rgb(0x737373),
            badge: rgb(0xe5e5e5),
            thumb: rgb(0xe5e5e5),
        }
    }

    pub fn from_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self::dark(),
            ThemeMode::Light => Self::light(),
        }
    }

    pub fn global(cx: &App) -> &Self {
        cx.global::<Self>()
    }

    pub fn set_mode(mode: ThemeMode, cx: &mut App) {
        cx.set_global(Self::from_mode(mode));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palettes_differ_and_modes_round_trip() {
        assert_eq!(Theme::dark().mode, ThemeMode::Dark);
        assert_eq!(Theme::light().mode, ThemeMode::Light);
        assert_eq!(Theme::from_mode(ThemeMode::Light).mode, ThemeMode::Light);
        assert_ne!(Theme::dark().background, Theme::light().background);
        assert_ne!(Theme::dark().primary, Theme::dark().accent);
        assert_ne!(Theme::dark().text_primary, Theme::light().text_primary);
        assert_ne!(Theme::dark().chip_active_bg, Theme::light().chip_active_bg);
    }
}
