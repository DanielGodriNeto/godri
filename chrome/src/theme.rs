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
    /// Frame surfaces: toolbar strip and status bar (`chrome`), tab bar (`chrome2`).
    /// Rule: on `chrome` and `chrome2`, `accent` and `agent` only paint icons, borders and indicators;
    /// labels use `text`.
    pub chrome: Color,
    pub chrome2: Color,
    /// Text and glyphs drawn on `danger` (close hover).
    pub on_accent: Color,
    /// Agent indicator color.
    pub agent: Color,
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
            chrome: rgb(0x20, 0x20, 0x20),
            chrome2: rgb(0x20, 0x20, 0x20),
            on_accent: rgb(0xff, 0xff, 0xff),
            agent: rgb(0x8f, 0xb3, 0x6a),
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
            chrome: rgb(0x12, 0x0f, 0x0c),
            chrome2: rgb(0x12, 0x0f, 0x0c),
            on_accent: rgb(0xff, 0xff, 0xff),
            agent: rgb(0x8f, 0xb3, 0x6a),
            compact: false,
            contrast: false,
        }
    }

    /// Godri "Koi" dark theme: deep teal-ink surfaces with warm koi-orange accent.
    pub fn koi_dark() -> Self {
        Self {
            bg0: rgb(0x0e, 0x14, 0x18),
            bg1: rgb(0x13, 0x1b, 0x20),
            bg2: rgb(0x19, 0x24, 0x2b),
            bg3: rgb(0x22, 0x30, 0x39),
            bg4: rgb(0x2c, 0x3d, 0x48),
            line: rgb(0x26, 0x36, 0x40),
            line_strong: rgb(0x3d, 0x52, 0x60),
            text: rgb(0xed, 0xe8, 0xdf),
            text2: rgb(0xb8, 0xc0, 0xc4),
            text3: rgb(0xa7, 0xb4, 0xba),
            accent: rgb(0xef, 0x7d, 0x42),
            servo: rgb(0xef, 0x7d, 0x42),
            chromium: rgb(0x58, 0xb0, 0xad),
            ok: rgb(0x8f, 0xb3, 0x6a),
            warn: rgb(0xd9, 0xa4, 0x41),
            danger: rgb(0xe0, 0x60, 0x4f),
            menu_bg: rgb(0x19, 0x24, 0x2b),
            menu_hover: rgb(0x22, 0x30, 0x39),
            menu_sep: rgb(0x3d, 0x52, 0x60),
            select_bg: rgb(0x3a, 0x2a, 0x20),
            chrome: rgb(0x0e, 0x14, 0x18),
            chrome2: rgb(0x0e, 0x14, 0x18),
            on_accent: rgb(0xff, 0xff, 0xff),
            agent: rgb(0x8f, 0xb3, 0x6a),
            compact: false,
            contrast: false,
        }
    }

    /// Sumi: blue-black ink surfaces, warm paper text, hanko red accent.
    pub const fn sumi_dark() -> Self {
        Self {
            bg0: rgb(0x0e, 0x11, 0x16),
            bg1: rgb(0x15, 0x19, 0x22),
            bg2: rgb(0x15, 0x19, 0x22),
            bg3: rgb(0x1c, 0x22, 0x2d),
            bg4: rgb(0x23, 0x2a, 0x37),
            line: rgb(0x2b, 0x33, 0x42),
            line_strong: rgb(0x3d, 0x47, 0x59),
            text: rgb(0xe8, 0xe3, 0xd8),
            text2: rgb(0xa9, 0xad, 0xb6),
            // Kept over the mockup mute (#7D8492): more contrast on the surfaces.
            text3: rgb(0x8a, 0x91, 0xa0),
            accent: rgb(0xeb, 0x58, 0x45),
            servo: rgb(0xeb, 0x58, 0x45),
            chromium: rgb(0x58, 0xb0, 0xad),
            ok: rgb(0x8f, 0xb3, 0x6a),
            warn: rgb(0xe3, 0xb3, 0x41),
            danger: rgb(0xeb, 0x58, 0x45),
            menu_bg: rgb(0x15, 0x19, 0x22),
            menu_hover: rgb(0x1c, 0x22, 0x2d),
            menu_sep: rgb(0x3d, 0x47, 0x59),
            select_bg: rgb(0x4a, 0x23, 0x20),
            chrome: rgb(0x15, 0x19, 0x22),
            chrome2: rgb(0x12, 0x16, 0x1d),
            on_accent: rgb(0x0e, 0x11, 0x16),
            agent: rgb(0x4f, 0xd1, 0xa1),
            compact: false,
            contrast: false,
        }
    }

    /// Washi: light paper surfaces, ink text, hanko red accent.
    /// `danger` is the close-button hover fill (hanko red); its glyph uses `on_accent`.
    pub const fn washi_light() -> Self {
        Self {
            bg0: rgb(0xf4, 0xef, 0xe3),
            bg1: rgb(0xea, 0xe3, 0xd2),
            bg2: rgb(0xea, 0xe3, 0xd2),
            bg3: rgb(0xfb, 0xf8, 0xf0),
            bg4: rgb(0xdf, 0xd8, 0xc6),
            line: rgb(0xcb, 0xc2, 0xab),
            line_strong: rgb(0xb0, 0xa6, 0x8c),
            text: rgb(0x1f, 0x23, 0x28),
            text2: rgb(0x46, 0x4c, 0x54),
            text3: rgb(0x4f, 0x55, 0x5e),
            accent: rgb(0xbe, 0x31, 0x1d),
            servo: rgb(0xbe, 0x31, 0x1d),
            chromium: rgb(0x1d, 0x64, 0x69),
            ok: rgb(0x3f, 0x64, 0x1f),
            warn: rgb(0x7a, 0x50, 0x00),
            danger: rgb(0xbe, 0x31, 0x1d),
            menu_bg: rgb(0xfb, 0xf8, 0xf0),
            menu_hover: rgb(0xea, 0xe3, 0xd2),
            menu_sep: rgb(0xcb, 0xc2, 0xab),
            select_bg: rgb(0xf2, 0xcb, 0xc2),
            chrome: rgb(0xd2, 0xca, 0xb9),
            chrome2: rgb(0xe0, 0xd8, 0xc7),
            on_accent: rgb(0xff, 0xff, 0xff),
            agent: rgb(0x0a, 0x73, 0x55),
            compact: false,
            contrast: false,
        }
    }

    /// Raises text/line contrast and pushes surfaces to the extreme for accessibility:
    /// towards black for dark themes, towards white for light ones.
    pub fn high_contrast(mut self) -> Self {
        // Red channel of the base surface tells light from dark.
        if self.bg0 & 0xff > 0x80 {
            self.bg0 = rgb(0xff, 0xff, 0xff);
            self.bg1 = rgb(0xf4, 0xf4, 0xf4);
            self.bg2 = rgb(0xea, 0xea, 0xea);
            self.bg3 = rgb(0xd6, 0xd6, 0xd6);
            self.bg4 = rgb(0xc8, 0xc8, 0xc8);
            self.line = rgb(0x77, 0x77, 0x77);
            self.line_strong = rgb(0x44, 0x44, 0x44);
            self.text = rgb(0x00, 0x00, 0x00);
            self.text2 = rgb(0x11, 0x11, 0x11);
            self.text3 = rgb(0x22, 0x22, 0x22);
            self.menu_bg = rgb(0xff, 0xff, 0xff);
            self.menu_hover = rgb(0xd6, 0xd6, 0xd6);
            self.menu_sep = rgb(0x44, 0x44, 0x44);
            self.chrome = self.bg0;
            self.chrome2 = self.bg0;
            self.contrast = true;
            return self;
        }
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
        self.chrome = self.bg0;
        self.chrome2 = self.bg0;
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

/// Accent swatches offered on Sumi and Washi, hanko red first (the default).
pub const SUMI_ACCENTS: &[&str] = &["#eb5845", "#5e8ddb", "#d9718f"];
pub const WASHI_ACCENTS: &[&str] = &["#be311d", "#3b56a5", "#8a5a00"];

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

    fn contrast(a: Color, b: Color) -> f64 {
        let lum = |c: Color| {
            let ch = |shift: u32| {
                let v = f64::from((c >> shift) & 0xff) / 255.0;
                if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * ch(0) + 0.7152 * ch(8) + 0.0722 * ch(16)
        };
        let (x, y) = (lum(a), lum(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    fn assert_readable(label: &str, fg: Color, bg: Color) {
        let ratio = contrast(fg, bg);
        assert!(ratio >= 4.5, "{label}: {ratio:.3} (fg {fg:06x}, bg {bg:06x})");
    }

    #[test]
    fn sumi_and_washi_text_meets_wcag_aa() {
        for (name, base) in [("sumi", Theme::sumi_dark()), ("washi", Theme::washi_light())] {
            for t in [base, base.high_contrast()] {
                let surfaces = [t.bg0, t.bg1, t.bg2, t.bg3, t.bg4, t.menu_bg, t.menu_hover, t.chrome, t.chrome2];
                for (i, bg) in surfaces.into_iter().enumerate() {
                    for (j, fg) in [t.text, t.text2, t.text3].into_iter().enumerate() {
                        assert_readable(&format!("{name} hc={} text{j} surface{i}", t.contrast), fg, bg);
                    }
                }
                // Icons and borders on the frame (strip, tabs, status) need 3:1.
                for bg in [t.chrome, t.chrome2] {
                    for fg in [t.accent, t.servo, t.chromium, t.ok, t.warn] {
                        let ratio = contrast(fg, bg);
                        assert!(ratio >= 3.0, "{name} hc={} icon on chrome: {ratio:.3}", t.contrast);
                    }
                }
                // Selected omnibox text and the hovered close button.
                assert_readable(name, t.text, t.select_bg);
                assert_readable(name, t.on_accent, t.danger);
                // The agent indicator sits on the frame and the content surface: 3:1.
                for bg in [t.chrome, t.chrome2, t.bg0] {
                    let ratio = contrast(t.agent, bg);
                    assert!(ratio >= 3.0, "{name} hc={} agent on {bg:06x}: {ratio:.3}", t.contrast);
                }
            }
            // Colors painted as text or icons on the chrome surfaces, and `bg0` on the accent.
            for bg in [base.bg0, base.bg1, base.bg2, base.bg3] {
                for fg in [base.accent, base.servo, base.chromium, base.ok, base.warn] {
                    assert_readable(name, fg, bg);
                }
            }
            assert_readable(name, base.bg0, base.accent);
        }
    }

    #[test]
    fn resting_icon_colours_meet_4_5_on_toolbar_surfaces() {
        // Toolbar icons at rest use `text` (active) and `text2`. They sit on the
        // frame, the bar and the menu hover, so each pair needs 4.5:1 in both
        // themes, including high contrast.
        for base in [Theme::sumi_dark(), Theme::washi_light()] {
            for t in [base, base.high_contrast()] {
                for bg in [t.chrome, t.chrome2, t.bg3, t.menu_hover] {
                    for fg in [t.text, t.text2] {
                        assert_readable(&format!("hc={} icon rest", t.contrast), fg, bg);
                    }
                }
            }
        }
    }

    #[test]
    fn close_glyph_is_readable_on_danger_in_every_theme() {
        for base in [Theme::vivaldi_dark(), Theme::warm_dark(), Theme::koi_dark(), Theme::sumi_dark(), Theme::washi_light()] {
            for t in [base, base.high_contrast()] {
                let ratio = contrast(t.on_accent, t.danger);
                assert!(ratio >= 3.0, "on_accent on danger {}: {ratio:.3}", t.contrast);
            }
        }
    }

    #[test]
    fn koi_dark_matches_tokens() {
        let t = Theme::koi_dark();
        assert_eq!(t.bg0, parse_hex("#0e1418").unwrap());
        assert_eq!(t.bg1, parse_hex("#131b20").unwrap());
        assert_eq!(t.bg2, parse_hex("#19242b").unwrap());
        assert_eq!(t.bg3, parse_hex("#223039").unwrap());
        assert_eq!(t.bg4, parse_hex("#2c3d48").unwrap());
        assert_eq!(t.line, parse_hex("#263640").unwrap());
        assert_eq!(t.line_strong, parse_hex("#3d5260").unwrap());
        assert_eq!(t.text, parse_hex("#ede8df").unwrap());
        assert_eq!(t.text2, parse_hex("#b8c0c4").unwrap());
        assert_eq!(t.text3, parse_hex("#a7b4ba").unwrap());
        assert_eq!(t.accent, parse_hex("#ef7d42").unwrap());
        assert_eq!(t.servo, parse_hex("#ef7d42").unwrap());
        assert_eq!(t.chromium, parse_hex("#58b0ad").unwrap());
        assert_eq!(t.ok, parse_hex("#8fb36a").unwrap());
        assert_eq!(t.warn, parse_hex("#d9a441").unwrap());
        assert_eq!(t.danger, parse_hex("#e0604f").unwrap());
        // Legacy themes keep the glyph color they had on the close hover.
        assert_eq!(t.on_accent, parse_hex("#ffffff").unwrap());
        assert_eq!(t.agent, t.ok);
        assert_eq!(t.menu_bg, parse_hex("#19242b").unwrap());
        assert_eq!(t.menu_hover, parse_hex("#223039").unwrap());
        assert_eq!(t.menu_sep, parse_hex("#3d5260").unwrap());
        assert_eq!(t.select_bg, parse_hex("#3a2a20").unwrap());
        assert!(!t.compact);
        assert!(!t.contrast);
    }

    #[test]
    fn sumi_dark_matches_tokens() {
        let t = Theme::sumi_dark();
        assert_eq!(t.bg0, parse_hex("#0e1116").unwrap());
        assert_eq!(t.bg1, parse_hex("#151922").unwrap());
        assert_eq!(t.bg3, parse_hex("#1c222d").unwrap());
        assert_eq!(t.line, parse_hex("#2b3342").unwrap());
        assert_eq!(t.text, parse_hex("#e8e3d8").unwrap());
        assert_eq!(t.text2, parse_hex("#a9adb6").unwrap());
        assert_eq!(t.accent, parse_hex("#eb5845").unwrap());
        assert_eq!(t.warn, parse_hex("#e3b341").unwrap());
        // color-mix(panel 62%, bg) from mockup-chrome.css, precomputed.
        assert_eq!(t.chrome, parse_hex("#151922").unwrap());
        assert_eq!(t.chrome2, parse_hex("#12161d").unwrap());
        assert_eq!(t.agent, parse_hex("#4fd1a1").unwrap());
        assert_eq!(t.danger, parse_hex("#eb5845").unwrap());
        assert_eq!(t.on_accent, parse_hex("#0e1116").unwrap());
    }

    #[test]
    fn washi_light_matches_tokens() {
        let t = Theme::washi_light();
        assert_eq!(t.bg0, parse_hex("#f4efe3").unwrap());
        assert_eq!(t.bg1, parse_hex("#eae3d2").unwrap());
        assert_eq!(t.bg3, parse_hex("#fbf8f0").unwrap());
        assert_eq!(t.line, parse_hex("#cbc2ab").unwrap());
        assert_eq!(t.text, parse_hex("#1f2328").unwrap());
        assert_eq!(t.text2, parse_hex("#464c54").unwrap());
        // Darker than the mockup mute (#5f656e) so it reads on the frame.
        assert_eq!(t.text3, parse_hex("#4f555e").unwrap());
        assert_eq!(t.accent, parse_hex("#be311d").unwrap());
        // Darker than the mockup amber (#8a5a00) for the same reason as text3.
        assert_eq!(t.warn, parse_hex("#7a5000").unwrap());
        // color-mix(panel 86%, #3d3320) and color-mix(panel 94%, #3d3320).
        assert_eq!(t.chrome, parse_hex("#d2cab9").unwrap());
        assert_eq!(t.chrome2, parse_hex("#e0d8c7").unwrap());
        assert_eq!(t.agent, parse_hex("#0a7355").unwrap());
        assert_eq!(t.danger, parse_hex("#be311d").unwrap());
        assert_eq!(t.on_accent, parse_hex("#ffffff").unwrap());
    }

    #[test]
    fn sumi_and_washi_swatches_start_with_hanko_and_stay_readable() {
        for (base, list) in [(Theme::sumi_dark(), SUMI_ACCENTS), (Theme::washi_light(), WASHI_ACCENTS)] {
            assert_eq!(parse_hex(list[0]), Some(base.accent));
            for hex in list {
                let c = parse_hex(hex).unwrap();
                for bg in [base.bg0, base.bg1, base.bg3, base.chrome, base.chrome2] {
                    let ratio = contrast(c, bg);
                    assert!(ratio >= 3.0, "swatch {hex} on {bg:06x}: {ratio:.3}");
                }
            }
        }
    }

    #[test]
    fn group_colors_are_stable_and_from_the_palette() {
        assert_eq!(group_color("Trabalho"), group_color("Trabalho"));
        assert_eq!(group_color(""), rgb(0x4f, 0xa3, 0xa5));
        assert_eq!(parse_hex("#e8743b"), Some(rgb(0xe8, 0x74, 0x3b)));
    }
}
