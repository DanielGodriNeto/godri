//! Keys pressed while a Chromium page has the keyboard. The UI's shortcut
//! table lives in the UI webview, which never sees these keys, so the core
//! turns the combinations Godri uses into key events the UI can replay.

use winit::keyboard::{Key, KeyCode, NamedKey, PhysicalKey};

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
        0x60 => "0",
        0x6B => "=",
        0x6D => "-",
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

/// A press winit made up for a key that was already held when the window got the focus back
/// (a layer closing does that): nobody typed it here. Made-up releases are real news.
pub fn is_phantom_press(state: winit::event::ElementState, synthetic: bool) -> bool {
    synthetic && state == winit::event::ElementState::Pressed
}

/// True for combinations Godri owns: the page must not also act on them.
/// Editing keys (copy, paste, select all, undo) and everything else pass through.
pub fn swallow(press: &KeyPress) -> bool {
    let function = press.key.starts_with('F') && press.key.len() > 1;
    if function {
        return !press.ctrl && !press.alt && matches!(press.key, "F2" | "F3" | "F4" | "F5" | "F6" | "F9");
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

/// The keys the native interface acts on, mirroring `keys::on_shortcut` with no tab open and every bar closed.
/// Tests check this list against `on_shortcut` for every key and modifier set. WebView2 keeps the rest, so Ctrl+P still prints.
pub fn native_acts_on(press: &KeyPress) -> bool {
    let key = press.key;
    let (ctrl, shift, alt) = (press.ctrl, press.shift, press.alt);
    if alt {
        return !ctrl && !shift && matches!(key, "ArrowLeft" | "ArrowRight");
    }
    if !ctrl {
        // F3 and Shift+F3 always act: closed, they open the find bar; open, they step the matches.
        return key == "F3" || (!shift && matches!(key, "F2" | "F4" | "F5" | "F6"));
    }
    match key {
        "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "0" | "=" | "+" | "-" | "r" | "Tab" => true,
        "t" | "w" | "l" | "k" | "d" | "f" | "PageDown" | "PageUp" => !shift,
        "n" => shift,
        _ => false,
    }
}

/// Shortcuts that act once per press: a held key must not repeat them.
pub fn fires_once(press: &KeyPress) -> bool {
    if !press.ctrl && !press.alt && press.key == "F2" {
        return true;
    }
    press.ctrl && !press.alt && matches!((press.key, press.shift), ("t", false) | ("n", true) | ("d", false))
}

/// True when a repeat of a once-per-press shortcut must do nothing. Other repeats (arrows, zoom, tab cycling) stay.
pub fn repeat_ignored(press: &KeyPress, was_down: bool) -> bool {
    was_down && fires_once(press)
}

/// Modifiers held in the Servo child window, read from that window's own modifier events.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

/// What the Servo child window does with one key event.
#[derive(Debug, PartialEq, Eq)]
pub enum Route {
    /// The app acts on the press.
    App(KeyPress),
    /// The app owns the key but this event does nothing (a held once-per-press shortcut, or the release of an owned key).
    Swallow,
    /// The page gets the event.
    Page,
}

/// DOM name of a key the app may act on. Ctrl takes the physical key for digits and signs, as Chromium's virtual keys do.
pub fn key_name(logical: &Key, physical: PhysicalKey, ctrl: bool) -> Option<&'static str> {
    if ctrl {
        if let PhysicalKey::Code(code) = physical {
            let name = match code {
                KeyCode::Digit0 | KeyCode::Numpad0 => "0",
                KeyCode::Digit1 => "1",
                KeyCode::Digit2 => "2",
                KeyCode::Digit3 => "3",
                KeyCode::Digit4 => "4",
                KeyCode::Digit5 => "5",
                KeyCode::Digit6 => "6",
                KeyCode::Digit7 => "7",
                KeyCode::Digit8 => "8",
                KeyCode::Digit9 => "9",
                KeyCode::Equal | KeyCode::NumpadAdd => "=",
                KeyCode::Minus | KeyCode::NumpadSubtract => "-",
                KeyCode::Comma => ",",
                KeyCode::Period => ".",
                _ => "",
            };
            if !name.is_empty() {
                return Some(name);
            }
        }
    }
    match logical {
        Key::Character(text) => {
            let mut chars = text.chars();
            let ch = chars.next()?;
            if chars.next().is_some() {
                return None;
            }
            let lower = ch.to_ascii_lowercase();
            if lower.is_ascii_lowercase() {
                return Some(LETTERS[usize::from(lower as u8 - b'a')]);
            }
            if lower.is_ascii_digit() {
                return Some(DIGITS[usize::from(lower as u8 - b'0')]);
            }
            match lower {
                '=' => Some("="),
                '-' => Some("-"),
                '+' => Some("+"),
                ',' => Some(","),
                '.' => Some("."),
                _ => None,
            }
        }
        Key::Named(named) => Some(match named {
            NamedKey::Tab => "Tab",
            NamedKey::PageUp => "PageUp",
            NamedKey::PageDown => "PageDown",
            NamedKey::ArrowLeft => "ArrowLeft",
            NamedKey::ArrowRight => "ArrowRight",
            NamedKey::ArrowUp => "ArrowUp",
            NamedKey::ArrowDown => "ArrowDown",
            NamedKey::Home => "Home",
            NamedKey::End => "End",
            NamedKey::Enter => "Enter",
            NamedKey::Escape => "Escape",
            NamedKey::F1 => "F1",
            NamedKey::F2 => "F2",
            NamedKey::F3 => "F3",
            NamedKey::F4 => "F4",
            NamedKey::F5 => "F5",
            NamedKey::F6 => "F6",
            NamedKey::F7 => "F7",
            NamedKey::F8 => "F8",
            NamedKey::F9 => "F9",
            NamedKey::F10 => "F10",
            NamedKey::F11 => "F11",
            NamedKey::F12 => "F12",
            _ => return None,
        }),
        _ => None,
    }
}

/// Keys the Servo child window holds back for the app. Holds the physical keys the app took on press, so their release does not reach the page.
#[derive(Debug)]
pub struct ServoKeys {
    /// True in the native interface (its table); false in the WebView2 interface (the `swallow` table).
    native: bool,
    owned: Vec<PhysicalKey>,
}

impl ServoKeys {
    pub fn new(native: bool) -> Self {
        Self { native, owned: Vec::new() }
    }

    /// Decides one key event. Modifier keys have no name, so they always reach the page.
    pub fn route(&mut self, physical: PhysicalKey, key: Option<&'static str>, held: Held, pressed: bool, repeat: bool) -> Route {
        if !pressed {
            return match self.owned.iter().position(|p| *p == physical) {
                Some(i) => {
                    self.owned.swap_remove(i);
                    Route::Swallow
                }
                None => Route::Page,
            };
        }
        let Some(name) = key else { return Route::Page };
        // AltGr is Ctrl+Alt on Windows and types characters: the page gets it.
        if held.ctrl && held.alt {
            return Route::Page;
        }
        let press = KeyPress { key: name, ctrl: held.ctrl, shift: held.shift, alt: held.alt };
        let owned = if self.native { native_acts_on(&press) } else { swallow(&press) };
        if !owned {
            return Route::Page;
        }
        if !self.owned.contains(&physical) {
            self.owned.push(physical);
        }
        if repeat_ignored(&press, repeat) {
            Route::Swallow
        } else {
            Route::App(press)
        }
    }

    /// Forgets every held key, when the child window loses the focus.
    pub fn reset(&mut self) {
        self.owned.clear();
    }
}

/// Where the keyboard focus is when a shortcut is looked up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    StartPage,
    WebPage,
    Field,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Next,
    Prev,
}

