//! Native Rust UI foundation (`--native-ui` / `GODRI_NATIVE_UI=1` opt-in).
//! Keeps default WebView2 UI untouched until visual & feature parity is complete.

pub mod canvas;
pub mod icons;
pub mod menus;
pub mod settings;
pub mod sidebar;
pub mod startpage;
pub mod statusbar;
pub mod tabbar;
pub mod theme;
pub mod toolbar;
pub mod widgets;

use std::ffi::c_void;

use winit::event::{ElementState, MouseButton};
use winit::keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

use crate::engine::Bounds;
use crate::shortcut_keys::KeyPress;
use crate::state::TabView;
use canvas::{begin_frame, Fonts, GdiBackbuffer, Rect};
use theme::Theme;
use widgets::{ScrollState, TextInput};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelKind {
    Bookmarks,
    History,
    Downloads,
    Notes,
    Reading,
    Feeds,
    Ai,
    Settings,
}

impl PanelKind {
    pub const ALL: &'static [PanelKind] = &[
        PanelKind::Bookmarks,
        PanelKind::Downloads,
        PanelKind::History,
        PanelKind::Notes,
        PanelKind::Reading,
        PanelKind::Feeds,
        PanelKind::Ai,
        PanelKind::Settings,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PanelKind::Bookmarks => "Favoritos",
            PanelKind::History => "Histórico",
            PanelKind::Downloads => "Downloads",
            PanelKind::Notes => "Notas",
            PanelKind::Reading => "Leitura",
            PanelKind::Feeds => "Feeds",
            PanelKind::Ai => "IA",
            PanelKind::Settings => "Configurações",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChromeTab {
    pub id: u32,
    pub title: String,
    pub url: String,
    pub active: bool,
    pub loading: bool,
    pub pinned: bool,
    pub hibernated: bool,
    pub audible: bool,
    pub muted: bool,
    pub tiled: bool,
    pub private: bool,
    pub group: Option<String>,
    pub group_suggested: bool,
    pub workspace: String,
    pub zoom: f64,
    pub blocked: u32,
    pub engine: &'static str,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChromeSnapshot {
    pub tabs: Vec<ChromeTab>,
    pub active_id: Option<u32>,
    pub active_url: String,
    pub active_title: String,
    pub workspace: String,
    pub can_back: bool,
    pub can_forward: bool,
    pub loading: bool,
    pub hover: Option<String>,
    pub toast: Option<String>,
    pub maximized: bool,
    pub engine_label: &'static str,
    pub zoom_pct: u32,
    pub tiled: bool,
    pub blocked: u32,
    pub memory_mb: u64,
    pub workspaces: Vec<String>,
    pub bookmarks: Vec<(String, String)>,
    pub history: Vec<(String, String)>,
    pub downloads: Vec<(String, String)>,
    pub notes: Vec<(String, String)>,
    pub reading: Vec<(String, String)>,
    pub clock_hm: String,
    pub clock_date: String,
}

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

impl ChromeSnapshot {
    pub fn from_tabs(tabs: &[TabView], maximized: bool, toast: Option<String>) -> Self {
        let mut out = Vec::with_capacity(tabs.len());
        let (clock_hm, clock_date) = local_clock_strings();
        let mut s = Self {
            maximized,
            toast,
            zoom_pct: 100,
            engine_label: "Nativo",
            clock_hm,
            clock_date,
            ..Self::default()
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
}

#[derive(Clone, Debug, PartialEq)]
pub enum HitTarget {
    LogoMenu,
    WorkspaceBtn,
    Tab(u32),
    TabClose(u32),
    GroupNote(String),
    NewTab,
    TabListBtn,
    DragStrip,
    WinMin,
    WinMax,
    WinClose,
    Back,
    Forward,
    Reload,
    Omnibox,
    SuggestItem(usize),
    BlockerShield,
    SwapEngine,
    SiteActions,
    RailToggle(PanelKind),
    PanelClose,
    PanelItem(usize),
    StartSearch,
    SpeedDial(String),
    MenuItem(usize),
    ZoomMinus,
    ZoomReset,
    ZoomPlus,
    TileToggle,
    None,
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
    LayoutChanged,
    Redraw,
    None,
}

pub struct ChromeState {
    pub snap: ChromeSnapshot,
    pub omnibox: TextInput,
    pub hovered: HitTarget,
    pub active_panel: Option<PanelKind>,
    pub panel_scroll: ScrollState,
    pub open_menu: Option<menus::OpenMenu>,
    pub suggestions: Vec<String>,
    pub suggest_seq: u64,
    pub menu_selected: Option<usize>,
    pub blocker_mode: &'static str,
    pub last_click: Option<(std::time::Instant, HitTarget)>,
    pub https_only: bool,
    pub clear_on_close: bool,
    pub proxy_mode: usize,
    pub parallel_downloads: bool,
    pub ai_provider: usize,
    pub agent_mode: bool,
    pub mods: Vec<bool>,
}

impl Default for ChromeState {
    fn default() -> Self {
        Self {
            snap: ChromeSnapshot::default(),
            omnibox: TextInput::default(),
            hovered: HitTarget::None,
            active_panel: None,
            panel_scroll: ScrollState::default(),
            open_menu: None,
            suggestions: Vec::new(),
            suggest_seq: 0,
            menu_selected: None,
            blocker_mode: "ads",
            last_click: None,
            https_only: false,
            clear_on_close: false,
            proxy_mode: 0,
            parallel_downloads: true,
            ai_provider: 0,
            agent_mode: false,
            mods: vec![false; settings::MOD_NAMES.len()],
        }
    }
}

impl ChromeState {
    pub fn display_url(url: &str) -> &str {
        if url.starts_with("godri://start") || url == "about:blank" { "" } else { url }
    }

    pub fn sync_tabs(&mut self, tabs: &[TabView], maximized: bool, toast: Option<String>) {
        self.snap = ChromeSnapshot::from_tabs(tabs, maximized, toast);
        if !self.omnibox.focused {
            self.omnibox.text = Self::display_url(&self.snap.active_url).to_string();
            self.omnibox.select_all = false;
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
        let side_r = Rect::new(0.0, nav_r.bottom(), theme.rail_w() + sidebar::panel_width(self), sb_top - nav_r.bottom());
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
            self.omnibox.blur_with(Self::display_url(&self.snap.active_url));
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
            HitTarget::Omnibox | HitTarget::StartSearch => {
                self.omnibox.focus_with(Self::display_url(&self.snap.active_url));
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
                NativeAction::LayoutChanged
            }
            HitTarget::PanelClose => {
                self.active_panel = None;
                NativeAction::LayoutChanged
            }
            HitTarget::PanelItem(idx) => {
                if self.active_panel == Some(PanelKind::Settings) {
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
            (true, false, false, "t") => NativeAction::NewTab(None),
            (true, false, false, "w") => self.snap.active_id.map_or(NativeAction::None, NativeAction::CloseTab),
            (true, false, false, "l") | (false, false, false, "F6") => {
                self.omnibox.focus_with(Self::display_url(&self.snap.active_url));
                NativeAction::FocusOmnibox
            }
            (true, false, _, "r") | (false, false, false, "F5") => NativeAction::Reload,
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
        let (ctrl, alt, shift) = (mods.control_key(), mods.alt_key(), mods.shift_key());
        if ctrl || alt || matches!(logical, Key::Named(NamedKey::F5 | NamedKey::F6)) {
            if self.omnibox.focused && ctrl {
                match physical {
                    PhysicalKey::Code(KeyCode::KeyA) => {
                        self.omnibox.select_all = true;
                        return NativeAction::Redraw;
                    }
                    PhysicalKey::Code(KeyCode::KeyC) => {
                        let _ = crate::clipboard::set_text(&self.omnibox.text);
                        return NativeAction::None;
                    }
                    PhysicalKey::Code(KeyCode::KeyV) => {
                        if let Some(clip) = crate::clipboard::get_text() {
                            self.omnibox.push_str(&clip);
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
            return NativeAction::None;
        }
        match logical {
            Key::Named(NamedKey::Enter) => {
                let q = self.omnibox.text.trim().to_string();
                self.omnibox.focused = false;
                self.omnibox.select_all = false;
                self.suggestions.clear();
                if q.is_empty() { NativeAction::Redraw } else { NativeAction::Navigate(q) }
            }
            Key::Named(NamedKey::Escape) => {
                self.omnibox.blur_with(Self::display_url(&self.snap.active_url));
                self.suggestions.clear();
                NativeAction::Redraw
            }
            Key::Named(NamedKey::Backspace) => {
                self.omnibox.backspace();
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
    painted_once: bool,
}

impl Drop for NativeChrome {
    fn drop(&mut self) {
        self.backbuffer = None;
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
        Ok(Self {
            hwnd,
            px_size: (size.width, size.height),
            scale,
            cursor_xy: (0.0, 0.0),
            modifiers: ModifiersState::empty(),
            theme: Theme::from_settings(settings),
            state: ChromeState::default(),
            fonts: Fonts::create(scale),
            backbuffer: None,
            painted_once: false,
        })
    }

    pub fn logical_size(&self) -> (f64, f64) {
        (self.px_size.0 as f64 / self.scale, self.px_size.1 as f64 / self.scale)
    }

    pub fn content_bounds(&self) -> Bounds {
        let (w, h) = self.logical_size();
        self.state.content_bounds(w, h, &self.theme)
    }

    pub fn resize(&mut self, px_w: u32, px_h: u32, scale: f64) {
        self.px_size = (px_w, px_h);
        if (self.scale - scale).abs() > 0.01 {
            self.scale = scale;
            self.fonts.destroy();
            self.fonts = Fonts::create(scale);
        }
        self.backbuffer = None;
    }

    pub fn set_cursor(&mut self, px_x: f64, px_y: f64) -> bool {
        let (x, y) = (px_x / self.scale, px_y / self.scale);
        self.cursor_xy = (x, y);
        let (w, h) = self.logical_size();
        self.state.on_cursor_move(w, h, &self.theme, x, y)
    }

    pub fn mouse_button(&mut self, button: MouseButton, state: ElementState) -> NativeAction {
        let (w, h) = self.logical_size();
        self.state.on_mouse_button(w, h, &self.theme, self.cursor_xy.0, self.cursor_xy.1, button, state)
    }

    pub fn paint(&mut self) {
        let px_w = self.px_size.0.max(1) as i32;
        let px_h = self.px_size.1.max(1) as i32;
        let (lw, lh) = self.logical_size();
        let theme = &self.theme;
        let state = &self.state;
        begin_frame(self.hwnd, px_w, px_h, self.scale, &self.fonts, &mut self.backbuffer, |c| {
            c.fill_rect(Rect::new(0.0, 0.0, lw, lh), theme.bg0);
            let tb_r = Rect::new(0.0, 0.0, lw, theme.tabbar_h());
            tabbar::draw(c, tb_r, state, theme);
            let nav_r = Rect::new(0.0, tb_r.bottom(), lw, theme.toolbar_h());
            toolbar::draw(c, nav_r, state, theme);
            let sb_top = (lh - theme.statusbar_h()).max(nav_r.bottom());
            let sb_r = Rect::new(0.0, sb_top, lw, theme.statusbar_h());
            let side_r = Rect::new(0.0, nav_r.bottom(), theme.rail_w() + sidebar::panel_width(state), sb_top - nav_r.bottom());
            sidebar::draw(c, side_r, state, theme);
            let cb = state.content_bounds(lw, lh, theme);
            let cr = Rect::new(cb.x, cb.y, cb.width, cb.height);
            if state.snap.active_url.starts_with("godri://") {
                startpage::draw(c, cr, state, theme);
            } else {
                c.fill_rect(cr, theme.bg1);
            }
            statusbar::draw(c, sb_r, state, theme);
            toolbar::draw_suggestions(c, nav_r, state, theme);
            if let Some(menu) = &state.open_menu {
                menus::draw(c, menu, state, theme);
            }
        });
        if !self.painted_once {
            self.painted_once = true;
            crate::startup_trace::mark("first paint done");
        }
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
}
