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
    /// The active tab is a private tab (the profile chip says "Privada").
    pub active_private: bool,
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
    pub ui: crate::contract::UiSnapshot,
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
    /// A numbered part of a slice (see `Slot`); the slice defines the meaning of the index.
    Part(Slot, u32),
    None,
}

/// Owner of a `HitTarget::Part`. One variant per slice, so new slices do not edit this enum.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Tabs,
    Toolbar,
    HoverCard,
    Menus,
    Palette,
    FindBar,
    Drawer,
    Notes,
    Feeds,
    Permission,
    SitePanel,
    Private,
    Notice,
    AgentMesa,
    AgentBar,
    ErrorPage,
    FirstRun,
    Reader,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextInput {
    pub focused: bool,
    pub text: String,
    /// Byte index into `text`, always on a grapheme-cluster boundary.
    pub cursor: usize,
    /// Selection anchor (byte index); equal to `cursor` means no selection.
    pub anchor: usize,
    /// Horizontal scroll offset in logical pixels.
    pub scroll_x: f64,
    /// IME composition text shown at the cursor but not part of `text` yet.
    pub preedit: String,
}

fn is_extend(c: char) -> bool {
    matches!(c as u32,
        0x0300..=0x036F | 0x0483..=0x0489 | 0x0591..=0x05BD | 0x05BF | 0x05C1..=0x05C2 |
        0x0610..=0x061A | 0x064B..=0x065F | 0x0670 | 0x06D6..=0x06ED | 0x0711 | 0x0730..=0x074A |
        0x07A6..=0x07F3 | 0x0816..=0x082D | 0x0859..=0x085B | 0x08D3..=0x0903 | 0x093A..=0x094F |
        0x0951..=0x0957 | 0x0962..=0x0963 | 0x0981..=0x0983 | 0x09BC | 0x09BE..=0x09C4 |
        0x09C7..=0x09C8 | 0x09CB..=0x09CD | 0x0A01..=0x0A03 | 0x0A3C | 0x0A3E..=0x0A4D |
        0x0ABC | 0x0ABE..=0x0ACD | 0x0B3C | 0x0B3E..=0x0B4D | 0x0BBE..=0x0BCD |
        0x0C3E..=0x0C4D | 0x0CBE..=0x0CD4 | 0x0D3E..=0x0D4D | 0x0DCA | 0x0DCF..=0x0DD4 |
        0x0DD6 | 0x0DDF | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x200D | 0x20D0..=0x20FF |
        0x302A..=0x302F | 0x3099..=0x309A | 0xFE00..=0xFE0F | 0xFE20..=0xFE2F |
        0xE0100..=0xE01EF | 0x1F3FB..=0x1F3FF | 0xE0020..=0xE007F)
}

