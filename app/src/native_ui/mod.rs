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
mod keys;
mod view;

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

#[cfg(test)]
mod tests;
