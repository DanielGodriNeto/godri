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
    /// Back to the default zoom from settings; the host resolves the level.
    ZoomReset,
    WinMin,
    WinMax,
    WinClose,
    DragWindow,
    ToggleMaximize,
    FocusOmnibox,
    /// One find-in-page step on the active tab; `clear` drops the highlight.
    Find { text: String, backwards: bool, clear: bool },
    /// Esc in the find bar: clears the highlight and gives the keyboard back to the page.
    FindEnd,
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

/// Where the keyboard belongs: in the interface, or in the page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeyboardHome {
    #[default]
    Page,
    Ui,
}

/// The layers that can take the keyboard, read once an action has run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Layers {
    /// The address bar has the focus.
    pub address: bool,
    pub find: bool,
    pub palette: bool,
    /// A menu or a permission prompt.
    pub other: bool,
}

/// The one rule for the keyboard: any open layer keeps it in the interface.
pub fn keyboard_home(layers: Layers) -> KeyboardHome {
    if layers.address || layers.find || layers.palette || layers.other {
        KeyboardHome::Ui
    } else {
        KeyboardHome::Page
    }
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
    pub(crate) parts: slices::Parts,
    /// Regions of the last window key: paint, clicks and the page share them.
    pub(super) layout: layout::Cache,
 pub(super) shell: layout::Shell,
    /// Window scale factor, so region edges land on physical pixels.
    pub(super) scale: f64,
    pub(super) drafts: drafts::Drafts,
    /// Where the keyboard went after the last action.
    pub(super) keyboard: KeyboardHome,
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
            keyboard: KeyboardHome::Page,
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
    /// Which layers are open right now.
    pub fn layers(&self) -> Layers {
        Layers {
            address: self.omnibox.focused,
            find: self.parts.findbar.own.open,
            palette: self.parts.palette.own.open,
            other: self.open_menu.is_some() || self.permission_prompt.is_some(),
        }
    }

    /// Applies the keyboard rule after an action. Returns the home only when its owner changes:
    /// to the interface when a layer opens, back to the page when the last layer closes.
    /// Repeated actions return None, so the window is not refocused on every key.
    pub(crate) fn keyboard_move(&mut self) -> Option<KeyboardHome> {
        let home = keyboard_home(self.layers());
        let before = std::mem::replace(&mut self.keyboard, home);
        (before != home).then_some(home)
    }

    /// The page took the keyboard by itself (a click in it, or the window came back to the page).
    /// The stored owner is the page now, so the next layer action moves the keyboard again.
    pub fn page_has_keyboard(&mut self) {
        self.keyboard = KeyboardHome::Page;
    }

    /// True when the point is inside the page rectangle (where the web content draws).
    pub fn in_page(&self, width: f64, height: f64, theme: &Theme, x: f64, y: f64) -> bool {
        let page = self.content_bounds(width, height, theme);
        x >= page.x && x < page.x + page.width && y >= page.y && y < page.y + page.height
    }

    /// True when a press lands on the page itself. A menu, the address suggestions or a control drawn over the page keep the owner.
    pub fn pointer_on_page(&self, width: f64, height: f64, theme: &Theme, x: f64, y: f64) -> bool {
        self.in_page(width, height, theme, x, y) && self.hit_test(width, height, theme, x, y) == HitTarget::None
    }

    /// A left press inside the page gives the page the keyboard. Servo sends no focus event, so this takes its place.
    pub fn pointer_pressed(&mut self, in_page: bool, button: MouseButton, pressed: bool) {
        if pressed && button == MouseButton::Left && in_page {
            self.page_has_keyboard();
        }
    }

    pub fn display_url(url: &str) -> &str {
        godri_chrome::ChromeState::display_url(url)
    }

    pub fn apply_snapshot(&mut self, snap: ChromeSnapshot) {
        let switched = snap.active_id != self.snap.active_id;
        let private_changed = snap.active_private != self.snap.active_private;
        let was_focused = self.omnibox.focused;
        if switched {
            self.stash_draft();
        }
        self.snap = snap;
        if switched && private_changed {
            // A find query typed in a private tab never reaches a normal one (and the reverse).
            let own = &mut self.parts.findbar.own;
            own.query.clear();
            own.count = None;
            own.all = false;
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

    /// Focuses the address bar, bringing back the draft kept for this tab, if there is one.
    pub(super) fn focus_address(&mut self) {
        if let Some(draft) = self.snap.active_id.and_then(|id| self.drafts.take(id)) {
            self.omnibox = draft;
            self.omnibox.focused = true;
            // The restored draft is selected, so typing replaces it.
            self.omnibox.select_all();
            return;
        }
        let url = Self::display_url(&self.snap.active_url).to_owned();
        self.omnibox.focus_with(&url);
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

    /// The one geometry of the window, computed once per change of its key.
    pub(super) fn regions(&self, width: f64, height: f64, theme: &Theme) -> layout::Layout {
        self.layout.get(layout::LayoutKey {
            width,
            height,
            scale: self.scale,
            compact: theme.compact,
            drawer_w: sidebar::panel_width(self),
            shell: self.shell,
            inset_top: if self.parts.findbar.own.open { super::findbar::BAND_H } else { 0.0 },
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
    fn a_find_query_never_crosses_from_a_private_tab_to_a_normal_one() {
        let mut state = ChromeState::default();
        state.apply_snapshot(snapshot_from_tabs(&[test_tab(1, true, false)], false, None));
        state.apply_snapshot(snapshot_from_tabs(&[test_tab(2, true, true)], false, None));
        state.parts.findbar.own.query = "segredo".into();
        state.apply_snapshot(snapshot_from_tabs(&[test_tab(1, true, false)], false, None));
        assert!(state.parts.findbar.own.query.is_empty(), "the private query stayed behind");
    }

    #[test]
    fn snapshot_marks_active_normal_tab() {
        let tabs = vec![test_tab(1, false, true), test_tab(2, true, false)];
        let snap = snapshot_from_tabs(&tabs, false, None);
        assert!(!snap.active_private);
    }

    #[test]
    fn open_find_bar_gets_a_visible_band_over_the_page() {
        let theme = Theme::vivaldi_dark();
        let mut state = ChromeState::default();
        let closed = state.regions(1200.0, 800.0, &theme);
        assert_eq!(closed.banner.h, 0.0);
        state.parts.findbar.own.open = true;
        let open = state.regions(1200.0, 800.0, &theme);
        let bar = super::findbar::layout(open.banner, &state, &theme);
        let items = super::findbar::items(&bar);
        assert!(!items.is_empty(), "open find bar has no controls");
        assert!(items.iter().all(|i| i.rect.h > 0.0), "find bar controls have no height");
        assert!(open.banner.h >= super::findbar::BAND_H - 0.5, "open find bar reserves no band");
        assert!(open.content.y > closed.content.y + 0.5, "page is not moved below the bar");
    }

    #[test]
    fn a_left_press_in_the_page_gives_the_page_the_keyboard() {
        let mut state = ChromeState::default();
        state.keyboard = KeyboardHome::Ui;
        state.pointer_pressed(false, MouseButton::Left, true);
        assert_eq!(state.keyboard, KeyboardHome::Ui, "a click outside the page keeps the owner");
        state.pointer_pressed(true, MouseButton::Right, true);
        assert_eq!(state.keyboard, KeyboardHome::Ui, "only a left press counts");
        state.pointer_pressed(true, MouseButton::Left, false);
        assert_eq!(state.keyboard, KeyboardHome::Ui, "only the press counts, not the release");
        state.pointer_pressed(true, MouseButton::Left, true);
        assert_eq!(state.keyboard, KeyboardHome::Page);
    }

    #[test]
    fn a_press_on_a_menu_or_suggestion_over_the_page_keeps_the_owner() {
        let theme = Theme::vivaldi_dark();
        let (w, h) = (1200.0, 800.0);
        let free = ChromeState::default();
        let page = free.content_bounds(w, h, &theme);
        let (cx, cy) = (page.x + page.width / 2.0, page.y + page.height / 2.0);
        assert!(free.pointer_on_page(w, h, &theme, cx, cy), "a free point of the page gives it the keyboard");

        let mut typing = ChromeState::default();
        typing.omnibox.focused = true;
        typing.omnibox.text = "rus".into();
        typing.suggestions = vec!["rust".into(), "ruby".into()];
        let (sx, sy) = (300.0, 42.0 + 40.0 + 4.0 + 4.0 + 15.0);
        assert!(typing.in_page(w, h, &theme, sx, sy), "the suggestion sits over the page");
        assert!(!typing.pointer_on_page(w, h, &theme, sx, sy), "a suggestion keeps the owner");

        let mut menu = ChromeState { shell: layout::Shell::V4, ..ChromeState::default() };
        menus::on_click(&mut menu, &HitTarget::LogoMenu, 0.0, 0.0, 800.0);
        let steps = 4.0;
        let over_menu = (0..(page.height / steps) as usize)
            .flat_map(|j| (0..(page.width / steps) as usize).map(move |i| (page.x + i as f64 * steps, page.y + j as f64 * steps)))
            .find(|&(x, y)| menu.hit_test(w, h, &theme, x, y) != HitTarget::None)
            .expect("the open menu reaches over the page");
        assert!(menu.in_page(w, h, &theme, over_menu.0, over_menu.1), "the menu point is inside the page rectangle");
        assert!(!menu.pointer_on_page(w, h, &theme, over_menu.0, over_menu.1), "a menu keeps the owner");
    }

    #[test]
    fn only_a_point_inside_the_page_rectangle_is_the_page() {
        let theme = Theme::vivaldi_dark();
        let mut state = ChromeState::default();
        let page = state.content_bounds(1000.0, 800.0, &theme);
        let inside = (page.x + page.width / 2.0, page.y + page.height / 2.0);
        assert!(state.in_page(1000.0, 800.0, &theme, inside.0, inside.1), "centre of the page");
        assert!(!state.in_page(1000.0, 800.0, &theme, 5.0, page.y + 5.0), "sidebar strip or left chrome");
        assert!(!state.in_page(1000.0, 800.0, &theme, inside.0, 2.0), "top chrome, tab and find strip");
        assert!(!state.in_page(1000.0, 800.0, &theme, 999.0, 799.0 + page.y), "below the page");
        state.keyboard = KeyboardHome::Ui;
        let outside = state.in_page(1000.0, 800.0, &theme, 2.0, 2.0);
        state.pointer_pressed(outside, MouseButton::Left, true);
        assert_eq!(state.keyboard, KeyboardHome::Ui, "a click on the find count keeps the owner");
    }
}
