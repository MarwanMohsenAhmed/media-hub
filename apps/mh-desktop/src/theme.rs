//! Design tokens: spacing, radius, typography, and the Dark and
//! Light palettes every screen shares. Colors live here only, so
//! a palette change is one edit, never a hunt through screens.

#![allow(dead_code)]

use gpui::{App, Background, Global, Rgba, linear_color_stop, linear_gradient, rgb};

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TopbarTheme {
    Default,
    MacOS,
    ClassicMac,
    Win11,
    WinXP,
    Win98,
    Ubuntu,
    Oled,
    Nord,
    Catppuccin,
    Midnight,
    Sunset,
    Ocean,
    Forest,
    Amethyst,
}

impl TopbarTheme {
    pub const ALL: [Self; 15] = [
        Self::Default,
        Self::MacOS,
        Self::ClassicMac,
        Self::Win11,
        Self::WinXP,
        Self::Win98,
        Self::Ubuntu,
        Self::Oled,
        Self::Nord,
        Self::Catppuccin,
        Self::Midnight,
        Self::Sunset,
        Self::Ocean,
        Self::Forest,
        Self::Amethyst,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::MacOS => "macos",
            Self::ClassicMac => "classic_mac",
            Self::Win11 => "win11",
            Self::WinXP => "winxp",
            Self::Win98 => "win98",
            Self::Ubuntu => "ubuntu",
            Self::Oled => "oled",
            Self::Nord => "nord",
            Self::Catppuccin => "catppuccin",
            Self::Midnight => "midnight",
            Self::Sunset => "sunset",
            Self::Ocean => "ocean",
            Self::Forest => "forest",
            Self::Amethyst => "amethyst",
        }
    }

    pub fn from_key(key: &str) -> Self {
        match key {
            "macos" => Self::MacOS,
            "classic_mac" => Self::ClassicMac,
            "win11" => Self::Win11,
            "winxp" => Self::WinXP,
            "win98" => Self::Win98,
            "ubuntu" => Self::Ubuntu,
            "oled" => Self::Oled,
            "nord" => Self::Nord,
            "catppuccin" => Self::Catppuccin,
            "midnight" => Self::Midnight,
            "sunset" => Self::Sunset,
            "ocean" => Self::Ocean,
            "forest" => Self::Forest,
            "amethyst" => Self::Amethyst,
            _ => Self::Default,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogoStyle {
    Default,
    MacOS,
    ClassicMac,
    Win11,
    WinXP,
    Win98,
    Ubuntu,
    Minimal,
}

impl LogoStyle {
    pub const ALL: [Self; 8] = [
        Self::Default,
        Self::MacOS,
        Self::ClassicMac,
        Self::Win11,
        Self::WinXP,
        Self::Win98,
        Self::Ubuntu,
        Self::Minimal,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::MacOS => "macos",
            Self::ClassicMac => "classic_mac",
            Self::Win11 => "win11",
            Self::WinXP => "winxp",
            Self::Win98 => "win98",
            Self::Ubuntu => "ubuntu",
            Self::Minimal => "minimal",
        }
    }

    pub fn from_key(key: &str) -> Self {
        match key {
            "macos" => Self::MacOS,
            "classic_mac" => Self::ClassicMac,
            "win11" => Self::Win11,
            "winxp" => Self::WinXP,
            "win98" => Self::Win98,
            "ubuntu" => Self::Ubuntu,
            "minimal" => Self::Minimal,
            _ => Self::Default,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidebarStyle {
    Default,
    MacOS,
    ClassicMac,
    Win11,
    WinXP,
    Win98,
    Ubuntu,
    Oled,
    Nord,
    Catppuccin,
}

impl SidebarStyle {
    pub const ALL: [Self; 10] = [
        Self::Default,
        Self::MacOS,
        Self::ClassicMac,
        Self::Win11,
        Self::WinXP,
        Self::Win98,
        Self::Ubuntu,
        Self::Oled,
        Self::Nord,
        Self::Catppuccin,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::MacOS => "macos",
            Self::ClassicMac => "classic_mac",
            Self::Win11 => "win11",
            Self::WinXP => "winxp",
            Self::Win98 => "win98",
            Self::Ubuntu => "ubuntu",
            Self::Oled => "oled",
            Self::Nord => "nord",
            Self::Catppuccin => "catppuccin",
        }
    }

    pub fn from_key(key: &str) -> Self {
        match key {
            "macos" => Self::MacOS,
            "classic_mac" => Self::ClassicMac,
            "win11" => Self::Win11,
            "winxp" => Self::WinXP,
            "win98" => Self::Win98,
            "ubuntu" => Self::Ubuntu,
            "oled" => Self::Oled,
            "nord" => Self::Nord,
            "catppuccin" => Self::Catppuccin,
            _ => Self::Default,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct SidebarPalette {
    pub background: Background,
    pub swatch: Rgba,
    pub border: Rgba,
    pub active_bg: Rgba,
    pub active_border: Rgba,
    pub hover_bg: Rgba,
    pub indicator: Rgba,
    pub show_indicator: bool,
    pub icon_active: Rgba,
    pub icon_inactive: Rgba,
    pub text_active: Rgba,
    pub text_inactive: Rgba,
    pub row_radius: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowButtonsStyle {
    Win11,
    MacOS,
    ClassicMac,
    WinXP,
    Win98,
    Ubuntu,
}

impl WindowButtonsStyle {
    pub const ALL: [Self; 6] = [
        Self::Win11,
        Self::MacOS,
        Self::ClassicMac,
        Self::WinXP,
        Self::Win98,
        Self::Ubuntu,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Win11 => "win11",
            Self::MacOS => "macos",
            Self::ClassicMac => "classic_mac",
            Self::WinXP => "winxp",
            Self::Win98 => "win98",
            Self::Ubuntu => "ubuntu",
        }
    }

    pub fn from_key(key: &str) -> Self {
        match key {
            "macos" => Self::MacOS,
            "classic_mac" => Self::ClassicMac,
            "winxp" => Self::WinXP,
            "win98" => Self::Win98,
            "ubuntu" => Self::Ubuntu,
            _ => Self::Win11,
        }
    }

    pub fn is_left_side(self) -> bool {
        matches!(self, Self::MacOS | Self::ClassicMac)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CanvasTheme {
    Default,
    MacOS,
    ClassicMac,
    Win11,
    WinXP,
    Win98,
    Ubuntu,
    Oled,
    Nord,
    Catppuccin,
}

impl CanvasTheme {
    pub const ALL: [Self; 10] = [
        Self::Default,
        Self::MacOS,
        Self::ClassicMac,
        Self::Win11,
        Self::WinXP,
        Self::Win98,
        Self::Ubuntu,
        Self::Oled,
        Self::Nord,
        Self::Catppuccin,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::MacOS => "macos",
            Self::ClassicMac => "classic_mac",
            Self::Win11 => "win11",
            Self::WinXP => "winxp",
            Self::Win98 => "win98",
            Self::Ubuntu => "ubuntu",
            Self::Oled => "oled",
            Self::Nord => "nord",
            Self::Catppuccin => "catppuccin",
        }
    }

    pub fn from_key(key: &str) -> Self {
        match key {
            "macos" => Self::MacOS,
            "classic_mac" => Self::ClassicMac,
            "win11" => Self::Win11,
            "winxp" => Self::WinXP,
            "win98" => Self::Win98,
            "ubuntu" => Self::Ubuntu,
            "oled" => Self::Oled,
            "nord" => Self::Nord,
            "catppuccin" => Self::Catppuccin,
            _ => Self::Default,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellThemePreset {
    Default,
    MacOS,
    ClassicMac,
    Win11,
    WinXP,
    Win98,
    Ubuntu,
    Oled,
    Nord,
    Catppuccin,
}

impl ShellThemePreset {
    pub const ALL: [Self; 10] = [
        Self::Default,
        Self::MacOS,
        Self::ClassicMac,
        Self::Win11,
        Self::WinXP,
        Self::Win98,
        Self::Ubuntu,
        Self::Oled,
        Self::Nord,
        Self::Catppuccin,
    ];

    pub fn parts(
        self,
    ) -> (
        CanvasTheme,
        TopbarTheme,
        LogoStyle,
        SidebarStyle,
        WindowButtonsStyle,
    ) {
        match self {
            Self::Default => (
                CanvasTheme::Default,
                TopbarTheme::Default,
                LogoStyle::Default,
                SidebarStyle::Default,
                WindowButtonsStyle::Win11,
            ),
            Self::MacOS => (
                CanvasTheme::MacOS,
                TopbarTheme::MacOS,
                LogoStyle::MacOS,
                SidebarStyle::MacOS,
                WindowButtonsStyle::MacOS,
            ),
            Self::ClassicMac => (
                CanvasTheme::ClassicMac,
                TopbarTheme::ClassicMac,
                LogoStyle::ClassicMac,
                SidebarStyle::ClassicMac,
                WindowButtonsStyle::ClassicMac,
            ),
            Self::Win11 => (
                CanvasTheme::Win11,
                TopbarTheme::Win11,
                LogoStyle::Win11,
                SidebarStyle::Win11,
                WindowButtonsStyle::Win11,
            ),
            Self::WinXP => (
                CanvasTheme::WinXP,
                TopbarTheme::WinXP,
                LogoStyle::WinXP,
                SidebarStyle::WinXP,
                WindowButtonsStyle::WinXP,
            ),
            Self::Win98 => (
                CanvasTheme::Win98,
                TopbarTheme::Win98,
                LogoStyle::Win98,
                SidebarStyle::Win98,
                WindowButtonsStyle::Win98,
            ),
            Self::Ubuntu => (
                CanvasTheme::Ubuntu,
                TopbarTheme::Ubuntu,
                LogoStyle::Ubuntu,
                SidebarStyle::Ubuntu,
                WindowButtonsStyle::Ubuntu,
            ),
            Self::Oled => (
                CanvasTheme::Oled,
                TopbarTheme::Oled,
                LogoStyle::Minimal,
                SidebarStyle::Oled,
                WindowButtonsStyle::Win11,
            ),
            Self::Nord => (
                CanvasTheme::Nord,
                TopbarTheme::Nord,
                LogoStyle::Minimal,
                SidebarStyle::Nord,
                WindowButtonsStyle::Win11,
            ),
            Self::Catppuccin => (
                CanvasTheme::Catppuccin,
                TopbarTheme::Catppuccin,
                LogoStyle::MacOS,
                SidebarStyle::Catppuccin,
                WindowButtonsStyle::MacOS,
            ),
        }
    }

    pub fn detect(
        canvas: CanvasTheme,
        topbar: TopbarTheme,
        logo: LogoStyle,
        sidebar: SidebarStyle,
        buttons: WindowButtonsStyle,
    ) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|preset| preset.parts() == (canvas, topbar, logo, sidebar, buttons))
    }

    pub fn next(self) -> Self {
        let idx = Self::ALL
            .iter()
            .position(|preset| *preset == self)
            .unwrap_or(0);
        Self::ALL[(idx + 1) % Self::ALL.len()]
    }
}

#[derive(Debug, Clone, Copy)]
pub struct TopbarPalette {
    pub background: Background,
    pub swatch: Rgba,
    pub swatch_end: Rgba,
    pub border: Rgba,
    pub text_primary: Rgba,
    pub text_muted: Rgba,
    pub control_bg: Rgba,
    pub control_hover: Rgba,
    pub control_active: Rgba,
    pub input_bg: Rgba,
    pub input_border: Rgba,
    pub accent: Rgba,
    pub brand_bg: Background,
    pub brand_fg: Rgba,
    pub search_radius: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct LogoPalette {
    pub bg: Background,
    pub border: Rgba,
    pub fg: Rgba,
    pub shadow: Rgba,
    pub tile_tl: Rgba,
    pub tile_tr: Rgba,
    pub tile_bl: Rgba,
    pub tile_br: Rgba,
}

#[derive(Debug, Clone, Copy)]
pub struct WindowButtonsPalette {
    pub min_bg: Background,
    pub min_hover: Rgba,
    pub min_active: Rgba,
    pub min_border: Rgba,
    pub min_fg: Rgba,
    pub max_bg: Background,
    pub max_hover: Rgba,
    pub max_active: Rgba,
    pub max_border: Rgba,
    pub max_fg: Rgba,
    pub close_bg: Background,
    pub close_hover: Rgba,
    pub close_active: Rgba,
    pub close_border: Rgba,
    pub close_fg: Rgba,
    pub traffic_border: Rgba,
}

/// One complete palette. YouTube-authentic neutral surfaces paired
/// with MediaHub's coral + amber brand identity.
#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub mode: ThemeMode,
    pub canvas_theme: CanvasTheme,
    pub topbar_theme: TopbarTheme,
    pub logo_style: LogoStyle,
    pub sidebar_style: SidebarStyle,
    pub window_buttons: WindowButtonsStyle,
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
            canvas_theme: CanvasTheme::Default,
            topbar_theme: TopbarTheme::Default,
            logo_style: LogoStyle::Default,
            sidebar_style: SidebarStyle::Default,
            window_buttons: WindowButtonsStyle::Win11,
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
            canvas_theme: CanvasTheme::Default,
            topbar_theme: TopbarTheme::Default,
            logo_style: LogoStyle::Default,
            sidebar_style: SidebarStyle::Default,
            window_buttons: WindowButtonsStyle::Win11,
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

    pub fn from_parts(
        mode: ThemeMode,
        canvas_theme: CanvasTheme,
        topbar_theme: TopbarTheme,
        logo_style: LogoStyle,
        sidebar_style: SidebarStyle,
        window_buttons: WindowButtonsStyle,
    ) -> Self {
        let mut theme = Self::from_mode(mode);
        theme.apply_canvas_theme(canvas_theme);
        theme.topbar_theme = topbar_theme;
        theme.logo_style = logo_style;
        theme.sidebar_style = sidebar_style;
        theme.window_buttons = window_buttons;
        theme
    }

    fn apply_canvas_theme(&mut self, canvas: CanvasTheme) {
        self.canvas_theme = canvas;
        let is_dark = self.mode == ThemeMode::Dark;
        match canvas {
            CanvasTheme::Default => {}
            CanvasTheme::MacOS => {
                if is_dark {
                    self.background = rgb(0x141417);
                    self.surface = rgb(0x1b1c20);
                    self.elevated = rgb(0x1e1f24);
                    self.card = rgb(0x27282f);
                    self.card_hover = rgb(0x32343d);
                    self.input = rgb(0x18191d);
                    self.border = rgb(0x2f313a);
                    self.primary = rgb(0x0a84ff);
                    self.primary_hover = rgb(0x409cff);
                    self.accent = rgb(0x5e5ce6);
                    self.accent_end = rgb(0x0a84ff);
                } else {
                    self.background = rgb(0xf8f9fb);
                    self.surface = rgb(0xeceef2);
                    self.elevated = rgb(0xffffff);
                    self.card = rgb(0xebedf2);
                    self.card_hover = rgb(0xdfe3ea);
                    self.input = rgb(0xffffff);
                    self.border = rgb(0xd3d6de);
                    self.primary = rgb(0x007aff);
                    self.primary_hover = rgb(0x3395ff);
                    self.accent = rgb(0x5856d6);
                    self.accent_end = rgb(0x007aff);
                }
            }
            CanvasTheme::ClassicMac => {
                if is_dark {
                    self.background = rgb(0x1b1f26);
                    self.surface = rgb(0x232830);
                    self.elevated = rgb(0x262c36);
                    self.card = rgb(0x313846);
                    self.card_hover = rgb(0x3c4557);
                    self.input = rgb(0x181c22);
                    self.border = rgb(0x414a5c);
                    self.primary = rgb(0x3875d7);
                    self.primary_hover = rgb(0x5a94ee);
                    self.accent = rgb(0x6ec1ff);
                    self.accent_end = rgb(0x3875d7);
                } else {
                    self.background = rgb(0xf1f4f8);
                    self.surface = rgb(0xdce4ef);
                    self.elevated = rgb(0xffffff);
                    self.card = rgb(0xe4eaf2);
                    self.card_hover = rgb(0xd4deec);
                    self.input = rgb(0xffffff);
                    self.border = rgb(0xb0bfd2);
                    self.primary = rgb(0x2c66c4);
                    self.primary_hover = rgb(0x3875d7);
                    self.accent = rgb(0x1b6be6);
                    self.accent_end = rgb(0x6ec1ff);
                }
            }
            CanvasTheme::Win11 => {
                if is_dark {
                    self.background = rgb(0x14161a);
                    self.surface = rgb(0x1a1c20);
                    self.elevated = rgb(0x202329);
                    self.card = rgb(0x282c34);
                    self.card_hover = rgb(0x333842);
                    self.input = rgb(0x181a1f);
                    self.border = rgb(0x30343e);
                    self.primary = rgb(0x60cdff);
                    self.primary_hover = rgb(0x88dbff);
                    self.on_primary = rgb(0x09131d);
                    self.accent = rgb(0x0078d4);
                    self.accent_end = rgb(0x60cdff);
                } else {
                    self.background = rgb(0xf9fafc);
                    self.surface = rgb(0xf3f4f6);
                    self.elevated = rgb(0xffffff);
                    self.card = rgb(0xedf0f5);
                    self.card_hover = rgb(0xe2e6ee);
                    self.input = rgb(0xffffff);
                    self.border = rgb(0xd5dae4);
                    self.primary = rgb(0x0067c0);
                    self.primary_hover = rgb(0x0078d4);
                    self.accent = rgb(0x0078d4);
                    self.accent_end = rgb(0x38bdf8);
                }
            }
            CanvasTheme::WinXP => {
                if is_dark {
                    self.background = rgb(0x101c33);
                    self.surface = rgb(0x15284c);
                    self.elevated = rgb(0x172b52);
                    self.card = rgb(0x1f386b);
                    self.card_hover = rgb(0x29498a);
                    self.input = rgb(0x0d1930);
                    self.border = rgb(0x35589a);
                    self.primary = rgb(0x3b82f6);
                    self.primary_hover = rgb(0x60a5fa);
                    self.accent = rgb(0x52c43b);
                    self.accent_end = rgb(0x3b82f6);
                } else {
                    self.background = rgb(0xedf2fc);
                    self.surface = rgb(0xd6dff7);
                    self.elevated = rgb(0xffffff);
                    self.card = rgb(0xe0e8fa);
                    self.card_hover = rgb(0xcbd9f7);
                    self.input = rgb(0xffffff);
                    self.border = rgb(0x9ab4e8);
                    self.primary = rgb(0x215dc6);
                    self.primary_hover = rgb(0x316ac5);
                    self.accent = rgb(0x2ea027);
                    self.accent_end = rgb(0x215dc6);
                }
            }
            CanvasTheme::Win98 => {
                if is_dark {
                    self.background = rgb(0x162626);
                    self.surface = rgb(0x2b2b2b);
                    self.elevated = rgb(0x262626);
                    self.card = rgb(0x363636);
                    self.card_hover = rgb(0x454545);
                    self.input = rgb(0x1a1a1a);
                    self.border = rgb(0x6b6b6b);
                    self.primary = rgb(0x1084d0);
                    self.primary_hover = rgb(0x289ae5);
                    self.accent = rgb(0x008080);
                    self.accent_end = rgb(0x1084d0);
                } else {
                    self.background = rgb(0xd4d0c8);
                    self.surface = rgb(0xc0c0c0);
                    self.elevated = rgb(0xdcdad5);
                    self.card = rgb(0xc8c5be);
                    self.card_hover = rgb(0xb8b5ae);
                    self.input = rgb(0xffffff);
                    self.border = rgb(0x808080);
                    self.primary = rgb(0x000080);
                    self.primary_hover = rgb(0x1084d0);
                    self.accent = rgb(0x008080);
                    self.accent_end = rgb(0x1084d0);
                }
            }
            CanvasTheme::Ubuntu => {
                if is_dark {
                    self.background = rgb(0x1e1820);
                    self.surface = rgb(0x2c222e);
                    self.elevated = rgb(0x29202b);
                    self.card = rgb(0x382c3a);
                    self.card_hover = rgb(0x47384a);
                    self.input = rgb(0x18131a);
                    self.border = rgb(0x4b3b4e);
                    self.primary = rgb(0xe95420);
                    self.primary_hover = rgb(0xf26e41);
                    self.accent = rgb(0x77216f);
                    self.accent_end = rgb(0xe95420);
                } else {
                    self.background = rgb(0xfaf8f7);
                    self.surface = rgb(0xf2ecea);
                    self.elevated = rgb(0xffffff);
                    self.card = rgb(0xeee6e3);
                    self.card_hover = rgb(0xe4d9d5);
                    self.input = rgb(0xffffff);
                    self.border = rgb(0xd8cbc6);
                    self.primary = rgb(0xe95420);
                    self.primary_hover = rgb(0xc74316);
                    self.accent = rgb(0x77216f);
                    self.accent_end = rgb(0xe95420);
                }
            }
            CanvasTheme::Oled => {
                self.mode = ThemeMode::Dark;
                self.background = rgb(0x000000);
                self.surface = rgb(0x000000);
                self.elevated = rgb(0x0b0b0c);
                self.card = rgb(0x161618);
                self.card_hover = rgb(0x242428);
                self.input = rgb(0x0a0a0b);
                self.border = rgb(0x26262a);
                self.primary = rgb(0xff4d2e);
                self.primary_hover = rgb(0xff6a4d);
                self.accent = rgb(0xff8a00);
                self.accent_end = rgb(0xffb020);
                self.chip_active_bg = rgb(0xffffff);
                self.chip_active_text = rgb(0x000000);
                self.text_primary = rgb(0xffffff);
                self.text_secondary = rgb(0xa1a1aa);
                self.text_muted = rgb(0x71717a);
                self.badge = rgb(0x18181b);
                self.thumb = rgb(0x111113);
            }
            CanvasTheme::Nord => {
                if is_dark {
                    self.background = rgb(0x2e3440);
                    self.surface = rgb(0x272c36);
                    self.elevated = rgb(0x3b4252);
                    self.card = rgb(0x434c5e);
                    self.card_hover = rgb(0x4c566a);
                    self.input = rgb(0x242933);
                    self.border = rgb(0x4c566a);
                    self.primary = rgb(0x88c0d0);
                    self.primary_hover = rgb(0x8fbcbb);
                    self.on_primary = rgb(0x1e222a);
                    self.accent = rgb(0x81a1c1);
                    self.accent_end = rgb(0x88c0d0);
                    self.chip_active_bg = rgb(0x88c0d0);
                    self.chip_active_text = rgb(0x2e3440);
                    self.text_primary = rgb(0xeceff4);
                    self.text_secondary = rgb(0xd8dee9);
                    self.text_muted = rgb(0x9aa5b9);
                    self.badge = rgb(0x434c5e);
                    self.thumb = rgb(0x3b4252);
                } else {
                    self.background = rgb(0xeceff4);
                    self.surface = rgb(0xe5e9f0);
                    self.elevated = rgb(0xf8fafc);
                    self.card = rgb(0xd8dee9);
                    self.card_hover = rgb(0xc9d1df);
                    self.input = rgb(0xffffff);
                    self.border = rgb(0xc2cbd9);
                    self.primary = rgb(0x5e81ac);
                    self.primary_hover = rgb(0x4c6e99);
                    self.accent = rgb(0x88c0d0);
                    self.accent_end = rgb(0x5e81ac);
                    self.text_primary = rgb(0x2e3440);
                    self.text_secondary = rgb(0x4c566a);
                    self.text_muted = rgb(0x6b778c);
                }
            }
            CanvasTheme::Catppuccin => {
                if is_dark {
                    self.background = rgb(0x1e1e2e);
                    self.surface = rgb(0x181825);
                    self.elevated = rgb(0x242436);
                    self.card = rgb(0x313244);
                    self.card_hover = rgb(0x45475a);
                    self.input = rgb(0x181825);
                    self.border = rgb(0x45475a);
                    self.primary = rgb(0xcba6f7);
                    self.primary_hover = rgb(0xdabfff);
                    self.on_primary = rgb(0x11111b);
                    self.accent = rgb(0xf5c2e7);
                    self.accent_end = rgb(0x89b4fa);
                    self.chip_active_bg = rgb(0xcba6f7);
                    self.chip_active_text = rgb(0x11111b);
                    self.text_primary = rgb(0xcdd6f4);
                    self.text_secondary = rgb(0xa6adc8);
                    self.text_muted = rgb(0x7f849c);
                    self.badge = rgb(0x313244);
                    self.thumb = rgb(0x242436);
                } else {
                    self.background = rgb(0xeff1f5);
                    self.surface = rgb(0xe6e9ef);
                    self.elevated = rgb(0xffffff);
                    self.card = rgb(0xdce0e8);
                    self.card_hover = rgb(0xccd0da);
                    self.input = rgb(0xffffff);
                    self.border = rgb(0xbcc0cc);
                    self.primary = rgb(0x8839ef);
                    self.primary_hover = rgb(0x9e58f7);
                    self.accent = rgb(0xea76cb);
                    self.accent_end = rgb(0x1e66f5);
                    self.chip_active_bg = rgb(0x8839ef);
                    self.chip_active_text = rgb(0xffffff);
                    self.text_primary = rgb(0x4c4f69);
                    self.text_secondary = rgb(0x5c5f77);
                    self.text_muted = rgb(0x7c7f93);
                }
            }
        }
    }

    pub fn canvas_swatch(&self, canvas: CanvasTheme) -> (Rgba, Rgba) {
        let mut preview = Self::from_mode(self.mode);
        preview.apply_canvas_theme(canvas);
        (preview.background, preview.primary)
    }

    pub fn global(cx: &App) -> &Self {
        cx.global::<Self>()
    }

    pub fn set_mode(mode: ThemeMode, cx: &mut App) {
        let prev = *cx.global::<Self>();
        cx.set_global(Self::from_parts(
            mode,
            prev.canvas_theme,
            prev.topbar_theme,
            prev.logo_style,
            prev.sidebar_style,
            prev.window_buttons,
        ));
    }

    pub fn set_canvas_theme(canvas_theme: CanvasTheme, cx: &mut App) {
        let prev = *cx.global::<Self>();
        cx.set_global(Self::from_parts(
            prev.mode,
            canvas_theme,
            prev.topbar_theme,
            prev.logo_style,
            prev.sidebar_style,
            prev.window_buttons,
        ));
    }

    pub fn set_topbar_theme(topbar_theme: TopbarTheme, cx: &mut App) {
        let prev = *cx.global::<Self>();
        cx.set_global(Self::from_parts(
            prev.mode,
            prev.canvas_theme,
            topbar_theme,
            prev.logo_style,
            prev.sidebar_style,
            prev.window_buttons,
        ));
    }

    pub fn set_logo_style(logo_style: LogoStyle, cx: &mut App) {
        let prev = *cx.global::<Self>();
        cx.set_global(Self::from_parts(
            prev.mode,
            prev.canvas_theme,
            prev.topbar_theme,
            logo_style,
            prev.sidebar_style,
            prev.window_buttons,
        ));
    }

    pub fn set_sidebar_style(sidebar_style: SidebarStyle, cx: &mut App) {
        let prev = *cx.global::<Self>();
        cx.set_global(Self::from_parts(
            prev.mode,
            prev.canvas_theme,
            prev.topbar_theme,
            prev.logo_style,
            sidebar_style,
            prev.window_buttons,
        ));
    }

    pub fn set_window_buttons(window_buttons: WindowButtonsStyle, cx: &mut App) {
        let prev = *cx.global::<Self>();
        cx.set_global(Self::from_parts(
            prev.mode,
            prev.canvas_theme,
            prev.topbar_theme,
            prev.logo_style,
            prev.sidebar_style,
            window_buttons,
        ));
    }

    pub fn apply_shell_preset(preset: ShellThemePreset, cx: &mut App) {
        let mode = cx.global::<Self>().mode;
        let (canvas, topbar, logo, sidebar, buttons) = preset.parts();
        cx.set_global(Self::from_parts(
            mode, canvas, topbar, logo, sidebar, buttons,
        ));
    }

    pub fn logo_palette(&self) -> LogoPalette {
        let tb = self.topbar_palette();
        match self.logo_style {
            LogoStyle::Default => LogoPalette {
                bg: tb.brand_bg,
                border: self.border,
                fg: tb.brand_fg,
                shadow: self.primary.alpha(0.3),
                tile_tl: self.primary,
                tile_tr: self.accent_end,
                tile_bl: self.accent,
                tile_br: self.primary,
            },
            LogoStyle::MacOS => LogoPalette {
                bg: linear_gradient(
                    135.,
                    linear_color_stop(rgb(0x0a84ff), 0.),
                    linear_color_stop(rgb(0x5e5ce6), 1.),
                ),
                border: rgb(0xffffff).alpha(0.28),
                fg: rgb(0xffffff),
                shadow: rgb(0x0a84ff).alpha(0.35),
                tile_tl: rgb(0x0a84ff),
                tile_tr: rgb(0x5e5ce6),
                tile_bl: rgb(0x5e5ce6),
                tile_br: rgb(0x0a84ff),
            },
            LogoStyle::ClassicMac => LogoPalette {
                bg: linear_gradient(
                    180.,
                    linear_color_stop(rgb(0x7ac7ff), 0.),
                    linear_color_stop(rgb(0x1b6be6), 1.),
                ),
                border: rgb(0x164e9e),
                fg: rgb(0xffffff),
                shadow: rgb(0x1b6be6).alpha(0.3),
                tile_tl: rgb(0x7ac7ff),
                tile_tr: rgb(0x1b6be6),
                tile_bl: rgb(0x1b6be6),
                tile_br: rgb(0x7ac7ff),
            },
            LogoStyle::Win11 => LogoPalette {
                bg: tb.control_bg.into(),
                border: tb.border,
                fg: tb.text_primary,
                shadow: self.background.alpha(0.2),
                tile_tl: rgb(0x0078d4),
                tile_tr: rgb(0x60cdff),
                tile_bl: rgb(0x60cdff),
                tile_br: rgb(0x0078d4),
            },
            LogoStyle::WinXP => LogoPalette {
                bg: linear_gradient(
                    180.,
                    linear_color_stop(rgb(0xffffff).alpha(0.22), 0.),
                    linear_color_stop(rgb(0x000000).alpha(0.18), 1.),
                ),
                border: rgb(0xffffff).alpha(0.45),
                fg: rgb(0xffffff),
                shadow: self.background.alpha(0.25),
                tile_tl: rgb(0xf25022),
                tile_tr: rgb(0x7fba00),
                tile_bl: rgb(0x00a4ef),
                tile_br: rgb(0xffb900),
            },
            LogoStyle::Win98 => LogoPalette {
                bg: rgb(0xc0c0c0).into(),
                border: rgb(0xffffff),
                fg: rgb(0x111111),
                shadow: self.background.alpha(0.2),
                tile_tl: rgb(0xe83b28),
                tile_tr: rgb(0x63b81e),
                tile_bl: rgb(0x0088d1),
                tile_br: rgb(0xf5b400),
            },
            LogoStyle::Ubuntu => LogoPalette {
                bg: rgb(0xe95420).into(),
                border: rgb(0xffffff).alpha(0.35),
                fg: rgb(0xffffff),
                shadow: rgb(0xe95420).alpha(0.3),
                tile_tl: rgb(0xe95420),
                tile_tr: rgb(0xf26e41),
                tile_bl: rgb(0x77216f),
                tile_br: rgb(0xe95420),
            },
            LogoStyle::Minimal => LogoPalette {
                bg: tb.control_bg.alpha(0.).into(),
                border: tb.text_primary.alpha(0.65),
                fg: tb.text_primary,
                shadow: self.background.alpha(0.),
                tile_tl: tb.text_primary,
                tile_tr: tb.text_primary,
                tile_bl: tb.text_primary,
                tile_br: tb.text_primary,
            },
        }
    }

    pub fn window_buttons_palette(&self, is_window_active: bool) -> WindowButtonsPalette {
        self.window_buttons_palette_for(self.window_buttons, is_window_active)
    }

    pub fn window_buttons_palette_for(
        &self,
        style: WindowButtonsStyle,
        is_window_active: bool,
    ) -> WindowButtonsPalette {
        let tb = self.topbar_palette();
        match style {
            WindowButtonsStyle::MacOS | WindowButtonsStyle::ClassicMac => {
                let is_classic = style == WindowButtonsStyle::ClassicMac;
                let inactive_dot = if self.mode == ThemeMode::Dark {
                    rgb(0x4a4a4e)
                } else {
                    rgb(0xc8c8cc)
                };
                let (close_bg, min_bg, max_bg): (Background, Background, Background) =
                    if !is_window_active {
                        (
                            inactive_dot.into(),
                            inactive_dot.into(),
                            inactive_dot.into(),
                        )
                    } else if is_classic {
                        (
                            linear_gradient(
                                180.,
                                linear_color_stop(rgb(0xff8a80), 0.),
                                linear_color_stop(rgb(0xe0342b), 1.),
                            ),
                            linear_gradient(
                                180.,
                                linear_color_stop(rgb(0xffe082), 0.),
                                linear_color_stop(rgb(0xe59c12), 1.),
                            ),
                            linear_gradient(
                                180.,
                                linear_color_stop(rgb(0x7ee88e), 0.),
                                linear_color_stop(rgb(0x1ea836), 1.),
                            ),
                        )
                    } else {
                        (
                            rgb(0xff5f57).into(),
                            rgb(0xfebc2e).into(),
                            rgb(0x28c840).into(),
                        )
                    };
                WindowButtonsPalette {
                    min_bg,
                    min_hover: rgb(0xfebc2e),
                    min_active: rgb(0xe59c12),
                    min_border: rgb(0x000000).alpha(0.22),
                    min_fg: rgb(0x5c3c00),
                    max_bg,
                    max_hover: rgb(0x28c840),
                    max_active: rgb(0x1ea836),
                    max_border: rgb(0x000000).alpha(0.22),
                    max_fg: rgb(0x004d0e),
                    close_bg,
                    close_hover: rgb(0xff5f57),
                    close_active: rgb(0xe0342b),
                    close_border: rgb(0x000000).alpha(0.22),
                    close_fg: rgb(0x4d0000),
                    traffic_border: rgb(0x000000).alpha(0.22),
                }
            }
            WindowButtonsStyle::WinXP => {
                let blue_grad = linear_gradient(
                    180.,
                    linear_color_stop(rgb(0x4b91ff), 0.),
                    linear_color_stop(rgb(0x1450c8), 1.),
                );
                let red_grad = linear_gradient(
                    180.,
                    linear_color_stop(rgb(0xf06554), 0.),
                    linear_color_stop(rgb(0xc12718), 1.),
                );
                WindowButtonsPalette {
                    min_bg: blue_grad.clone(),
                    min_hover: rgb(0x4b91ff),
                    min_active: rgb(0x1450c8),
                    min_border: rgb(0xffffff).alpha(0.65),
                    min_fg: rgb(0xffffff),
                    max_bg: blue_grad,
                    max_hover: rgb(0x4b91ff),
                    max_active: rgb(0x1450c8),
                    max_border: rgb(0xffffff).alpha(0.65),
                    max_fg: rgb(0xffffff),
                    close_bg: red_grad,
                    close_hover: rgb(0xf06554),
                    close_active: rgb(0xc12718),
                    close_border: rgb(0xffffff).alpha(0.7),
                    close_fg: rgb(0xffffff),
                    traffic_border: rgb(0xffffff).alpha(0.65),
                }
            }
            WindowButtonsStyle::Win98 => WindowButtonsPalette {
                min_bg: rgb(0xc0c0c0).into(),
                min_hover: rgb(0xd4d0c8),
                min_active: rgb(0xa0a0a0),
                min_border: rgb(0xffffff),
                min_fg: rgb(0x111111),
                max_bg: rgb(0xc0c0c0).into(),
                max_hover: rgb(0xd4d0c8),
                max_active: rgb(0xa0a0a0),
                max_border: rgb(0xffffff),
                max_fg: rgb(0x111111),
                close_bg: rgb(0xc0c0c0).into(),
                close_hover: rgb(0xd4d0c8),
                close_active: rgb(0xa0a0a0),
                close_border: rgb(0xffffff),
                close_fg: rgb(0x111111),
                traffic_border: rgb(0xffffff),
            },
            WindowButtonsStyle::Ubuntu => WindowButtonsPalette {
                min_bg: rgb(0x4d444d).into(),
                min_hover: rgb(0x635763),
                min_active: rgb(0x3a323a),
                min_border: rgb(0x635763),
                min_fg: rgb(0xffffff),
                max_bg: rgb(0x4d444d).into(),
                max_hover: rgb(0x635763),
                max_active: rgb(0x3a323a),
                max_border: rgb(0x635763),
                max_fg: rgb(0xffffff),
                close_bg: if is_window_active {
                    rgb(0xe95420).into()
                } else {
                    rgb(0x4d444d).into()
                },
                close_hover: rgb(0xf26e41),
                close_active: rgb(0xc74316),
                close_border: rgb(0xf26e41),
                close_fg: rgb(0xffffff),
                traffic_border: rgb(0x635763),
            },
            WindowButtonsStyle::Win11 => WindowButtonsPalette {
                min_bg: tb.control_bg.alpha(0.).into(),
                min_hover: tb.control_hover,
                min_active: tb.control_active,
                min_border: tb.border,
                min_fg: tb.text_primary,
                max_bg: tb.control_bg.alpha(0.).into(),
                max_hover: tb.control_hover,
                max_active: tb.control_active,
                max_border: tb.border,
                max_fg: tb.text_primary,
                close_bg: tb.control_bg.alpha(0.).into(),
                close_hover: self.window_close_hover,
                close_active: self.window_close_hover,
                close_border: tb.border,
                close_fg: tb.text_primary,
                traffic_border: tb.border,
            },
        }
    }

    pub fn window_buttons_preview(&self, style: WindowButtonsStyle) -> (Rgba, Rgba, Rgba) {
        let pal = self.window_buttons_palette_for(style, true);
        (pal.close_hover, pal.min_hover, pal.max_hover)
    }

    pub fn sidebar_palette(&self) -> SidebarPalette {
        self.sidebar_palette_for(self.sidebar_style)
    }

    pub fn sidebar_palette_for(&self, style: SidebarStyle) -> SidebarPalette {
        let is_dark = self.mode == ThemeMode::Dark;
        match style {
            SidebarStyle::Default => SidebarPalette {
                background: self.surface.into(),
                swatch: self.surface,
                border: self.border,
                active_bg: self.card,
                active_border: self.border,
                hover_bg: self.card_hover,
                indicator: self.primary,
                show_indicator: true,
                icon_active: self.primary,
                icon_inactive: self.text_primary,
                text_active: self.text_primary,
                text_inactive: self.text_secondary,
                row_radius: RADIUS_MD,
            },
            SidebarStyle::MacOS => {
                if is_dark {
                    let bg = rgb(0x1b1c20);
                    SidebarPalette {
                        background: bg.into(),
                        swatch: bg,
                        border: rgb(0x2d2f36),
                        active_bg: rgb(0x0a84ff),
                        active_border: rgb(0x0a84ff),
                        hover_bg: rgb(0x282a30),
                        indicator: rgb(0x0a84ff),
                        show_indicator: false,
                        icon_active: rgb(0xffffff),
                        icon_inactive: rgb(0xa1a1aa),
                        text_active: rgb(0xffffff),
                        text_inactive: rgb(0xd4d4d8),
                        row_radius: 7.0,
                    }
                } else {
                    let bg = rgb(0xeceef2);
                    SidebarPalette {
                        background: bg.into(),
                        swatch: bg,
                        border: rgb(0xd4d6dc),
                        active_bg: rgb(0x007aff),
                        active_border: rgb(0x007aff),
                        hover_bg: rgb(0xdfe2e8),
                        indicator: rgb(0x007aff),
                        show_indicator: false,
                        icon_active: rgb(0xffffff),
                        icon_inactive: rgb(0x52525b),
                        text_active: rgb(0xffffff),
                        text_inactive: rgb(0x27272a),
                        row_radius: 7.0,
                    }
                }
            }
            SidebarStyle::ClassicMac => {
                if is_dark {
                    let bg = rgb(0x232830);
                    SidebarPalette {
                        background: linear_gradient(
                            180.,
                            linear_color_stop(rgb(0x2b303a), 0.),
                            linear_color_stop(rgb(0x1f232b), 1.),
                        ),
                        swatch: bg,
                        border: rgb(0x3b4250),
                        active_bg: rgb(0x3875d7),
                        active_border: rgb(0x5a94ee),
                        hover_bg: rgb(0x323844),
                        indicator: rgb(0x5a94ee),
                        show_indicator: false,
                        icon_active: rgb(0xffffff),
                        icon_inactive: rgb(0xb8c0cc),
                        text_active: rgb(0xffffff),
                        text_inactive: rgb(0xdce2ec),
                        row_radius: 4.0,
                    }
                } else {
                    let bg = rgb(0xdce4ef);
                    SidebarPalette {
                        background: linear_gradient(
                            180.,
                            linear_color_stop(rgb(0xe8eef6), 0.),
                            linear_color_stop(rgb(0xd4deec), 1.),
                        ),
                        swatch: bg,
                        border: rgb(0x9fb1c7),
                        active_bg: rgb(0x3875d7),
                        active_border: rgb(0x295db3),
                        hover_bg: rgb(0xcbd7e8),
                        indicator: rgb(0x3875d7),
                        show_indicator: false,
                        icon_active: rgb(0xffffff),
                        icon_inactive: rgb(0x334155),
                        text_active: rgb(0xffffff),
                        text_inactive: rgb(0x1e293b),
                        row_radius: 4.0,
                    }
                }
            }
            SidebarStyle::Win11 => {
                if is_dark {
                    let bg = rgb(0x1a1c20);
                    SidebarPalette {
                        background: bg.into(),
                        swatch: bg,
                        border: rgb(0x2a2d34),
                        active_bg: rgb(0x282b32),
                        active_border: rgb(0x353942),
                        hover_bg: rgb(0x24272e),
                        indicator: rgb(0x60cdff),
                        show_indicator: true,
                        icon_active: rgb(0x60cdff),
                        icon_inactive: rgb(0xd0d4dc),
                        text_active: rgb(0xffffff),
                        text_inactive: rgb(0xb8bec9),
                        row_radius: 6.0,
                    }
                } else {
                    let bg = rgb(0xf3f4f6);
                    SidebarPalette {
                        background: bg.into(),
                        swatch: bg,
                        border: rgb(0xe0e2e7),
                        active_bg: rgb(0xe6e8ec),
                        active_border: rgb(0xd5d8df),
                        hover_bg: rgb(0xe9ebef),
                        indicator: rgb(0x0067c0),
                        show_indicator: true,
                        icon_active: rgb(0x0067c0),
                        icon_inactive: rgb(0x3f444e),
                        text_active: rgb(0x111827),
                        text_inactive: rgb(0x374151),
                        row_radius: 6.0,
                    }
                }
            }
            SidebarStyle::WinXP => {
                if is_dark {
                    let start = rgb(0x193366);
                    let end = rgb(0x0f2247);
                    SidebarPalette {
                        background: linear_gradient(
                            180.,
                            linear_color_stop(start, 0.),
                            linear_color_stop(end, 1.),
                        ),
                        swatch: start,
                        border: rgb(0x35589a),
                        active_bg: rgb(0x2557b8),
                        active_border: rgb(0x5288eb),
                        hover_bg: rgb(0x204282),
                        indicator: rgb(0x74b0ff),
                        show_indicator: false,
                        icon_active: rgb(0xffffff),
                        icon_inactive: rgb(0xc8dcff),
                        text_active: rgb(0xffffff),
                        text_inactive: rgb(0xe0ecff),
                        row_radius: 4.0,
                    }
                } else {
                    let start = rgb(0x7ba2e7);
                    let end = rgb(0x6375d6);
                    SidebarPalette {
                        background: linear_gradient(
                            180.,
                            linear_color_stop(start, 0.),
                            linear_color_stop(end, 1.),
                        ),
                        swatch: start,
                        border: rgb(0x4b6cc2),
                        active_bg: rgb(0xd6dff7),
                        active_border: rgb(0xffffff),
                        hover_bg: rgb(0x95b6f0),
                        indicator: rgb(0x215dc6),
                        show_indicator: false,
                        icon_active: rgb(0x15428b),
                        icon_inactive: rgb(0xffffff),
                        text_active: rgb(0x15428b),
                        text_inactive: rgb(0xffffff),
                        row_radius: 4.0,
                    }
                }
            }
            SidebarStyle::Win98 => {
                if is_dark {
                    let bg = rgb(0x2b2b2b);
                    SidebarPalette {
                        background: bg.into(),
                        swatch: bg,
                        border: rgb(0x5c5c5c),
                        active_bg: rgb(0x000080),
                        active_border: rgb(0xffffff),
                        hover_bg: rgb(0x3a3a3a),
                        indicator: rgb(0x1084d0),
                        show_indicator: false,
                        icon_active: rgb(0xffffff),
                        icon_inactive: rgb(0xd4d0c8),
                        text_active: rgb(0xffffff),
                        text_inactive: rgb(0xe5e5e5),
                        row_radius: 2.0,
                    }
                } else {
                    let bg = rgb(0xc0c0c0);
                    SidebarPalette {
                        background: bg.into(),
                        swatch: bg,
                        border: rgb(0x808080),
                        active_bg: rgb(0x000080),
                        active_border: rgb(0xffffff),
                        hover_bg: rgb(0xd4d0c8),
                        indicator: rgb(0x000080),
                        show_indicator: false,
                        icon_active: rgb(0xffffff),
                        icon_inactive: rgb(0x111111),
                        text_active: rgb(0xffffff),
                        text_inactive: rgb(0x111111),
                        row_radius: 2.0,
                    }
                }
            }
            SidebarStyle::Ubuntu => {
                if is_dark {
                    let bg = rgb(0x2c222e);
                    SidebarPalette {
                        background: bg.into(),
                        swatch: bg,
                        border: rgb(0x4b3b4e),
                        active_bg: rgb(0x3f2c3f),
                        active_border: rgb(0xe95420),
                        hover_bg: rgb(0x372939),
                        indicator: rgb(0xe95420),
                        show_indicator: true,
                        icon_active: rgb(0xe95420),
                        icon_inactive: rgb(0xddd4de),
                        text_active: rgb(0xffffff),
                        text_inactive: rgb(0xcac0cc),
                        row_radius: 8.0,
                    }
                } else {
                    let bg = rgb(0xf2ecea);
                    SidebarPalette {
                        background: bg.into(),
                        swatch: bg,
                        border: rgb(0xd8cbc6),
                        active_bg: rgb(0xe9dfd9),
                        active_border: rgb(0xe95420),
                        hover_bg: rgb(0xe8deda),
                        indicator: rgb(0xe95420),
                        show_indicator: true,
                        icon_active: rgb(0xe95420),
                        icon_inactive: rgb(0x3d333d),
                        text_active: rgb(0x1e161e),
                        text_inactive: rgb(0x4a3d4a),
                        row_radius: 8.0,
                    }
                }
            }
            SidebarStyle::Oled => {
                let bg = rgb(0x000000);
                SidebarPalette {
                    background: bg.into(),
                    swatch: bg,
                    border: rgb(0x26262a),
                    active_bg: rgb(0x141416),
                    active_border: rgb(0x303036),
                    hover_bg: rgb(0x1c1c20),
                    indicator: rgb(0xff4d2e),
                    show_indicator: true,
                    icon_active: rgb(0xff4d2e),
                    icon_inactive: rgb(0xe4e4e7),
                    text_active: rgb(0xffffff),
                    text_inactive: rgb(0xa1a1aa),
                    row_radius: RADIUS_MD,
                }
            }
            SidebarStyle::Nord => {
                if is_dark {
                    let bg = rgb(0x272c36);
                    SidebarPalette {
                        background: bg.into(),
                        swatch: bg,
                        border: rgb(0x4c566a),
                        active_bg: rgb(0x3b4252),
                        active_border: rgb(0x5e81ac),
                        hover_bg: rgb(0x434c5e),
                        indicator: rgb(0x88c0d0),
                        show_indicator: true,
                        icon_active: rgb(0x88c0d0),
                        icon_inactive: rgb(0xd8dee9),
                        text_active: rgb(0xeceff4),
                        text_inactive: rgb(0xb8c2d3),
                        row_radius: 8.0,
                    }
                } else {
                    let bg = rgb(0xe5e9f0);
                    SidebarPalette {
                        background: bg.into(),
                        swatch: bg,
                        border: rgb(0xc2cbd9),
                        active_bg: rgb(0xd8dee9),
                        active_border: rgb(0x5e81ac),
                        hover_bg: rgb(0xcbd3e0),
                        indicator: rgb(0x5e81ac),
                        show_indicator: true,
                        icon_active: rgb(0x5e81ac),
                        icon_inactive: rgb(0x2e3440),
                        text_active: rgb(0x2e3440),
                        text_inactive: rgb(0x4c566a),
                        row_radius: 8.0,
                    }
                }
            }
            SidebarStyle::Catppuccin => {
                if is_dark {
                    let bg = rgb(0x181825);
                    SidebarPalette {
                        background: bg.into(),
                        swatch: bg,
                        border: rgb(0x313244),
                        active_bg: rgb(0x313244),
                        active_border: rgb(0xcba6f7),
                        hover_bg: rgb(0x242436),
                        indicator: rgb(0xcba6f7),
                        show_indicator: true,
                        icon_active: rgb(0xcba6f7),
                        icon_inactive: rgb(0xcdd6f4),
                        text_active: rgb(0xcdd6f4),
                        text_inactive: rgb(0xa6adc8),
                        row_radius: 9.0,
                    }
                } else {
                    let bg = rgb(0xe6e9ef);
                    SidebarPalette {
                        background: bg.into(),
                        swatch: bg,
                        border: rgb(0xbcc0cc),
                        active_bg: rgb(0xdce0e8),
                        active_border: rgb(0x8839ef),
                        hover_bg: rgb(0xd2d7e0),
                        indicator: rgb(0x8839ef),
                        show_indicator: true,
                        icon_active: rgb(0x8839ef),
                        icon_inactive: rgb(0x4c4f69),
                        text_active: rgb(0x4c4f69),
                        text_inactive: rgb(0x5c5f77),
                        row_radius: 9.0,
                    }
                }
            }
        }
    }

    pub fn topbar_palette(&self) -> TopbarPalette {
        self.topbar_palette_for(self.topbar_theme)
    }

    pub fn topbar_palette_for(&self, variant: TopbarTheme) -> TopbarPalette {
        let default_brand_bg = linear_gradient(
            135.,
            linear_color_stop(self.primary, 0.),
            linear_color_stop(self.accent_end, 1.),
        );
        match variant {
            TopbarTheme::Default => TopbarPalette {
                background: self.surface.into(),
                swatch: self.surface,
                swatch_end: self.card,
                border: self.border,
                text_primary: self.text_primary,
                text_muted: self.text_muted,
                control_bg: self.card,
                control_hover: self.card_hover,
                control_active: self.border,
                input_bg: self.input,
                input_border: self.border,
                accent: self.primary,
                brand_bg: default_brand_bg,
                brand_fg: self.on_primary,
                search_radius: 999.0,
            },
            TopbarTheme::MacOS => {
                if self.mode == ThemeMode::Dark {
                    let start = rgb(0x2a2a2e);
                    let end = rgb(0x202024);
                    TopbarPalette {
                        background: linear_gradient(
                            180.,
                            linear_color_stop(start, 0.),
                            linear_color_stop(end, 1.),
                        ),
                        swatch: start,
                        swatch_end: end,
                        border: rgb(0x3a3a40),
                        text_primary: rgb(0xf5f5f7),
                        text_muted: rgb(0x98989f),
                        control_bg: rgb(0x323238),
                        control_hover: rgb(0x42424a),
                        control_active: rgb(0x52525b),
                        input_bg: rgb(0x18181b),
                        input_border: rgb(0x3f3f46),
                        accent: rgb(0x0a84ff),
                        brand_bg: default_brand_bg,
                        brand_fg: self.on_primary,
                        search_radius: 999.0,
                    }
                } else {
                    let start = rgb(0xf6f6f8);
                    let end = rgb(0xe8e8ed);
                    TopbarPalette {
                        background: linear_gradient(
                            180.,
                            linear_color_stop(start, 0.),
                            linear_color_stop(end, 1.),
                        ),
                        swatch: start,
                        swatch_end: end,
                        border: rgb(0xd1d1d6),
                        text_primary: rgb(0x1d1d1f),
                        text_muted: rgb(0x6e6e73),
                        control_bg: rgb(0xe2e2e7),
                        control_hover: rgb(0xd4d4dc),
                        control_active: rgb(0xc4c4ce),
                        input_bg: rgb(0xffffff),
                        input_border: rgb(0xc7c7cc),
                        accent: rgb(0x007aff),
                        brand_bg: default_brand_bg,
                        brand_fg: self.on_primary,
                        search_radius: 999.0,
                    }
                }
            }
            TopbarTheme::ClassicMac => {
                if self.mode == ThemeMode::Dark {
                    let start = rgb(0x4a4e57);
                    let end = rgb(0x2c2f36);
                    TopbarPalette {
                        background: linear_gradient(
                            180.,
                            linear_color_stop(start, 0.),
                            linear_color_stop(end, 1.),
                        ),
                        swatch: start,
                        swatch_end: end,
                        border: rgb(0x1e2025),
                        text_primary: rgb(0xf2f4f8),
                        text_muted: rgb(0xb0b7c3),
                        control_bg: rgb(0x3a3e46),
                        control_hover: rgb(0x4e545e),
                        control_active: rgb(0x626a76),
                        input_bg: rgb(0x1f2228),
                        input_border: rgb(0x58606d),
                        accent: rgb(0x4c9aff),
                        brand_bg: default_brand_bg,
                        brand_fg: self.on_primary,
                        search_radius: 6.0,
                    }
                } else {
                    let start = rgb(0xe5e5e5);
                    let end = rgb(0xbdbdbd);
                    TopbarPalette {
                        background: linear_gradient(
                            180.,
                            linear_color_stop(start, 0.),
                            linear_color_stop(end, 1.),
                        ),
                        swatch: start,
                        swatch_end: end,
                        border: rgb(0x8c8c8c),
                        text_primary: rgb(0x1a1a1a),
                        text_muted: rgb(0x555555),
                        control_bg: rgb(0xd5d5d5),
                        control_hover: rgb(0xc4c4c4),
                        control_active: rgb(0xababab),
                        input_bg: rgb(0xffffff),
                        input_border: rgb(0x969696),
                        accent: rgb(0x3875d7),
                        brand_bg: default_brand_bg,
                        brand_fg: self.on_primary,
                        search_radius: 6.0,
                    }
                }
            }
            TopbarTheme::Win11 => {
                if self.mode == ThemeMode::Dark {
                    let start = rgb(0x202227);
                    let end = rgb(0x1b1d22);
                    TopbarPalette {
                        background: linear_gradient(
                            180.,
                            linear_color_stop(start, 0.),
                            linear_color_stop(end, 1.),
                        ),
                        swatch: start,
                        swatch_end: end,
                        border: rgb(0x2f323a),
                        text_primary: rgb(0xffffff),
                        text_muted: rgb(0x9ea4b0),
                        control_bg: rgb(0x2b2e36),
                        control_hover: rgb(0x373b45),
                        control_active: rgb(0x454a56),
                        input_bg: rgb(0x14161a),
                        input_border: rgb(0x3a3e48),
                        accent: rgb(0x60cdff),
                        brand_bg: default_brand_bg,
                        brand_fg: self.on_primary,
                        search_radius: 999.0,
                    }
                } else {
                    let start = rgb(0xf3f5f8);
                    let end = rgb(0xe9ecf2);
                    TopbarPalette {
                        background: linear_gradient(
                            180.,
                            linear_color_stop(start, 0.),
                            linear_color_stop(end, 1.),
                        ),
                        swatch: start,
                        swatch_end: end,
                        border: rgb(0xd3d8e2),
                        text_primary: rgb(0x111827),
                        text_muted: rgb(0x6b7280),
                        control_bg: rgb(0xe1e5ed),
                        control_hover: rgb(0xd4dae5),
                        control_active: rgb(0xc4ccd9),
                        input_bg: rgb(0xffffff),
                        input_border: rgb(0xc5ccd8),
                        accent: rgb(0x0067c0),
                        brand_bg: default_brand_bg,
                        brand_fg: self.on_primary,
                        search_radius: 999.0,
                    }
                }
            }
            TopbarTheme::WinXP => {
                let start = rgb(0x0058e6);
                let end = rgb(0x2b8eff);
                TopbarPalette {
                    background: linear_gradient(
                        180.,
                        linear_color_stop(rgb(0x3a9bff), 0.),
                        linear_color_stop(start, 0.25),
                    ),
                    swatch: start,
                    swatch_end: end,
                    border: rgb(0x003399),
                    text_primary: rgb(0xffffff),
                    text_muted: rgb(0xd6e8ff),
                    control_bg: rgb(0x1a6be0),
                    control_hover: rgb(0x3987f5),
                    control_active: rgb(0x0d4cb5),
                    input_bg: rgb(0x0a2d6e),
                    input_border: rgb(0x5ca0ff),
                    accent: rgb(0x74d14c),
                    brand_bg: linear_gradient(
                        135.,
                        linear_color_stop(rgb(0x3eb535), 0.),
                        linear_color_stop(rgb(0x1f8219), 1.),
                    ),
                    brand_fg: rgb(0xffffff),
                    search_radius: 4.0,
                }
            }
            TopbarTheme::Win98 => {
                let start = rgb(0x000080);
                let end = rgb(0x1084d0);
                TopbarPalette {
                    background: linear_gradient(
                        90.,
                        linear_color_stop(start, 0.),
                        linear_color_stop(end, 1.),
                    ),
                    swatch: start,
                    swatch_end: end,
                    border: rgb(0x808080),
                    text_primary: rgb(0xffffff),
                    text_muted: rgb(0xd4d0c8),
                    control_bg: rgb(0xc0c0c0),
                    control_hover: rgb(0xd4d0c8),
                    control_active: rgb(0xa0a0a0),
                    input_bg: rgb(0x00005a),
                    input_border: rgb(0xffffff),
                    accent: rgb(0x008080),
                    brand_bg: rgb(0xc0c0c0).into(),
                    brand_fg: rgb(0x000080),
                    search_radius: 2.0,
                }
            }
            TopbarTheme::Ubuntu => {
                let start = rgb(0x3b263a);
                let end = rgb(0x2c1b2b);
                TopbarPalette {
                    background: linear_gradient(
                        135.,
                        linear_color_stop(start, 0.),
                        linear_color_stop(end, 1.),
                    ),
                    swatch: start,
                    swatch_end: rgb(0xe95420),
                    border: rgb(0x543852),
                    text_primary: rgb(0xfdf7f5),
                    text_muted: rgb(0xd4c2cf),
                    control_bg: rgb(0x4b3149),
                    control_hover: rgb(0x61405e),
                    control_active: rgb(0x744d70),
                    input_bg: rgb(0x221621),
                    input_border: rgb(0x684865),
                    accent: rgb(0xe95420),
                    brand_bg: rgb(0xe95420).into(),
                    brand_fg: rgb(0xffffff),
                    search_radius: 999.0,
                }
            }
            TopbarTheme::Oled => {
                let start = rgb(0x000000);
                TopbarPalette {
                    background: start.into(),
                    swatch: start,
                    swatch_end: rgb(0x161618),
                    border: rgb(0x26262a),
                    text_primary: rgb(0xffffff),
                    text_muted: rgb(0x71717a),
                    control_bg: rgb(0x161618),
                    control_hover: rgb(0x242428),
                    control_active: rgb(0x323238),
                    input_bg: rgb(0x0a0a0b),
                    input_border: rgb(0x26262a),
                    accent: rgb(0xff4d2e),
                    brand_bg: default_brand_bg,
                    brand_fg: rgb(0xffffff),
                    search_radius: 999.0,
                }
            }
            TopbarTheme::Nord => {
                if self.mode == ThemeMode::Dark {
                    let start = rgb(0x272c36);
                    let end = rgb(0x2e3440);
                    TopbarPalette {
                        background: linear_gradient(
                            135.,
                            linear_color_stop(start, 0.),
                            linear_color_stop(end, 1.),
                        ),
                        swatch: start,
                        swatch_end: rgb(0x88c0d0),
                        border: rgb(0x4c566a),
                        text_primary: rgb(0xeceff4),
                        text_muted: rgb(0x9aa5b9),
                        control_bg: rgb(0x3b4252),
                        control_hover: rgb(0x434c5e),
                        control_active: rgb(0x4c566a),
                        input_bg: rgb(0x242933),
                        input_border: rgb(0x4c566a),
                        accent: rgb(0x88c0d0),
                        brand_bg: default_brand_bg,
                        brand_fg: self.on_primary,
                        search_radius: 999.0,
                    }
                } else {
                    let start = rgb(0xe5e9f0);
                    let end = rgb(0xd8dee9);
                    TopbarPalette {
                        background: linear_gradient(
                            135.,
                            linear_color_stop(start, 0.),
                            linear_color_stop(end, 1.),
                        ),
                        swatch: start,
                        swatch_end: rgb(0x5e81ac),
                        border: rgb(0xc2cbd9),
                        text_primary: rgb(0x2e3440),
                        text_muted: rgb(0x6b778c),
                        control_bg: rgb(0xd8dee9),
                        control_hover: rgb(0xcbd3e0),
                        control_active: rgb(0xbec8d9),
                        input_bg: rgb(0xffffff),
                        input_border: rgb(0xc2cbd9),
                        accent: rgb(0x5e81ac),
                        brand_bg: default_brand_bg,
                        brand_fg: self.on_primary,
                        search_radius: 999.0,
                    }
                }
            }
            TopbarTheme::Catppuccin => {
                if self.mode == ThemeMode::Dark {
                    let start = rgb(0x181825);
                    let end = rgb(0x1e1e2e);
                    TopbarPalette {
                        background: linear_gradient(
                            135.,
                            linear_color_stop(start, 0.),
                            linear_color_stop(end, 1.),
                        ),
                        swatch: start,
                        swatch_end: rgb(0xcba6f7),
                        border: rgb(0x45475a),
                        text_primary: rgb(0xcdd6f4),
                        text_muted: rgb(0x7f849c),
                        control_bg: rgb(0x313244),
                        control_hover: rgb(0x45475a),
                        control_active: rgb(0x585b70),
                        input_bg: rgb(0x11111b),
                        input_border: rgb(0x45475a),
                        accent: rgb(0xcba6f7),
                        brand_bg: default_brand_bg,
                        brand_fg: self.on_primary,
                        search_radius: 999.0,
                    }
                } else {
                    let start = rgb(0xe6e9ef);
                    let end = rgb(0xeff1f5);
                    TopbarPalette {
                        background: linear_gradient(
                            135.,
                            linear_color_stop(start, 0.),
                            linear_color_stop(end, 1.),
                        ),
                        swatch: start,
                        swatch_end: rgb(0x8839ef),
                        border: rgb(0xbcc0cc),
                        text_primary: rgb(0x4c4f69),
                        text_muted: rgb(0x7c7f93),
                        control_bg: rgb(0xdce0e8),
                        control_hover: rgb(0xccd0da),
                        control_active: rgb(0xbcc0cc),
                        input_bg: rgb(0xffffff),
                        input_border: rgb(0xbcc0cc),
                        accent: rgb(0x8839ef),
                        brand_bg: default_brand_bg,
                        brand_fg: self.on_primary,
                        search_radius: 999.0,
                    }
                }
            }
            TopbarTheme::Midnight => {
                let start = rgb(0x0b132b);
                let end = rgb(0x1b264f);
                TopbarPalette {
                    background: linear_gradient(
                        135.,
                        linear_color_stop(start, 0.),
                        linear_color_stop(end, 1.),
                    ),
                    swatch: start,
                    swatch_end: end,
                    border: rgb(0x2b3a67),
                    text_primary: rgb(0xf1f5f9),
                    text_muted: rgb(0x94a3b8),
                    control_bg: rgb(0x1e293b),
                    control_hover: rgb(0x334155),
                    control_active: rgb(0x475569),
                    input_bg: rgb(0x090f24),
                    input_border: rgb(0x334155),
                    accent: rgb(0x38bdf8),
                    brand_bg: default_brand_bg,
                    brand_fg: self.on_primary,
                    search_radius: 999.0,
                }
            }
            TopbarTheme::Sunset => {
                let start = rgb(0x9a1f16);
                let end = rgb(0xd95f18);
                TopbarPalette {
                    background: linear_gradient(
                        135.,
                        linear_color_stop(start, 0.),
                        linear_color_stop(end, 1.),
                    ),
                    swatch: start,
                    swatch_end: end,
                    border: rgb(0xea7a2f),
                    text_primary: rgb(0xffffff),
                    text_muted: rgb(0xfde6d8),
                    control_bg: rgb(0x7c1c14),
                    control_hover: rgb(0xb8331c),
                    control_active: rgb(0x8c2315),
                    input_bg: rgb(0x5c140e),
                    input_border: rgb(0xd96b43),
                    accent: rgb(0xffd166),
                    brand_bg: rgb(0xffffff).into(),
                    brand_fg: rgb(0xb82918),
                    search_radius: 999.0,
                }
            }
            TopbarTheme::Ocean => {
                let start = rgb(0x042f2e);
                let end = rgb(0x0e4d5e);
                TopbarPalette {
                    background: linear_gradient(
                        135.,
                        linear_color_stop(start, 0.),
                        linear_color_stop(end, 1.),
                    ),
                    swatch: start,
                    swatch_end: end,
                    border: rgb(0x155e75),
                    text_primary: rgb(0xecfeff),
                    text_muted: rgb(0x99f6e4),
                    control_bg: rgb(0x0b3b44),
                    control_hover: rgb(0x155e75),
                    control_active: rgb(0x1e7891),
                    input_bg: rgb(0x032224),
                    input_border: rgb(0x155e75),
                    accent: rgb(0x2dd4bf),
                    brand_bg: default_brand_bg,
                    brand_fg: self.on_primary,
                    search_radius: 999.0,
                }
            }
            TopbarTheme::Forest => {
                let start = rgb(0x052e16);
                let end = rgb(0x14532d);
                TopbarPalette {
                    background: linear_gradient(
                        135.,
                        linear_color_stop(start, 0.),
                        linear_color_stop(end, 1.),
                    ),
                    swatch: start,
                    swatch_end: end,
                    border: rgb(0x166534),
                    text_primary: rgb(0xecfdf5),
                    text_muted: rgb(0x86efac),
                    control_bg: rgb(0x0b3d20),
                    control_hover: rgb(0x166534),
                    control_active: rgb(0x15803d),
                    input_bg: rgb(0x041f10),
                    input_border: rgb(0x166534),
                    accent: rgb(0x4ade80),
                    brand_bg: default_brand_bg,
                    brand_fg: self.on_primary,
                    search_radius: 999.0,
                }
            }
            TopbarTheme::Amethyst => {
                let start = rgb(0x1e1035);
                let end = rgb(0x3b1d6a);
                TopbarPalette {
                    background: linear_gradient(
                        135.,
                        linear_color_stop(start, 0.),
                        linear_color_stop(end, 1.),
                    ),
                    swatch: start,
                    swatch_end: end,
                    border: rgb(0x581c87),
                    text_primary: rgb(0xf5f3ff),
                    text_muted: rgb(0xc4b5fd),
                    control_bg: rgb(0x2e1752),
                    control_hover: rgb(0x4c1d95),
                    control_active: rgb(0x6d28d9),
                    input_bg: rgb(0x140a24),
                    input_border: rgb(0x4c1d95),
                    accent: rgb(0xc084fc),
                    brand_bg: default_brand_bg,
                    brand_fg: self.on_primary,
                    search_radius: 999.0,
                }
            }
        }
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
        assert_eq!(TopbarTheme::from_key("midnight"), TopbarTheme::Midnight);
        assert_eq!(TopbarTheme::from_key("unknown"), TopbarTheme::Default);
        assert_ne!(
            Theme::dark().topbar_palette_for(TopbarTheme::Midnight).swatch,
            Theme::dark().topbar_palette_for(TopbarTheme::Sunset).swatch
        );
    }
}
