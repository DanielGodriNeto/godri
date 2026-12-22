//! Native Rust UI foundation (`--native-ui` / `GODRI_NATIVE_UI=1` opt-in).
//! Keeps default WebView2 UI untouched until visual & feature parity is complete.

pub mod canvas;
pub mod koi;
#[allow(dead_code)]
mod layout;
pub mod menus;
pub mod settings;
pub mod sidebar;
pub mod startpage;
pub mod statusbar;
pub mod theme;
pub mod widgets;

pub use godri_chrome::{icons, tabbar, toolbar};
pub use godri_chrome::{ChromeSnapshot, ChromeTab, HitTarget, PanelKind};

use std::cell::RefCell;
use std::ffi::c_void;
use std::ops::{Deref, DerefMut};

use winit::event::{ElementState, MouseButton};
use winit::keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

use crate::engine::Bounds;
use crate::shortcut_keys::KeyPress;
use crate::state::TabView;
use canvas::{begin_frame, Damage, Fonts, GdiBackbuffer, GdiCache, Rect};
use theme::Theme;
use widgets::ScrollState;

pub fn local_clock_strings() -> (String, String) {
    // SAFETY: GetLocalTime writes to a local SYSTEMTIME struct cleanly on Windows.
    let st = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    let hm = format!("{:02}:{:02}", st.wHour, st.wMinute);
    let weekday = match st.wDayOfWeek {
        0 => "domingo",
        1 => "segunda-feira",
        2 => "terça-feira",
        3 => "quarta-feira",
        4 => "quinta-feira",
        5 => "sexta-feira",
        _ => "sábado",
    };
    let month = match st.wMonth {
        1 => "janeiro",
        2 => "fevereiro",
        3 => "março",
        4 => "abril",
        5 => "maio",
        6 => "junho",
        7 => "julho",
        8 => "agosto",
        9 => "setembro",
        10 => "outubro",
        11 => "novembro",
        _ => "dezembro",
    };
    let date = format!("{weekday}, {} de {month} de {}", st.wDay, st.wYear);
    (hm, date)
}

pub fn snapshot_from_tabs(tabs: &[TabView], maximized: bool, toast: Option<String>) -> ChromeSnapshot {
    let mut out = Vec::with_capacity(tabs.len());
    let (clock_hm, clock_date) = local_clock_strings();
    let mut s = ChromeSnapshot {
        maximized,
        toast,
        zoom_pct: 100,
        engine_label: "Nativo",
        clock_hm,
        clock_date,
        ..ChromeSnapshot::default()
    };
    for t in tabs {
        if t.active {
            s.active_id = Some(t.id);
            s.active_url = t.url.clone();
            s.active_title = t.title.clone();
            s.workspace = t.workspace.clone();
            s.can_back = t.can_back;
            s.can_forward = t.can_forward;
            s.loading = t.loading;
            s.hover = t.hover_url.clone();
            s.zoom_pct = (t.zoom * 100.0).round() as u32;
            s.tiled = t.tiled;
            s.blocked = t.blocked;
            s.engine_label = match t.engine {
                "chromium" => "Chromium",
                "servo" => "Servo",
                _ => "Nativo",
            };
        }
        out.push(ChromeTab {
            id: t.id,
            title: t.title.clone(),
            url: t.url.clone(),
            active: t.active,
            loading: t.loading,
            pinned: t.pinned,
            hibernated: t.hibernated,
            audible: t.audible,
            muted: t.muted,
            tiled: t.tiled,
            private: t.private,
            group: t.group.clone(),
            group_suggested: t.group_suggested,
            workspace: t.workspace.clone(),
            zoom: t.zoom,
            blocked: t.blocked,
            engine: t.engine,
        });
    }
    if s.workspace.is_empty() {
        s.workspace = "Geral".into();
    }
    s.tabs = out;
    s
}

#[derive(Clone, Debug, PartialEq)]
pub enum NativeAction {
    SelectTab(u32),
    CloseTab(u32),
    NewTab(Option<String>),
    Navigate(String),
    Back,
    Forward,
    Reload,
    SwapEngine,
    CycleBlocker,
    PinTab(u32, bool),
    SetGroup(u32, Option<String>),
    SwitchWorkspace(String),
    Zoom(f64),
    WinMin,
    WinMax,
    WinClose,
    DragWindow,
    ToggleMaximize,
    FocusOmnibox,
    SelectIndex(usize),
    CycleTab(bool),
    OpenPanelUrl(String),
    ToggleSetting(usize),
    OpenProfile(String),
    CreateProfile(String),
    RenameProfile(String, String),
    RemoveProfile(String),
    CycleProfileColor,
    LayoutChanged,
    Redraw,
    None,
}

pub struct ChromeState {
    pub chrome: godri_chrome::ChromeState,
    pub active_panel: Option<PanelKind>,
    pub panel_scroll: ScrollState,
    pub open_menu: Option<menus::OpenMenu>,
    pub suggest_seq: u64,
    pub menu_selected: Option<usize>,
    pub last_click: Option<(std::time::Instant, HitTarget)>,
    pub https_only: bool,
    pub clear_on_close: bool,
    pub proxy_mode: usize,
    pub parallel_downloads: bool,
    pub ai_provider: usize,
    pub agent_mode: bool,
    pub mods: Vec<bool>,
    pub profile: crate::profiles::ProfileView,
    pub profiles: Vec<crate::profiles::ProfileView>,
    pub profile_name: godri_chrome::TextInput,
    pub koi: koi::Koi,
    pub profile_copy: bool,
    pub profile_editing: Option<String>,
    pub profile_remove: Option<String>,
}

