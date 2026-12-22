//! Spatial keyboard navigation for Chromium pages: Shift+arrows move the focus to the
//! nearest element in that direction, by `getBoundingClientRect` geometry. The script is an
//! isolated IIFE: it reads only element positions, sends nothing to the core, ignores
//! synthetic events and never captures keys inside text fields. It is injected only into
//! user tabs and only while the `spatialNav` setting is on.

/// The page script, shared with the headless test page (`app/ui/tests/spatial-nav.html`).
pub const SCRIPT: &str = include_str!("../ui/js/spatial-nav.js");

/// Removes the listener from a document that already has the script installed.
const OFF_SCRIPT: &str = "window.__godriSpatialNav&&typeof window.__godriSpatialNav.off==='function'&&window.__godriSpatialNav.off()";

pub fn script() -> String {
    SCRIPT.to_string()
}

/// Script that installs (`on`) or removes (off) spatial navigation in the current document.
pub fn toggle_script(on: bool) -> &'static str {
    if on { SCRIPT } else { OFF_SCRIPT }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_script_is_a_standalone_iife_that_ignores_page_data() {
        let s = script();
        assert!(s.contains("(function ()"));
        assert!(s.trim_end().ends_with(")();"));
        for banned in ["fetch(", "XMLHttpRequest", "localStorage", "sessionStorage", "document.cookie", "postMessage", "window.ipc", "eval(", "innerHTML", "textContent", ".value"] {
            assert!(!s.contains(banned), "script must not touch {banned}");
        }
        assert!(s.contains("getBoundingClientRect"));
        assert!(s.contains("e.isTrusted !== true"));
        assert!(s.contains("e.shiftKey"));
        for key in ["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown"] {
            assert!(s.contains(key), "missing {key}");
        }
        assert!(s.contains("isContentEditable"));
        assert!(s.contains("TEXTAREA") && s.contains("INPUT"));
        assert!(s.contains("preventDefault"));
    }

    #[test]
    fn toggle_script_turns_off_without_reinjecting() {
        assert_eq!(toggle_script(true), SCRIPT);
        let off = toggle_script(false);
        assert!(off.contains(".off()"));
        assert!(!off.contains("getBoundingClientRect"));
    }
}
