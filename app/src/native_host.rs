//! Native-UI host: dispatch of NativeAction and native chrome sync, moved out of main.rs.

use super::*;

/// Ctrl+D favorites the active page, except an internal page (`godri://`, start page).
fn favorite_command(url: &str, title: &str) -> Option<UiCommand> {
    (!crate::tab_meta::is_internal(url)).then(|| UiCommand::BookmarkAdd { url: url.to_owned(), title: title.to_owned(), folder: None })
}

impl Browser {
    /// Single point where a tab change reaches the find bar: closes it, clears the old
    /// tab's highlight and gives the page its area back. Runs on every sync and redraw.
    pub(crate) fn sync_find_bar_scope(&mut self) {
        let Some(native) = &mut self.native else { return };
        let left = native.sync_find_scope(self.model.tabs.active_id(), self.model.tabs.active_url().unwrap_or(""));
        if let Some(id) = left {
            self.model.tabs.clear_find_on(id);
            self.model.tabs.set_layout(native.content_bounds());
        }
    }

    pub(crate) fn sync_native(&mut self) {
        self.ensure_feeds_loaded();
        self.sync_find_bar_scope();
        if let Some(native) = &mut self.native {
            let views = self.model.tabs.view();
            let mut snap = native_ui::snapshot_from_tabs(
                &views,
                self.window.is_maximized(),
                self.native_toast.clone(),
            );
            snap.bookmarks = self
                .model
                .library
                .bookmarks
                .iter()
                .take(30)
                .map(|b| (b.title.clone(), b.url.clone()))
                .collect();
            snap.history = self
                .model
                .library
                .history
                .iter()
                .take(30)
                .map(|h| (h.title.clone(), h.url.clone()))
                .collect();
            snap.downloads = self
                .model
                .downloads
                .borrow()
                .items()
                .iter()
                .take(30)
                .map(|d| (d.file.clone(), format!("{:?}", d.state)))
                .collect();
            snap.notes = self
                .model
                .library
                .notes
                .iter()
                .take(30)
                .map(|n| (n.text.clone(), n.url.clone().unwrap_or_default()))
                .collect();
            snap.reading = self
                .model
                .library
                .reading
                .iter()
                .take(30)
                .map(|r| (r.title.clone(), r.url.clone()))
                .collect();
            snap.feeds = self.feeds.sidebar_rows();
            snap.memory_mb = native.memory_label_mb(memory::display_tree_megabytes(), memory::app_megabytes());
            snap.workspaces = self.model.tabs.workspaces().to_vec();

            let v = self.model.settings.value();
            let blocker_mode = match self.model.settings.adblock_mode() {
                crate::blocker::Mode::Ads => "ads",
                crate::blocker::Mode::Trackers => "trackers",
                crate::blocker::Mode::Off => "off",
            };
            let https_only = self.model.settings.https_only();
            let clear_on_close = self.model.settings.clear_on_close().is_some();
            let proxy_mode = match v.get("proxyMode").and_then(|x| x.as_str()) {
                Some("none") => 1,
                _ => 0,
            };
            let parallel_downloads = v
                .get("parallelDownloads")
                .and_then(|x| x.as_bool())
                .unwrap_or(true);
            let ai_provider = match v
                .get("aiProvider")
                .and_then(|p| p.get("kind"))
                .and_then(|k| k.as_str())
            {
                Some("openai") => 1,
                Some("anthropic") => 2,
                Some("ollama") => 3,
                Some("lmstudio") => 4,
                _ => 0,
            };
            let agent_mode = self.model.settings.agent_mode();
            let mods: Vec<bool> = native_ui::settings::MOD_NAMES
                .iter()
                .map(|name| {
                    v.get("visualMods")
                        .and_then(|m| m.get(*name))
                        .and_then(|b| b.as_bool())
                        .unwrap_or(false)
                })
                .collect();

            let permission_prompt = self
                .model
                .tabs
                .active_view_id()
                .and_then(|view| self.model.permissions.borrow().current_prompt_for(view).cloned());

            let snap_changed = snap != native.state.snap;
            let profile = self.model.profile.clone();
            let profiles = self.model.profiles.clone();
            let state_changed = native.state.blocker_mode != blocker_mode
                || native.state.https_only != https_only
                || native.state.clear_on_close != clear_on_close
                || native.state.proxy_mode != proxy_mode
                || native.state.parallel_downloads != parallel_downloads
                || native.state.ai_provider != ai_provider
                || native.state.agent_mode != agent_mode
                || native.state.mods != mods
                || native.state.profile != profile
                || native.state.profiles != profiles
                || native.state.permission_prompt != permission_prompt;
            if !snap_changed && !state_changed {
                return;
            }
            if snap_changed {
                native.state.apply_snapshot(snap);
                if std::mem::take(&mut native.state.ime_reset) {
                    self.window.set_ime_allowed(false);
                    self.window.set_ime_allowed(native.state.omnibox.focused);
                }
            }
            native.state.blocker_mode = blocker_mode;
            native.state.https_only = https_only;
            native.state.clear_on_close = clear_on_close;
            native.state.proxy_mode = proxy_mode;
            native.state.parallel_downloads = parallel_downloads;
            native.state.ai_provider = ai_provider;
            native.state.agent_mode = agent_mode;
            native.state.mods = mods;
            native.state.profile = profile;
            native.state.profiles = profiles;
            native.state.permission_prompt = permission_prompt;
            native.refresh_panel_scroll();
            native.invalidate_full();
            if self.startup.first_paint_done {
                self.window.request_redraw();
            }
        }
    }