impl Default for ChromeState {
    fn default() -> Self {
        Self {
            chrome: godri_chrome::ChromeState::default(),
            active_panel: None,
            panel_scroll: ScrollState::default(),
            open_menu: None,
            suggest_seq: 0,
            menu_selected: None,
            last_click: None,
            https_only: false,
            clear_on_close: false,
            proxy_mode: 0,
            parallel_downloads: true,
            ai_provider: 0,
            agent_mode: false,
            mods: vec![false; settings::MOD_NAMES.len()],
            profile: crate::profiles::default_view(true),
            profiles: vec![crate::profiles::default_view(true)],
            profile_name: godri_chrome::TextInput::default(),
            koi: koi::Koi::default(),
            profile_copy: true,
            profile_editing: None,
            profile_remove: None,
        }
    }
}

impl Deref for ChromeState {
    type Target = godri_chrome::ChromeState;

    fn deref(&self) -> &Self::Target {
        &self.chrome
    }
}

impl DerefMut for ChromeState {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.chrome
    }
}

impl ChromeState {
    pub fn display_url(url: &str) -> &str {
        godri_chrome::ChromeState::display_url(url)
    }

    pub fn apply_snapshot(&mut self, snap: ChromeSnapshot) {
        let switched = snap.active_id != self.snap.active_id;
        self.snap = snap;
        // Text typed for one tab must never reach (or be suggested in) another one.
        if switched {
            self.suggestions.clear();
            self.suggest_seq += 1;
        }
        let url = Self::display_url(&self.snap.active_url).to_string();
        if switched && self.omnibox.focused {
            if url.is_empty() {
                self.omnibox.focus_with("");
            } else {
                self.omnibox.blur_with(&url);
            }
        } else if !self.omnibox.focused {
            self.omnibox.set_text(&url);
        }
    }

    #[allow(dead_code)]
    pub fn sync_tabs(&mut self, tabs: &[TabView], maximized: bool, toast: Option<String>) {
        let snap = snapshot_from_tabs(tabs, maximized, toast);
        self.apply_snapshot(snap);
    }

    pub fn sidebar_rect(&self, width: f64, height: f64, theme: &Theme) -> Rect {
        let top = theme.tabbar_h() + theme.toolbar_h();
        let bottom = (height - theme.statusbar_h()).max(top + 1.0);
        let w = (theme.rail_w() + sidebar::panel_width(self)).min(width.max(0.0));
        Rect::new(0.0, top, w, bottom - top)
    }

    pub fn update_scroll_bounds(&mut self, width: f64, height: f64, theme: &Theme) {
        if self.active_panel.is_some() {
            let side = self.sidebar_rect(width, height, theme);
            sidebar::update_scroll_bounds(self, side, theme);
        } else {
            self.panel_scroll = ScrollState::default();
        }
    }

    pub fn content_bounds(&self, width: f64, height: f64, theme: &Theme) -> Bounds {
        let panel_w = sidebar::panel_width(self);
        let left = theme.rail_w() + panel_w;
        let top = theme.tabbar_h() + theme.toolbar_h();
        let bottom = (height - theme.statusbar_h()).max(top + 1.0);
        Bounds {
            x: left,
            y: top,
            width: (width - left).max(1.0),
            height: (bottom - top).max(1.0),
        }
    }