/// Action a shortcut triggers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shortcut {
    NewTab,
    NewPrivateTab,
    CloseTab,
    ReopenClosed,
    CycleRecent(Dir),
    CycleBar(Dir),
    SelectIndex(u8),
    SelectLast,
    FocusAddress,
    Palette,
    Back,
    Forward,
    Reload,
    Escape,
    Find,
    FindNext,
    FindPrev,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    Print,
    BookmarkAdd,
    Reader,
    CapturePage,
    CaptureArea,
    MainMenu,
    TogglePanel,
    PanelBookmarks,
    PanelHistory,
    PanelDownloads,
    PanelNotes,
    PanelReading,
    ToggleCompactRail,
    Settings,
    StopAgent,
}

/// One row of the single shortcut table: a combination and the contexts where it acts.
struct Binding {
    key: &'static str,
    ctrl: bool,
    shift: bool,
    alt: bool,
    action: Shortcut,
    start: bool,
    web: bool,
    field: bool,
}

impl Binding {
    fn allows(&self, focus: Focus) -> bool {
        match focus {
            Focus::StartPage => self.start,
            Focus::WebPage => self.web,
            Focus::Field => self.field,
        }
    }
}

const fn bind(key: &'static str, mods: (bool, bool, bool), action: Shortcut, ctx: (bool, bool, bool)) -> Binding {
    Binding { key, ctrl: mods.0, shift: mods.1, alt: mods.2, action, start: ctx.0, web: ctx.1, field: ctx.2 }
}

