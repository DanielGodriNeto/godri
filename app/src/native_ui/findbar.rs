//! U-C2 find in page bar. Ctrl+F opens it under the tab bar. Typing searches the page; F3 and
//! Enter go to the next match, Shift+F3 and Shift+Enter to the previous one. Esc closes it and
//! clears the highlight. The page's answer comes back as a count (`set_count`).

use std::borrow::Cow;
use std::time::Instant;

use godri_chrome::contract::{hit, Item, ItemFlags, Role};
use godri_chrome::{Align, Font, Surface};

use super::*;

/// Width of the search field.
const FIELD_W: f64 = 260.0;
/// Width of each step button and of the close button.
const BTN_W: f64 = 72.0;
const PAD: f64 = 8.0;
const GAP: f64 = 6.0;

/// State only this slice reads; `ChromeState` holds it.
#[derive(Default)]
pub struct Own {
    pub open: bool,
    pub query: String,
    /// Matches the page reported for `query`; `None` until it answers.
    pub count: Option<u32>,
}

/// Running animations; empty while idle.
#[derive(Default)]
pub struct Anim;

/// Computed once per change and kept, so paint, clicks and names share it.
#[derive(Default)]
pub struct L {
    items: Vec<Item>,
    /// The whole bar; `None` when closed.
    frame: Option<Rect>,
    /// Where the match count is drawn.
    count_at: Option<Rect>,
}

/// Targets of the bar, as `HitTarget::Part(Slot::FindBar, n)`.
const FIELD: u32 = 0;
const PREV: u32 = 1;
const NEXT: u32 = 2;
const CLOSE: u32 = 3;

/// What the count line says: nothing before a search, "Sem resultados", or "n resultado(s)".
pub fn count_label(query: &str, count: Option<u32>) -> Option<String> {
    if query.is_empty() {
        return None;
    }
    match count? {
        0 => Some("Sem resultados".to_owned()),
        1 => Some("1 resultado".to_owned()),
        n => Some(format!("{n} resultados")),
    }
}

/// Search step for the current query. Empty query clears the highlight instead.
fn search(own: &Own, backwards: bool) -> NativeAction {
    NativeAction::Find { text: own.query.clone(), backwards, clear: own.query.is_empty() }
}

fn open(own: &mut Own) {
    own.open = true;
}

fn close(own: &mut Own) -> NativeAction {
    own.open = false;
    own.count = None;
    NativeAction::Find { text: String::new(), backwards: false, clear: true }
}

/// Keys while the bar is open (and Ctrl+F, which opens it). `None` leaves the key to the page.
pub fn key(own: &mut Own, press: &KeyPress) -> Option<NativeAction> {
    if press.key == "f" && press.ctrl && !press.shift && !press.alt {
        open(own);
        return Some(NativeAction::Redraw);
    }
    if !own.open {
        return None;
    }
    let plain = !press.ctrl && !press.alt;
    match press.key {
        "Escape" => Some(close(own)),
        "F3" if plain => Some(search(own, press.shift)),
        "Enter" if plain => Some(search(own, press.shift)),
        "Backspace" if plain => {
            own.query.pop();
            own.count = None;
            Some(search(own, false))
        }
        _ => None,
    }
}

/// Typed text becomes the query and searches at once.
pub fn text(own: &mut Own, typed: &str) -> Option<NativeAction> {
    if !own.open {
        return None;
    }
    own.query.extend(typed.chars().filter(|c| !c.is_control()));
    own.count = None;
    Some(search(own, false))
}

/// Action for a click on one of the bar's targets.
pub fn click(own: &mut Own, part: u32) -> Option<NativeAction> {
    if !own.open {
        return None;
    }
    match part {
        PREV => Some(search(own, true)),
        NEXT => Some(search(own, false)),
        CLOSE => Some(close(own)),
        _ => Some(NativeAction::Redraw),
    }
}

