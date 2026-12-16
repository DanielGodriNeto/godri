use super::canvas::{Canvas, Rect};
use super::theme::Theme;
use super::{ChromeState, HitTarget, NativeAction};

#[derive(Clone, Debug, PartialEq)]
pub struct MenuEntry {
    pub label: String,
    pub shortcut: &'static str,
    pub action: NativeAction,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OpenMenu {
    pub rect: Rect,
    pub entries: Vec<MenuEntry>,
}

pub fn main_menu() -> OpenMenu {
    OpenMenu {
        rect: Rect::new(8.0, 44.0, 230.0, 240.0),
        entries: vec![
            MenuEntry { label: "Nova aba".into(), shortcut: "Ctrl+T", action: NativeAction::NewTab(None) },
            MenuEntry { label: "Recarregar".into(), shortcut: "Ctrl+R", action: NativeAction::Reload },
            MenuEntry { label: "Trocar motor".into(), shortcut: "", action: NativeAction::SwapEngine },
            MenuEntry { label: "Sair".into(), shortcut: "Alt+F4", action: NativeAction::WinClose },
        ],
    }
}

pub fn draw(c: &Canvas<'_>, menu: &OpenMenu, _state: &ChromeState, theme: &Theme) {
    c.round_rect(menu.rect, 6.0, theme.menu_bg, Some(theme.line_strong));
}

pub fn hit_test(menu: &OpenMenu, x: f64, y: f64) -> HitTarget {
    if !menu.rect.contains(x, y) {
        return HitTarget::None;
    }
    let idx = ((y - menu.rect.y - 6.0) / 32.0).floor() as isize;
    if idx >= 0 && (idx as usize) < menu.entries.len() {
        HitTarget::MenuItem(idx as usize)
    } else {
        HitTarget::None
    }
}

pub fn activate(menu: &OpenMenu, idx: usize) -> NativeAction {
    menu.entries.get(idx).map(|e| e.action.clone()).unwrap_or(NativeAction::Redraw)
}
