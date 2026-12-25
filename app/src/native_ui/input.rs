//! Mouse handling of the chrome state.

use super::*;
use godri_chrome::state::Slot;

impl ChromeState {
    /// A pick from the address suggestions: the text goes to the page. Shared by the bar and its layer.
    /// A new list replaces the old one; the highlight of the old list goes with it.
    pub fn set_suggestions(&mut self, list: &[String]) {
        self.suggestions = list.to_vec();
        if matches!(self.hovered, HitTarget::SuggestItem(_)) {
            self.hovered = HitTarget::None;
        }
    }

    pub fn pick_suggestion(&mut self, i: usize) -> NativeAction {
        let Some(text) = self.suggestions.get(i).cloned() else { return NativeAction::Redraw };
        self.omnibox.blur_with(&text);
        self.suggestions.clear();
        self.hovered = HitTarget::None;
        NativeAction::Navigate(text)
    }

    pub fn on_cursor_move(&mut self, w: f64, h: f64, theme: &Theme, x: f64, y: f64) -> bool {
        let next = self.hit_test(w, h, theme, x, y);
        if next != self.hovered {
            self.hovered = next;
            return true;
        }
        false
    }

    pub fn on_mouse_button(
        &mut self,
        w: f64,
        h: f64,
        theme: &Theme,
        x: f64,
        y: f64,
        button: MouseButton,
        state: ElementState,
    ) -> NativeAction {
        self.on_mouse_button_with(w, h, theme, x, y, button, state, &|s| s.chars().count() as f64 * 7.4)
    }

    pub fn on_mouse_button_with(
        &mut self,
        w: f64,
        h: f64,
        theme: &Theme,
        x: f64,
        y: f64,
        button: MouseButton,
        state: ElementState,
        measure: &dyn Fn(&str) -> f64,
    ) -> NativeAction {
        if state != ElementState::Pressed {
            return NativeAction::None;
        }
        let target = self.hit_test(w, h, theme, x, y);
        self.parts.mark_stale();
        if button == MouseButton::Middle {
            return match target {
                HitTarget::Tab(id) => NativeAction::CloseTab(id),
                _ => NativeAction::None,
            };
        }
        if button == MouseButton::Right {
            if let HitTarget::Tab(id) = target {
                if let Some(tab) = self.snap.tabs.iter().find(|t| t.id == id) {
                    let menu = menus::tab_context_menu_at(tab, x, y);
                    self.menu_selected = menus::first_selectable(&menu);
                    self.open_menu = Some(menu);
                    return NativeAction::Redraw;
                }
            }
            return NativeAction::None;
        }
        if button != MouseButton::Left {
            return NativeAction::None;
        }
        if self.profile_name.focused && !settings::is_profile_input_row(self, &target) {
            let name = self.profile_name.text.clone();
            self.profile_name.blur_with(&name);
            self.profile_editing = None;
        }
        if self.open_menu.is_some()
            && !matches!(
                target,
                HitTarget::MenuItem(_) | HitTarget::LogoMenu | HitTarget::WorkspaceBtn | HitTarget::TabListBtn
            )
        {
            self.open_menu = None;
            self.menu_selected = None;
            return NativeAction::Redraw;
        }

        if target != HitTarget::Omnibox
            && !matches!(target, HitTarget::SuggestItem(_))
            && self.omnibox.focused
            // Another tab: the snapshot swaps the text and keeps it as this tab's draft.
            && !matches!(target, HitTarget::Tab(id) if Some(id) != self.snap.active_id)
        {
            let active = Self::display_url(&self.snap.active_url).to_string();
            self.omnibox.blur_with(&active);
            self.suggestions.clear();
        }

        if let Some(act) = slices::on_click(self, &target) {
            return act;
        }
        if let Some(act) = slices::on_classic_click(self, &target, x, y, w) {
            return act;
        }

        match target {
            HitTarget::Tab(id) => NativeAction::SelectTab(id),
            HitTarget::TabClose(id) => NativeAction::CloseTab(id),
            HitTarget::NewTab => NativeAction::NewTab(None),
            HitTarget::WinMin => NativeAction::WinMin,
            HitTarget::WinMax => NativeAction::WinMax,
            HitTarget::WinClose => NativeAction::WinClose,
            HitTarget::Back => NativeAction::Back,
            HitTarget::Forward => NativeAction::Forward,
            HitTarget::Reload => NativeAction::Reload,
            HitTarget::SwapEngine => NativeAction::SwapEngine,
            HitTarget::Omnibox => {
                let now = std::time::Instant::now();
                let dbl = matches!(
                    &self.last_click,
                    Some((prev, HitTarget::Omnibox)) if now.duration_since(*prev).as_millis() < 400
                );
                if self.omnibox.focused {
                    self.last_click = if dbl { None } else { Some((now, HitTarget::Omnibox)) };
                    let tr = self.omnibox_text_rect(w, h, theme);
                    let idx = self.omnibox.index_at_x(measure, x - tr.x, tr.w);
                    if dbl {
                        self.omnibox.select_word_at(idx);
                    } else {
                        self.omnibox.cursor = idx;
                        self.omnibox.anchor = idx;
                        self.omnibox.clear_preedit();
                    }
                    return NativeAction::Redraw;
                }
                self.last_click = Some((now, HitTarget::Omnibox));
                self.focus_address();
                NativeAction::FocusOmnibox
            }
            HitTarget::SuggestItem(i) => self.pick_suggestion(i),
            HitTarget::BlockerShield => NativeAction::CycleBlocker,
            HitTarget::SiteActions => {
                self.active_panel = Some(PanelKind::Settings);
                NativeAction::LayoutChanged
            }
            HitTarget::DragStrip => {
                let now = std::time::Instant::now();
                let dbl = matches!(
                    &self.last_click,
                    Some((prev, HitTarget::DragStrip)) if now.duration_since(*prev).as_millis() < 400
                );
                self.last_click = if dbl { None } else { Some((now, HitTarget::DragStrip)) };
                if dbl { NativeAction::ToggleMaximize } else { NativeAction::DragWindow }
            }
            HitTarget::Part(Slot::Tabs, n) => shell_v4::workspace_at(self, n),
            _ => {
                self.open_menu = None;
                self.menu_selected = None;
                NativeAction::Redraw
            }
        }
    }
}
