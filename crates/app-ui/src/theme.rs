//! Theme & Design Tokens stored as a GPUI `Global`.
//!
//! Defaults to a YouTube-inspired desktop Dark Mode with live Dark/Light switching.

use gpui::{App, Global, Hsla, Pixels, px, rgb};

/// Consistent spacing tokens.
pub const SP_XS: f32 = 4.0;
pub const SP_SM: f32 = 8.0;
pub const SP_MD: f32 = 12.0;
pub const SP_LG: f32 = 16.0;
pub const SP_XL: f32 = 24.0;

/// Consistent border radius tokens (`6px`, `10px`, `12px`).
pub const RADIUS_SM: f32 = 6.0;
pub const RADIUS_MD: f32 = 10.0;
pub const RADIUS_LG: f32 = 12.0;

/// Typography scale tokens.
pub const TEXT_XS: f32 = 11.0;
pub const TEXT_SM: f32 = 12.0;
pub const TEXT_BASE: f32 = 14.0;
pub const TEXT_LG: f32 = 16.0;
pub const TEXT_XL: f32 = 20.0;

/// Active theme variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    Dark,
    Light,
}

#[allow(dead_code)]
impl ThemeMode {
    pub fn toggle(self) -> Self {
        match self {
            ThemeMode::Dark => ThemeMode::Light,
            ThemeMode::Light => ThemeMode::Dark,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ThemeMode::Dark => "Dark",
            ThemeMode::Light => "Light",
        }
    }
}

/// Color palette and design tokens for the entire application.
#[derive(Debug, Clone, Copy)]
#[allow(dead_code)]
pub struct Theme {
    pub mode: ThemeMode,
    pub canvas_bg: Hsla,
    pub surface_bg: Hsla,
    pub card_bg: Hsla,
    pub card_hover_bg: Hsla,
    pub input_bg: Hsla,
    pub border: Hsla,
    pub accent: Hsla,
    pub accent_hover: Hsla,
    pub accent_text: Hsla,
    pub status_active: Hsla,
    pub status_warning: Hsla,
    pub status_error: Hsla,
    pub text_primary: Hsla,
    pub text_secondary: Hsla,
    pub text_muted: Hsla,
    pub badge_bg: Hsla,
    pub thumb_bg: Hsla,
}

impl Global for Theme {}

impl Theme {
    pub fn dark() -> Self {
        Self {
            mode: ThemeMode::Dark,
            canvas_bg: rgb(0x0F0F0F).into(),
            surface_bg: rgb(0x181818).into(),
            card_bg: rgb(0x212121).into(),
            card_hover_bg: rgb(0x2A2A2A).into(),
            input_bg: rgb(0x121212).into(),
            border: rgb(0x2D2D2D).into(),
            accent: rgb(0xFF2E4D).into(),
            accent_hover: rgb(0xFF4762).into(),
            accent_text: rgb(0xFFFFFF).into(),
            status_active: rgb(0x22C55E).into(),
            status_warning: rgb(0xF59E0B).into(),
            status_error: rgb(0xEF4444).into(),
            text_primary: rgb(0xF5F5F5).into(),
            text_secondary: rgb(0xAAAAAA).into(),
            text_muted: rgb(0x717171).into(),
            badge_bg: rgb(0x2B2B2B).into(),
            thumb_bg: rgb(0x1D1F24).into(),
        }
    }

    pub fn light() -> Self {
        Self {
            mode: ThemeMode::Light,
            canvas_bg: rgb(0xF7F7F8).into(),
            surface_bg: rgb(0xFFFFFF).into(),
            card_bg: rgb(0xF0F0F2).into(),
            card_hover_bg: rgb(0xE6E6EA).into(),
            input_bg: rgb(0xFFFFFF).into(),
            border: rgb(0xDCDCE0).into(),
            accent: rgb(0xE53935).into(),
            accent_hover: rgb(0xD32F2F).into(),
            accent_text: rgb(0xFFFFFF).into(),
            status_active: rgb(0x16A34A).into(),
            status_warning: rgb(0xD97706).into(),
            status_error: rgb(0xDC2626).into(),
            text_primary: rgb(0x121214).into(),
            text_secondary: rgb(0x52525B).into(),
            text_muted: rgb(0x71717A).into(),
            badge_bg: rgb(0xE4E4E7).into(),
            thumb_bg: rgb(0xD4D4D8).into(),
        }
    }

    pub fn from_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self::dark(),
            ThemeMode::Light => Self::light(),
        }
    }

    pub fn init(cx: &mut App) {
        cx.set_global(Self::dark());
    }

    pub fn global(cx: &App) -> &Self {
        cx.global::<Self>()
    }

    pub fn set_mode(mode: ThemeMode, cx: &mut App) {
        cx.set_global(Self::from_mode(mode));
    }

    #[allow(dead_code)]
    pub fn radius_sm() -> Pixels {
        px(RADIUS_SM)
    }

    #[allow(dead_code)]
    pub fn radius_md() -> Pixels {
        px(RADIUS_MD)
    }

    #[allow(dead_code)]
    pub fn radius_lg() -> Pixels {
        px(RADIUS_LG)
    }
}
