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
        if let Some(t) = text.filter(|t| !ctrl && !alt && !t.chars().any(char::is_control)) {
            if let Some(act) = slices::on_text(self, t) {
                return act;
            }
        }
        if let Some(act) = profiles::on_key(self, logical, text, shift) {
            return act;
        }
        if ctrl || alt || matches!(logical, Key::Named(NamedKey::F4 | NamedKey::F5 | NamedKey::F6)) {
            if self.omnibox.focused && ctrl {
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
                if let Some(t) = text.filter(|t| !ctrl && !alt && t.chars().any(|c| !c.is_control())) {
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

pub(super) fn winit_to_press(logical: &Key, physical: PhysicalKey, ctrl: bool, shift: bool, alt: bool) -> Option<KeyPress> {
    let vk = match physical {
        PhysicalKey::Code(KeyCode::KeyT) => 0x54,
        PhysicalKey::Code(KeyCode::KeyW) => 0x57,
        PhysicalKey::Code(KeyCode::KeyL) => 0x4C,
        PhysicalKey::Code(KeyCode::KeyF) => 0x46,
        PhysicalKey::Code(KeyCode::KeyR) => 0x52,
        PhysicalKey::Code(KeyCode::Digit1) => 0x31,
        PhysicalKey::Code(KeyCode::Digit2) => 0x32,
        PhysicalKey::Code(KeyCode::Digit3) => 0x33,
        PhysicalKey::Code(KeyCode::Digit4) => 0x34,
        PhysicalKey::Code(KeyCode::Digit5) => 0x35,
        PhysicalKey::Code(KeyCode::Digit6) => 0x36,
        PhysicalKey::Code(KeyCode::Digit7) => 0x37,
        PhysicalKey::Code(KeyCode::Digit8) => 0x38,
        PhysicalKey::Code(KeyCode::Digit9) => 0x39,
        _ => match logical {
            Key::Named(NamedKey::Tab) => 0x09,
            Key::Named(NamedKey::PageUp) => 0x21,
            Key::Named(NamedKey::PageDown) => 0x22,
            Key::Named(NamedKey::ArrowLeft) => 0x25,
            Key::Named(NamedKey::ArrowRight) => 0x27,
            Key::Named(NamedKey::F2) => 0x71,
            Key::Named(NamedKey::F4) => 0x73,
            Key::Named(NamedKey::F5) => 0x74,
            Key::Named(NamedKey::F6) => 0x75,
            _ => return None,
        },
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
