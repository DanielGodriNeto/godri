//! Chrome state, actions, snapshot building, geometry and hit test.

use super::*;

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
            s.active_private = t.private;
            s.workspace = t.workspace.clone();
            s.can_back = t.can_back;
            s.can_forward = t.can_forward;
            s.loading = t.loading;
            s.ui.security = godri_chrome::contract::page_security(&t.url);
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
    NewPrivateTab,
    Bookmark,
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
    TogglePanel(godri_chrome::state::PanelKind),
    Redraw,
    PermissionAnswer { id: u64, allow: bool, remember: bool },
    /// F6 while a request is up: the keyboard goes to it.
    FocusPermission,
    None,
}

pub struct ChromeState {
    pub chrome: godri_chrome::ChromeState,
    pub active_panel: Option<PanelKind>,
    pub panel_scroll: ScrollState,
    pub open_menu: Option<menus::OpenMenu>,
    /// The active tab's permission request.
    pub permission_prompt: Option<crate::permissions::Prompt>,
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
    /// State and stored layout of every slice listed in `slices`.
    pub(super) parts: slices::Parts,
    /// Regions of the last window key: paint, clicks and the page share them.
    pub(super) layout: layout::Cache,
    pub(super) shell: layout::Shell,
    pub tabs: layout::TabsPosition,
    /// Window scale factor, so region edges land on physical pixels.
    pub(super) scale: f64,
    pub(super) drafts: drafts::Drafts,
    /// The active tab changed under a focused address bar: the window must
    /// cancel the system composition.
    pub ime_reset: bool,
    /// Drops composition events that belong to the previous tab.
    pub(super) ime_stale: bool,
}