const ALL: (bool, bool, bool) = (true, true, true);
const NO_MODS: (bool, bool, bool) = (false, false, false);
const CTRL: (bool, bool, bool) = (true, false, false);
const CTRL_SHIFT: (bool, bool, bool) = (true, true, false);
const ALT: (bool, bool, bool) = (false, false, true);
const SHIFT: (bool, bool, bool) = (false, true, false);
const WEB_AND_FIELD: (bool, bool, bool) = (false, true, true);
const WEB_ONLY: (bool, bool, bool) = (false, true, false);
const START_AND_FIELD: (bool, bool, bool) = (true, false, true);

/// The only shortcut table. `lookup` reads it; each row lists the contexts where it acts.
const TABLE: &[Binding] = &[
    bind("t", CTRL, Shortcut::NewTab, ALL),
    bind("n", CTRL_SHIFT, Shortcut::NewPrivateTab, ALL),
    bind("w", CTRL, Shortcut::CloseTab, ALL),
    bind("t", CTRL_SHIFT, Shortcut::ReopenClosed, ALL),
    bind("Tab", CTRL, Shortcut::CycleRecent(Dir::Next), ALL),
    bind("Tab", CTRL_SHIFT, Shortcut::CycleRecent(Dir::Prev), ALL),
    bind("PageDown", CTRL, Shortcut::CycleBar(Dir::Next), ALL),
    bind("PageUp", CTRL, Shortcut::CycleBar(Dir::Prev), ALL),
    bind("1", CTRL, Shortcut::SelectIndex(1), ALL),
    bind("2", CTRL, Shortcut::SelectIndex(2), ALL),
    bind("3", CTRL, Shortcut::SelectIndex(3), ALL),
    bind("4", CTRL, Shortcut::SelectIndex(4), ALL),
    bind("5", CTRL, Shortcut::SelectIndex(5), ALL),
    bind("6", CTRL, Shortcut::SelectIndex(6), ALL),
    bind("7", CTRL, Shortcut::SelectIndex(7), ALL),
    bind("8", CTRL, Shortcut::SelectIndex(8), ALL),
    bind("9", CTRL, Shortcut::SelectLast, ALL),
    bind("l", CTRL, Shortcut::FocusAddress, ALL),
    bind("F6", NO_MODS, Shortcut::FocusAddress, ALL),
    bind("k", CTRL, Shortcut::Palette, ALL),
    bind("F2", NO_MODS, Shortcut::Palette, ALL),
    bind("ArrowLeft", ALT, Shortcut::Back, ALL),
    bind("ArrowRight", ALT, Shortcut::Forward, ALL),
    bind("r", CTRL, Shortcut::Reload, ALL),
    bind("r", CTRL_SHIFT, Shortcut::Reload, ALL),
    bind("F5", NO_MODS, Shortcut::Reload, ALL),
    bind("Escape", NO_MODS, Shortcut::Escape, ALL),
    bind("f", CTRL, Shortcut::Find, WEB_AND_FIELD),
    bind("F3", NO_MODS, Shortcut::FindNext, WEB_AND_FIELD),
    bind("F3", SHIFT, Shortcut::FindPrev, WEB_AND_FIELD),
    bind("=", CTRL, Shortcut::ZoomIn, WEB_AND_FIELD),
    bind("=", CTRL_SHIFT, Shortcut::ZoomIn, WEB_AND_FIELD),
    bind("-", CTRL, Shortcut::ZoomOut, WEB_AND_FIELD),
    bind("0", CTRL, Shortcut::ZoomReset, WEB_AND_FIELD),
    bind("p", CTRL, Shortcut::Print, WEB_ONLY),
    bind("d", CTRL, Shortcut::BookmarkAdd, WEB_AND_FIELD),
    bind("F9", NO_MODS, Shortcut::Reader, WEB_ONLY),
    bind("s", CTRL_SHIFT, Shortcut::CapturePage, WEB_ONLY),
    bind("a", CTRL_SHIFT, Shortcut::CaptureArea, WEB_ONLY),
    bind("F10", NO_MODS, Shortcut::MainMenu, START_AND_FIELD),
    bind("F4", NO_MODS, Shortcut::TogglePanel, ALL),
    bind("b", CTRL, Shortcut::PanelBookmarks, ALL),
    bind("h", CTRL, Shortcut::PanelHistory, ALL),
    bind("j", CTRL, Shortcut::PanelDownloads, ALL),
    bind("o", CTRL_SHIFT, Shortcut::PanelNotes, ALL),
    bind("l", CTRL_SHIFT, Shortcut::PanelReading, ALL),
    bind("b", CTRL_SHIFT, Shortcut::ToggleCompactRail, ALL),
    bind(",", CTRL, Shortcut::Settings, ALL),
    bind(".", CTRL_SHIFT, Shortcut::StopAgent, ALL),
];

