//! Pure chrome state: snapshot, hit targets, text input and tab operations.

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
    pub feeds: Vec<(String, String)>,
    pub ai: Vec<(String, String)>,
    pub clock_hm: String,
    pub clock_date: String,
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

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextInput {
    pub focused: bool,
    pub text: String,
    pub select_all: bool,
}

impl TextInput {
    pub fn focus_with(&mut self, value: &str) {
        self.focused = true;
        self.text = value.to_string();
        self.select_all = !self.text.is_empty();
    }

    pub fn blur_with(&mut self, value: &str) {
        self.focused = false;
        self.select_all = false;
        self.text = value.to_string();
    }

    pub fn push_str(&mut self, s: &str) {
        if self.select_all {
            self.text.clear();
            self.select_all = false;
        }
        for ch in s.chars().filter(|c| !c.is_control()) {
            self.text.push(ch);
        }
    }

    pub fn backspace(&mut self) {
        if self.select_all {
            self.text.clear();
            self.select_all = false;
        } else {
            self.text.pop();
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScrollState {
    pub offset: f64,
    pub max_scroll: f64,
}

impl ScrollState {
    pub fn scroll_by(&mut self, delta: f64) {
        self.offset = (self.offset + delta).clamp(0.0, self.max_scroll.max(0.0));
    }

    pub fn set_bounds(&mut self, content_h: f64, viewport_h: f64) {
        self.max_scroll = (content_h - viewport_h).max(0.0);
        self.offset = self.offset.clamp(0.0, self.max_scroll);
    }
}

#[derive(Clone, Debug)]
pub struct ChromeState {
    pub snap: ChromeSnapshot,
    pub omnibox: TextInput,
    pub hovered: HitTarget,
    pub suggestions: Vec<String>,
    pub blocker_mode: &'static str,
}

impl Default for ChromeState {
    fn default() -> Self {
        Self {
            snap: ChromeSnapshot::default(),
            omnibox: TextInput::default(),
            hovered: HitTarget::None,
            suggestions: Vec::new(),
            blocker_mode: "ads",
        }
    }
}

impl ChromeState {
    pub fn display_url(url: &str) -> &str {
        if url.starts_with("godri://start") || url == "about:blank" { "" } else { url }
    }

    /// Opens a tab and makes it active. Pure chrome state, used headless and in tests.
    pub fn open_tab(&mut self, title: &str) -> u32 {
        let id = self.snap.tabs.iter().map(|t| t.id).max().unwrap_or(0).saturating_add(1);
        let url = format!("https://example.com/{id}");
        for tab in &mut self.snap.tabs {
            tab.active = false;
        }
        let workspace = if self.snap.workspace.is_empty() { "Geral".to_string() } else { self.snap.workspace.clone() };
        self.snap.tabs.push(ChromeTab {
            id,
            title: title.to_string(),
            url: url.clone(),
            active: true,
            loading: false,
            pinned: false,
            hibernated: false,
            audible: false,
            muted: false,
            tiled: false,
            private: false,
            group: None,
            group_suggested: false,
            workspace,
            zoom: 1.0,
            blocked: 0,
            engine: "servo",
        });
        self.snap.active_id = Some(id);
        self.snap.active_url = url;
        self.snap.active_title = title.to_string();
        if self.snap.workspace.is_empty() {
            self.snap.workspace = "Geral".into();
        }
        id
    }

    /// Switches the active tab by id, updating the active snapshot fields.
    pub fn switch_tab(&mut self, id: u32) -> bool {
        let Some(idx) = self.snap.tabs.iter().position(|t| t.id == id) else {
            return false;
        };
        for tab in &mut self.snap.tabs {
            tab.active = tab.id == id;
        }
        let tab = &self.snap.tabs[idx];
        self.snap.active_id = Some(tab.id);
        self.snap.active_url = tab.url.clone();
        self.snap.active_title = tab.title.clone();
        if !tab.workspace.is_empty() {
            self.snap.workspace = tab.workspace.clone();
        }
        true
    }

    /// Closes a tab by id; closing the active tab activates a neighbour.
    pub fn close_tab(&mut self, id: u32) -> bool {
        let Some(idx) = self.snap.tabs.iter().position(|t| t.id == id) else {
            return false;
        };
        let was_active = self.snap.tabs[idx].active;
        self.snap.tabs.remove(idx);
        if was_active {
            let next_id = self.snap.tabs.get(idx).or_else(|| self.snap.tabs.last()).map(|t| t.id);
            if let Some(next_id) = next_id {
                self.switch_tab(next_id);
            } else {
                self.snap.active_id = None;
                self.snap.active_url.clear();
                self.snap.active_title.clear();
            }
        }
        true
    }
}
