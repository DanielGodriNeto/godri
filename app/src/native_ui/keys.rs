//! Shortcuts, keyboard and IME handling of the chrome state.

use super::*;

impl ChromeState {
    /// A new tab starts with an empty, focused address bar.
    pub(super) fn open_new_tab_bar(&mut self) {
        self.stash_draft();
        self.omnibox.focus_with("");
        self.suggestions.clear();
    }

    pub fn on_shortcut(&mut self, press: &KeyPress) -> NativeAction {
        if let Some(d) = press.key.chars().next().filter(|_| press.ctrl && !press.alt && press.key.len() == 1) {
            if let Some(num) = d.to_digit(10) {
                if num >= 1 {
                    return NativeAction::SelectIndex((num - 1) as usize);
                }
            }
        }
        if self.permission_prompt.is_some() && press.key == "F6" && !press.ctrl && !press.alt && !press.shift {
            return NativeAction::FocusPermission;
        }
        if let Some(act) = palette::on_key(self, press) {
            return act;
        }
        if let Some(act) = findbar::on_key(self, press) {
            return act;
        }
        match (press.ctrl, press.alt, press.shift, press.key) {
            (true, false, false, "t") => {
                self.open_new_tab_bar();
                NativeAction::NewTab(None)
            }
            (true, false, false, "w") => self.snap.active_id.map_or(NativeAction::None, NativeAction::CloseTab),
            (true, false, false, "l") | (true, false, false, "k") | (false, false, false, "F6") => {
                self.focus_address();
                NativeAction::FocusOmnibox
            }
            (true, false, true, "n") => NativeAction::NewPrivateTab,
            (true, false, false, "d") => NativeAction::Bookmark,
            (true, false, _, "=") | (true, false, _, "+") => zoom_step(self.snap.zoom_pct, true),
            (true, false, _, "-") => zoom_step(self.snap.zoom_pct, false),
            (true, false, _, "0") => NativeAction::ZoomReset,
            (true, false, _, "r") | (false, false, false, "F5") => NativeAction::Reload,
            (false, false, false, "F4") => {
                self.active_panel = if self.active_panel.is_some() { None } else { Some(PanelKind::Bookmarks) };
                self.panel_scroll = ScrollState::default();
                NativeAction::Redraw
            }
            (false, true, false, "ArrowLeft") => NativeAction::Back,
            (false, true, false, "ArrowRight") => NativeAction::Forward,
            (true, false, false, "Tab") | (true, false, false, "PageDown") => NativeAction::CycleTab(true),
            (true, false, true, "Tab") | (true, false, false, "PageUp") => NativeAction::CycleTab(false),
            _ => NativeAction::None,
        }
    }

