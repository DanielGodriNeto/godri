//! Mouse handling of the chrome state.

use super::*;

impl ChromeState {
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
            HitTarget::ZoomMinus => NativeAction::Zoom((self.snap.zoom_pct.saturating_sub(10).max(25)) as f64 / 100.0),
            HitTarget::ZoomPlus => NativeAction::Zoom((self.snap.zoom_pct.saturating_add(10).min(500)) as f64 / 100.0),
            HitTarget::ZoomReset => NativeAction::Zoom(1.0),
            HitTarget::Omnibox => {
                let now = std::time::Instant::now();
                let dbl = matches!(
                    &self.last_click,
                    Some((prev, HitTarget::Omnibox)) if now.duration_since(*prev).as_millis() < 400
                );
                if self.omnibox.focused {
                    self.last_click = if dbl { None } else { Some((now, HitTarget::Omnibox)) };
                    let nav_r = Rect::new(0.0, theme.tabbar_h(), w, theme.toolbar_h());
                    let tr = toolbar::omnibox_text_rect(nav_r, self, theme);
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
                let url = Self::display_url(&self.snap.active_url).to_owned();
                self.omnibox.focus_with(&url);
                NativeAction::FocusOmnibox
            }
            HitTarget::StartSearch => {
                let url = Self::display_url(&self.snap.active_url).to_owned();
                self.omnibox.focus_with(&url);
                NativeAction::FocusOmnibox
            }
            HitTarget::SuggestItem(i) => {
                if let Some(text) = self.suggestions.get(i).cloned() {
                    self.omnibox.blur_with(&text);
                    self.suggestions.clear();
                    NativeAction::Navigate(text)
                } else {
                    NativeAction::Redraw
                }
            }
            HitTarget::BlockerShield => NativeAction::CycleBlocker,
            HitTarget::SiteActions => {
                self.active_panel = Some(PanelKind::Settings);
                NativeAction::LayoutChanged
            }
            HitTarget::SpeedDial(url) => NativeAction::Navigate(url),
            HitTarget::RailToggle(kind) => {
                self.active_panel = if self.active_panel == Some(kind) { None } else { Some(kind) };
                self.panel_scroll = ScrollState::default();
                self.open_menu = None;
                NativeAction::LayoutChanged
            }
            HitTarget::PanelClose => {
                self.active_panel = None;
                self.panel_scroll = ScrollState::default();
                NativeAction::LayoutChanged
            }
            HitTarget::PanelItem(idx) => {
                if self.active_panel == Some(PanelKind::Settings) {
                    if let Some(row) = settings::profile_action_at(self, idx) {
                        let is_remove = matches!(&row, settings::ProfileRow::Remove(_));
                        if !is_remove {
                            self.profile_remove = None;
                        }
                        return match row {
                            settings::ProfileRow::Open(slug) => NativeAction::OpenProfile(slug),
                            settings::ProfileRow::Rename(slug) => {
                                if let Some(view) = self.profiles.iter().find(|p| p.slug == slug).cloned() {
                                    self.profile_editing = Some(slug);
                                    self.profile_remove = None;
                                    self.profile_name.focus_with(&view.name);
                                }
                                NativeAction::Redraw
                            }
                            settings::ProfileRow::Remove(slug) => {
                                if self.profile_remove.as_deref() == Some(slug.as_str()) {
                                    self.profile_remove = None;
                                    NativeAction::RemoveProfile(slug)
                                } else {
                                    self.profile_remove = Some(slug);
                                    NativeAction::Redraw
                                }
                            }
                            settings::ProfileRow::CycleColor => NativeAction::CycleProfileColor,
                            settings::ProfileRow::CopyDefault => {
                                self.profile_copy = !self.profile_copy;
                                NativeAction::Redraw
                            }
                            settings::ProfileRow::Create => {
                                let switching = self.profile_editing.is_some();
                                self.profile_editing = None;
                                if switching || !self.profile_name.focused {
                                    self.profile_name.focus_with("");
                                }
                                NativeAction::Redraw
                            }
                        };
                    }
                    NativeAction::ToggleSetting(idx)
                } else if let Some(url) = sidebar::panel_item_url(self, idx) {
                    NativeAction::OpenPanelUrl(url)
                } else {
                    NativeAction::Redraw
                }
            }
            HitTarget::WorkspaceBtn => {
                let menu = menus::workspace_menu_at(&self.snap.workspaces, &self.snap.workspace, x, y + 6.0);
                self.menu_selected = menus::first_selectable(&menu);
                self.open_menu = Some(menu);
                NativeAction::Redraw
            }
            HitTarget::TabListBtn => {
                let x = (w - 250.0).max(8.0);
                if self.open_menu.is_some() {
                    self.open_menu = None;
                    self.menu_selected = None;
                } else {
                    let menu = menus::tabs_menu(&self.snap.tabs, x);
                    self.menu_selected = menus::first_selectable(&menu);
                    self.open_menu = Some(menu);
                }
                NativeAction::Redraw
            }
            HitTarget::LogoMenu => {
                if self.open_menu.is_some() {
                    self.open_menu = None;
                    self.menu_selected = None;
                } else {
                    let menu = menus::main_menu();
                    self.menu_selected = menus::first_selectable(&menu);
                    self.open_menu = Some(menu);
                }
                NativeAction::Redraw
            }
            HitTarget::MenuItem(idx) => {
                let act = self.open_menu.as_ref().map(|m| menus::activate(m, idx)).unwrap_or(NativeAction::Redraw);
                self.open_menu = None;
                self.menu_selected = None;
                act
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
            _ => {
                self.open_menu = None;
                self.menu_selected = None;
                NativeAction::Redraw
            }
        }
    }
}