impl Default for ChromeState {
    fn default() -> Self {
        Self {
            chrome: godri_chrome::ChromeState::default(),
            active_panel: None,
            panel_scroll: ScrollState::default(),
            open_menu: None,
            permission_prompt: None,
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
            parts: slices::Parts::default(),
            layout: layout::Cache::default(),
            scale: 1.0,
            shell: layout::Shell::default(),
            tabs: layout::TabsPosition::Top,
            drafts: drafts::Drafts::default(),
            ime_reset: false,
            ime_stale: false,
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
        let reveal = switched || snap.tabs.len() != self.snap.tabs.len();
        let was_focused = self.omnibox.focused;
        if switched {
            self.stash_draft();
        }
        self.snap = snap;
        if reveal {
            self.chrome.tab_reveal = true;
        }
        self.parts.mark_stale();
        self.drafts.retain_live(&self.chrome.snap.tabs);
        let url = Self::display_url(&self.snap.active_url).to_string();
        if !switched {
            if !was_focused {
                self.omnibox.set_text(&url);
            }
            return;
        }
        // Text typed for one tab must never reach (or be suggested in) another one.
        self.suggestions.clear();
        self.suggest_seq += 1;
        if let Some(draft) = self.snap.active_id.and_then(|id| self.drafts.take(id)) {
            self.omnibox = draft;
        } else if !was_focused {
            self.omnibox.set_text(&url);
        } else if url.is_empty() {
            self.omnibox.focus_with("");
        } else {
            self.omnibox.blur_with(&url);
        }
        self.ime_reset = was_focused || self.omnibox.focused;
        self.ime_stale = was_focused;
    }

    /// Keeps what was typed in the active tab before another one takes its place.
    pub(super) fn stash_draft(&mut self) {
        let Some(tab) = self.snap.active_id else { return };
        let url = &self.chrome.snap.active_url;
        if self.chrome.omnibox.focused && self.chrome.omnibox.text != Self::display_url(url) {
            self.drafts.save(tab, url, &self.chrome.omnibox);
        }
    }

    #[allow(dead_code)]
    pub fn sync_tabs(&mut self, tabs: &[TabView], maximized: bool, toast: Option<String>) {
        let snap = snapshot_from_tabs(tabs, maximized, toast);
        self.apply_snapshot(snap);
    }

    /// Sets the tab position. Returns `true` when it changed.
    pub fn set_tabs_position(&mut self, tabs: layout::TabsPosition) -> bool {
        if self.tabs == tabs {
            return false;
        }
        self.tabs = tabs;
        self.tab_reveal = true;
        self.parts.mark_stale();
        true
    }

    pub fn tab_column(&self, width: f64, height: f64, theme: &Theme) -> Option<Rect> {
        if self.shell != layout::Shell::V4 {
            return None;
        }
        let r = self.regions(width, height, theme).tabs;
        godri_chrome::tabbar::v4::accepts_wheel(r).then_some(r)
    }

    /// The one geometry of the window, computed once per change of its key.
    pub(super) fn regions(&self, width: f64, height: f64, theme: &Theme) -> layout::Layout {
        self.layout.get(layout::LayoutKey {
            width,
            height,
            scale: self.scale,
            compact: theme.compact,
            drawer_w: sidebar::panel_width(self),
            shell: self.shell,
            tabs: self.tabs,
            ..layout::LayoutKey::default()
        })
    }

    pub fn sidebar_rect(&self, width: f64, height: f64, theme: &Theme) -> Rect {
        let regions = self.regions(width, height, theme);
        match self.shell {
            layout::Shell::Classic => regions.sidebar(),
            layout::Shell::V4 => shell_v4::panel_side(&regions, theme),
        }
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
        let regions = self.regions(width, height, theme);
        let page = match self.shell {
            layout::Shell::Classic => regions.content,
            layout::Shell::V4 => shell_v4::page(&regions),
        };
        Bounds { x: page.x, y: page.y, width: page.w, height: page.h }
    }

    pub fn hit_test(&self, width: f64, height: f64, theme: &Theme, x: f64, y: f64) -> HitTarget {
        if let Some(menu) = &self.open_menu {
            let hit = menus::hit_test(menu, x, y);
            if hit != HitTarget::None {
                return hit;
            }
        }
        let part = self.parts.hit(x, y);
        if part != HitTarget::None {
            return part;
        }
        let regions = self.regions(width, height, theme);
        if self.shell == layout::Shell::V4 {
            let hit = shell_v4::hit_test(self, &regions, theme, x, y);
            if hit != HitTarget::None {
                return hit;
            }
            let cb = self.content_bounds(width, height, theme);
            let cr = Rect::new(cb.x, cb.y, cb.width, cb.height);
            return if self.snap.active_url.starts_with("godri://") {
                startpage::hit_test(cr, self, theme, x, y)
            } else {
                HitTarget::None
            };
        }
        let tb_r = regions.titlebar;
        if tb_r.contains(x, y) {
            return tabbar::hit_test(tb_r, self, theme, x, y);
        }
        let nav_r = regions.toolbar;
        if y >= nav_r.y {
            let hit = toolbar::hit_test(nav_r, self, theme, x, y);
            if hit != HitTarget::None {
                return hit;
            }
        }
        if nav_r.contains(x, y) {
            return HitTarget::None;
        }
        let sb_r = regions.statusbar;
        if sb_r.contains(x, y) {
            return statusbar::hit_test(sb_r, self, theme, x, y);
        }
        let side_r = regions.sidebar();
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
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_tab(id: u32, active: bool, private: bool) -> TabView {
        TabView {
            id,
            url: format!("https://site{id}.example/"),
            title: format!("Tab {id}"),
            engine: "servo",
            active,
            pinned: false,
            hibernated: false,
            loading: false,
            group: None,
            group_suggested: false,
            group_why: Vec::new(),
            workspace: "Geral".into(),
            zoom: 1.0,
            agent: false,
            private,
            reader: false,
            tiled: false,
            tab_mb: None,
            hover_url: None,
            can_back: true,
            can_forward: false,
            audible: false,
            muted: false,
            blocked: 0,
            agent_waiting: None,
            agent_waiting_by: None,
        }
    }

    #[test]
    fn snapshot_marks_active_private_tab() {
        let tabs = vec![test_tab(1, false, false), test_tab(2, true, true)];
        let snap = snapshot_from_tabs(&tabs, false, None);
        assert!(snap.active_private);
    }

    #[test]
    fn snapshot_marks_active_normal_tab() {
        let tabs = vec![test_tab(1, false, true), test_tab(2, true, false)];
        let snap = snapshot_from_tabs(&tabs, false, None);
        assert!(!snap.active_private);
    }

    #[test]
    fn snapshot_sets_ui_security_for_active_tab() {
        use godri_chrome::contract::Security;

        let mut http = test_tab(1, true, false);
        http.url = "http://example.com/".into();
        assert_eq!(snapshot_from_tabs(&[http.clone()], false, None).ui.security, Security::Insecure);

        let mut http_loading = http.clone();
        http_loading.loading = true;
        // HTTP stays insecure while loading; only the indicator shape changes (chrome test).
        assert_eq!(snapshot_from_tabs(&[http_loading], false, None).ui.security, Security::Insecure);

        let https = test_tab(2, true, false);
        assert_eq!(snapshot_from_tabs(&[https.clone()], false, None).ui.security, Security::Unknown);

        let mut local = test_tab(3, true, false);
        local.url = "http://localhost:3000/".into();
        assert_eq!(snapshot_from_tabs(&[local], false, None).ui.security, Security::Unknown);

        let mut empty = test_tab(4, true, false);
        empty.url = String::new();
        assert_eq!(snapshot_from_tabs(&[empty], false, None).ui.security, Security::Unknown);

        let mut tab1 = http;
        let mut tab2 = https;
        tab1.active = true;
        tab2.active = false;
        assert_eq!(snapshot_from_tabs(&[tab1.clone(), tab2.clone()], false, None).ui.security, Security::Insecure);
        tab1.active = false;
        tab2.active = true;
        assert_eq!(snapshot_from_tabs(&[tab1, tab2], false, None).ui.security, Security::Unknown);
    }

    #[test]
    fn set_tabs_position_recomputes_layout_once() {
        let theme = Theme::vivaldi_dark();
        let mut state = ChromeState {
            shell: layout::Shell::V4,
            tabs: layout::TabsPosition::Top,
            ..Default::default()
        };
        let top = state.regions(1280.0, 800.0, &theme);
        assert_eq!(state.layout.computed.get(), 1);
        assert!(state.set_tabs_position(layout::TabsPosition::Left));
        let left = state.regions(1280.0, 800.0, &theme);
        assert_eq!(state.layout.computed.get(), 2);
        assert_ne!(left.tabs, top.tabs);
        assert_ne!(left.content, top.content);
        assert_eq!(state.regions(1280.0, 800.0, &theme), left);
        assert_eq!(state.layout.computed.get(), 2);
    }
}