    pub fn on_winit_key(&mut self, logical: &Key, physical: PhysicalKey, text: Option<&str>, mods: ModifiersState) -> NativeAction {
        if let Some(act) = menus::on_key(self, logical) {
            return act;
        }
        self.parts.mark_stale();
        let (ctrl, alt, shift) = (mods.control_key(), mods.alt_key(), mods.shift_key());
        if let Some(press) = slice_press(logical, physical, ctrl, shift, alt) {
            if let Some(act) = slices::on_key(self, &press) {
                return act;
            }
        }
        // Text needs Ctrl and Alt both off, or both on (AltGr on Windows). Alt alone never types.
        if let Some(t) = text.filter(|t| ctrl == alt && !t.chars().any(char::is_control)) {
            if let Some(act) = slices::on_text(self, t) {
                return act;
            }
        }
        if let Some(act) = profiles::on_key(self, logical, text, shift) {
            return act;
        }
        // Ctrl+Alt (AltGr on Windows) types text, so it never reaches the shortcut table.
        if self.omnibox.focused && ctrl && !alt {
            match physical {
                PhysicalKey::Code(KeyCode::KeyA) => {
                    self.omnibox.select_all();
                    return NativeAction::Redraw;
                }
                PhysicalKey::Code(KeyCode::KeyC) => {
                    if self.omnibox.has_selection() {
                        let _ = crate::clipboard::set_text(self.omnibox.selected_text());
                    }
                    return NativeAction::None;
                }
                PhysicalKey::Code(KeyCode::KeyX) => {
                    if self.omnibox.has_selection() {
                        let _ = crate::clipboard::set_text(self.omnibox.selected_text());
                        self.omnibox.delete_selection();
                        return NativeAction::Redraw;
                    }
                    return NativeAction::None;
                }
                PhysicalKey::Code(KeyCode::KeyV) => {
                    if let Some(clip) = crate::clipboard::get_text() {
                        self.omnibox.insert(&clip);
                        return NativeAction::Redraw;
                    }
                    return NativeAction::None;
                }
                _ => {}
            }
        }
        if let Some(press) = winit_to_press(logical, physical, ctrl, shift, alt) {
            let act = self.on_shortcut(&press);
            if act != NativeAction::None {
                return act;
            }
        }
        if !self.omnibox.focused {
            if !ctrl && !alt {
                if let Some(act) = sidebar::on_key(self, logical) {
                    return act;
                }
            }
            return NativeAction::None;
        }
        match logical {
            // The list has a highlight (the hover): the arrows move it, Enter takes it.
            Key::Named(NamedKey::ArrowDown | NamedKey::ArrowUp) if !self.suggestions.is_empty() => {
                let n = self.suggestions.len();
                let down = matches!(logical, Key::Named(NamedKey::ArrowDown));
                let next = match (self.hovered.clone(), down) {
                    (HitTarget::SuggestItem(i), true) => (i + 1) % n,
                    (HitTarget::SuggestItem(i), false) => (i + n - 1) % n,
                    (_, true) => 0,
                    (_, false) => n - 1,
                };
                self.hovered = HitTarget::SuggestItem(next);
                NativeAction::Redraw
            }
            Key::Named(NamedKey::Enter) if matches!(self.hovered, HitTarget::SuggestItem(_)) && !self.suggestions.is_empty() => {
                let HitTarget::SuggestItem(i) = self.hovered else { return NativeAction::None };
                self.pick_suggestion(i)
            }
            Key::Named(NamedKey::Enter) => {
                let q = self.omnibox.text.trim().to_string();
                // The page takes this address now: an older draft must not come back.
                if let Some(id) = self.snap.active_id {
                    let _ = self.drafts.take(id);
                }
                self.omnibox.focused = false;
                self.omnibox.anchor = self.omnibox.cursor;
                self.omnibox.clear_preedit();
                self.suggestions.clear();
                if q.is_empty() { NativeAction::Redraw } else { NativeAction::Navigate(q) }
            }
            Key::Named(NamedKey::Escape) => {
                let active = Self::display_url(&self.snap.active_url).to_string();
                self.omnibox.blur_with(&active);
                self.suggestions.clear();
                NativeAction::Redraw
            }
            Key::Named(NamedKey::Backspace) => {
                self.omnibox.backspace();
                NativeAction::Redraw
            }
            Key::Named(NamedKey::Delete) => {
                self.omnibox.delete();
                NativeAction::Redraw
            }
            Key::Named(NamedKey::ArrowLeft) => {
                self.omnibox.move_left(shift);
                NativeAction::Redraw
            }
            Key::Named(NamedKey::ArrowRight) => {
                self.omnibox.move_right(shift);
                NativeAction::Redraw
            }
            Key::Named(NamedKey::Home) => {
                self.omnibox.home(shift);
                NativeAction::Redraw
            }
            Key::Named(NamedKey::End) => {
                self.omnibox.end(shift);
                NativeAction::Redraw
            }
            Key::Named(NamedKey::Space) => {
                self.omnibox.push_str(" ");
                NativeAction::Redraw
            }
            _ => {
                if let Some(t) = text.filter(|t| ctrl == alt && t.chars().any(|c| !c.is_control())) {
                    self.omnibox.push_str(t);
                    NativeAction::Redraw
                } else {
                    NativeAction::None
                }
            }
        }
    }

    /// A new composition started, so it belongs to the tab on screen.
    pub fn on_ime_enabled(&mut self) {
        self.ime_stale = false;
    }

    pub fn on_ime_commit(&mut self, text: &str) -> NativeAction {
        self.parts.mark_stale();
        if self.ime_stale {
            return NativeAction::None;
        }
        if let Some(act) = (!text.is_empty()).then(|| slices::on_text(self, text)).flatten() {
            return act;
        }
        if let Some(act) = profiles::on_text(self, text) {
            return act;
        }
        if !self.omnibox.focused {
            return NativeAction::None;
        }
        if text.is_empty() {
            if self.omnibox.preedit.is_empty() {
                return NativeAction::None;
            }
            self.omnibox.clear_preedit();
            return NativeAction::Redraw;
        }
        self.omnibox.commit(text);
        NativeAction::Redraw
    }

    pub fn on_ime_preedit(&mut self, text: &str) -> NativeAction {
        if self.ime_stale {
            return NativeAction::None;
        }
        if !self.omnibox.focused {
            return NativeAction::None;
        }
        let before = self.omnibox.preedit.clone();
        self.omnibox.set_preedit(text);
        if self.omnibox.preedit != before {
            NativeAction::Redraw
        } else {
            NativeAction::None
        }
    }