    pub(crate) fn apply_native_setting(&mut self, idx: usize) {
        let Some(edit) = self
            .native
            .as_ref()
            .and_then(|n| native_ui::settings::edit_at(&n.state, &n.theme, idx))
        else {
            return;
        };
        let mut obj = self.model.settings.value().as_object().cloned().unwrap_or_default();
        obj.insert(edit.key.to_string(), edit.value);
        let toast = self.model.dispatch(
            UiCommand::SettingsSet { settings: serde_json::Value::Object(obj) },
            unix_now(),
        );
        if let Some(native) = &mut self.native {
            native.theme = native_ui::theme::from_settings(&self.model.settings);
            native.refresh_panel_scroll();
            native.invalidate_full();
            self.window.request_redraw();
        }
        if let Some(message) = toast {
            self.native_toast = Some(message);
        }
        self.push_state();
    }

    /// Sends the page's find answer to the native find bar. A page that cannot
    /// answer sends nothing, so the bar shows no count for it.
    pub(crate) fn native_find_result(&mut self, json: &str) {
        let Ok(result) = serde_json::from_str::<crate::find::FindResult>(json) else { return };
        if let Some(native) = &mut self.native {
            native.set_find_count(result.n);
        }
    }

    /// Runs a native action. When the palette closes and the action did not move the focus,
    /// the keyboard goes back to the page.
    pub(crate) fn handle_native_action(&mut self, act: native_ui::NativeAction) -> bool {
        let was_open = self.native.as_ref().is_some_and(|n| n.state.parts.palette.own.open);
        let moves = moves_focus(&act);
        let new_tab = opens_tab(&act);
        let quit = self.dispatch_native_action(act);
        let now_open = self.native.as_ref().is_some_and(|n| n.state.parts.palette.own.open);
        if new_tab {
            if let Some(n) = &self.native {
                n.take_keyboard();
            }
            self.window.set_ime_allowed(true);
        }
        if returns_focus(was_open, now_open, moves) {
            self.model.tabs.focus_page();
        }
        quit
    }

