//! Visual tokens matching `app/ui/css/tokens.css` (Vivaldi Dark default + Warm Dark).

use crate::surface::Color;

pub const fn rgb(r: u8, g: u8, b: u8) -> Color {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Theme {
    pub bg0: Color,
    pub bg1: Color,
    pub bg2: Color,
    pub bg3: Color,
    pub bg4: Color,
    pub line: Color,
    pub line_strong: Color,
    pub text: Color,
    pub text2: Color,
    pub text3: Color,
    pub accent: Color,
    pub servo: Color,
    pub chromium: Color,
    pub ok: Color,
    pub warn: Color,
    pub danger: Color,
    pub menu_bg: Color,
    pub menu_hover: Color,
    pub menu_sep: Color,
    pub select_bg: Color,
    pub compact: bool,
    pub contrast: bool,
}

impl Theme {
    pub fn vivaldi_dark() -> Self {
        Self {
            bg0: rgb(0x20, 0x20, 0x20),
            bg1: rgb(0x1c, 0x1c, 0x1c),
            bg2: rgb(0x10, 0x10, 0x10),
            bg3: rgb(0x2b, 0x2b, 0x2b),
            bg4: rgb(0x36, 0x36, 0x36),
            line: rgb(0x2b, 0x2b, 0x2b),
            line_strong: rgb(0x3a, 0x3a, 0x3a),
            text: rgb(0xe6, 0xe6, 0xe6),
            text2: rgb(0xbd, 0xbd, 0xbd),
            text3: rgb(0x9a, 0x9a, 0x9a),
            accent: rgb(0x4d, 0x7c, 0xfe),
            servo: rgb(0xe8, 0x74, 0x3b),
            chromium: rgb(0x4f, 0xa3, 0xa5),
            ok: rgb(0x8f, 0xb3, 0x6a),
            warn: rgb(0xd9, 0xa4, 0x41),
            danger: rgb(0xe0, 0x60, 0x4f),
            menu_bg: rgb(0x1f, 0x1f, 0x1f),
            menu_hover: rgb(0x38, 0x38, 0x38),
            menu_sep: rgb(0x5e, 0x5e, 0x5e),
            select_bg: rgb(0x2c, 0x45, 0x7d),
            compact: false,
            contrast: false,
        }
    }

    pub fn warm_dark() -> Self {
        Self {
            bg0: rgb(0x12, 0x0f, 0x0c),
            bg1: rgb(0x1a, 0x16, 0x12),
            bg2: rgb(0x22, 0x1d, 0x17),
            bg3: rgb(0x2b, 0x25, 0x1d),
            bg4: rgb(0x36, 0x2e, 0x24),
            line: rgb(0x32, 0x2a, 0x21),
            line_strong: rgb(0x4a, 0x40, 0x34),
            text: rgb(0xec, 0xe4, 0xd8),
            text2: rgb(0xb8, 0xad, 0x9d),
            text3: rgb(0xa3, 0x98, 0x86),
            accent: rgb(0xe8, 0x74, 0x3b),
            servo: rgb(0xe8, 0x74, 0x3b),
            chromium: rgb(0x4f, 0xa3, 0xa5),
            ok: rgb(0x8f, 0xb3, 0x6a),
            warn: rgb(0xd9, 0xa4, 0x41),
            danger: rgb(0xe0, 0x60, 0x4f),
            menu_bg: rgb(0x22, 0x1d, 0x17),
            menu_hover: rgb(0x36, 0x2e, 0x24),
            menu_sep: rgb(0x4a, 0x40, 0x34),
            select_bg: rgb(0x52, 0x2d, 0x1c),
            compact: false,
            contrast: false,
        }
    }

    /// Raises text/line contrast and darkens surfaces for accessibility.
    pub fn high_contrast(mut self) -> Self {
        self.bg0 = rgb(0x00, 0x00, 0x00);
        self.bg1 = rgb(0x0a, 0x0a, 0x0a);
        self.bg2 = rgb(0x14, 0x14, 0x14);
        self.bg3 = rgb(0x2e, 0x2e, 0x2e);
        self.bg4 = rgb(0x40, 0x40, 0x40);
        self.line = rgb(0x55, 0x55, 0x55);
        self.line_strong = rgb(0x8a, 0x8a, 0x8a);
        self.text = rgb(0xff, 0xff, 0xff);
        self.text2 = rgb(0xe0, 0xe0, 0xe0);
        self.text3 = rgb(0xc8, 0xc8, 0xc8);
        self.menu_sep = rgb(0x8a, 0x8a, 0x8a);
        self.contrast = true;
        self
    }

    pub fn tabbar_h(&self) -> f64 {
        if self.compact { 36.0 } else { 42.0 }
    }

    pub fn toolbar_h(&self) -> f64 {
        if self.compact { 36.0 } else { 40.0 }
    }

    pub fn statusbar_h(&self) -> f64 {
        if self.compact { 28.0 } else { 32.0 }
    }

    pub fn rail_w(&self) -> f64 {
        40.0
    }
}

pub fn parse_hex(hex: &str) -> Option<Color> {
    let s = hex.strip_prefix('#').unwrap_or(hex);
    if s.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&s[0..2], 16).ok()?;
    let g = u8::from_str_radix(&s[2..4], 16).ok()?;
    let b = u8::from_str_radix(&s[4..6], 16).ok()?;
    Some(rgb(r, g, b))
}

/// Stable palette color for a group name, matching `app/src/tab_meta.rs`.
pub fn group_color(name: &str) -> Color {
    const PALETTE: [Color; 8] = [
        rgb(0x4f, 0xa3, 0xa5),
        rgb(0xe8, 0x74, 0x3b),
        rgb(0x7b, 0x6f, 0xd6),
        rgb(0xc0, 0x55, 0x6f),
        rgb(0x6a, 0xa8, 0x4f),
        rgb(0xd6, 0xa7, 0x3b),
        rgb(0x4a, 0x86, 0xc8),
        rgb(0x9a, 0x6b, 0x4f),
    ];
    let sum = name.bytes().fold(0usize, |acc, b| acc.wrapping_mul(31).wrapping_add(b as usize));
    PALETTE[sum % PALETTE.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_colors_are_stable_and_from_the_palette() {
        assert_eq!(group_color("Trabalho"), group_color("Trabalho"));
        assert_eq!(group_color(""), rgb(0x4f, 0xa3, 0xa5));
        assert_eq!(parse_hex("#e8743b"), Some(rgb(0xe8, 0x74, 0x3b)));
    }
}