    pub fn on_ime_disabled(&mut self) -> NativeAction {
        if self.omnibox.preedit.is_empty() {
            NativeAction::None
        } else {
            self.omnibox.clear_preedit();
            NativeAction::Redraw
        }
    }
}

/// Keys a slice can act on: the editing and navigation keys, then the window shortcuts.
fn slice_press(logical: &Key, physical: PhysicalKey, ctrl: bool, shift: bool, alt: bool) -> Option<KeyPress> {
    let key = match logical {
        Key::Named(NamedKey::Enter) => "Enter",
        Key::Named(NamedKey::Escape) => "Escape",
        Key::Named(NamedKey::Backspace) => "Backspace",
        Key::Named(NamedKey::Delete) => "Delete",
        Key::Named(NamedKey::ArrowUp) => "ArrowUp",
        Key::Named(NamedKey::ArrowDown) => "ArrowDown",
        Key::Named(NamedKey::Home) => "Home",
        Key::Named(NamedKey::End) => "End",
        _ => return winit_to_press(logical, physical, ctrl, shift, alt),
    };
    Some(KeyPress { key, ctrl, shift, alt })
}

const LETTER_CODES: [KeyCode; 26] = [
    KeyCode::KeyA, KeyCode::KeyB, KeyCode::KeyC, KeyCode::KeyD, KeyCode::KeyE, KeyCode::KeyF, KeyCode::KeyG,
    KeyCode::KeyH, KeyCode::KeyI, KeyCode::KeyJ, KeyCode::KeyK, KeyCode::KeyL, KeyCode::KeyM, KeyCode::KeyN,
    KeyCode::KeyO, KeyCode::KeyP, KeyCode::KeyQ, KeyCode::KeyR, KeyCode::KeyS, KeyCode::KeyT, KeyCode::KeyU,
    KeyCode::KeyV, KeyCode::KeyW, KeyCode::KeyX, KeyCode::KeyY, KeyCode::KeyZ,
];
const DIGIT_CODES: [KeyCode; 10] = [
    KeyCode::Digit0, KeyCode::Digit1, KeyCode::Digit2, KeyCode::Digit3, KeyCode::Digit4,
    KeyCode::Digit5, KeyCode::Digit6, KeyCode::Digit7, KeyCode::Digit8, KeyCode::Digit9,
];
const FUNCTION_KEYS: [NamedKey; 12] = [
    NamedKey::F1, NamedKey::F2, NamedKey::F3, NamedKey::F4, NamedKey::F5, NamedKey::F6,
    NamedKey::F7, NamedKey::F8, NamedKey::F9, NamedKey::F10, NamedKey::F11, NamedKey::F12,
];

/// Windows virtual-key code of a physical key, for the keys the shortcut table can name.
fn physical_vk(code: KeyCode) -> Option<u32> {
    if let Some(i) = LETTER_CODES.iter().position(|c| *c == code) {
        return Some(0x41 + i as u32);
    }
    if let Some(i) = DIGIT_CODES.iter().position(|c| *c == code) {
        return Some(0x30 + i as u32);
    }
    Some(match code {
        KeyCode::Equal => 0xBB,
        KeyCode::Comma => 0xBC,
        KeyCode::Minus => 0xBD,
        KeyCode::Period => 0xBE,
        KeyCode::Numpad0 => 0x60,
        KeyCode::NumpadAdd => 0x6B,
        KeyCode::NumpadSubtract => 0x6D,
        _ => return None,
    })
}

/// The zoom the status bar buttons ask for: 10 points a step, from 25% to 500%.
pub(super) fn zoom_step(pct: u32, up: bool) -> NativeAction {
    let next = if up { pct.saturating_add(10).min(500) } else { pct.saturating_sub(10).max(25) };
    NativeAction::Zoom(next as f64 / 100.0)
}

/// Windows virtual-key code of a named key that has no fixed physical code here.
fn named_vk(logical: &Key) -> Option<u32> {
    let Key::Named(named) = logical else { return None };
    if let Some(i) = FUNCTION_KEYS.iter().position(|k| k == named) {
        return Some(0x70 + i as u32);
    }
    Some(match named {
        NamedKey::Tab => 0x09,
        NamedKey::PageUp => 0x21,
        NamedKey::PageDown => 0x22,
        NamedKey::ArrowLeft => 0x25,
        NamedKey::ArrowRight => 0x27,
        _ => return None,
    })
}

