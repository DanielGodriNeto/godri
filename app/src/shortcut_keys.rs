//! Keys pressed while a Chromium page has the keyboard. The UI's shortcut
//! table lives in the UI webview, which never sees these keys, so the core
//! turns the combinations Godri uses into key events the UI can replay.

/// A key press worth forwarding to the UI.
#[derive(Debug, PartialEq, Eq)]
pub struct KeyPress {
    /// The DOM `KeyboardEvent.key` value.
    pub key: &'static str,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

/// Name of a virtual-key code the UI shortcuts use; letters and digits are
/// handled by the caller.
fn named(vk: u32) -> Option<&'static str> {
    Some(match vk {
        0x09 => "Tab",
        0x0D => "Enter",
        0x1B => "Escape",
        0x21 => "PageUp",
        0x22 => "PageDown",
        0x23 => "End",
        0x24 => "Home",
        0x25 => "ArrowLeft",
        0x26 => "ArrowUp",
        0x27 => "ArrowRight",
        0x28 => "ArrowDown",
        0x70 => "F1",
        0x71 => "F2",
        0x72 => "F3",
        0x73 => "F4",
        0x74 => "F5",
        0x75 => "F6",
        0x76 => "F7",
        0x77 => "F8",
        0x78 => "F9",
        0x79 => "F10",
        0x7A => "F11",
        0x7B => "F12",
        0xBB => "=",
        0xBC => ",",
        0xBD => "-",
        0xBE => ".",
        _ => return None,
    })
}

const LETTERS: [&str; 26] = [
    "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p", "q", "r", "s", "t", "u", "v", "w", "x", "y", "z",
];
const DIGITS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];

/// Maps a key-down to a press the UI may want: it needs Ctrl or Alt, or it
/// is an F-key. Plain typing is never forwarded.
pub fn translate(vk: u32, ctrl: bool, shift: bool, alt: bool) -> Option<KeyPress> {
    let key = match vk {
        0x41..=0x5A => LETTERS[(vk - 0x41) as usize],
        0x30..=0x39 => DIGITS[(vk - 0x30) as usize],
        _ => named(vk)?,
    };
    let function = key.starts_with('F') && key.len() > 1;
    (ctrl || alt || function).then_some(KeyPress { key, ctrl, shift, alt })
}

/// True for combinations Godri owns: the page must not also act on them.
/// Editing keys (copy, paste, select all, undo) and everything else pass through.
pub fn swallow(press: &KeyPress) -> bool {
    let function = press.key.starts_with('F') && press.key.len() > 1;
    if function {
        return matches!(press.key, "F2" | "F3" | "F4" | "F5" | "F9" | "F11");
    }
    if press.alt {
        return matches!(press.key, "ArrowLeft" | "ArrowRight" | "Enter");
    }
    if !press.ctrl {
        return false;
    }
    matches!(
        press.key,
        "t" | "w" | "l" | "f" | "k" | "d" | "b" | "h" | "j" | "n" | "p" | "r" | "," | "=" | "-" | "0" | "Tab" | "PageUp" | "PageDown"
    ) || (press.key.len() == 1 && DIGITS.contains(&press.key))
        || (press.shift && matches!(press.key, "s" | "a"))
}

/// Script for the UI that replays `press` as a keydown on the window.
pub fn replay_script(press: &KeyPress) -> String {
    format!(
        "window.godri&&window.godri.onKey&&window.godri.onKey({{key:\"{}\",ctrlKey:{},shiftKey:{},altKey:{}}})",
        press.key, press.ctrl, press.shift, press.alt
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_typing_is_not_forwarded() {
        assert_eq!(translate(0x41, false, false, false), None);
        assert_eq!(translate(0x41, false, true, false), None);
        assert_eq!(translate(0x09, false, false, false), None);
    }

    #[test]
    fn ctrl_combinations_and_function_keys_are_forwarded() {
        let f = translate(0x46, true, false, false).unwrap();
        assert_eq!((f.key, f.ctrl, f.shift, f.alt), ("f", true, false, false));
        assert_eq!(translate(0x78, false, false, false).unwrap().key, "F9");
        assert_eq!(translate(0x31, true, false, false).unwrap().key, "1");
        assert_eq!(translate(0x21, true, false, false).unwrap().key, "PageUp");
        assert_eq!(translate(0xBB, true, true, false).unwrap().key, "=");
        assert_eq!(translate(0x25, false, false, true).unwrap().key, "ArrowLeft");
    }

    #[test]
    fn unknown_keys_are_ignored() {
        assert_eq!(translate(0xFF, true, false, false), None);
        assert_eq!(translate(0x11, true, false, false), None);
    }

    #[test]
    fn godri_combinations_are_swallowed_but_editing_keys_pass() {
        let press = |vk, ctrl, shift, alt| translate(vk, ctrl, shift, alt).unwrap();
        assert!(swallow(&press(0x46, true, false, false)));
        assert!(swallow(&press(0x54, true, true, false)));
        assert!(swallow(&press(0x09, true, false, false)));
        assert!(swallow(&press(0x35, true, false, false)));
        assert!(swallow(&press(0x78, false, false, false)));
        assert!(swallow(&press(0x73, false, false, false)), "F4 toggles the panel");
        assert!(swallow(&press(0x74, false, false, false)), "F5 reloads");
        assert!(swallow(&press(0x7A, false, false, false)), "F11 toggles focus mode");
        assert!(swallow(&press(0x25, false, false, true)));
        assert!(swallow(&press(0x53, true, true, false)));
        assert!(swallow(&press(0x41, true, true, false)));
        assert!(swallow(&press(0x4E, true, true, false)), "Ctrl+Shift+N opens a private tab");
        assert!(swallow(&press(0x50, true, false, false)));
        assert!(swallow(&press(0x52, true, false, false)));
        assert!(!swallow(&press(0x53, true, false, false)));
        for vk in [0x43, 0x56, 0x58, 0x41, 0x5A, 0x59] {
            assert!(!swallow(&press(vk, true, false, false)), "{vk:#x}");
        }
        for vk in [0x70, 0x76, 0x77, 0x79, 0x7A, 0x7B] {
            assert!(!swallow(&press(vk, false, false, false)), "{vk:#x} unbound F-key passes to the page");
        }
    }

    #[test]
    fn replay_script_carries_the_modifiers() {
        let press = translate(0x4C, true, false, false).unwrap();
        assert_eq!(
            replay_script(&press),
            "window.godri&&window.godri.onKey&&window.godri.onKey({key:\"l\",ctrlKey:true,shiftKey:false,altKey:false})"
        );
        let private = translate(0x4E, true, true, false).unwrap();
        assert_eq!(
            replay_script(&private),
            "window.godri&&window.godri.onKey&&window.godri.onKey({key:\"n\",ctrlKey:true,shiftKey:true,altKey:false})"
        );
    }
}
