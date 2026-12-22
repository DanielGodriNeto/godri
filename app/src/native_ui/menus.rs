use super::canvas::{Align, Canvas, Rect};
use super::theme::Theme;
use super::{ChromeState, HitTarget, NativeAction};

/// Height of a regular menu row (logical px).
pub const ROW_H: f64 = 32.0;
/// Height reserved for a separator row.
pub const SEP_H: f64 = 9.0;
/// Vertical padding between the card edge and the first/last row.
pub const PAD_Y: f64 = 6.0;
/// Horizontal padding between the card edge and a row hit-area.
pub const PAD_X: f64 = 4.0;
/// Corner radius of the menu card.
pub const RADIUS: f64 = 6.0;
const HEADER_H: f64 = 4.0;

#[derive(Clone, Debug, PartialEq)]
pub struct MenuEntry {
    pub label: String,
    pub shortcut: &'static str,
    pub action: NativeAction,
    pub separator: bool,
}

impl MenuEntry {
    pub fn item(label: impl Into<String>, shortcut: &'static str, action: NativeAction) -> Self {
        Self { label: label.into(), shortcut, action, separator: false }
    }

    pub fn separator() -> Self {
        Self { label: String::new(), shortcut: "", action: NativeAction::Redraw, separator: true }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct OpenMenu {
    pub rect: Rect,
    pub entries: Vec<MenuEntry>,
}

impl OpenMenu {
    /// Builds a menu, sizing `rect.h` from its entries.
    pub fn new(rect: Rect, entries: Vec<MenuEntry>) -> Self {
        let h = menu_height(&entries);
        Self { rect: Rect::new(rect.x, rect.y, rect.w, h), entries }
    }

    /// Total content height required for the entries.
    pub fn content_height(&self) -> f64 {
        menu_height(&self.entries)
    }
}

/// Computes the natural card height of a list of entries.
pub fn menu_height(entries: &[MenuEntry]) -> f64 {
    let rows: f64 = entries
        .iter()
        .map(|e| if e.separator { SEP_H } else { ROW_H })
        .sum();
    PAD_Y * 2.0 + HEADER_H + rows
}

pub fn main_menu() -> OpenMenu {
    OpenMenu::new(
        Rect::new(8.0, 44.0, 230.0, 0.0),
        vec![
            MenuEntry::item("Nova aba", "Ctrl+T", NativeAction::NewTab(None)),
            MenuEntry::item("Recarregar", "Ctrl+R", NativeAction::Reload),
            MenuEntry::item("Trocar motor", "", NativeAction::SwapEngine),
            MenuEntry::separator(),
            MenuEntry::item("Sair", "Alt+F4", NativeAction::WinClose),
        ],
    )
}

/// The v4 rail is hidden below 640 px, so its menu also opens the panels.
fn v4_main_menu() -> OpenMenu {
    use super::PanelKind::{Bookmarks, Downloads, History, Settings};
    let menu = main_menu();
    let mut entries = menu.entries;
    let quit = entries.split_off(entries.len() - 2);
    entries.push(MenuEntry::separator());
    entries.extend([Bookmarks, History, Downloads, Settings].map(|kind| {
        MenuEntry::item(kind.label(), "", NativeAction::TogglePanel(kind))
    }));
    entries.extend(quit);
    OpenMenu::new(menu.rect, entries)
}

/// A panel entry does what its rail button does.
fn run(state: &mut ChromeState, act: NativeAction) -> NativeAction {
    match act {
        NativeAction::TogglePanel(kind) => {
            super::sidebar::on_click(state, &HitTarget::RailToggle(kind)).unwrap_or(NativeAction::Redraw)
        }
        act => act,
    }
}

pub fn tab_context_menu(tab_id: u32) -> OpenMenu {
    OpenMenu::new(
        Rect::new(0.0, 0.0, 210.0, 0.0),
        vec![
            MenuEntry::item("Nova aba", "Ctrl+T", NativeAction::NewTab(None)),
            MenuEntry::item("Recarregar", "Ctrl+R", NativeAction::Reload),
            MenuEntry::separator(),
            MenuEntry::item("Fechar aba", "Ctrl+W", NativeAction::CloseTab(tab_id)),
        ],
    )
}

pub fn tab_context_menu_at(tab: &super::ChromeTab, x: f64, y: f64) -> OpenMenu {
    let mut entries = vec![
        MenuEntry::item("Nova aba", "Ctrl+T", NativeAction::NewTab(None)),
        MenuEntry::item("Recarregar", "Ctrl+R", NativeAction::Reload),
        MenuEntry::separator(),
        MenuEntry::item(
            if tab.pinned { "Desafixar aba" } else { "Fixar aba" },
            "",
            NativeAction::PinTab(tab.id, !tab.pinned),
        ),
    ];
    if tab.group.is_some() {
        entries.push(MenuEntry::item("Remover da pilha", "", NativeAction::SetGroup(tab.id, None)));
    }
    entries.push(MenuEntry::separator());
    entries.push(MenuEntry::item("Fechar aba", "Ctrl+W", NativeAction::CloseTab(tab.id)));
    OpenMenu::new(Rect::new(x, y, 210.0, 0.0), entries)
}

pub fn tabs_menu(tabs: &[super::ChromeTab], x: f64) -> OpenMenu {
    let mut entries = Vec::with_capacity(tabs.len().max(1));
    for tab in tabs {
        let raw = if tab.title.trim().is_empty() { tab.url.as_str() } else { tab.title.as_str() };
        let label = if tab.active { format!("● {}", raw) } else { raw.to_string() };
        entries.push(MenuEntry::item(label, "", NativeAction::SelectTab(tab.id)));
    }
    if entries.is_empty() {
        entries.push(MenuEntry::item("Nova aba", "Ctrl+T", NativeAction::NewTab(None)));
    }
    OpenMenu::new(Rect::new(x, 44.0, 240.0, 0.0), entries)
}

pub fn workspace_menu(workspaces: &[String], current: &str) -> OpenMenu {
    workspace_menu_at(workspaces, current, 0.0, 0.0)
}

pub fn workspace_menu_at(workspaces: &[String], current: &str, x: f64, y: f64) -> OpenMenu {
    let mut entries = Vec::with_capacity(workspaces.len() + 2);
    if workspaces.is_empty() {
        entries.push(MenuEntry::item("Geral", "", NativeAction::Redraw));
    } else {
        for ws in workspaces {
            let active = ws == current;
            let label = if active { format!("● {}", ws) } else { ws.clone() };
            entries.push(MenuEntry::item(label, "", NativeAction::SwitchWorkspace(ws.clone())));
        }
    }
    entries.push(MenuEntry::separator());
    entries.push(MenuEntry::item("Novo espaço de trabalho", "", NativeAction::Redraw));
    OpenMenu::new(Rect::new(x, y, 220.0, 0.0), entries)
}

/// First non-separator menu row, used when a menu opens for keyboard navigation.
pub fn first_selectable(menu: &OpenMenu) -> Option<usize> {
    menu.entries.iter().position(|e| !e.separator)
}

/// Moves the keyboard selection by `delta`, skipping separators and wrapping.
pub fn step_selection(menu: &OpenMenu, current: Option<usize>, delta: i32) -> Option<usize> {
    let rows: Vec<usize> = menu
        .entries
        .iter()
        .enumerate()
        .filter(|(_, e)| !e.separator)
        .map(|(i, _)| i)
        .collect();
    if rows.is_empty() {
        return None;
    }
    let pos = current.and_then(|c| rows.iter().position(|&i| i == c));
    let next = match (pos, delta.signum()) {
        (Some(p), 1) => (p + 1) % rows.len(),
        (Some(p), -1) => (p + rows.len() - 1) % rows.len(),
        (None, -1) => rows.len() - 1,
        _ => 0,
    };
    Some(rows[next])
}

/// Returns the row rectangle for entry `idx` (including separators), if any.
pub fn entry_rect(menu: &OpenMenu, idx: usize) -> Option<Rect> {
    if idx >= menu.entries.len() {
        return None;
    }
    let mut y = menu.rect.y + PAD_Y + HEADER_H;
    for (i, e) in menu.entries.iter().enumerate() {
        let h = if e.separator { SEP_H } else { ROW_H };
        if i == idx {
            return Some(Rect::new(menu.rect.x + PAD_X, y, (menu.rect.w - PAD_X * 2.0).max(0.0), h));
        }
        y += h;
    }
    None
}

pub fn draw(c: &Canvas<'_>, menu: &OpenMenu, state: &ChromeState, theme: &Theme) {
    c.round_rect(menu.rect, RADIUS, theme.menu_bg, Some(theme.line_strong));

    // Subtle top accent header.
    let accent = Rect::new(menu.rect.x + 10.0, menu.rect.y + 2.0, (menu.rect.w - 20.0).max(0.0), 2.0);
    c.round_rect(accent, 1.0, theme.accent, None);

    let mut y = menu.rect.y + PAD_Y + HEADER_H;
    for (i, entry) in menu.entries.iter().enumerate() {
        if entry.separator {
            let sep_x = menu.rect.x + 10.0;
            let sep_w = (menu.rect.w - 20.0).max(0.0);
            c.fill_rect(Rect::new(sep_x, y + SEP_H / 2.0, sep_w, 1.0), theme.menu_sep);
            y += SEP_H;
            continue;
        }
        let row = Rect::new(menu.rect.x + PAD_X, y, (menu.rect.w - PAD_X * 2.0).max(0.0), ROW_H);
        let hovered =
            state.hovered == HitTarget::MenuItem(i) || state.menu_selected == Some(i);
        if hovered {
            c.round_rect(row, 4.0, theme.menu_hover, None);
        }

        let inner_x = row.x + 10.0;
        let inner_w = (row.w - 20.0).max(0.0);
        let shortcut_w = 78.0_f64.min(inner_w * 0.45);
        let label_w = (inner_w - if entry.shortcut.is_empty() { 0.0 } else { shortcut_w }).max(0.0);

        let label_rect = Rect::new(inner_x, row.y, label_w, row.h);
        c.text(c.fonts.ui, &entry.label, label_rect, theme.text, Align::Left);

        if !entry.shortcut.is_empty() {
            let shortcut_rect = Rect::new(row.right() - 10.0 - shortcut_w, row.y, shortcut_w, row.h);
            c.text(c.fonts.small, entry.shortcut, shortcut_rect, theme.text3, Align::Right);
        }
        y += ROW_H;
    }
}

pub fn hit_test(menu: &OpenMenu, x: f64, y: f64) -> HitTarget {
    if !menu.rect.contains(x, y) {
        return HitTarget::None;
    }
    let mut row_y = menu.rect.y + PAD_Y + HEADER_H;
    for (i, entry) in menu.entries.iter().enumerate() {
        let h = if entry.separator { SEP_H } else { ROW_H };
        if y >= row_y && y < row_y + h {
            return if entry.separator { HitTarget::None } else { HitTarget::MenuItem(i) };
        }
        row_y += h;
    }
    HitTarget::None
}

pub fn activate(menu: &OpenMenu, idx: usize) -> NativeAction {
    menu.entries
        .get(idx)
        .filter(|e| !e.separator)
        .map(|e| e.action.clone())
        .unwrap_or(NativeAction::Redraw)
}

/// Clicks on the menu buttons and entries. `(x, y)` is the click, `w` the window width.
pub(super) fn on_click(
    state: &mut super::ChromeState,
    target: &super::HitTarget,
    x: f64,
    y: f64,
    w: f64,
) -> Option<super::NativeAction> {
    use super::{NativeAction, HitTarget};
    Some(match target.clone() {
        HitTarget::WorkspaceBtn => {
            let menu = workspace_menu_at(&state.snap.workspaces, &state.snap.workspace, x, y + 6.0);
            state.menu_selected = first_selectable(&menu);
            state.open_menu = Some(menu);
            NativeAction::Redraw
        }
        HitTarget::TabListBtn => {
            let x = (w - 250.0).max(8.0);
            if state.open_menu.is_some() {
                state.open_menu = None;
                state.menu_selected = None;
            } else {
                let menu = tabs_menu(&state.snap.tabs, x);
                state.menu_selected = first_selectable(&menu);
                state.open_menu = Some(menu);
            }
            NativeAction::Redraw
        }
        HitTarget::LogoMenu => {
            if state.open_menu.is_some() {
                state.open_menu = None;
                state.menu_selected = None;
            } else {
                let menu = match state.shell {
                    super::layout::Shell::V4 => v4_main_menu(),
                    super::layout::Shell::Classic => main_menu(),
                };
                state.menu_selected = first_selectable(&menu);
                state.open_menu = Some(menu);
            }
            NativeAction::Redraw
        }
        HitTarget::MenuItem(idx) => {
            let act = state.open_menu.as_ref().map(|m| activate(m, idx)).unwrap_or(NativeAction::Redraw);
            state.open_menu = None;
            state.menu_selected = None;
            run(state, act)
        }
        _ => return None,
    })
}

fn close(state: &mut super::ChromeState) {
    state.open_menu = None;
    state.menu_selected = None;
}

/// Keys of the open menu. `None` when no menu is open or the key is not one of them.
pub(super) fn on_key(state: &mut super::ChromeState, logical: &winit::keyboard::Key) -> Option<super::NativeAction> {
    use super::NativeAction;
    use winit::keyboard::{Key, NamedKey};
    let menu = state.open_menu.as_ref()?;
    Some(match logical {
        Key::Named(NamedKey::Escape) => {
            close(state);
            NativeAction::Redraw
        }
        Key::Named(key @ (NamedKey::ArrowDown | NamedKey::ArrowUp)) => {
            let step = if *key == NamedKey::ArrowDown { 1 } else { -1 };
            state.menu_selected = step_selection(menu, state.menu_selected, step);
            NativeAction::Redraw
        }
        Key::Named(NamedKey::Enter) => {
            let act = state.menu_selected.map(|idx| activate(menu, idx)).unwrap_or(NativeAction::Redraw);
            close(state);
            run(state, act)
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-6, "expected {b}, got {a}");
    }

    #[test]
    fn main_menu_fits_entries() {
        let m = main_menu();
        let expected = PAD_Y * 2.0 + HEADER_H + 4.0 * ROW_H + SEP_H;
        approx(m.rect.h, expected);
        approx(m.content_height(), expected);
        // all entries fit inside the card
        for i in 0..m.entries.len() {
            let r = entry_rect(&m, i).expect("entry rect");
            assert!(r.y >= m.rect.y);
            assert!(r.bottom() <= m.rect.bottom() + 1e-6);
        }
        assert!(main_menu().entries.iter().any(|e| e.separator));
    }

    #[test]
    fn hit_test_rows_and_bounds() {
        let m = main_menu();
        let first = entry_rect(&m, 0).unwrap();
        assert_eq!(hit_test(&m, first.x + 5.0, first.y + 5.0), HitTarget::MenuItem(0));

        let second = entry_rect(&m, 1).unwrap();
        assert_eq!(hit_test(&m, second.x + 5.0, second.y + second.h - 0.5), HitTarget::MenuItem(1));

        let sep = m.entries.iter().position(|e| e.separator).unwrap();
        let sep_rect = entry_rect(&m, sep).unwrap();
        assert_eq!(hit_test(&m, sep_rect.x + 5.0, sep_rect.y + 2.0), HitTarget::None);

        let last = m.entries.len() - 1;
        let last_rect = entry_rect(&m, last).unwrap();
        assert_eq!(hit_test(&m, last_rect.x + 5.0, last_rect.y + 5.0), HitTarget::MenuItem(last));

        // outside bounds
        assert_eq!(hit_test(&m, m.rect.x - 1.0, m.rect.y + 10.0), HitTarget::None);
        assert_eq!(hit_test(&m, m.rect.x + 10.0, m.rect.bottom() + 1.0), HitTarget::None);
        assert_eq!(hit_test(&m, m.rect.right() + 1.0, m.rect.y + 10.0), HitTarget::None);
    }

    #[test]
    fn activate_returns_actions() {
        let m = tab_context_menu(42);
        assert_eq!(activate(&m, 0), NativeAction::NewTab(None));
        assert_eq!(activate(&m, 1), NativeAction::Reload);
        assert_eq!(activate(&m, 3), NativeAction::CloseTab(42));
        let sep = m.entries.iter().position(|e| e.separator).unwrap();
        assert_eq!(activate(&m, sep), NativeAction::Redraw);
        assert_eq!(activate(&m, 999), NativeAction::Redraw);

        let main = main_menu();
        assert_eq!(activate(&main, main.entries.len() - 1), NativeAction::WinClose);
    }

    #[test]
    fn workspace_menu_lists_current_and_add() {
        let m = workspace_menu(&["Geral".into(), "Trabalho".into()], "Trabalho");
        assert_eq!(m.entries[0].label, "Geral");
        assert_eq!(m.entries[1].label, "● Trabalho");
        assert!(m.entries.iter().any(|e| e.separator));
        assert_eq!(m.entries.last().unwrap().label, "Novo espaço de trabalho");
        let r = entry_rect(&m, 1).unwrap();
        assert_eq!(hit_test(&m, r.x + 2.0, r.y + 2.0), HitTarget::MenuItem(1));

        let empty = workspace_menu(&[], "Geral");
        assert_eq!(empty.entries[0].label, "Geral");
        assert_eq!(activate(&m, 1), NativeAction::SwitchWorkspace("Trabalho".into()));
    }

    fn fixture_tab(id: u32, pinned: bool, group: Option<&str>) -> super::super::ChromeTab {
        super::super::ChromeTab {
            id,
            title: "T".into(),
            url: "https://example.com".into(),
            active: false,
            loading: false,
            pinned,
            hibernated: false,
            audible: false,
            muted: false,
            tiled: false,
            private: false,
            group: group.map(str::to_string),
            group_suggested: false,
            workspace: "Geral".into(),
            zoom: 1.0,
            blocked: 0,
            engine: "servo",
        }
    }

    #[test]
    fn tab_context_menu_positions_and_exposes_pin_and_stack_actions() {
        let tab = fixture_tab(7, false, Some("Work"));
        let m = tab_context_menu_at(&tab, 120.0, 30.0);
        assert_eq!((m.rect.x, m.rect.y), (120.0, 30.0));
        let actions: Vec<NativeAction> = m.entries.iter().map(|e| e.action.clone()).collect();
        assert!(actions.contains(&NativeAction::PinTab(7, true)));
        assert!(actions.contains(&NativeAction::SetGroup(7, None)));
        assert_eq!(actions.last(), Some(&NativeAction::CloseTab(7)));

        let pinned = tab_context_menu_at(&fixture_tab(8, true, None), 0.0, 0.0);
        assert!(pinned.entries.iter().any(|e| e.action == NativeAction::PinTab(8, false)));
        assert!(!pinned.entries.iter().any(|e| matches!(e.action, NativeAction::SetGroup(..))));
    }

    #[test]
    fn keyboard_selection_skips_separators_and_wraps() {
        let m = main_menu();
        let sep = m.entries.iter().position(|e| e.separator).unwrap();
        assert_eq!(first_selectable(&m), Some(0));
        assert_eq!(step_selection(&m, None, 1), Some(0));
        assert_eq!(step_selection(&m, None, -1), Some(m.entries.len() - 1));
        let after = step_selection(&m, Some(sep - 1), 1).unwrap();
        assert!(after > sep, "separator skipped: {after}");
        assert_ne!(after, sep);
        let back = step_selection(&m, Some(after), -1).unwrap();
        assert_ne!(back, sep);
        assert_eq!(step_selection(&m, Some(m.entries.len() - 1), 1), Some(0));
        assert_eq!(step_selection(&m, Some(0), -1), Some(m.entries.len() - 1));
    }
}