    fn dispatch_native_action(&mut self, act: native_ui::NativeAction) -> bool {
        use native_ui::NativeAction as A;
        let cmd = match act {
            // The menu resolves `TogglePanel` itself.
            A::None | A::TogglePanel(_) => return false,
            A::FocusPermission => {
                if let Some(n) = &self.native {
                    n.focus_permission();
                }
                return false;
            }
            A::PermissionAnswer { id, allow, remember } => {
                let answer = UiCommand::PermissionAnswer { id, allow, remember: Some(remember) };
                if let Some(message) = self.model.dispatch(answer, unix_now()) {
                    self.native_toast = Some(message);
                }
                self.push_state();
                return false;
            }
            A::Redraw => {
                if let Some(n) = &mut self.native {
                    if !n.has_damage() {
                        n.invalidate_full();
                    }
                }
                self.window.request_redraw();
                return false;
            }
            A::FocusOmnibox => {
                self.window.set_ime_allowed(true);
                if self.model.settings.engine_policy() != crate::settings::EnginePolicy::Servo {
                    self.model.tabs.request_chromium_prewarm();
                } else if self.model.tabs.needs_servo_prewarm() {
                    let _ = self.proxy.send_event(UserEvent::PrewarmServo);
                }
                if let Some(n) = &mut self.native {
                    n.invalidate_omnibox();
                }
                self.window.request_redraw();
                return false;
            }
            A::Find { text, backwards, clear } => {
                match self.model.tabs.find_step(&text, backwards, clear) {
                    crate::tabs::FindStart::NoPage => {
                        if let Some(native) = &mut self.native {
                            native.set_find_notice(native_ui::findbar::Notice::NoPage);
                        }
                        self.window.request_redraw();
                    }
                    crate::tabs::FindStart::Unsupported => {
                        if let Some(native) = &mut self.native {
                            native.set_find_notice(native_ui::findbar::Notice::Unsupported);
                        }
                        self.window.request_redraw();
                    }
                    crate::tabs::FindStart::Started => {}
                }
                return false;
            }
            A::FindEnd => {
                let _ = self.model.tabs.find("", false, true);
                // The palette may have taken the bar's place and keeps the keyboard.
                let palette_open = self.native.as_ref().is_some_and(|n| n.state.parts.palette.own.open);
                if !palette_open {
                    self.model.tabs.focus_page();
                }
                if let Some(n) = &mut self.native {
                    let bounds = n.content_bounds();
                    self.model.tabs.set_layout(bounds);
                    n.invalidate_full();
                }
                self.window.request_redraw();
                return false;
            }
            A::ToggleSetting(idx) => {
                self.apply_native_setting(idx);
                return false;
            }
            A::OpenProfile(slug) => {
                let toast = self.model.dispatch(UiCommand::ProfileOpen { slug }, unix_now());
                if toast.is_some() {
                    self.native_toast = toast;
                }
                self.sync_native();
                if self.native.is_some() {
                    if self.native_toast.is_some() {
                        self.window.request_redraw();
                    }
                } else {
                    self.push_state_only();
                }
                return false;
            }
            A::CreateProfile(name) => {
                let copy_default = self.native.as_ref().is_some_and(|n| n.state.profile_copy);
                let toast = self.model.dispatch(UiCommand::ProfileCreate { name: Some(name), copy_default }, unix_now());
                self.native_toast = toast;
                if let Some(n) = &mut self.native {
                    n.state.profile_name.blur_with("");
                    n.state.profile_editing = None;
                }
                self.sync_native();
                self.push_state_only();
                self.window.request_redraw();
                return false;
            }
            A::RenameProfile(slug, name) => {
                let toast = self.model.dispatch(UiCommand::ProfileRename { slug, name }, unix_now());
                self.native_toast = toast;
                if let Some(n) = &mut self.native {
                    n.state.profile_name.blur_with("");
                    n.state.profile_editing = None;
                }
                self.sync_native();
                self.push_state_only();
                self.window.request_redraw();
                return false;
            }
            A::RemoveProfile(slug) => {
                let toast = self.model.dispatch(UiCommand::ProfileRemove { slug }, unix_now());
                self.native_toast = toast;
                if let Some(n) = &mut self.native {
                    n.state.profile_remove = None;
                }
                self.sync_native();
                self.push_state_only();
                self.window.request_redraw();
                return false;
            }
            A::CycleProfileColor => {
                let toast = self.model.dispatch(UiCommand::ProfileColorCycle, unix_now());
                self.native_toast = toast;
                self.sync_native();
                self.push_state_only();
                self.window.request_redraw();
                return false;
            }
            A::OpenPanelUrl(text) => UiCommand::Navigate { text },
            A::CycleBlocker => {
                let mut obj = self.model.settings.value().as_object().cloned().unwrap_or_default();
                let next = match obj.get("adblock").and_then(|v| v.as_str()).unwrap_or("off") {
                    "ads" => "trackers",
                    "trackers" => "off",
                    _ => "ads",
                };
                obj.insert("adblock".into(), serde_json::json!(next));
                let toast = self.model.dispatch(
                    UiCommand::SettingsSet { settings: serde_json::Value::Object(obj) },
                    unix_now(),
                );
                if let Some(message) = toast {
                    self.native_toast = Some(message);
                }
                self.push_state();
                return false;
            }
            A::PinTab(id, pinned) => UiCommand::Pin { id, pinned },
            A::SetGroup(id, group) => UiCommand::SetGroup { id, group },
            A::SwitchWorkspace(ws) => {
                let views = self.model.tabs.view();
                let Some(tab) = views.iter().find(|t| t.workspace == ws) else { return false };
                UiCommand::Select { id: tab.id }
            }
            A::LayoutChanged => {
                if let Some(n) = &mut self.native {
                    let bounds = n.content_bounds();
                    self.model.tabs.set_layout(bounds);
                    n.refresh_panel_scroll();
                    n.invalidate_full();
                }
                self.window.request_redraw();
                return false;
            }
            A::WinMin => {
                self.window.set_minimized(true);
                return false;
            }
            A::WinMax | A::ToggleMaximize => {
                self.window.set_maximized(!self.window.is_maximized());
                self.sync_native();
                return false;
            }
            A::WinClose => return true,
            A::DragWindow => {
                let _ = self.window.drag_window();
                return false;
            }
            A::SelectTab(id) => UiCommand::Select { id },
            A::CloseTab(id) => UiCommand::Close { id },
            A::NewTab(url) => UiCommand::NewTab { url },
            A::NewPrivateTab => UiCommand::NewPrivateTab { url: None },
            A::Bookmark => {
                let Some(tab) = self.model.tabs.view().into_iter().find(|t| t.active) else { return false };
                let Some(cmd) = favorite_command(&tab.url, &tab.title) else { return false };
                cmd
            }
            A::Navigate(text) => UiCommand::Navigate { text },
            A::Back => UiCommand::Back,
            A::Forward => UiCommand::Forward,
            A::Reload => UiCommand::Reload,
            A::SwapEngine => UiCommand::Swap,
            A::Zoom(level) => UiCommand::Zoom { level },
            A::SelectIndex(idx) => {
                let Some(id) = self.model.tabs.view().get(idx).map(|t| t.id) else { return false };
                UiCommand::Select { id }
            }
            A::CycleTab(next) => {
                let views = self.model.tabs.view();
                if views.len() < 2 {
                    return false;
                }
                let cur = views.iter().position(|t| t.active).unwrap_or(0);
                let idx = if next { (cur + 1) % views.len() } else { (cur + views.len() - 1) % views.len() };
                UiCommand::Select { id: views[idx].id }
            }
        };
        let name = cmd.metric_name();
        metrics::action_begin(name);
        let skip_push = matches!(cmd, UiCommand::Print);
        self.native_toast = self.model.dispatch(cmd, unix_now());
        if skip_push && self.native_toast.is_some() {
            self.push_state_only();
        } else {
            self.push_state();
        }
        if metrics::enabled() && self.native.is_some() {
            self.start_measure_wait();
        } else {
            metrics::action_end();
            self.schedule_measure_next();
        }
        false
    }
}