    pub fn hit_test(&self, width: f64, height: f64, theme: &Theme, x: f64, y: f64) -> HitTarget {
        if let Some(menu) = &self.open_menu {
            let hit = menus::hit_test(menu, x, y);
            if hit != HitTarget::None {
                return hit;
            }
        }
        let tb_r = Rect::new(0.0, 0.0, width, theme.tabbar_h());
        if tb_r.contains(x, y) {
            return tabbar::hit_test(tb_r, self, theme, x, y);
        }
        let nav_r = Rect::new(0.0, theme.tabbar_h(), width, theme.toolbar_h());
        if y >= nav_r.y {
            let hit = toolbar::hit_test(nav_r, self, theme, x, y);
            if hit != HitTarget::None {
                return hit;
            }
        }
        if nav_r.contains(x, y) {
            return HitTarget::None;
        }
        let sb_top = (height - theme.statusbar_h()).max(nav_r.bottom());
        let sb_r = Rect::new(0.0, sb_top, width, theme.statusbar_h());
        if sb_r.contains(x, y) {
            return statusbar::hit_test(sb_r, self, theme, x, y);
        }
        let side_r = self.sidebar_rect(width, height, theme);
        if side_r.contains(x, y) {
            return sidebar::hit_test(side_r, self, theme, x, y);
        }
        if self.snap.active_url.starts_with("godri://") {
            let cb = self.content_bounds(width, height, theme);
            let cr = Rect::new(cb.x, cb.y, cb.width, cb.height);
            return startpage::hit_test(cr, self, theme, x, y);
        }
        HitTarget::None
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
        {
            let active = Self::display_url(&self.snap.active_url).to_string();
            self.omnibox.blur_with(&active);
            self.suggestions.clear();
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
        let (ctrl, alt, shift) = (mods.control_key(), mods.alt_key(), mods.shift_key());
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

    pub fn on_ime_commit(&mut self, text: &str) -> NativeAction {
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

fn winit_to_press(logical: &Key, physical: PhysicalKey, ctrl: bool, shift: bool, alt: bool) -> Option<KeyPress> {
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

pub struct NativeChrome {
    hwnd: windows::Win32::Foundation::HWND,
    px_size: (u32, u32),
    scale: f64,
    cursor_xy: (f64, f64),
    pub modifiers: ModifiersState,
    pub theme: Theme,
    pub state: ChromeState,
    fonts: Fonts,
    backbuffer: Option<GdiBackbuffer>,
    cache: RefCell<GdiCache>,
    damage: Damage,
}

impl Drop for NativeChrome {
    fn drop(&mut self) {
        self.backbuffer = None;
        self.cache.borrow_mut().clear();
        self.fonts.destroy();
    }
}

impl NativeChrome {
    pub fn new(window: &Window, settings: &crate::settings::Settings) -> Result<Self, String> {
        let RawWindowHandle::Win32(handle) = window.window_handle().map_err(|e| e.to_string())?.as_raw() else {
            return Err("non-Win32 window".into());
        };
        let hwnd = windows::Win32::Foundation::HWND(handle.hwnd.get() as *mut c_void);
        let size = window.inner_size();
        let scale = window.scale_factor();
        let mut damage = Damage::default();
        damage.mark_full();
        Ok(Self {
            hwnd,
            px_size: (size.width, size.height),
            scale,
            cursor_xy: (0.0, 0.0),
            modifiers: ModifiersState::empty(),
            theme: theme::from_settings(settings),
            state: ChromeState::default(),
            fonts: Fonts::create(scale),
            backbuffer: None,
            cache: RefCell::new(GdiCache::default()),
            damage,
        })
    }

    pub fn logical_size(&self) -> (f64, f64) {
        (self.px_size.0 as f64 / self.scale, self.px_size.1 as f64 / self.scale)
    }

    pub fn scale_factor(&self) -> f64 {
        self.scale
    }

    pub fn content_bounds(&self) -> Bounds {
        let (w, h) = self.logical_size();
        self.state.content_bounds(w, h, &self.theme)
    }

    pub fn invalidate_full(&mut self) {
        self.damage.mark_full();
    }

    pub fn invalidate_rect(&mut self, r: Rect) {
        self.damage.add(r);
    }

    pub fn has_damage(&self) -> bool {
        self.damage.has_damage()
    }

    pub fn refresh_panel_scroll(&mut self) {
        let (w, h) = self.logical_size();
        self.state.update_scroll_bounds(w, h, &self.theme);
    }

    /// Applies a new physical size/scale. False when neither changed (repeated Resized events),
    /// so callers do not invalidate and redraw the whole window for nothing.
    pub fn resize(&mut self, px_w: u32, px_h: u32, scale: f64) -> bool {
        let scale_changed = (self.scale - scale).abs() > 0.01;
        let changed = self.px_size != (px_w, px_h) || scale_changed;
        if !changed {
            return false;
        }
        self.px_size = (px_w, px_h);
        if scale_changed {
            self.scale = scale;
            self.fonts.destroy();
            self.fonts = Fonts::create(scale);
            self.cache.borrow_mut().clear();
        }
        self.damage.mark_full();
        true
    }

    fn dirty_for_target(&self, target: &HitTarget) -> Rect {
        let (w, h) = self.logical_size();
        let tb_h = self.theme.tabbar_h();
        let nav_h = self.theme.toolbar_h();
        match target {
            HitTarget::WinMin | HitTarget::WinMax | HitTarget::WinClose | HitTarget::LogoMenu
            | HitTarget::WorkspaceBtn | HitTarget::Tab(_) | HitTarget::TabClose(_) | HitTarget::NewTab
            | HitTarget::TabListBtn | HitTarget::DragStrip | HitTarget::GroupNote(_) => {
                Rect::new(0.0, 0.0, w, tb_h)
            }
            HitTarget::Back | HitTarget::Forward | HitTarget::Reload | HitTarget::Omnibox
            | HitTarget::SuggestItem(_) | HitTarget::BlockerShield | HitTarget::SwapEngine
            | HitTarget::SiteActions => toolbar::dirty_rect(Rect::new(0.0, tb_h, w, nav_h), &self.state, &self.theme),
            HitTarget::ZoomMinus | HitTarget::ZoomReset | HitTarget::ZoomPlus | HitTarget::TileToggle => {
                Rect::new(0.0, (h - self.theme.statusbar_h()).max(0.0), w, self.theme.statusbar_h())
            }
            HitTarget::RailToggle(_) | HitTarget::PanelClose | HitTarget::PanelItem(_) => {
                self.state.sidebar_rect(w, h, &self.theme)
            }
            HitTarget::StartSearch | HitTarget::SpeedDial(_) => {
                let cb = self.state.content_bounds(w, h, &self.theme);
                Rect::new(cb.x, cb.y, cb.width, cb.height)
            }
            HitTarget::MenuItem(_) => {
                if let Some(menu) = &self.state.open_menu {
                    Rect::new(menu.rect.x - 8.0, menu.rect.y - 8.0, menu.rect.w + 16.0, menu.rect.h + 16.0)
                } else {
                    Rect::new(0.0, 0.0, w, h)
                }
            }
            HitTarget::None => Rect::default(),
        }
    }

    pub fn set_cursor(&mut self, px_x: f64, px_y: f64) -> bool {
        let (x, y) = (px_x / self.scale, px_y / self.scale);
        self.cursor_xy = (x, y);
        let (w, h) = self.logical_size();
        let old = self.state.hovered.clone();
        let changed = self.state.on_cursor_move(w, h, &self.theme, x, y);
        if changed {
            let old_r = self.dirty_for_target(&old);
            let new_r = self.dirty_for_target(&self.state.hovered);
            self.damage.add(old_r);
            self.damage.add(new_r);
        }
        changed
    }

    pub fn mouse_button(&mut self, button: MouseButton, state: ElementState) -> NativeAction {
        let (w, h) = self.logical_size();
        let omni_click = button == MouseButton::Left
            && state == ElementState::Pressed
            && self.state.omnibox.focused
            && self.state.hit_test(w, h, &self.theme, self.cursor_xy.0, self.cursor_xy.1) == HitTarget::Omnibox;
        let act = if omni_click {
            let dc = unsafe { windows::Win32::Graphics::Gdi::GetDC(Some(self.hwnd)) };
            if !dc.is_invalid() {
                let act = {
                    let c = canvas::Canvas { dc, fonts: &self.fonts, scale: self.scale, cache: &self.cache };
                    let measure = |s: &str| c.text_width(c.fonts.ui, s);
                    self.state.on_mouse_button_with(
                        w, h, &self.theme, self.cursor_xy.0, self.cursor_xy.1, button, state, &measure,
                    )
                };
                unsafe { let _ = windows::Win32::Graphics::Gdi::ReleaseDC(Some(self.hwnd), dc); }
                act
            } else {
                self.state.on_mouse_button(w, h, &self.theme, self.cursor_xy.0, self.cursor_xy.1, button, state)
            }
        } else {
            self.state.on_mouse_button(w, h, &self.theme, self.cursor_xy.0, self.cursor_xy.1, button, state)
        };
        self.refresh_omnibox_scroll();
        if state == ElementState::Pressed {
            self.damage.mark_full();
            self.refresh_panel_scroll();
        }
        act
    }

    /// Native mouse wheel: only scrolls when the pointer is over an open side panel.
    pub fn on_wheel(&mut self, line_delta: f64, pixel_delta: f64) -> bool {
        if self.state.active_panel.is_none() {
            return false;
        }
        let (w, h) = self.logical_size();
        let side = self.state.sidebar_rect(w, h, &self.theme);
        let panel_x = self.theme.rail_w();
        let (cx, cy) = self.cursor_xy;
        if cx < panel_x || cx >= side.x + side.w || cy < side.y || cy >= side.bottom() {
            return false;
        }
        self.state.update_scroll_bounds(w, h, &self.theme);
        let dy = if line_delta.abs() > 0.001 {
            line_delta * sidebar::ROW_H
        } else {
            pixel_delta / self.scale
        };
        let before = self.state.panel_scroll.offset;
        self.state.panel_scroll.scroll_by(-dy);
        if (self.state.panel_scroll.offset - before).abs() > 0.001 {
            self.invalidate_rect(Rect::new(panel_x, side.y, (side.w - panel_x).max(0.0), side.h));
            true
        } else {
            false
        }
    }

    /// Updates the model's horizontal scroll offset using real font metrics so
    /// the caret stays visible without pinning to the right edge while moving.
    pub fn refresh_omnibox_scroll(&mut self) {
        if !self.state.omnibox.focused {
            return;
        }
        let (w, _) = self.logical_size();
        let nav_r = Rect::new(0.0, self.theme.tabbar_h(), w, self.theme.toolbar_h());
        let rect = toolbar::omnibox_text_rect(nav_r, &self.state, &self.theme);
        let dc = unsafe { windows::Win32::Graphics::Gdi::GetDC(Some(self.hwnd)) };
        if dc.is_invalid() {
            return;
        }
        {
            let c = canvas::Canvas { dc, fonts: &self.fonts, scale: self.scale, cache: &self.cache };
            let measure = |s: &str| c.text_width(c.fonts.ui, s);
            self.state.omnibox.ensure_cursor_visible(&measure, rect.w);
        }
        unsafe { let _ = windows::Win32::Graphics::Gdi::ReleaseDC(Some(self.hwnd), dc); }
    }

    pub fn invalidate_omnibox(&mut self) {
        let (w, _) = self.logical_size();
        let tb_h = self.theme.tabbar_h();
        let nav_r = Rect::new(0.0, tb_h, w, self.theme.toolbar_h());
        self.damage.add(toolbar::dirty_rect(nav_r, &self.state, &self.theme));
    }

    pub fn invalidate_suggestions(&mut self) {
        let (w, _) = self.logical_size();
        let nav_r = Rect::new(0.0, self.theme.tabbar_h(), w, self.theme.toolbar_h());
        if let Some(dd) = toolbar::suggest_rect(nav_r, &self.state, &self.theme) {
            self.damage.add(dd);
        }
    }

    /// Repaints only the start-page clock card when its text changed. False when nothing
    /// needed repainting (clock not visible, unchanged, or no backbuffer yet).
    pub fn refresh_clock(&mut self, hm: &str, date: &str) -> bool {
        if self.state.snap.clock_hm == hm && self.state.snap.clock_date == date {
            return false;
        }
        self.state.snap.clock_hm.clear();
        self.state.snap.clock_hm.push_str(hm);
        self.state.snap.clock_date.clear();
        self.state.snap.clock_date.push_str(date);
        if !self.state.snap.active_url.starts_with("godri://") {
            return false;
        }
        if self.state.open_menu.is_some() {
            // A menu may overlap the card; let the next full paint redraw both.
            return false;
        }
        let (lw, lh) = self.logical_size();
        let cb = self.state.content_bounds(lw, lh, &self.theme);
        let cr = Rect::new(cb.x, cb.y, cb.width, cb.height);
        let Some(region) = startpage::clock_refresh_region(cr, &self.state) else { return false };
        let px = (self.px_size.0.max(1) as i32, self.px_size.1.max(1) as i32);
        let (fonts, theme, state, backbuffer, cache) = (&self.fonts, &self.theme, &self.state, &mut self.backbuffer, &self.cache);
        canvas::redraw_region(self.hwnd, px, self.scale, fonts, backbuffer, cache, region, |c| {
            startpage::refresh_clock_text(c, cr, state, theme);
        })
    }

    /// True while the koi lake is on screen and animating.
    pub fn koi_active(&self) -> bool {
        self.state.snap.active_url.starts_with("godri://")
    }

    /// Advances the koi lake and marks the content area damaged. False if nothing to repaint.
    pub fn tick_koi(&mut self, dt: f64) -> bool {
        if !self.koi_active() {
            return false;
        }
        let (lw, lh) = self.logical_size();
        let cb = self.state.content_bounds(lw, lh, &self.theme);
        let cr = Rect::new(cb.x, cb.y, cb.width, cb.height);
        let (cols, rows) = startpage::koi_grid(cr);
        if cols == 0 || rows == 0 {
            return false;
        }
        self.state.koi.resize(cols, rows);
        self.state.koi.step(dt);
        self.damage.add(cr);
        true
    }

    pub fn paint(&mut self) {
        let px_w = self.px_size.0.max(1) as i32;
        let px_h = self.px_size.1.max(1) as i32;
        let (lw, lh) = self.logical_size();
        self.state.update_scroll_bounds(lw, lh, &self.theme);
        let mut dmg = std::mem::take(&mut self.damage);
        if !dmg.has_damage() {
            if canvas::present_cached(self.hwnd, px_w, px_h, &self.backbuffer) {
                crate::metrics::frame();
                return;
            }
            dmg.mark_full();
        }
        let theme = &self.theme;
        let state = &self.state;
        // Animation frames only damage the page area: skip repainting the chrome around it.
        let cb0 = state.content_bounds(lw, lh, theme);
        let content_only = !dmg.full
            && !dmg.rects.is_empty()
            && state.open_menu.is_none()
            && dmg.rects.iter().all(|r| r.x >= cb0.x && r.y >= cb0.y && r.right() <= cb0.x + cb0.width && r.bottom() <= cb0.y + cb0.height);
        begin_frame(
            self.hwnd,
            px_w,
            px_h,
            self.scale,
            &self.fonts,
            &mut self.backbuffer,
            &self.cache,
            &dmg,
            |c| {
                let tb_r = Rect::new(0.0, 0.0, lw, theme.tabbar_h());
                let nav_r = Rect::new(0.0, tb_r.bottom(), lw, theme.toolbar_h());
                let sb_top = (lh - theme.statusbar_h()).max(nav_r.bottom());
                let sb_r = Rect::new(0.0, sb_top, lw, theme.statusbar_h());
                let cb = state.content_bounds(lw, lh, theme);
                let cr = Rect::new(cb.x, cb.y, cb.width, cb.height);
                if !content_only {
                    c.fill_rect(Rect::new(0.0, 0.0, lw, lh), theme.bg0);
                    tabbar::draw(c, tb_r, state, theme);
                    toolbar::draw(c, nav_r, state, theme);
                    let side_r = state.sidebar_rect(lw, lh, theme);
                    sidebar::draw(c, side_r, state, theme);
                }
                if state.snap.active_url.starts_with("godri://") {
                    startpage::draw(c, cr, state, theme);
                } else {
                    c.fill_rect(cr, theme.bg1);
                }
                if !content_only {
                    statusbar::draw(c, sb_r, state, theme);
                }
                toolbar::draw_suggestions(c, nav_r, state, theme);
                if let Some(menu) = &state.open_menu {
                    menus::draw(c, menu, state, theme);
                }
            },
        );
        crate::metrics::frame();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_bounds_accounts_for_rail_and_bars() {
        let state = ChromeState::default();
        let theme = Theme::vivaldi_dark();
        let b = state.content_bounds(1200.0, 800.0, &theme);
        assert_eq!(b.x, theme.rail_w());
        assert_eq!(b.y, theme.tabbar_h() + theme.toolbar_h());
        assert_eq!(b.width, 1200.0 - theme.rail_w());
        assert_eq!(b.height, 800.0 - theme.tabbar_h() - theme.toolbar_h() - theme.statusbar_h());
    }

    #[test]
    fn f4_toggles_the_native_side_panel_and_f5_reloads() {
        let mut state = ChromeState::default();
        let press = |key| KeyPress { key, ctrl: false, shift: false, alt: false };
        assert_eq!(state.on_shortcut(&press("F4")), NativeAction::Redraw);
        assert_eq!(state.active_panel, Some(PanelKind::Bookmarks));
        assert_eq!(state.on_shortcut(&press("F4")), NativeAction::Redraw);
        assert_eq!(state.active_panel, None);
        assert_eq!(state.on_shortcut(&press("F5")), NativeAction::Reload);
    }

    #[test]
    fn resize_with_same_size_and_scale_does_not_invalidate() {
        let mut native = NativeChrome {
            hwnd: windows::Win32::Foundation::HWND(std::ptr::null_mut()),
            px_size: (1200, 800),
            scale: 1.0,
            cursor_xy: (0.0, 0.0),
            modifiers: ModifiersState::empty(),
            theme: Theme::vivaldi_dark(),
            state: ChromeState::default(),
            fonts: Fonts::create(1.0),
            backbuffer: None,
            cache: RefCell::new(GdiCache::default()),
            damage: Damage::default(),
        };
        // Repeated Resized events with the same physical size/scale must not
        // mark the whole frame dirty (startup repaint twice regression).
        let _ = std::mem::take(&mut native.damage);
        let _ = native.resize(1200, 800, 1.0);
        assert!(!native.damage.has_damage(), "unchanged resize must not invalidate the frame");
        let _ = native.resize(1400, 800, 1.0);
        assert!(native.damage.has_damage(), "a real resize still invalidates");
    }

    #[test]
    fn menu_keyboard_navigation_and_escape() {
        let mut state = ChromeState::default();
        state.open_menu = Some(menus::main_menu());
        state.menu_selected = menus::first_selectable(state.open_menu.as_ref().unwrap());
        assert_eq!(state.menu_selected, Some(0));
        let mods = ModifiersState::empty();
        let down = state.on_winit_key(
            &Key::Named(NamedKey::ArrowDown),
            PhysicalKey::Code(KeyCode::ArrowDown),
            None,
            mods,
        );
        assert_eq!(down, NativeAction::Redraw);
        assert_eq!(state.menu_selected, Some(1));
        let enter = state.on_winit_key(
            &Key::Named(NamedKey::Enter),
            PhysicalKey::Code(KeyCode::Enter),
            None,
            mods,
        );
        assert_eq!(enter, NativeAction::Reload);
        assert!(state.open_menu.is_none());
        assert_eq!(state.menu_selected, None);

        state.open_menu = Some(menus::main_menu());
        let esc = state.on_winit_key(
            &Key::Named(NamedKey::Escape),
            PhysicalKey::Code(KeyCode::Escape),
            None,
            mods,
        );
        assert_eq!(esc, NativeAction::Redraw);
        assert!(state.open_menu.is_none());
    }

    #[test]
    fn profile_name_input_types_and_submits_a_create_action() {
        let mut state = ChromeState::default();
        state.profile_name.focus_with("");
        let mods = ModifiersState::empty();
        let act = state.on_winit_key(
            &Key::Character("T".into()),
            PhysicalKey::Code(KeyCode::KeyT),
            Some("T"),
            mods,
        );
        assert_eq!(act, NativeAction::Redraw);
        assert_eq!(state.profile_name.text, "T");
        let act = state.on_winit_key(
            &Key::Named(NamedKey::Space),
            PhysicalKey::Code(KeyCode::Space),
            Some(" "),
            mods,
        );
        assert_eq!(act, NativeAction::Redraw);
        let act = state.on_winit_key(
            &Key::Character("a".into()),
            PhysicalKey::Code(KeyCode::KeyA),
            Some("a"),
            mods,
        );
        assert_eq!(act, NativeAction::Redraw);
        assert_eq!(state.profile_name.text, "T a");
        let act = state.on_winit_key(
            &Key::Named(NamedKey::Enter),
            PhysicalKey::Code(KeyCode::Enter),
            None,
            mods,
        );
        assert_eq!(act, NativeAction::CreateProfile("T a".into()));
        assert!(!state.profile_name.focused);
        assert!(state.profile_name.text.is_empty());
    }

    #[test]
    fn profile_name_input_edits_an_existing_name_and_returns_a_rename_action() {
        let mut state = ChromeState::default();
        let mut p = crate::profiles::default_view(false);
        p.slug = "trabalho".into();
        p.name = "Trabalho".into();
        p.initials = "T".into();
        p.is_default = false;
        state.profiles.push(p);
        state.profile_editing = Some("trabalho".into());
        state.profile_name.focus_with("Trabalho");
        let mods = ModifiersState::empty();
        // The name starts selected; End keeps it and moves the cursor after it.
        state.on_winit_key(&Key::Named(NamedKey::End), PhysicalKey::Code(KeyCode::End), None, mods);
        state.profile_name.push_str("x");
        let act = state.on_winit_key(
            &Key::Named(NamedKey::Enter),
            PhysicalKey::Code(KeyCode::Enter),
            None,
            mods,
        );
        assert_eq!(act, NativeAction::RenameProfile("trabalho".into(), "Trabalhox".into()));
        assert!(state.profile_editing.is_none());
        assert!(!state.profile_name.focused);
        state.profile_remove = Some("trabalho".into());
        let esc = state.on_winit_key(
            &Key::Named(NamedKey::Escape),
            PhysicalKey::Code(KeyCode::Escape),
            None,
            mods,
        );
        assert_eq!(esc, NativeAction::Redraw);
        assert!(state.profile_remove.is_none());
    }

    #[test]
    fn profile_name_input_escape_cancels_without_action() {
        let mut state = ChromeState::default();
        state.profile_name.focus_with("x");
        let act = state.on_winit_key(
            &Key::Named(NamedKey::Escape),
            PhysicalKey::Code(KeyCode::Escape),
            None,
            ModifiersState::empty(),
        );
        assert_eq!(act, NativeAction::Redraw);
        assert!(!state.profile_name.focused);
        assert!(state.profile_name.text.is_empty());
    }

    #[test]
    fn suggestion_click_navigates_and_clears_dropdown() {
        let theme = Theme::vivaldi_dark();
        let mut state = ChromeState::default();
        state.omnibox.focused = true;
        state.omnibox.text = "rus".into();
        state.suggestions = vec!["rust".into(), "ruby".into()];
        let (w, h) = (1200.0, 800.0);
        // Toolbar is 40px tall below the 42px tab bar; suggestions start 4px under it.
        let (x, y) = (300.0, 42.0 + 40.0 + 4.0 + 4.0 + 15.0);
        assert_eq!(state.hit_test(w, h, &theme, x, y), HitTarget::SuggestItem(0));
        let act = state.on_mouse_button(w, h, &theme, x, y, MouseButton::Left, ElementState::Pressed);
        assert_eq!(act, NativeAction::Navigate("rust".into()));
        assert!(state.suggestions.is_empty());
        assert!(!state.omnibox.focused);
        assert_eq!(state.omnibox.text, "rust");
    }

    fn tab_snap(id: u32, url: &str) -> ChromeSnapshot {
        ChromeSnapshot { active_id: Some(id), active_url: url.into(), ..Default::default() }
    }

    fn typing_on(id: u32, url: &str) -> ChromeState {
        let mut state = ChromeState::default();
        state.apply_snapshot(tab_snap(id, url));
        state.omnibox.focus_with("segredo");
        state.suggestions = vec!["segredo da aba".into()];
        state
    }

    #[test]
    fn tab_switch_drops_the_previous_tab_omnibox_text() {
        for (from, to) in [("https://privada.example/", "https://comum.example/"), ("https://comum.example/", "https://privada.example/")] {
            let mut state = typing_on(1, from);
            let seq = state.suggest_seq;
            state.apply_snapshot(tab_snap(2, to));
            assert_eq!(state.omnibox.text, to);
            assert!(!state.omnibox.focused);
            assert!(state.suggestions.is_empty());
            assert_ne!(state.suggest_seq, seq, "a late reply must be dropped");
        }
    }

    #[test]
    fn closing_the_tab_being_typed_in_drops_its_text() {
        let mut state = typing_on(2, "https://b.example/");
        state.apply_snapshot(tab_snap(1, "https://a.example/"));
        assert_eq!(state.omnibox.text, "https://a.example/");
        assert!(state.suggestions.is_empty());
    }

    #[test]
    fn switching_to_a_blank_tab_keeps_an_empty_omnibox_ready() {
        let mut state = typing_on(1, "https://a.example/");
        state.apply_snapshot(tab_snap(2, "godri://start"));
        assert!(state.omnibox.focused);
        assert_eq!(state.omnibox.text, "");
        assert!(state.suggestions.is_empty());
    }

    #[test]
    fn ctrl_t_leaves_the_new_tab_omnibox_ready_to_type() {
        for typing in [true, false] {
            let mut state = ChromeState::default();
            state.apply_snapshot(tab_snap(1, "https://a.example/"));
            if typing {
                state.omnibox.focus_with("segredo");
            }
            let act = key(&mut state, Key::Character("t".into()), KeyCode::KeyT, Some("t"), ModifiersState::CONTROL);
            assert_eq!(act, NativeAction::NewTab(None));
            state.apply_snapshot(tab_snap(2, "godri://start"));
            assert!(state.omnibox.focused);
            assert_eq!(state.omnibox.text, "");
        }
    }

    #[test]
    fn same_tab_snapshot_keeps_what_the_user_typed() {
        let mut state = typing_on(1, "https://a.example/");
        let seq = state.suggest_seq;
        state.apply_snapshot(tab_snap(1, "https://a.example/redirect"));
        assert!(state.omnibox.focused);
        assert_eq!(state.omnibox.text, "segredo");
        assert_eq!(state.suggestions.len(), 1);
        assert_eq!(state.suggest_seq, seq);
    }

    fn key(state: &mut ChromeState, logical: Key, code: KeyCode, text: Option<&str>, mods: ModifiersState) -> NativeAction {
        state.on_winit_key(&logical, PhysicalKey::Code(code), text, mods)
    }

    #[test]
    fn omnibox_keyboard_edits_selection_home_end_delete_and_utf8() {
        let mut state = ChromeState::default();
        let mods = ModifiersState::empty();
        let shift = ModifiersState::SHIFT;
        state.omnibox.focus_with("abc");
        state.omnibox.end(false);
        assert_eq!(key(&mut state, Key::Named(NamedKey::ArrowLeft), KeyCode::ArrowLeft, None, mods), NativeAction::Redraw);
        assert_eq!(state.omnibox.cursor, 2);
        key(&mut state, Key::Named(NamedKey::ArrowLeft), KeyCode::ArrowLeft, None, shift);
        assert_eq!(state.omnibox.selected_text(), "b");
        key(&mut state, Key::Character("X".into()), KeyCode::KeyX, Some("X"), mods);
        assert_eq!(state.omnibox.text, "aXc");
        key(&mut state, Key::Named(NamedKey::Home), KeyCode::Home, None, mods);
        assert_eq!(state.omnibox.cursor, 0);
        key(&mut state, Key::Named(NamedKey::Delete), KeyCode::Delete, None, mods);
        assert_eq!(state.omnibox.text, "Xc");
        key(&mut state, Key::Named(NamedKey::End), KeyCode::End, None, shift);
        assert_eq!(state.omnibox.selected_text(), "Xc");

        // Combining accent and emoji are deleted as single graphemes.
        state.omnibox.focus_with("e\u{301}😀");
        state.omnibox.end(false);
        key(&mut state, Key::Named(NamedKey::Backspace), KeyCode::Backspace, None, mods);
        assert_eq!(state.omnibox.text, "e\u{301}");
        key(&mut state, Key::Named(NamedKey::Backspace), KeyCode::Backspace, None, mods);
        assert_eq!(state.omnibox.text, "");
        assert_eq!(state.omnibox.cursor, 0);
    }

    #[test]
    fn omnibox_enter_and_alt_enter_still_navigate() {
        let mut state = ChromeState::default();
        state.omnibox.focus_with("example.com");
        let act = key(&mut state, Key::Named(NamedKey::Enter), KeyCode::Enter, None, ModifiersState::empty());
        assert_eq!(act, NativeAction::Navigate("example.com".into()));
        assert!(!state.omnibox.focused);

        state.omnibox.focus_with("termo");
        let act = key(&mut state, Key::Named(NamedKey::Enter), KeyCode::Enter, None, ModifiersState::ALT);
        assert_eq!(act, NativeAction::Navigate("termo".into()));
        assert!(!state.omnibox.focused);
    }

    #[test]
    fn ime_preedit_commit_and_disable_keep_indices_safe() {
        let mut state = ChromeState::default();
        state.omnibox.focus_with("ab");
        state.omnibox.end(false);
        key(&mut state, Key::Named(NamedKey::ArrowLeft), KeyCode::ArrowLeft, None, ModifiersState::empty());
        assert_eq!(state.on_ime_preedit("にほ"), NativeAction::Redraw);
        assert_eq!(state.omnibox.text, "ab");
        assert_eq!(state.omnibox.cursor, 1);
        assert_eq!(state.omnibox.display_text(), "aにほb");
        assert_eq!(state.on_ime_commit("日本"), NativeAction::Redraw);
        assert_eq!(state.omnibox.text, "a日本b");
        assert_eq!(state.omnibox.preedit, "");
        assert!(state.omnibox.text.is_char_boundary(state.omnibox.cursor));

        state.omnibox.focus_with("abc");
        assert_eq!(state.on_ime_preedit("x"), NativeAction::Redraw);
        assert_eq!(state.on_ime_disabled(), NativeAction::Redraw);
        assert_eq!(state.omnibox.preedit, "");
        assert_eq!(state.on_ime_disabled(), NativeAction::None);
        assert_eq!(state.on_ime_commit("ç"), NativeAction::Redraw);
        assert_eq!(state.omnibox.text, "ç");
        assert_eq!(state.on_ime_commit(""), NativeAction::None);
    }

    #[test]
    fn omnibox_double_click_selects_word() {
        let theme = Theme::vivaldi_dark();
        let mut state = ChromeState::default();
        state.omnibox.focus_with("hello world");
        let (w, h) = (1200.0, 800.0);
        let nav_r = Rect::new(0.0, theme.tabbar_h(), w, theme.toolbar_h());
        let tr = toolbar::omnibox_text_rect(nav_r, &state, &theme);
        let measure = |s: &str| s.chars().count() as f64 * 10.0;
        let (x, y) = (tr.x + 68.0, tr.y + tr.h / 2.0);
        let first = state.on_mouse_button_with(w, h, &theme, x, y, MouseButton::Left, ElementState::Pressed, &measure);
        assert_eq!(first, NativeAction::Redraw);
        assert!(!state.omnibox.has_selection());
        let second = state.on_mouse_button_with(w, h, &theme, x, y, MouseButton::Left, ElementState::Pressed, &measure);
        assert_eq!(second, NativeAction::Redraw);
        assert_eq!(state.omnibox.selected_text(), "world");
    }
}
