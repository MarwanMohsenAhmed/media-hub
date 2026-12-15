//! Design tokens: spacing, radius, typography, and the Dark and
//! Light palettes every screen shares. Colors live here only, so
//! a palette change is one edit, never a hunt through screens.

#![allow(dead_code)] // Foundation: full surface consumed by later UI tasks.

use gpui::{App, Global, Rgba, rgb};

pub const SP_XS: f32 = 4.0;
pub const SP_SM: f32 = 8.0;
pub const SP_MD: f32 = 12.0;
pub const SP_LG: f32 = 16.0;

pub const RADIUS_SM: f32 = 6.0;
pub const RADIUS_MD: f32 = 10.0;

pub const TEXT_XS: f32 = 11.0;
pub const TEXT_SM: f32 = 12.0;
pub const TEXT_BASE: f32 = 14.0;
pub const TEXT_LG: f32 = 16.0;
pub const TEXT_XL: f32 = 20.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    Dark,
    Light,
}

/// One complete palette. High contrast in both modes: primary
/// text on canvas exceeds 12:1, secondary exceeds 7:1.
#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub mode: ThemeMode,
    pub background: Rgba,
    pub surface: Rgba,
    pub card: Rgba,
    pub card_hover: Rgba,
    pub input: Rgba,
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
            background: rgb(0x0b0d10),
            surface: rgb(0x161a21),
            card: rgb(0x1c212b),
            card_hover: rgb(0x252c38),
            input: rgb(0x12161d),
            border: rgb(0x2c3442),
            primary: rgb(0xff4d2e),
            secondary: rgb(0x5b7aa6),
            accent: rgb(0xff8a00),
            accent_end: rgb(0xffb020),
            primary_hover: rgb(0xff6a4d),
            on_primary: rgb(0xffffff),
            success: rgb(0x22c55e),
            warning: rgb(0xf59e0b),
            error: rgb(0xef4444),
            text_primary: rgb(0xf3f6fb),
            text_secondary: rgb(0xb8c2d1),
            text_muted: rgb(0x8494a9),
            badge: rgb(0x2a3342),
            thumb: rgb(0x232a36),
        }
    }

    pub fn light() -> Self {
        Self {
            mode: ThemeMode::Light,
            background: rgb(0xf5f7fa),
            surface: rgb(0xffffff),
            card: rgb(0xffffff),
            card_hover: rgb(0xeef2f7),
            input: rgb(0xffffff),
            border: rgb(0xd4dce6),
            primary: rgb(0xe63e1e),
            secondary: rgb(0x3f5f8a),
            accent: rgb(0xd97706),
            accent_end: rgb(0xf59e0b),
            primary_hover: rgb(0xff4d2e),
            on_primary: rgb(0xffffff),
            success: rgb(0x15803d),
            warning: rgb(0xb45309),
            error: rgb(0xdc2626),
            text_primary: rgb(0x111827),
            text_secondary: rgb(0x3f4c63),
            text_muted: rgb(0x64748b),
            badge: rgb(0xe2e8f0),
            thumb: rgb(0xe5ebf2),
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
    }
}