/// Turns a winit key into the shortcut table's key. Plain text gives None: `translate` needs a modifier or a function key.
pub(super) fn winit_to_press(logical: &Key, physical: PhysicalKey, ctrl: bool, shift: bool, alt: bool) -> Option<KeyPress> {
    // Ctrl+Alt is AltGr on Windows: it types text (ç, @), so it is never a shortcut.
    if ctrl && alt {
        return None;
    }
    let vk = match physical {
        PhysicalKey::Code(code) => physical_vk(code).or_else(|| named_vk(logical))?,
        PhysicalKey::Unidentified(_) => named_vk(logical)?,
    };
    crate::shortcut_keys::translate(vk, ctrl, shift, alt)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcut_f2_opens_palette() {
        let mut state = ChromeState::default();
        let press = KeyPress { key: "F2", ctrl: false, shift: false, alt: false };
        let _ = state.on_shortcut(&press);
        assert!(state.parts.palette.own.open);
    }

    #[test]
    fn shortcut_ctrl_f_opens_findbar() {
        let mut state = ChromeState::default();
        let press = KeyPress { key: "f", ctrl: true, shift: false, alt: false };
        let _ = state.on_shortcut(&press);
        assert!(state.parts.findbar.own.open);
    }

    #[test]
    fn ctrl_f_from_the_address_bar_moves_the_focus_to_the_find_bar() {
        let mut state = ChromeState::default();
        state.omnibox.focus_with("https://example.com");
        let press = KeyPress { key: "f", ctrl: true, shift: false, alt: false };
        let _ = state.on_shortcut(&press);
        assert!(state.parts.findbar.own.open);
        assert!(!state.omnibox.focused);
        let typed = findbar::on_text(&mut state, "x");
        assert!(typed.is_some());
        assert_eq!(state.parts.findbar.own.query, "x");
    }

    #[test]
    fn ctrl_f_closes_an_open_palette_so_only_one_takes_the_keys() {
        let mut state = ChromeState::default();
        let _ = state.on_shortcut(&KeyPress { key: "F2", ctrl: false, shift: false, alt: false });
        assert!(state.parts.palette.own.open);
        let _ = state.on_shortcut(&KeyPress { key: "f", ctrl: true, shift: false, alt: false });
        assert!(!state.parts.palette.own.open);
        assert!(state.parts.findbar.own.open);
    }

    #[test]
    fn f2_with_the_find_bar_open_closes_the_bar_and_opens_the_palette() {
        let mut state = ChromeState::default();
        let _ = state.on_shortcut(&KeyPress { key: "f", ctrl: true, shift: false, alt: false });
        let act = state.on_shortcut(&KeyPress { key: "F2", ctrl: false, shift: false, alt: false });
        assert_eq!(act, NativeAction::FindEnd);
        assert!(!state.parts.findbar.own.open);
        assert!(state.parts.palette.own.open);
    }
}

#[cfg(test)]
mod walk_tests {
    use super::*;

    fn ch(text: &str) -> Key {
        Key::Character(text.into())
    }

    fn mods(ctrl: bool, shift: bool, alt: bool) -> ModifiersState {
        let mut m = ModifiersState::empty();
        if ctrl {
            m |= ModifiersState::CONTROL;
        }
        if shift {
            m |= ModifiersState::SHIFT;
        }
        if alt {
            m |= ModifiersState::ALT;
        }
        m
    }

    /// Every shortcut the README, the menus and the native handlers announce: (logical, physical, ctrl, shift, alt, table key).
    fn announced() -> Vec<(Key, KeyCode, bool, bool, bool, &'static str)> {
        vec![
            (ch("t"), KeyCode::KeyT, true, false, false, "t"),
            (ch("w"), KeyCode::KeyW, true, false, false, "w"),
            (ch("l"), KeyCode::KeyL, true, false, false, "l"),
            (ch("k"), KeyCode::KeyK, true, false, false, "k"),
            (ch("d"), KeyCode::KeyD, true, false, false, "d"),
            (ch("n"), KeyCode::KeyN, true, true, false, "n"),
            (ch("r"), KeyCode::KeyR, true, false, false, "r"),
            (ch("f"), KeyCode::KeyF, true, false, false, "f"),
            (ch("="), KeyCode::Equal, true, false, false, "="),
            (ch("-"), KeyCode::Minus, true, false, false, "-"),
            (ch("0"), KeyCode::Digit0, true, false, false, "0"),
            (ch("1"), KeyCode::Digit1, true, false, false, "1"),
            (ch("9"), KeyCode::Digit9, true, false, false, "9"),
            (Key::Named(NamedKey::Tab), KeyCode::Tab, true, false, false, "Tab"),
            (Key::Named(NamedKey::Tab), KeyCode::Tab, true, true, false, "Tab"),
            (Key::Named(NamedKey::PageDown), KeyCode::PageDown, true, false, false, "PageDown"),
            (Key::Named(NamedKey::PageUp), KeyCode::PageUp, true, false, false, "PageUp"),
            (Key::Named(NamedKey::ArrowLeft), KeyCode::ArrowLeft, false, false, true, "ArrowLeft"),
            (Key::Named(NamedKey::ArrowRight), KeyCode::ArrowRight, false, false, true, "ArrowRight"),
            (Key::Named(NamedKey::F2), KeyCode::F2, false, false, false, "F2"),
            (Key::Named(NamedKey::F4), KeyCode::F4, false, false, false, "F4"),
            (Key::Named(NamedKey::F5), KeyCode::F5, false, false, false, "F5"),
            (Key::Named(NamedKey::F6), KeyCode::F6, false, false, false, "F6"),
        ]
    }