fn is_regional(c: char) -> bool {
    matches!(c as u32, 0x1F1E6..=0x1F1FF)
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Next grapheme boundary after `i` (byte index already on a boundary).
fn next_cluster(s: &str, i: usize) -> usize {
    if i >= s.len() {
        return s.len();
    }
    let mut chars = s[i..].char_indices();
    let Some((_, first)) = chars.next() else { return s.len() };
    if first == '\r' && s[i + 1..].starts_with('\n') {
        return i + 2;
    }
    let mut end = i + first.len_utf8();
    let mut ri = usize::from(is_regional(first));
    let mut zwj = first == '\u{200d}';
    for (off, c) in chars {
        let next_end = i + off + c.len_utf8();
        if is_extend(c) {
            end = next_end;
            zwj = c == '\u{200d}';
        } else if zwj {
            end = next_end;
            zwj = c == '\u{200d}';
            if is_regional(c) {
                ri += 1;
            }
        } else if ri == 1 && is_regional(c) {
            end = next_end;
            ri += 1;
        } else {
            break;
        }
    }
    end
}

/// Previous grapheme boundary before `i`.
fn prev_cluster(s: &str, i: usize) -> usize {
    let mut start = 0;
    while start < i {
        let next = next_cluster(s, start);
        if next >= i {
            return start;
        }
        start = next;
    }
    start
}

/// Floors `i` onto a char boundary at or below it.
fn floor_boundary(s: &str, mut i: usize) -> usize {
    i = i.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

impl TextInput {
    pub fn focus_with(&mut self, value: &str) {
        self.focused = true;
        self.set_text(value);
        self.anchor = 0;
    }

    pub fn blur_with(&mut self, value: &str) {
        self.focused = false;
        self.set_text(value);
    }

    pub fn set_text(&mut self, value: &str) {
        self.text.clear();
        self.text.push_str(value);
        self.cursor = self.text.len();
        self.anchor = self.cursor;
        self.scroll_x = 0.0;
        self.preedit.clear();
    }

    fn clamp_indices(&mut self) {
        self.cursor = floor_boundary(&self.text, self.cursor);
        self.anchor = floor_boundary(&self.text, self.anchor);
    }

    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.cursor = self.text.len();
    }

    pub fn selection(&self) -> Option<(usize, usize)> {
        let (a, b) = (
            floor_boundary(&self.text, self.anchor),
            floor_boundary(&self.text, self.cursor),
        );
        if a == b {
            None
        } else if a < b {
            Some((a, b))
        } else {
            Some((b, a))
        }
    }

    pub fn has_selection(&self) -> bool {
        self.selection().is_some()
    }

    pub fn selected_text(&self) -> &str {
        match self.selection() {
            Some((a, b)) => &self.text[a..b],
            None => "",
        }
    }

    /// Inserts printable text at the caret, replacing any selection.
    pub fn insert(&mut self, s: &str) {
        let clean: String = s.chars().filter(|c| !c.is_control()).collect();
        if clean.is_empty() {
            return;
        }
        self.delete_selection();
        self.clamp_indices();
        let at = self.cursor;
        self.text.insert_str(at, &clean);
        self.cursor = at + clean.len();
        self.anchor = self.cursor;
        self.preedit.clear();
    }

    /// Backsoft-compatible alias used by the older call sites.
    pub fn push_str(&mut self, s: &str) {
        self.insert(s);
    }

    pub fn delete_selection(&mut self) -> bool {
        let Some((a, b)) = self.selection() else {
            return false;
        };
        self.text.replace_range(a..b, "");
        self.cursor = a;
        self.anchor = a;
        true
    }

    pub fn backspace(&mut self) {
        if self.delete_selection() {
            return;
        }
        self.clamp_indices();
        if self.cursor == 0 {
            return;
        }
        let prev = prev_cluster(&self.text, self.cursor);
        self.text.replace_range(prev..self.cursor, "");
        self.cursor = prev;
        self.anchor = prev;
    }

    pub fn delete(&mut self) {
        if self.delete_selection() {
            return;
        }
        self.clamp_indices();
        if self.cursor >= self.text.len() {
            return;
        }
        let next = next_cluster(&self.text, self.cursor);
        self.text.replace_range(self.cursor..next, "");
        self.anchor = self.cursor;
    }

    fn collapse_or_step(&self, shift: bool, forward: bool) -> (usize, usize) {
        let sel = self.selection();
        if !shift {
            let target = match sel {
                Some((a, b)) => if forward { b } else { a },
                None => {
                    if forward {
                        if self.cursor >= self.text.len() { self.text.len() } else { next_cluster(&self.text, self.cursor) }
                    } else if self.cursor == 0 {
                        0
                    } else {
                        prev_cluster(&self.text, self.cursor)
                    }
                }
            };
            return (target, target);
        }
        let target = if forward {
            if self.cursor >= self.text.len() { self.text.len() } else { next_cluster(&self.text, self.cursor) }
        } else if self.cursor == 0 {
            0
        } else {
            prev_cluster(&self.text, self.cursor)
        };
        (target, self.anchor)
    }

    pub fn move_left(&mut self, shift: bool) {
        self.clamp_indices();
        let (cursor, anchor) = self.collapse_or_step(shift, false);
        self.cursor = cursor;
        self.anchor = anchor;
    }

    pub fn move_right(&mut self, shift: bool) {
        self.clamp_indices();
        let (cursor, anchor) = self.collapse_or_step(shift, true);
        self.cursor = cursor;
        self.anchor = anchor;
    }

    pub fn home(&mut self, shift: bool) {
        self.clamp_indices();
        self.cursor = 0;
        if !shift {
            self.anchor = 0;
        }
    }

    pub fn end(&mut self, shift: bool) {
        self.clamp_indices();
        self.cursor = self.text.len();
        if !shift {
            self.anchor = self.cursor;
        }
    }

    /// Selects the word/punctuation run around `byte` (double-click).
    pub fn select_word_at(&mut self, byte: usize) {
        self.clamp_indices();
        let idx = floor_boundary(&self.text, byte.min(self.text.len()));
        if self.text.is_empty() {
            self.cursor = idx;
            self.anchor = idx;
            return;
        }
        let click_idx = if idx < self.text.len() {
            idx
        } else {
            prev_cluster(&self.text, idx)
        };
        let ch = self.text[click_idx..].chars().next().unwrap_or(' ');
        if ch.is_whitespace() {
            self.cursor = idx;
            self.anchor = idx;
            return;
        }
        let word = is_word_char(ch);
        let mut start = click_idx;
        while start > 0 {
            let p = prev_cluster(&self.text, start);
            let c = self.text[p..].chars().next().unwrap_or(' ');
            if c.is_whitespace() || is_word_char(c) != word {
                break;
            }
            start = p;
        }
        let mut end = next_cluster(&self.text, click_idx);
        while end < self.text.len() {
            let c = self.text[end..].chars().next().unwrap_or(' ');
            if c.is_whitespace() || is_word_char(c) != word {
                break;
            }
            end = next_cluster(&self.text, end);
        }
        self.anchor = start;
        self.cursor = end;
    }

    pub fn set_preedit(&mut self, text: &str) {
        self.preedit = text.chars().filter(|c| !c.is_control()).collect();
    }

    pub fn clear_preedit(&mut self) {
        self.preedit.clear();
    }

    /// Commits IME text: clears the composition and inserts replacing any selection.
    pub fn commit(&mut self, text: &str) {
        self.preedit.clear();
        self.insert(text);
    }

    /// Text to display, with the IME preedit inserted at the caret.
    pub fn display_text(&self) -> String {
        if self.preedit.is_empty() {
            return self.text.clone();
        }
        let cur = floor_boundary(&self.text, self.cursor);
        let mut out = String::with_capacity(self.text.len() + self.preedit.len());
        out.push_str(&self.text[..cur]);
        out.push_str(&self.preedit);
        out.push_str(&self.text[cur..]);
        out
    }

    /// Width of `text[..byte]` using the supplied measurer.
    pub fn prefix_width(&self, byte: usize, measure: &dyn Fn(&str) -> f64) -> f64 {
        let b = floor_boundary(&self.text, byte);
        measure(&self.text[..b])
    }

    /// Scroll offset that keeps the caret inside `viewport_w` (also after resizing).
    pub fn effective_scroll_x(&self, measure: &dyn Fn(&str) -> f64, viewport_w: f64) -> f64 {
        let viewport = viewport_w.max(0.0);
        let cur = floor_boundary(&self.text, self.cursor);
        let caret_x = measure(&self.text[..cur]) + measure(&self.preedit);
        let caret_w = 2.0_f64.min(viewport);
        let mut sx = self.scroll_x.max(0.0);
        if caret_x < sx {
            sx = caret_x;
        }
        if caret_x + caret_w > sx + viewport {
            sx = (caret_x + caret_w - viewport).max(0.0);
        }
        let total = measure(&self.display_text());
        let max = (total + caret_w - viewport).max(0.0);
        sx.clamp(0.0, max)
    }

    pub fn ensure_cursor_visible(&mut self, measure: &dyn Fn(&str) -> f64, viewport_w: f64) {
        self.scroll_x = self.effective_scroll_x(measure, viewport_w);
    }

    /// Nearest grapheme boundary to horizontal position `x` (relative to text start).
    pub fn index_at_x(&self, measure: &dyn Fn(&str) -> f64, x: f64, viewport_w: f64) -> usize {
        let target = x + self.effective_scroll_x(measure, viewport_w);
        let mut best = 0;
        let mut best_d = f64::INFINITY;
        let mut i = 0;
        loop {
            let d = (measure(&self.text[..i]) - target).abs();
            if d < best_d {
                best_d = d;
                best = i;
            }
            if i >= self.text.len() {
                break;
            }
            i = next_cluster(&self.text, i);
        }
        best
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
    pub tab_offset: f64,
    pub tab_reveal: bool,
    /// Security label widths measured by this window's last draw (see `toolbar::v4`).
    pub toolbar_labels: std::cell::Cell<crate::toolbar::v4::LabelWidths>,
}

impl Default for ChromeState {
    fn default() -> Self {
        Self {
            snap: ChromeSnapshot::default(),
            omnibox: TextInput::default(),
            hovered: HitTarget::None,
            suggestions: Vec::new(),
            blocker_mode: "ads",
            tab_offset: 0.0,
            tab_reveal: true,
            toolbar_labels: std::cell::Cell::new(crate::toolbar::v4::LabelWidths::FALLBACK),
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

#[cfg(test)]
mod tests {
    use super::*;

    const CLUSTERS: &[&str] = &[
        "a", "Z", " ", "é", "e\u{301}", "ç", "中", "文", "😀", "👨‍👩‍👧‍👦", "🇧🇷", "👍🏽",
    ];

    fn measure(s: &str) -> f64 {
        s.chars().count() as f64 * 10.0
    }

    fn assert_safe(t: &TextInput, viewport: f64) {
        assert!(t.cursor <= t.text.len());
        assert!(t.anchor <= t.text.len());
        assert!(t.text.is_char_boundary(t.cursor), "cursor splits UTF-8");
        assert!(t.text.is_char_boundary(t.anchor), "anchor splits UTF-8");
        let _ = t.selected_text();
        let _ = t.display_text();
        let scroll = t.effective_scroll_x(&measure, viewport);
        let caret_x = t.prefix_width(t.cursor, &measure) + measure(&t.preedit);
        let w = 2.0_f64.min(viewport.max(0.0));
        assert!(caret_x + 0.001 >= scroll, "caret before scroll window");
        assert!(caret_x + w <= scroll + viewport.max(0.0) + 0.001, "caret past viewport");
    }

    #[test]
    fn grapheme_boundaries_combining_emoji_and_cjk() {
        let mut t = TextInput::default();
        t.set_text("e\u{301}x");
        assert_eq!(t.cursor, 4);
        t.backspace();
        assert_eq!(t.text, "e\u{301}");
        t.backspace();
        assert_eq!(t.text, "");

        t.set_text("a👨‍👩‍👧‍👦b");
        t.move_left(false);
        assert_eq!(t.cursor, t.text.len() - 1);
        t.move_left(true);
        assert_eq!(t.cursor, 1, "family emoji is one grapheme");
        t.delete();
        assert_eq!(t.text, "ab");

        t.set_text("🇧🇷x");
        t.home(false);
        t.move_right(false);
        assert_eq!(t.cursor, t.text.find('x').unwrap(), "flag is one grapheme");

        t.set_text("中文");
        t.backspace();
        assert_eq!(t.text, "中");
        t.backspace();
        assert_eq!(t.text, "");
    }

    #[test]
    fn arrows_shift_selection_home_end_delete() {
        let mut t = TextInput::default();
        t.set_text("abc");
        t.move_left(false);
        assert_eq!(t.cursor, 2);
        t.move_left(true);
        assert_eq!(t.selected_text(), "b");
        t.move_left(true);
        assert_eq!(t.selected_text(), "ab");
        t.move_right(true);
        assert_eq!(t.selected_text(), "b");
        t.insert("Z");
        assert_eq!(t.text, "aZc");
        assert_eq!(t.cursor, 2);
        assert!(!t.has_selection());

        t.set_text("hello");
        t.home(true);
        assert_eq!(t.selected_text(), "hello");
        t.end(false);
        assert_eq!(t.cursor, 5);
        assert!(!t.has_selection());

        t.set_text("abc");
        t.home(false);
        t.delete();
        assert_eq!(t.text, "bc");
        t.move_right(false);
        t.backspace();
        assert_eq!(t.text, "c");

        t.set_text("abcdef");
        t.select_all();
        t.backspace();
        assert_eq!(t.text, "");
    }

    #[test]
    fn insert_replaces_selection_and_word_double_click() {
        let mut t = TextInput::default();
        t.set_text("https://example.com");
        let idx = t.text.find("x").unwrap() + 1;
        t.select_word_at(idx);
        assert_eq!(t.selected_text(), "example");
        t.insert("rust");
        assert_eq!(t.text, "https://rust.com");
        assert!(!t.has_selection());

        t.set_text("foo bar");
        t.select_word_at(5);
        assert_eq!(t.selected_text(), "bar");
        t.select_word_at(3);
        assert!(!t.has_selection(), "whitespace double click clears selection");

        t.set_text("aé中");
        t.select_all();
        t.insert("ok");
        assert_eq!(t.text, "ok");
    }

    #[test]
    fn scroll_keeps_caret_visible_when_typing_and_resizing() {
        let mut t = TextInput::default();
        t.set_text("abcdefghijklmnopqrstuvwxyz");
        t.ensure_cursor_visible(&measure, 60.0);
        assert!(t.scroll_x > 0.0);
        assert_safe(&t, 60.0);

        t.move_left(true);
        t.move_left(true);
        t.ensure_cursor_visible(&measure, 60.0);
        assert_safe(&t, 60.0);

        t.home(false);
        t.ensure_cursor_visible(&measure, 60.0);
        assert_eq!(t.scroll_x, 0.0);

        t.end(false);
        let before = t.scroll_x;
        assert_safe(&t, 40.0);
        let after = t.effective_scroll_x(&measure, 40.0);
        assert!(after >= before);
        assert_safe(&t, 40.0);

        let mut short = TextInput::default();
        short.set_text("abc");
        short.ensure_cursor_visible(&measure, 200.0);
        assert_eq!(short.scroll_x, 0.0);
        assert_safe(&short, 200.0);
    }

    #[test]
    fn preedit_is_isolated_and_commit_replaces_selection() {
        let mut t = TextInput::default();
        t.set_text("ab");
        t.move_left(false);
        t.set_preedit("にほ");
        assert_eq!(t.text, "ab");
        assert_eq!(t.cursor, 1);
        assert_eq!(t.display_text(), "aにほb");
        assert_safe(&t, 100.0);
        t.commit("日本");
        assert_eq!(t.preedit, "");
        assert_eq!(t.text, "a日本b");
        assert!(t.text.is_char_boundary(t.cursor));
        assert_eq!(t.cursor, 1 + "日本".len());

        t.select_all();
        t.set_preedit("x");
        t.commit("ç");
        assert_eq!(t.text, "ç");
        assert_eq!(t.preedit, "");
        assert_safe(&t, 100.0);
    }

    #[test]
    fn index_at_x_picks_nearest_cluster() {
        let mut t = TextInput::default();
        t.set_text("aé中");
        assert_eq!(t.index_at_x(&measure, -5.0, 100.0), 0);
        assert_eq!(t.index_at_x(&measure, 5.0, 100.0), 0);
        assert_eq!(t.index_at_x(&measure, 6.0, 100.0), 1);
        assert_eq!(t.index_at_x(&measure, 16.0, 100.0), 1 + "é".len());
        assert_eq!(t.index_at_x(&measure, 26.0, 100.0), 1 + "é".len() + "中".len());
    }

    #[test]
    fn property_random_edits_keep_utf8_boundaries_and_caret_visible() {
        let mut seed: u64 = 0x9e3779b97f4a7c15;
        let mut next = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize
        };
        for _ in 0..80 {
            let mut t = TextInput::default();
            t.focus_with("");
            for _ in 0..120 {
                match next() % 12 {
                    0 => t.insert(CLUSTERS[next() % CLUSTERS.len()]),
                    1 => t.backspace(),
                    2 => t.delete(),
                    3 => t.move_left(false),
                    4 => t.move_left(true),
                    5 => t.move_right(false),
                    6 => t.move_right(true),
                    7 => t.home(next() % 2 == 0),
                    8 => t.end(next() % 2 == 0),
                    9 => t.select_all(),
                    10 => t.select_word_at(next() % (t.text.len() + 1)),
                    _ => t.set_preedit(CLUSTERS[next() % CLUSTERS.len()]),
                }
                let viewport = 30.0 + (next() % 200) as f64;
                t.ensure_cursor_visible(&measure, viewport);
                assert_safe(&t, viewport);
            }
        }
    }

    #[test]
    fn property_insert_then_backspace_restores_text() {
        let mut seed: u64 = 12345;
        for _ in 0..100 {
            seed = seed.wrapping_mul(2862933555777941757).wrapping_add(3037000493);
            let mut base = String::new();
            for _ in 0..((seed >> 40) % 6) {
                base.push_str(CLUSTERS[(seed as usize + base.len()) % CLUSTERS.len()]);
            }
            let piece = CLUSTERS[(seed >> 17) as usize % CLUSTERS.len()];
            let mut t = TextInput::default();
            t.set_text(&base);
            t.insert(piece);
            assert_eq!(t.text, format!("{base}{piece}"));
            assert!(t.cursor == t.text.len() && t.text.is_char_boundary(t.cursor));
            t.backspace();
            assert_eq!(t.text, base);
            assert_eq!(t.cursor, base.len());
        }
    }
}