pub fn layout(rect: Rect, state: &ChromeState, _theme: &Theme) -> L {
    let own = &state.parts.findbar.own;
    if !own.open {
        return L::default();
    }
    let h = rect.h.min(40.0).max(0.0);
    let y = rect.y + (rect.h - h) * 0.5;
    let mut x = rect.x + PAD;
    let field = Rect::new(x, y + 4.0, FIELD_W, h - 8.0);
    x = field.right() + GAP;
    let prev = Rect::new(x, y + 4.0, BTN_W, h - 8.0);
    x = prev.right() + GAP;
    let next = Rect::new(x, y + 4.0, BTN_W, h - 8.0);
    x = next.right() + GAP;
    let count_at = Rect::new(x, y, 140.0, h);
    let close_btn = Rect::new(rect.right() - PAD - BTN_W, y + 4.0, BTN_W, h - 8.0);
    let flags = ItemFlags { enabled: true, selected: false, checked: false, focusable: true };
    let items = vec![
        Item { target: HitTarget::Part(Slot::FindBar, FIELD), rect: field, role: Role::TextInput, flags },
        Item { target: HitTarget::Part(Slot::FindBar, PREV), rect: prev, role: Role::Button, flags: ItemFlags { focusable: false, ..flags } },
        Item { target: HitTarget::Part(Slot::FindBar, NEXT), rect: next, role: Role::Button, flags: ItemFlags { focusable: false, ..flags } },
        Item { target: HitTarget::Part(Slot::FindBar, CLOSE), rect: close_btn, role: Role::Button, flags: ItemFlags { focusable: false, ..flags } },
    ];
    L { items, frame: Some(Rect::new(rect.x, y, rect.w, h)), count_at: Some(count_at) }
}

pub fn items(l: &L) -> &[Item] {
    &l.items
}

pub fn item_name<'a>(_l: &'a L, _state: &'a ChromeState, target: HitTarget) -> Cow<'a, str> {
    Cow::Borrowed(match target {
        HitTarget::Part(Slot::FindBar, FIELD) => "Texto a buscar na página",
        HitTarget::Part(Slot::FindBar, PREV) => "Resultado anterior",
        HitTarget::Part(Slot::FindBar, NEXT) => "Próximo resultado",
        HitTarget::Part(Slot::FindBar, CLOSE) => "Fechar busca",
        _ => "",
    })
}

pub fn hit_test(l: &L, x: f64, y: f64) -> HitTarget {
    hit(items(l), x, y)
}

pub fn draw<S: Surface + ?Sized>(c: &S, l: &L, state: &ChromeState, theme: &Theme) {
    let Some(frame) = l.frame else { return };
    let own = &state.parts.findbar.own;
    c.fill_rect(frame, theme.chrome);
    c.fill_rect(Rect::new(frame.x, frame.y + frame.h - 1.0, frame.w, 1.0), theme.line);
    for item in &l.items {
        let label = match item.target {
            HitTarget::Part(Slot::FindBar, FIELD) => {
                c.round_rect(item.rect, 6.0, theme.bg2, Some(theme.line));
                let shown = if own.query.is_empty() { "Buscar na página" } else { own.query.as_str() };
                let color = if own.query.is_empty() { theme.text3 } else { theme.text };
                c.text(Font::Ui, shown, Rect::new(item.rect.x + 8.0, item.rect.y, item.rect.w - 16.0, item.rect.h), color, Align::Left);
                continue;
            }
            HitTarget::Part(Slot::FindBar, PREV) => "Anterior",
            HitTarget::Part(Slot::FindBar, NEXT) => "Próximo",
            _ => "Fechar",
        };
        c.round_rect(item.rect, 6.0, theme.bg2, Some(theme.line));
        c.text(Font::Small, label, item.rect, theme.text2, Align::Center);
    }
    if let (Some(at), Some(label)) = (l.count_at, count_label(&own.query, own.count)) {
        c.text(Font::Small, &label, at, theme.text2, Align::Left);
    }
}