/// True for actions that put the focus somewhere on purpose: the address bar, the find bar,
/// and a new tab, which opens with the address bar focused.
fn moves_focus(act: &native_ui::NativeAction) -> bool {
    use native_ui::NativeAction as A;
    matches!(act, A::FocusOmnibox | A::Find { .. } | A::FindEnd | A::NewTab(_) | A::NewPrivateTab)
}

/// True for the actions that open a tab.
fn opens_tab(act: &native_ui::NativeAction) -> bool {
    use native_ui::NativeAction as A;
    matches!(act, A::NewTab(_) | A::NewPrivateTab)
}

/// True when the palette was open and is now closed by an action that leaves the focus alone.
fn returns_focus(was_open: bool, now_open: bool, moves: bool) -> bool {
    was_open && !now_open && !moves
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn favorite_skips_internal_pages() {
        assert!(favorite_command("godri://start", "Início").is_none());
        let cmd = favorite_command("https://a.example/", "A").expect("web page");
        assert!(matches!(cmd, UiCommand::BookmarkAdd { ref url, .. } if url == "https://a.example/"));
    }
}

#[cfg(test)]
mod focus_tests {
    use super::*;
    use native_ui::NativeAction as A;

    #[test]
    fn escape_or_enter_closing_the_palette_returns_the_focus() {
        assert!(returns_focus(true, false, moves_focus(&A::Redraw)));
    }

    #[test]
    fn a_command_that_moves_the_focus_keeps_it() {
        assert!(!returns_focus(true, false, moves_focus(&A::FocusOmnibox)));
    }

    #[test]
    fn a_new_tab_takes_the_focus_to_the_bar_not_the_page() {
        for act in [A::NewTab(None), A::NewPrivateTab] {
            assert!(opens_tab(&act));
            assert!(!returns_focus(true, false, moves_focus(&act)));
        }
        assert!(!opens_tab(&A::Redraw));
    }

    #[test]
    fn an_open_or_newly_opened_palette_keeps_the_page_focus_untouched() {
        assert!(!returns_focus(true, true, moves_focus(&A::Redraw)));
        assert!(!returns_focus(false, true, moves_focus(&A::Redraw)));
    }
}