/// The action for a key press in a focus context, or None when the key goes on to its owner.
/// Ctrl+Alt (AltGr on Windows) never matches.
pub fn lookup(press: &KeyPress, focus: Focus) -> Option<Shortcut> {
    if press.ctrl && press.alt {
        return None;
    }
    TABLE
        .iter()
        .find(|b| b.key == press.key && b.ctrl == press.ctrl && b.shift == press.shift && b.alt == press.alt && b.allows(focus))
        .map(|b| b.action)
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

    const FOCUSES: [Focus; 3] = [Focus::StartPage, Focus::WebPage, Focus::Field];

    fn press_of(b: &Binding) -> KeyPress {
        KeyPress { key: b.key, ctrl: b.ctrl, shift: b.shift, alt: b.alt }
    }

    #[test]
    fn no_combination_and_context_pair_is_bound_twice() {
        for (i, a) in TABLE.iter().enumerate() {
            for b in &TABLE[i + 1..] {
                if press_of(a) == press_of(b) {
                    for focus in FOCUSES {
                        assert!(!(a.allows(focus) && b.allows(focus)), "{:?} bound twice in {focus:?}", press_of(a));
                    }
                }
            }
        }
    }

    #[test]
    fn every_row_acts_only_in_its_marked_contexts() {
        for b in TABLE {
            for focus in FOCUSES {
                let expected = b.allows(focus).then_some(b.action);
                assert_eq!(lookup(&press_of(b), focus), expected, "{} in {focus:?}", b.key);
            }
        }
    }

    #[test]
    fn ctrl_alt_never_matches_on_any_key() {
        for vk in 0..=0xFFu32 {
            for shift in [false, true] {
                if let Some(p) = translate(vk, true, shift, true) {
                    for focus in FOCUSES {
                        assert_eq!(lookup(&p, focus), None, "{} ctrl+alt", p.key);
                    }
                }
            }
        }
    }

    #[test]
    fn editing_keys_never_match() {
        for (vk, ctrl) in [(0x41, true), (0x43, true), (0x56, true), (0x58, true), (0x59, true), (0x5A, true), (0x25, true), (0x25, false)] {
            if let Some(p) = translate(vk, ctrl, false, false) {
                for focus in FOCUSES {
                    assert_eq!(lookup(&p, focus), None, "{} in {focus:?}", p.key);
                }
            }
        }
    }

    #[test]
    fn exact_modifiers_are_required() {
        let ctrl_shift_t = translate(0x54, true, true, false).unwrap();
        assert_eq!(lookup(&ctrl_shift_t, Focus::StartPage), Some(Shortcut::ReopenClosed));
        let ctrl_shift_1 = translate(0x31, true, true, false).unwrap();
        assert_eq!(lookup(&ctrl_shift_1, Focus::StartPage), None);
        let shift_f3 = translate(0x72, false, true, false).unwrap();
        assert_eq!(lookup(&shift_f3, Focus::WebPage), Some(Shortcut::FindPrev));
        assert_eq!(lookup(&shift_f3, Focus::Field), Some(Shortcut::FindPrev));
        assert_eq!(lookup(&shift_f3, Focus::StartPage), None);
    }

    #[test]
    fn stop_agent_and_downloads_use_the_documented_keys() {
        let stop = translate(0xBE, true, true, false).unwrap();
        assert_eq!(lookup(&stop, Focus::WebPage), Some(Shortcut::StopAgent));
        let downloads = translate(0x4A, true, false, false).unwrap();
        assert_eq!(lookup(&downloads, Focus::StartPage), Some(Shortcut::PanelDownloads));
    }

    #[test]
    fn reader_is_f9_only_on_web_pages() {
        let f9 = translate(0x78, false, false, false).unwrap();
        assert_eq!(lookup(&f9, Focus::WebPage), Some(Shortcut::Reader));
        assert_eq!(lookup(&f9, Focus::StartPage), None);
        assert_eq!(lookup(&f9, Focus::Field), None);
    }

    #[test]
    fn ctrl_nine_selects_the_last_tab_and_ctrl_digits_one_to_eight_select_by_index() {
        let nine = translate(0x39, true, false, false).unwrap();
        assert_eq!(lookup(&nine, Focus::WebPage), Some(Shortcut::SelectLast));
        let three = translate(0x33, true, false, false).unwrap();
        assert_eq!(lookup(&three, Focus::WebPage), Some(Shortcut::SelectIndex(3)));
    }

    #[test]
    fn escape_reaches_lookup_in_every_context() {
        let esc = KeyPress { key: "Escape", ctrl: false, shift: false, alt: false };
        for focus in FOCUSES {
            assert_eq!(lookup(&esc, focus), Some(Shortcut::Escape));
        }
    }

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
        assert!(swallow(&press(0x75, false, false, false)), "F6 reaches the address bar or a request");
        assert!(swallow(&press(0x25, false, false, true)));
        assert!(native_acts_on(&press(0x46, true, false, false)), "Ctrl+F is kept");
        assert!(!native_acts_on(&press(0x50, true, false, false)), "Ctrl+P goes to the page and prints");
        assert!(!native_acts_on(&press(0x42, true, false, false)), "Ctrl+B goes to the page");
        assert!(!native_acts_on(&press(0x53, true, true, false)), "Ctrl+Shift+S goes to the page");
        assert!(native_acts_on(&press(0x71, false, false, false)), "F2 opens the palette");
        assert!(native_acts_on(&press(0x72, false, false, false)), "F3 steps the find bar");
        assert!(native_acts_on(&press(0x72, false, true, false)), "Shift+F3 steps the find bar back");
        assert!(!native_acts_on(&press(0x78, false, false, false)), "F9 has no native action");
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
    fn only_a_press_made_up_on_focus_is_ignored() {
        use winit::event::ElementState::{Pressed, Released};
        assert!(is_phantom_press(Pressed, true));
        assert!(!is_phantom_press(Pressed, false));
        assert!(!is_phantom_press(Released, true), "the page must see the key go up");
        assert!(!is_phantom_press(Released, false));
    }

    #[test]
    fn ctrl_f_is_kept_from_the_page() {
        let f = KeyPress { key: "f", ctrl: true, shift: false, alt: false };
        assert!(swallow(&f), "the native find bar owns Ctrl+F");
        let k = KeyPress { key: "k", ctrl: true, shift: false, alt: false };
        assert!(swallow(&k), "other combinations stay owned");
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

    #[test]
    fn held_repeat_is_ignored_only_for_once_per_press_shortcuts() {
        let ct = KeyPress { key: "t", ctrl: true, shift: false, alt: false };
        let cn = KeyPress { key: "n", ctrl: true, shift: true, alt: false };
        let cd = KeyPress { key: "d", ctrl: true, shift: false, alt: false };
        let cequal = KeyPress { key: "=", ctrl: true, shift: false, alt: false };
        let ctab = KeyPress { key: "Tab", ctrl: true, shift: false, alt: false };
        let left = KeyPress { key: "ArrowLeft", ctrl: false, shift: false, alt: true };
        for once in [&ct, &cn, &cd] {
            assert!(repeat_ignored(once, true), "repeat of {} ignored", once.key);
            assert!(!repeat_ignored(once, false), "first press of {} kept", once.key);
        }
        for keep in [&cequal, &ctab, &left] {
            assert!(!repeat_ignored(keep, true), "repeat of {} kept", keep.key);
        }
    }
    #[test]
    fn key_name_reads_letters_by_logical_key_and_digits_by_position() {
        use winit::keyboard::NamedKey;
        let ch = |s: &str| Key::Character(s.into());
        assert_eq!(key_name(&ch("T"), PhysicalKey::Unidentified(winit::keyboard::NativeKeyCode::Unidentified), true), Some("t"));
        assert_eq!(key_name(&ch("!"), PhysicalKey::Code(KeyCode::Digit1), true), Some("1"), "Ctrl+Shift+1 keeps its digit");
        assert_eq!(key_name(&ch("="), PhysicalKey::Code(KeyCode::Equal), true), Some("="));
        assert_eq!(key_name(&ch("@"), PhysicalKey::Code(KeyCode::KeyQ), false), None, "a typed sign is text");
        assert_eq!(key_name(&Key::Named(NamedKey::F2), PhysicalKey::Code(KeyCode::F2), false), Some("F2"));
        assert_eq!(key_name(&Key::Named(NamedKey::Tab), PhysicalKey::Code(KeyCode::Tab), true), Some("Tab"));
        assert_eq!(key_name(&Key::Named(NamedKey::Control), PhysicalKey::Code(KeyCode::ControlLeft), true), None, "modifiers have no name");
    }

    #[test]
    fn servo_route_gives_the_app_its_keys_and_the_page_the_rest() {
        let t = PhysicalKey::Code(KeyCode::KeyT);
        let f2 = PhysicalKey::Code(KeyCode::F2);
        let a = PhysicalKey::Code(KeyCode::KeyA);
        let ctrl = Held { ctrl: true, ..Held::default() };
        let none = Held::default();
        let ct = KeyPress { key: "t", ctrl: true, shift: false, alt: false };
        let mut keys = ServoKeys::new(true);
        assert_eq!(keys.route(t, Some("t"), ctrl, true, false), Route::App(ct), "Ctrl+T acts");
        assert_eq!(keys.route(t, Some("t"), ctrl, true, true), Route::Swallow, "a held Ctrl+T does not repeat");
        assert_eq!(keys.route(t, Some("t"), ctrl, false, false), Route::Swallow, "its release never reaches the page");
        assert_eq!(keys.route(t, Some("t"), ctrl, false, false), Route::Page, "a second release is the page's");
        assert_eq!(keys.route(a, Some("a"), none, true, false), Route::Page, "typed text goes to the page");
        assert_eq!(keys.route(a, Some("a"), none, false, false), Route::Page);
        assert_eq!(keys.route(f2, Some("F2"), none, true, false), Route::App(KeyPress { key: "F2", ctrl: false, shift: false, alt: false }));
        assert_eq!(keys.route(f2, Some("F2"), none, true, true), Route::Swallow, "a held F2 does not repeat");
        assert_eq!(keys.route(f2, Some("F2"), none, false, false), Route::Swallow);
        let eq = PhysicalKey::Code(KeyCode::Equal);
        assert!(matches!(keys.route(eq, Some("="), ctrl, true, true), Route::App(_)), "a held zoom key repeats");
        assert!(matches!(keys.route(eq, Some("="), ctrl, false, false), Route::Swallow));
        assert_eq!(keys.route(PhysicalKey::Code(KeyCode::KeyP), Some("p"), ctrl, true, false), Route::Page, "Ctrl+P prints");
        assert_eq!(keys.route(PhysicalKey::Code(KeyCode::ControlLeft), None, ctrl, true, false), Route::Page, "a modifier reaches the page");
        assert_eq!(keys.route(PhysicalKey::Code(KeyCode::ControlLeft), None, none, false, false), Route::Page, "its release reaches the page");
        let altgr = Held { ctrl: true, alt: true, shift: false };
        assert_eq!(keys.route(PhysicalKey::Code(KeyCode::Digit2), Some("2"), altgr, true, false), Route::Page, "AltGr types, it does not act");
        let alt_left = Held { alt: true, ..Held::default() };
        assert!(matches!(keys.route(PhysicalKey::Code(KeyCode::ArrowLeft), Some("ArrowLeft"), alt_left, true, false), Route::App(_)));
        assert_eq!(keys.route(PhysicalKey::Code(KeyCode::F4), Some("F4"), alt_left, true, false), Route::Page, "Alt+F4 is not an app key here");
    }

    #[test]
    fn servo_route_forgets_held_keys_when_the_window_loses_the_focus() {
        let t = PhysicalKey::Code(KeyCode::KeyT);
        let ctrl = Held { ctrl: true, ..Held::default() };
        let mut keys = ServoKeys::new(true);
        assert!(matches!(keys.route(t, Some("t"), ctrl, true, false), Route::App(_)));
        keys.reset();
        assert_eq!(keys.route(t, Some("t"), Held::default(), false, false), Route::Page, "after a focus change the release is the page's");
    }

    #[test]
    fn servo_route_uses_the_webview_table_when_the_interface_is_webview() {
        let p = PhysicalKey::Code(KeyCode::KeyP);
        let t = PhysicalKey::Code(KeyCode::KeyT);
        let ctrl = Held { ctrl: true, ..Held::default() };
        let mut keys = ServoKeys::new(false);
        assert!(matches!(keys.route(p, Some("p"), ctrl, true, false), Route::App(_)), "Ctrl+P prints: the web UI binds it to print");
        assert!(matches!(keys.route(t, Some("t"), ctrl, true, false), Route::App(_)), "Ctrl+T is the app's in both interfaces");
    }
}