    #[test]
    fn every_announced_shortcut_arrives_and_acts_like_the_direct_path() {
        for (logical, code, ctrl, shift, alt, key) in announced() {
            let physical = PhysicalKey::Code(code);
            let got = winit_to_press(&logical, physical, ctrl, shift, alt).map(|p| (p.key, p.ctrl, p.shift, p.alt));
            assert_eq!(got, Some((key, ctrl, shift, alt)), "{key} does not arrive from {code:?}");
            let direct = acting_state().on_shortcut(&KeyPress { key, ctrl, shift, alt });
            assert_ne!(direct, NativeAction::None, "{key} is announced but the interface does nothing");
            let routed = acting_state().on_winit_key(&logical, physical, None, mods(ctrl, shift, alt));
            assert_eq!(routed, direct, "{key} acts differently from the interface");
        }
    }

    /// A state with a tab open, so the shortcuts that need one can act.
    fn acting_state() -> ChromeState {
        let mut state = ChromeState::default();
        state.snap.active_id = Some(1);
        state
    }

    #[test]
    fn native_keeps_only_the_keys_it_acts_on() {
        for press in [
            KeyPress { key: "F2", ctrl: false, shift: false, alt: false },
            KeyPress { key: "F4", ctrl: false, shift: false, alt: false },
            KeyPress { key: "F5", ctrl: false, shift: false, alt: false },
            KeyPress { key: "F6", ctrl: false, shift: false, alt: false },
            KeyPress { key: "F9", ctrl: false, shift: false, alt: false },
            KeyPress { key: "Enter", ctrl: false, shift: false, alt: true },
            KeyPress { key: "p", ctrl: true, shift: false, alt: false },
            KeyPress { key: "b", ctrl: true, shift: false, alt: false },
            KeyPress { key: "h", ctrl: true, shift: false, alt: false },
            KeyPress { key: "j", ctrl: true, shift: false, alt: false },
            KeyPress { key: ",", ctrl: true, shift: false, alt: false },
            KeyPress { key: "s", ctrl: true, shift: true, alt: false },
            KeyPress { key: "a", ctrl: true, shift: true, alt: false },
            KeyPress { key: "f", ctrl: true, shift: false, alt: false },
            KeyPress { key: "t", ctrl: true, shift: false, alt: false },
        ] {
            let acts = acting_state().on_shortcut(&press) != NativeAction::None;
            let kept = crate::shortcut_keys::native_acts_on(&press);
            assert_eq!(kept, acts, "{} kept={kept} acts={acts}", press.key);
        }
    }

    #[test]
    fn plain_text_and_altgr_never_become_shortcuts() {
        let typed = [
            (ch("a"), KeyCode::KeyA, false, false, false),
            (ch("T"), KeyCode::KeyT, false, true, false),
            (ch("1"), KeyCode::Digit1, false, false, false),
            (ch("="), KeyCode::Equal, false, false, false),
            (ch("ç"), KeyCode::Semicolon, false, false, false),
            (ch("ç"), KeyCode::KeyC, true, false, true),
            (ch("@"), KeyCode::Digit2, true, false, true),
            (ch("k"), KeyCode::KeyK, true, false, true),
        ];
        for (logical, code, ctrl, shift, alt) in typed {
            let physical = PhysicalKey::Code(code);
            assert!(winit_to_press(&logical, physical, ctrl, shift, alt).is_none(), "{logical:?} became a shortcut");
            let mut state = ChromeState::default();
            let act = state.on_winit_key(&logical, physical, None, mods(ctrl, shift, alt));
            assert_eq!(act, NativeAction::None, "{logical:?} acted as a shortcut");
            assert!(!state.parts.palette.own.open && !state.parts.findbar.own.open);
        }
    }
}

