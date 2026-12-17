//! Visual tokens matching `app/ui/css/tokens.css` (Vivaldi Dark default + Warm Dark).

use windows::Win32::Foundation::COLORREF;

use crate::settings::Settings;

pub const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF((r as u32) | ((g as u32) << 8) | ((b as u32) << 16))
}

#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub bg0: COLORREF,
    pub bg1: COLORREF,
    pub bg2: COLORREF,
    pub bg3: COLORREF,
    pub bg4: COLORREF,
    pub line: COLORREF,
    pub line_strong: COLORREF,
    pub text: COLORREF,
    pub text2: COLORREF,
    pub text3: COLORREF,
    pub accent: COLORREF,
    pub servo: COLORREF,
    pub chromium: COLORREF,
    pub ok: COLORREF,
    pub warn: COLORREF,
    pub danger: COLORREF,
    pub menu_bg: COLORREF,
    pub menu_hover: COLORREF,
    pub menu_sep: COLORREF,
    pub select_bg: COLORREF,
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

    pub fn from_settings(settings: &Settings) -> Self {
        let v = settings.value();
        let style = v
            .get("themeStyle")
            .or_else(|| v.get("style"))
            .and_then(|s| s.as_str())
            .unwrap_or("vivaldi");
        let mut t = if style == "warm" { Self::warm_dark() } else { Self::vivaldi_dark() };
        if let Some(hex) = v.get("accent").and_then(|s| s.as_str()) {
            if let Some(c) = parse_hex(hex) {
                t.accent = c;
            }
        }
        t.compact = v.get("density").and_then(|s| s.as_str()) == Some("compact");
        if v.get("contrast").and_then(|s| s.as_str()) == Some("high") {
            t = t.high_contrast();
        }
        t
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

pub fn parse_hex(hex: &str) -> Option<COLORREF> {
    let s = hex.strip_prefix('#').unwrap_or(hex);
    if s.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&s[0..2], 16).ok()?;
    let g = u8::from_str_radix(&s[2..4], 16).ok()?;
    let b = u8::from_str_radix(&s[4..6], 16).ok()?;
    Some(rgb(r, g, b))
}

pub fn group_color(name: &str) -> COLORREF {
    match crate::tab_meta::group_color(name) {
        "blue" => rgb(0x4d, 0x7c, 0xfe),
        "green" => rgb(0x8f, 0xb3, 0x6a),
        "amber" => rgb(0xd9, 0xa4, 0x41),
        "red" => rgb(0xe0, 0x60, 0x4f),
        "purple" => rgb(0xb0, 0x50, 0x8a),
        _ => rgb(0x4f, 0xa3, 0xa5),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn from(v: serde_json::Value) -> Theme {
        Theme::from_settings(&Settings::from_value(v).unwrap())
    }

    #[test]
    fn reads_webview_style_keys_and_contrast() {
        let t = from(json!({"themeStyle": "warm", "density": "compact", "accent": "#4fa3a5"}));
        assert_eq!(t.bg0, Theme::warm_dark().bg0);
        assert!(t.compact);
        assert_eq!(t.accent, parse_hex("#4fa3a5").unwrap());
        assert!(!t.contrast);

        let hc = from(json!({"contrast": "high", "themeStyle": "vivaldi"}));
        assert!(hc.contrast);
        assert_ne!(hc.text, Theme::vivaldi_dark().text);
        assert_eq!(hc.text, rgb(0xff, 0xff, 0xff));
    }
}
