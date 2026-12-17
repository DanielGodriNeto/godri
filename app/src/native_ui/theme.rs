//! App-side theme glue; tokens live in the standalone `godri-chrome` crate.

pub use godri_chrome::theme::{group_color, parse_hex, rgb, Theme};

use crate::settings::Settings;

pub fn from_settings(settings: &Settings) -> Theme {
    let v = settings.value();
    let style = v
        .get("themeStyle")
        .or_else(|| v.get("style"))
        .and_then(|s| s.as_str())
        .unwrap_or("vivaldi");
    let mut t = if style == "warm" { Theme::warm_dark() } else { Theme::vivaldi_dark() };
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
}