#[cfg(test)]
mod route_tests {
    use super::*;
    use crate::shortcut_keys;

    fn ch(text: &str) -> Key {
        Key::Character(text.into())
    }

    fn ctrl() -> ModifiersState {
        ModifiersState::CONTROL
    }

    fn altgr() -> ModifiersState {
        ModifiersState::CONTROL | ModifiersState::ALT
    }

    fn press(key: &'static str, ctrl: bool, shift: bool, alt: bool) -> KeyPress {
        KeyPress { key, ctrl, shift, alt }
    }

    #[test]
    fn altgr_types_into_the_address_bar() {
        let mut state = ChromeState::default();
        let _ = state.on_shortcut(&press("l", true, false, false));
        let _ = state.on_winit_key(&ch("@"), PhysicalKey::Code(KeyCode::Digit2), Some("@"), altgr());
        assert!(state.omnibox.text.ends_with('@'), "text was {:?}", state.omnibox.text);
    }

    #[test]
    fn altgr_types_into_the_find_bar() {
        let mut state = ChromeState::default();
        let _ = state.on_winit_key(&ch("f"), PhysicalKey::Code(KeyCode::KeyF), Some("f"), ctrl());
        let _ = state.on_winit_key(&ch("/"), PhysicalKey::Code(KeyCode::Digit7), Some("/"), altgr());
        assert!(state.parts.findbar.own.query.ends_with('/'), "query was {:?}", state.parts.findbar.own.query);
    }

    #[test]
    fn ctrl_a_then_typing_replaces_the_address() {
        let mut state = ChromeState::default();
        state.snap.zoom_pct = 100;
        let _ = state.on_shortcut(&press("l", true, false, false));
        state.omnibox.set_text("https://old.example/");
        let act = state.on_winit_key(&ch("a"), PhysicalKey::Code(KeyCode::KeyA), Some("\u{1}"), ctrl());
        assert_eq!(act, NativeAction::Redraw);
        assert_eq!(state.omnibox.selected_text(), "https://old.example/");
        let _ = state.on_winit_key(&ch("x"), PhysicalKey::Code(KeyCode::KeyX), Some("x"), ModifiersState::empty());
        assert_eq!(state.omnibox.text, "x");
    }

    #[test]
    fn ctrl_a_then_ime_text_replaces_the_address() {
        let mut state = ChromeState::default();
        let _ = state.on_shortcut(&press("l", true, false, false));
        state.omnibox.set_text("https://old.example/");
        let _ = state.on_winit_key(&ch("a"), PhysicalKey::Code(KeyCode::KeyA), Some("\u{1}"), ctrl());
        let _ = state.on_ime_commit("x");
        assert_eq!(state.omnibox.text, "x");
    }

    #[test]
    fn ctrl_a_in_the_find_bar_selects_the_query_for_typing() {
        let mut state = ChromeState::default();
        let _ = state.on_winit_key(&ch("f"), PhysicalKey::Code(KeyCode::KeyF), Some("f"), ctrl());
        let _ = state.on_winit_key(&ch("a"), PhysicalKey::Code(KeyCode::KeyA), Some("a"), ModifiersState::empty());
        let _ = state.on_winit_key(&ch("b"), PhysicalKey::Code(KeyCode::KeyB), Some("b"), ModifiersState::empty());
        let _ = state.on_winit_key(&ch("a"), PhysicalKey::Code(KeyCode::KeyA), Some("\u{1}"), ctrl());
        assert!(state.parts.findbar.own.all);
        let _ = state.on_winit_key(&ch("x"), PhysicalKey::Code(KeyCode::KeyX), Some("x"), ModifiersState::empty());
        assert_eq!(state.parts.findbar.own.query, "x");
    }

    #[test]
    fn ctrl_l_with_a_draft_selects_it_so_typing_replaces_it() {
        let mut state = ChromeState::default();
        state.snap.active_id = Some(1);
        state.omnibox.focus_with("draft text");
        state.omnibox.anchor = state.omnibox.cursor;
        state.stash_draft();
        let _ = state.on_shortcut(&press("l", true, false, false));
        assert!(state.omnibox.has_selection());
        let _ = state.on_winit_key(&ch("x"), PhysicalKey::Code(KeyCode::KeyX), Some("x"), ModifiersState::empty());
        assert_eq!(state.omnibox.text, "x");
    }

