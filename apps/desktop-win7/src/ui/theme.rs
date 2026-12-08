//! Modern miniQ design tokens and light/dark palettes for the Win7 custom-drawn UI.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    /// GDI COLORREF layout: 0x00BBGGRR.
    pub const fn colorref(self) -> u32 {
        (self.r as u32) | ((self.g as u32) << 8) | ((self.b as u32) << 16)
    }

    /// GDI+ ARGB layout: 0xAARRGGBB.
    pub const fn argb(self, alpha: u8) -> u32 {
        ((alpha as u32) << 24) | ((self.r as u32) << 16) | ((self.g as u32) << 8) | (self.b as u32)
    }

    /// Blend `self` toward `target` by `percent` (0..=100).
    pub const fn blend(self, target: Self, percent: u8) -> Self {
        let p = if percent > 100 { 100 } else { percent } as u16;
        let inv = 100 - p;
        Self {
            r: ((self.r as u16 * inv + target.r as u16 * p + 50) / 100) as u8,
            g: ((self.g as u16 * inv + target.g as u16 * p + 50) / 100) as u8,
            b: ((self.b as u16 * inv + target.b as u16 * p + 50) / 100) as u8,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeMode {
    #[default]
    Light,
    Dark,
}

impl ThemeMode {
    pub const fn toggle(self) -> Self {
        match self {
            Self::Light => Self::Dark,
            Self::Dark => Self::Light,
        }
    }

    pub const fn toggle_label(self) -> &'static str {
        match self {
            Self::Light => "深色",
            Self::Dark => "浅色",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonVariant {
    Primary,
    Secondary,
    Ghost,
    Danger,
    Nav,
    Pill,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub canvas: Rgb,
    pub sidebar: Rgb,
    pub header: Rgb,
    pub surface: Rgb,
    pub surface_subtle: Rgb,
    pub hover: Rgb,
    pub active: Rgb,
    pub border: Rgb,
    pub border_strong: Rgb,
    pub text: Rgb,
    pub text_mid: Rgb,
    pub text_dim: Rgb,
    pub accent: Rgb,
    pub accent_hover: Rgb,
    pub accent_pressed: Rgb,
    pub accent_fg: Rgb,
    pub accent_soft: Rgb,
    pub accent_border: Rgb,
    pub user_bubble: Rgb,
    pub user_bubble_border: Rgb,
    pub assistant_card: Rgb,
    pub assistant_card_border: Rgb,
    pub code_bg: Rgb,
    pub code_header: Rgb,
    pub code_border: Rgb,
    pub code_fg: Rgb,
    pub code_muted: Rgb,
    pub inline_code_bg: Rgb,
    pub inline_code_fg: Rgb,
    pub quote_bar: Rgb,
    pub quote_bg: Rgb,
    pub ok: Rgb,
    pub warn: Rgb,
    pub warn_bg: Rgb,
    pub warn_border: Rgb,
    pub danger: Rgb,
    pub danger_bg: Rgb,
    pub danger_border: Rgb,
    pub scrollbar_track: Rgb,
    pub scrollbar_thumb: Rgb,
    pub scrollbar_thumb_hover: Rgb,
}

impl Palette {
    pub const fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Light => Self::light(),
            ThemeMode::Dark => Self::dark(),
        }
    }

    /// Synced with modern miniQ light tokens (#F4F5F1 canvas, #FFFFFF cards, #14775F emerald accent).
    pub const fn light() -> Self {
        Self {
            canvas: Rgb::new(0xF4, 0xF5, 0xF1),
            sidebar: Rgb::new(0xEC, 0xEE, 0xE8),
            header: Rgb::new(0xF8, 0xF9, 0xF6),
            surface: Rgb::new(0xFF, 0xFF, 0xFF),
            surface_subtle: Rgb::new(0xF6, 0xF7, 0xF4),
            hover: Rgb::new(0xE4, 0xE8, 0xE0),
            active: Rgb::new(0xD9, 0xE9, 0xE2),
            border: Rgb::new(0xDF, 0xE3, 0xDC),
            border_strong: Rgb::new(0xC8, 0xCE, 0xC4),
            text: Rgb::new(0x17, 0x19, 0x1D),
            text_mid: Rgb::new(0x4A, 0x51, 0x5A),
            text_dim: Rgb::new(0x74, 0x7C, 0x86),
            accent: Rgb::new(0x14, 0x77, 0x5F),
            accent_hover: Rgb::new(0x0F, 0x64, 0x4F),
            accent_pressed: Rgb::new(0x0B, 0x51, 0x40),
            accent_fg: Rgb::new(0xFF, 0xFF, 0xFF),
            accent_soft: Rgb::new(0xE2, 0xF2, 0xEC),
            accent_border: Rgb::new(0xB6, 0xDC, 0xCE),
            user_bubble: Rgb::new(0xE3, 0xF2, 0xEC),
            user_bubble_border: Rgb::new(0xC2, 0xE1, 0xD5),
            assistant_card: Rgb::new(0xFF, 0xFF, 0xFF),
            assistant_card_border: Rgb::new(0xE3, 0xE6, 0xDF),
            code_bg: Rgb::new(0x1C, 0x21, 0x28),
            code_header: Rgb::new(0x26, 0x2D, 0x36),
            code_border: Rgb::new(0x33, 0x3C, 0x47),
            code_fg: Rgb::new(0xE6, 0xED, 0xF3),
            code_muted: Rgb::new(0x95, 0xA2, 0xB0),
            inline_code_bg: Rgb::new(0xEA, 0xEE, 0xE9),
            inline_code_fg: Rgb::new(0x10, 0x5B, 0x48),
            quote_bar: Rgb::new(0x14, 0x77, 0x5F),
            quote_bg: Rgb::new(0xF3, 0xF7, 0xF5),
            ok: Rgb::new(0x16, 0xA3, 0x4A),
            warn: Rgb::new(0xC9, 0x7A, 0x06),
            warn_bg: Rgb::new(0xFF, 0xF8, 0xE6),
            warn_border: Rgb::new(0xF3, 0xD3, 0x8A),
            danger: Rgb::new(0xDC, 0x26, 0x26),
            danger_bg: Rgb::new(0xFE, 0xF2, 0xF2),
            danger_border: Rgb::new(0xF5, 0xC2, 0xC2),
            scrollbar_track: Rgb::new(0xEC, 0xEE, 0xE8),
            scrollbar_thumb: Rgb::new(0xC4, 0xCA, 0xC1),
            scrollbar_thumb_hover: Rgb::new(0x9B, 0xA4, 0x99),
        }
    }

    /// Modern miniQ dark theme palette.
    pub const fn dark() -> Self {
        Self {
            canvas: Rgb::new(0x14, 0x17, 0x1A),
            sidebar: Rgb::new(0x1A, 0x1E, 0x23),
            header: Rgb::new(0x18, 0x1C, 0x21),
            surface: Rgb::new(0x1F, 0x24, 0x2B),
            surface_subtle: Rgb::new(0x25, 0x2B, 0x33),
            hover: Rgb::new(0x2A, 0x31, 0x3B),
            active: Rgb::new(0x1C, 0x3B, 0x33),
            border: Rgb::new(0x2E, 0x36, 0x40),
            border_strong: Rgb::new(0x3E, 0x48, 0x56),
            text: Rgb::new(0xEC, 0xF0, 0xF5),
            text_mid: Rgb::new(0xB8, 0xC1, 0xCC),
            text_dim: Rgb::new(0x88, 0x93, 0xA0),
            accent: Rgb::new(0x24, 0x9E, 0x80),
            accent_hover: Rgb::new(0x2C, 0xB4, 0x92),
            accent_pressed: Rgb::new(0x1B, 0x84, 0x6A),
            accent_fg: Rgb::new(0xFF, 0xFF, 0xFF),
            accent_soft: Rgb::new(0x19, 0x37, 0x30),
            accent_border: Rgb::new(0x28, 0x5A, 0x4E),
            user_bubble: Rgb::new(0x18, 0x38, 0x30),
            user_bubble_border: Rgb::new(0x27, 0x57, 0x4B),
            assistant_card: Rgb::new(0x1E, 0x23, 0x2A),
            assistant_card_border: Rgb::new(0x2D, 0x35, 0x40),
            code_bg: Rgb::new(0x11, 0x14, 0x18),
            code_header: Rgb::new(0x19, 0x1E, 0x25),
            code_border: Rgb::new(0x2A, 0x32, 0x3D),
            code_fg: Rgb::new(0xE6, 0xED, 0xF3),
            code_muted: Rgb::new(0x8D, 0x99, 0xA8),
            inline_code_bg: Rgb::new(0x27, 0x2F, 0x39),
            inline_code_fg: Rgb::new(0x63, 0xD4, 0xB6),
            quote_bar: Rgb::new(0x2C, 0xB4, 0x92),
            quote_bg: Rgb::new(0x1B, 0x26, 0x28),
            ok: Rgb::new(0x4E, 0xD0, 0x8B),
            warn: Rgb::new(0xEF, 0xB6, 0x5C),
            warn_bg: Rgb::new(0x2E, 0x25, 0x17),
            warn_border: Rgb::new(0x5B, 0x46, 0x22),
            danger: Rgb::new(0xF8, 0x71, 0x71),
            danger_bg: Rgb::new(0x32, 0x1B, 0x1D),
            danger_border: Rgb::new(0x63, 0x2A, 0x2E),
            scrollbar_track: Rgb::new(0x1A, 0x1E, 0x23),
            scrollbar_thumb: Rgb::new(0x3A, 0x43, 0x4F),
            scrollbar_thumb_hover: Rgb::new(0x51, 0x5D, 0x6D),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgb_conversions_match_gdi_bgr_and_gdiplus_argb() {
        let accent = Rgb::new(0x14, 0x77, 0x5F);
        assert_eq!(accent.colorref(), 0x005F_7714);
        assert_eq!(accent.argb(0xFF), 0xFF14_775F);
        assert_eq!(accent.argb(0x80), 0x8014_775F);
    }

    #[test]
    fn theme_toggle_is_symmetric_and_palettes_differ() {
        assert_eq!(ThemeMode::Light.toggle(), ThemeMode::Dark);
        assert_eq!(ThemeMode::Dark.toggle(), ThemeMode::Light);
        let light = Palette::for_mode(ThemeMode::Light);
        let dark = Palette::for_mode(ThemeMode::Dark);
        assert_ne!(light.canvas, dark.canvas);
        assert_ne!(light.text, dark.text);
        assert!(light.canvas.r > dark.canvas.r);
        assert!(dark.text.r > light.text.r);
    }

    #[test]
    fn rgb_blend_interpolates_endpoints_and_midpoint() {
        let a = Rgb::new(0, 100, 200);
        let b = Rgb::new(100, 200, 0);
        assert_eq!(a.blend(b, 0), a);
        assert_eq!(a.blend(b, 100), b);
        assert_eq!(a.blend(b, 50), Rgb::new(50, 150, 100));
    }
}
