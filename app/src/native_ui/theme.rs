//! App-side theme glue; tokens live in the standalone `godri-chrome` crate.

pub use godri_chrome::theme::{group_color, parse_hex, rgb, Theme};

use crate::settings::Settings;

pub fn from_settings(settings: &Settings) -> Theme {
    let v = settings.value();
    let style = v.get("style").and_then(|s| s.as_str()).unwrap_or("vivaldi");
    let mut t = if style == "warm" { Theme::warm_dark() } else { Theme::vivaldi_dark() };
    if let Some(hex) = v.get("accent").and_then(|s| s.as_str()) {
        if let Some(c) = parse_hex(hex) {
            t.accent = c;
        }
    }
    t.compact = v.get("density").and_then(|s| s.as_str()) == Some("compact");
    t
}