pub fn on_click(state: &mut ChromeState, target: &HitTarget) -> Option<NativeAction> {
    match target {
        HitTarget::Part(Slot::FindBar, part) => click(&mut state.parts.findbar.own, *part),
        _ => None,
    }
}

/// Ctrl+F opens the bar; F3, Enter and Esc work while it is open.
pub fn on_key(state: &mut ChromeState, press: &KeyPress) -> Option<NativeAction> {
    key(&mut state.parts.findbar.own, press)
}

pub fn on_text(state: &mut ChromeState, typed: &str) -> Option<NativeAction> {
    text(&mut state.parts.findbar.own, typed)
}

/// Stores the page's answer for the current search.
pub fn set_count(state: &mut ChromeState, count: u32) {
    state.parts.findbar.own.count = Some(count);
}

pub fn tick(_anim: &mut Anim, _now: Instant) -> Option<Rect> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(key: &'static str, ctrl: bool, shift: bool) -> KeyPress {
        KeyPress { key, ctrl, shift, alt: false }
    }

    #[test]
    fn ctrl_f_opens_and_keeps_the_query() {
        let mut own = Own { query: "abc".into(), ..Own::default() };
        assert_eq!(key(&mut own, &press("f", true, false)), Some(NativeAction::Redraw));
        assert!(own.open);
        assert_eq!(own.query, "abc");
    }

    #[test]
    fn keys_do_nothing_while_closed() {
        let mut own = Own::default();
        assert_eq!(key(&mut own, &press("F3", false, false)), None);
        assert_eq!(key(&mut own, &press("Enter", false, false)), None);
        assert_eq!(text(&mut own, "a"), None);
    }

    #[test]
    fn f3_and_enter_go_forward_shift_goes_back() {
        let mut own = Own { open: true, query: "x".into(), count: Some(2) };
        let next = NativeAction::Find { text: "x".into(), backwards: false, clear: false };
        let prev = NativeAction::Find { text: "x".into(), backwards: true, clear: false };
        assert_eq!(key(&mut own, &press("F3", false, false)), Some(next.clone()));
        assert_eq!(key(&mut own, &press("Enter", false, false)), Some(next));
        assert_eq!(key(&mut own, &press("F3", false, true)), Some(prev.clone()));
        assert_eq!(key(&mut own, &press("Enter", false, true)), Some(prev));
    }

    #[test]
    fn escape_closes_and_clears_the_highlight() {
        let mut own = Own { open: true, query: "x".into(), count: Some(3) };
        let action = key(&mut own, &press("Escape", false, false));
        assert_eq!(action, Some(NativeAction::Find { text: String::new(), backwards: false, clear: true }));
        assert!(!own.open);
        assert_eq!(own.count, None);
    }

    #[test]
    fn typing_searches_and_forgets_the_old_count() {
        let mut own = Own { open: true, query: String::new(), count: Some(4) };
        let action = text(&mut own, "ab");
        assert_eq!(own.query, "ab");
        assert_eq!(own.count, None);
        assert_eq!(action, Some(NativeAction::Find { text: "ab".into(), backwards: false, clear: false }));
    }

    #[test]
    fn empty_query_clears_instead_of_searching() {
        let mut own = Own { open: true, query: "a".into(), count: None };
        let action = key(&mut own, &press("Backspace", false, false));
        assert_eq!(action, Some(NativeAction::Find { text: String::new(), backwards: false, clear: true }));
    }

    #[test]
    fn count_label_states() {
        assert_eq!(count_label("", Some(3)), None);
        assert_eq!(count_label("a", None), None);
        assert_eq!(count_label("a", Some(0)).as_deref(), Some("Sem resultados"));
        assert_eq!(count_label("a", Some(1)).as_deref(), Some("1 resultado"));
        assert_eq!(count_label("a", Some(5)).as_deref(), Some("5 resultados"));
    }
}
