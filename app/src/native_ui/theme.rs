//! App-side theme glue; tokens live in the standalone `godri-chrome` crate.

pub use godri_chrome::theme::{parse_hex, rgb, Theme, SUMI_ACCENTS, WASHI_ACCENTS};

use crate::settings::Settings;

pub fn from_settings(settings: &Settings) -> Theme {
    let v = settings.value();
    let style = v
        .get("themeStyle")
        .or_else(|| v.get("style"))
        .and_then(|s| s.as_str())
        .unwrap_or("koi");
    let mut t = match style {
        "warm" => Theme::warm_dark(),
        "vivaldi" => Theme::vivaldi_dark(),
        "sumi" => Theme::sumi_dark(),
        "washi" => Theme::washi_light(),
        _ => Theme::koi_dark(),
    };
    if let Some(hex) = v.get("accent").and_then(|s| s.as_str()) {
        // Sumi and Washi take only their own swatches; any other saved color keeps the hanko red.
        let own_swatches = match style {
            "sumi" => Some(SUMI_ACCENTS),
            "washi" => Some(WASHI_ACCENTS),
            _ => None,
        };
        let allowed = own_swatches.is_none_or(|list| list.iter().any(|s| s.eq_ignore_ascii_case(hex)));
        if let Some(c) = parse_hex(hex).filter(|_| allowed) {
            t.accent = c;
        }
    }
    t.compact = v.get("density").and_then(|s| s.as_str()) == Some("compact");
    if v.get("contrast").and_then(|s| s.as_str()) == Some("high") {
        t = t.high_contrast();
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn from(v: serde_json::Value) -> Theme {
        from_settings(&Settings::from_value(v).unwrap())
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

    #[test]
    fn sumi_and_washi_are_selectable_and_keep_their_red_accent() {
        assert_eq!(from(json!({"themeStyle": "sumi"})), Theme::sumi_dark());
        assert_eq!(from(json!({"style": "washi"})), Theme::washi_light());
        assert_eq!(from(json!({"themeStyle": "washi", "accent": "#ef7d42"})), Theme::washi_light());
        // A saved color outside the theme's own swatches falls back to hanko red.
        let outside = from(json!({"themeStyle": "sumi", "accent": "#4fa3a5"}));
        assert_eq!(outside.accent, Theme::sumi_dark().accent);
        let invalid = from(json!({"themeStyle": "washi", "accent": "not-a-color"}));
        assert_eq!(invalid.accent, Theme::washi_light().accent);
    }

    #[test]
    fn sumi_and_washi_accept_their_own_swatches_case_insensitively() {
        let ai = from(json!({"themeStyle": "sumi", "accent": "#5E8DDB"}));
        assert_eq!(ai.accent, parse_hex("#5e8ddb").unwrap());
        let indigo = from(json!({"themeStyle": "washi", "accent": "#3b56a5"}));
        assert_eq!(indigo.accent, parse_hex("#3b56a5").unwrap());
    }

    #[test]
    fn legacy_themes_keep_any_saved_accent() {
        let koi = from(json!({"themeStyle": "koi", "accent": "#4fa3a5"}));
        assert_eq!(koi.accent, parse_hex("#4fa3a5").unwrap());
        let warm = from(json!({"themeStyle": "warm", "accent": "#ef7d42"}));
        assert_eq!(warm.accent, parse_hex("#ef7d42").unwrap());
    }

    #[test]
    fn missing_style_defaults_to_koi_and_legacy_styles_stay_selectable() {
        let koi = from(json!({}));
        assert_eq!(koi, Theme::koi_dark());
        let via_style = from(json!({"style": "koi"}));
        assert_eq!(via_style, Theme::koi_dark());
        let vivaldi = from(json!({"themeStyle": "vivaldi"}));
        assert_eq!(vivaldi, Theme::vivaldi_dark());
        let warm = from(json!({"themeStyle": "warm"}));
        assert_eq!(warm, Theme::warm_dark());
    }
}