    #[test]
    fn alt_alone_types_nothing() {
        let mut state = ChromeState::default();
        let _ = state.on_shortcut(&press("l", true, false, false));
        let before = state.omnibox.text.clone();
        let _ = state.on_winit_key(&ch("a"), PhysicalKey::Code(KeyCode::KeyA), Some("a"), ModifiersState::ALT);
        assert_eq!(state.omnibox.text, before);
    }

    #[test]
    fn zoom_keys_use_the_button_steps() {
        let mut state = ChromeState::default();
        state.snap.zoom_pct = 100;
        let zoom = |s: &mut ChromeState, key: Key, code: KeyCode, m: ModifiersState| s.on_winit_key(&key, PhysicalKey::Code(code), None, m);
        assert_eq!(zoom(&mut state, ch("="), KeyCode::Equal, ctrl()), NativeAction::Zoom(1.1));
        assert_eq!(zoom(&mut state, ch("-"), KeyCode::Minus, ctrl()), NativeAction::Zoom(0.9));
        assert_eq!(zoom(&mut state, ch("0"), KeyCode::Digit0, ctrl()), NativeAction::ZoomReset);
        assert_eq!(zoom(&mut state, ch("+"), KeyCode::NumpadAdd, ctrl()), NativeAction::Zoom(1.1));
        assert_eq!(zoom(&mut state, ch("-"), KeyCode::NumpadSubtract, ctrl()), NativeAction::Zoom(0.9));
        assert_eq!(zoom(&mut state, ch("0"), KeyCode::Numpad0, ctrl()), NativeAction::ZoomReset);
        state.snap.zoom_pct = 500;
        assert_eq!(zoom(&mut state, ch("="), KeyCode::Equal, ctrl()), NativeAction::Zoom(5.0));
        state.snap.zoom_pct = 25;
        assert_eq!(zoom(&mut state, ch("-"), KeyCode::Minus, ctrl()), NativeAction::Zoom(0.25));
    }

    #[test]
    fn page_route_zooms_the_same_way() {
        let mut state = ChromeState::default();
        state.snap.zoom_pct = 100;
        let k = shortcut_keys::translate(0xBB, true, false, false).expect("Ctrl+= is announced");
        assert_eq!(state.on_shortcut(&k), NativeAction::Zoom(1.1));
        let k = shortcut_keys::translate(0x6D, true, false, false).expect("Ctrl+Numpad- is announced");
        assert_eq!(state.on_shortcut(&k), NativeAction::Zoom(0.9));
    }

    #[test]
    fn a_click_in_the_page_hands_the_owner_back_so_ctrl_f_takes_the_keyboard() {
        let mut state = ChromeState::default();
        let _ = state.on_winit_key(&ch("f"), PhysicalKey::Code(KeyCode::KeyF), Some("f"), ctrl());
        assert_eq!(state.keyboard_move(), Some(KeyboardHome::Ui));
        state.page_has_keyboard();
        let _ = state.on_winit_key(&ch("f"), PhysicalKey::Code(KeyCode::KeyF), Some("f"), ctrl());
        assert_eq!(state.keyboard_move(), Some(KeyboardHome::Ui));
    }

    #[test]
    fn a_click_in_the_page_hands_the_owner_back_so_ctrl_l_takes_the_keyboard() {
        let mut state = ChromeState::default();
        let _ = state.on_winit_key(&ch("l"), PhysicalKey::Code(KeyCode::KeyL), Some("l"), ctrl());
        assert_eq!(state.keyboard_move(), Some(KeyboardHome::Ui));
        state.page_has_keyboard();
        let _ = state.on_winit_key(&ch("l"), PhysicalKey::Code(KeyCode::KeyL), Some("l"), ctrl());
        assert_eq!(state.keyboard_move(), Some(KeyboardHome::Ui));
    }

