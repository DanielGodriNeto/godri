//! Shortcuts, keyboard and IME handling of the chrome state.

use super::*;

impl ChromeState {
    pub fn on_shortcut(&mut self, press: &KeyPress) -> NativeAction {
        if let Some(d) = press.key.chars().next().filter(|_| press.ctrl && press.key.len() == 1) {
            if let Some(num) = d.to_digit(10) {
                if num >= 1 {
                    return NativeAction::SelectIndex((num - 1) as usize);
                }
            }
        }
        match (press.ctrl, press.alt, press.shift, press.key) {
            (true, false, false, "t") => {
                self.stash_draft();
                self.omnibox.focus_with("");
                self.suggestions.clear();
                NativeAction::NewTab(None)
            }
            (true, false, false, "w") => self.snap.active_id.map_or(NativeAction::None, NativeAction::CloseTab),
            (true, false, false, "l") | (false, false, false, "F6") => {
                let url = Self::display_url(&self.snap.active_url).to_owned();
                self.omnibox.focus_with(&url);
                NativeAction::FocusOmnibox
            }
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
        if self.open_menu.is_some() {
            match logical {
                Key::Named(NamedKey::Escape) => {
                    self.open_menu = None;
                    self.menu_selected = None;
                    return NativeAction::Redraw;
                }
                Key::Named(NamedKey::ArrowDown) => {
                    self.menu_selected = self
                        .open_menu
                        .as_ref()
                        .and_then(|m| menus::step_selection(m, self.menu_selected, 1));
                    return NativeAction::Redraw;
                }
                Key::Named(NamedKey::ArrowUp) => {
                    self.menu_selected = self
                        .open_menu
                        .as_ref()
                        .and_then(|m| menus::step_selection(m, self.menu_selected, -1));
                    return NativeAction::Redraw;
                }
                Key::Named(NamedKey::Enter) => {
                    let act = self
                        .open_menu
                        .as_ref()
                        .zip(self.menu_selected)
                        .map(|(m, idx)| menus::activate(m, idx))
                        .unwrap_or(NativeAction::Redraw);
                    self.open_menu = None;
                    self.menu_selected = None;
                    return act;
                }
                _ => {}
            }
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
        if self.profile_remove.is_some() && matches!(logical, Key::Named(NamedKey::Escape)) {
            self.profile_remove = None;
            return NativeAction::Redraw;
        }
        if self.profile_name.focused {
            match logical {
                Key::Named(NamedKey::Enter) => {
                    let name = self.profile_name.text.trim().to_string();
                    self.profile_name.blur_with("");
                    if let Some(slug) = self.profile_editing.take() {
                        return NativeAction::RenameProfile(slug, name);
                    }
                    return NativeAction::CreateProfile(name);
                }
                Key::Named(NamedKey::Escape) => {
                    self.profile_name.blur_with("");
                    self.profile_editing = None;
                    self.profile_remove = None;
                    return NativeAction::Redraw;
                }
                Key::Named(NamedKey::Backspace) => {
                    self.profile_name.backspace();
                    return NativeAction::Redraw;
                }
                Key::Named(key @ (NamedKey::ArrowLeft | NamedKey::ArrowRight | NamedKey::Home | NamedKey::End)) => {
                    let shift = mods.shift_key();
                    match key {
                        NamedKey::ArrowLeft => self.profile_name.move_left(shift),
                        NamedKey::ArrowRight => self.profile_name.move_right(shift),
                        NamedKey::Home => self.profile_name.home(shift),
                        _ => self.profile_name.end(shift),
                    }
                    return NativeAction::Redraw;
                }
                Key::Named(NamedKey::Space) => {
                    self.profile_name.push_str(" ");
                    return NativeAction::Redraw;
                }
                _ => {
                    if let Some(t) = text.filter(|t| !t.chars().any(|c| c.is_control())) {
                        self.profile_name.push_str(t);
                        return NativeAction::Redraw;
                    }
                    return NativeAction::None;
                }
            }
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
            if self.active_panel.is_some() && !ctrl && !alt {
                let step = match logical {
                    Key::Named(NamedKey::ArrowUp) => Some(-sidebar::ROW_H),
                    Key::Named(NamedKey::ArrowDown) => Some(sidebar::ROW_H),
                    Key::Named(NamedKey::PageUp) => Some(-sidebar::ROW_H * 6.0),
                    Key::Named(NamedKey::PageDown) => Some(sidebar::ROW_H * 6.0),
                    _ => None,
                };
                let before = self.panel_scroll.offset;
                match logical {
                    Key::Named(NamedKey::Home) => {
                        self.panel_scroll.scroll_by(-self.panel_scroll.offset);
                    }
                    Key::Named(NamedKey::End) => {
                        self.panel_scroll.scroll_by(self.panel_scroll.max_scroll);
                    }
                    _ => {
                        if let Some(delta) = step {
                            self.panel_scroll.scroll_by(delta);
                        }
                    }
                }
                if (self.panel_scroll.offset - before).abs() > 0.001 {
                    return NativeAction::Redraw;
                }
            }
            return NativeAction::None;
        }
        match logical {
            Key::Named(NamedKey::Enter) => {
                let q = self.omnibox.text.trim().to_string();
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
        if self.profile_name.focused && !text.is_empty() {
            self.profile_name.push_str(text);
            return NativeAction::Redraw;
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
            Key::Named(NamedKey::F4) => 0x73,
            Key::Named(NamedKey::F5) => 0x74,
            Key::Named(NamedKey::F6) => 0x75,
            _ => return None,
        },
    };
    crate::shortcut_keys::translate(vk, ctrl, shift, alt)
}