    #[test]
    fn escape_hands_the_keyboard_back_to_the_page_from_the_palette_and_the_find_bar() {
        let esc = KeyPress { key: "Escape", ctrl: false, shift: false, alt: false };
        let mut state = ChromeState::default();
        state.parts.palette.own.open = true;
        let _ = state.keyboard_move();
        assert_eq!(state.on_shortcut(&esc), NativeAction::Redraw);
        assert_eq!(state.keyboard_move(), Some(KeyboardHome::Page), "Esc closes the palette and the page types");

        let mut state = ChromeState::default();
        let _ = state.on_winit_key(&ch("f"), PhysicalKey::Code(KeyCode::KeyF), Some("f"), ctrl());
        let _ = state.keyboard_move();
        state.parts.findbar.own.query = "acao".to_owned();
        assert_eq!(state.on_shortcut(&esc), NativeAction::FindEnd);
        assert_eq!(state.keyboard_move(), Some(KeyboardHome::Page), "Esc closes the find bar and the page takes the keys");
        assert_eq!(state.parts.findbar.own.query, "acao", "a closed bar keeps the query for the next Ctrl+F");
        let _ = state.on_winit_key(&ch("f"), PhysicalKey::Code(KeyCode::KeyF), Some("f"), ctrl());
        assert!(state.parts.findbar.own.all, "Ctrl+F selects the kept query so typing replaces it");
    }

    /// A bar that is open or closed, with the keyboard on the page or on the interface.
    fn find_state(open: bool, home: KeyboardHome) -> ChromeState {
        let mut state = ChromeState::default();
        state.snap.active_id = Some(1);
        state.parts.findbar.own.open = open;
        state.keyboard = home;
        state
    }

    #[test]
    fn native_acts_on_matches_on_shortcut_in_every_find_and_focus_state() {
        let letters_digits = "abcdefghijklmnopqrstuvwxyz0123456789";
        let mut keys: Vec<&'static str> = (0..letters_digits.len()).map(|i| &letters_digits[i..i + 1]).collect();
        keys.extend([
            "=", "+", "-", ",", ".", "Tab", "PageUp", "PageDown", "ArrowLeft", "ArrowRight", "Enter", "Escape", "Backspace", "F2", "F3",
            "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12",
        ]);
        for open in [false, true] {
            for home in [KeyboardHome::Page, KeyboardHome::Ui] {
                for key in keys.iter().copied() {
                    for bits in 0..8u8 {
                        let press = KeyPress { key, ctrl: bits & 1 != 0, shift: bits & 2 != 0, alt: bits & 4 != 0 };
                        let acts = find_state(open, home).on_shortcut(&press) != NativeAction::None;
                        let kept = crate::shortcut_keys::native_acts_on(&press);
                        let plain = !press.ctrl && !press.alt;
                        let at = format!("{key} open={open} home={home:?} ctrl={} shift={} alt={}", press.ctrl, press.shift, press.alt);
                        if key == "F3" && plain {
                            // Closed, it opens the bar with the last query selected. Open, it steps the matches.
                            assert!(kept && acts, "{at}: F3 is kept and acts");
                        } else if open && plain && matches!(key, "Enter" | "Escape") {
                            // Enter and Esc stay with the page: the bar takes them on the winit path, not from the page.
                            assert!(!kept && acts, "{at}: left to the page");
                        } else if open && (key == "Backspace" || (key == "a" && press.ctrl && !press.alt && !press.shift)) {
                            // Typed in the bar through the winit path, never from the page. Ctrl+Backspace is not a bar action, so only `kept` is fixed.
                            assert!(!kept, "{at}: typed in the bar");
                        } else {
                            assert_eq!(kept, acts, "{at}: native keeps={kept}, interface acts={acts}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn f3_steps_the_bar_even_while_the_address_bar_has_the_focus_but_enter_does_not() {
        let mut state = find_state(true, KeyboardHome::Ui);
        state.omnibox.focused = true;
        let f3 = KeyPress { key: "F3", ctrl: false, shift: false, alt: false };
        assert!(matches!(state.on_shortcut(&f3), NativeAction::Find { backwards: false, .. }), "F3 steps forward");
        let shift_f3 = KeyPress { key: "F3", ctrl: false, shift: true, alt: false };
        assert!(matches!(state.on_shortcut(&shift_f3), NativeAction::Find { backwards: true, .. }), "Shift+F3 steps back");
        let enter = KeyPress { key: "Enter", ctrl: false, shift: false, alt: false };
        assert_eq!(state.on_shortcut(&enter), NativeAction::None, "Enter goes to the address bar");
    }

    #[test]
    fn f3_with_the_bar_closed_opens_it_with_the_kept_query_selected() {
        let mut state = find_state(false, KeyboardHome::Page);
        state.parts.findbar.own.query = "abc".into();
        let f3 = KeyPress { key: "F3", ctrl: false, shift: false, alt: false };
        assert_eq!(state.on_shortcut(&f3), NativeAction::LayoutChanged, "F3 opens the bar");
        assert!(state.parts.findbar.own.open, "the bar is open");
        assert!(state.parts.findbar.own.all, "the kept query is selected");
        assert_eq!(state.parts.findbar.own.query, "abc", "the query survives");
    }
}
