//! U-C2 find in page bar. Ctrl+F opens it under the tab bar. Typing searches the page; F3 and
//! Enter go to the next match, Shift+F3 and Shift+Enter to the previous one. Esc closes it and
//! clears the highlight. The page's answer comes back as a count (`set_count`).

use std::borrow::Cow;
use std::time::{Duration, Instant};

use godri_chrome::contract::{hit, Item, ItemFlags, Role};
use godri_chrome::{Align, Font, Surface};

use super::*;

/// Delay before typed find text triggers a search.
pub const SEARCH_DELAY: Duration = Duration::from_millis(150);

/// Width of the search field.
const FIELD_W: f64 = 260.0;
/// Height of the band the bar takes over the page while it is open.
pub const BAND_H: f64 = 40.0;
/// Width of each step button and of the close button.
const BTN_W: f64 = 72.0;
const PAD: f64 = 8.0;
const GAP: f64 = 6.0;

/// State only this slice reads; `ChromeState` holds it.
#[derive(Default)]
pub struct Own {
    pub open: bool,
    pub query: String,
    /// Ctrl+A selected the whole query: the next typed text or Backspace replaces it.
    pub all: bool,
    /// Matches the page reported for `query`; `None` until it answers.
    pub count: Option<u32>,
    /// Reason the search could not start on the active tab.
    pub notice: Notice,
    /// When the pending debounced search should run.
    pub due: Option<Instant>,
    /// Tab and address the count and notice belong to.
    pub scope: (Option<u32>, String),
}

/// Why a find-in-page step did not run.
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    #[default]
    None,
    NoPage,
    Unsupported,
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

/// What the count line says. Nothing before a search. "Busca indisponível neste motor" when
/// the engine cannot search. "Nenhuma página para pesquisar" when there is no active page.
/// Otherwise the total only: "N resultados", "1 resultado". "Sem resultados" only when the
/// page reported zero.
pub fn count_label(query: &str, notice: Notice, count: Option<u32>) -> Option<String> {
    if query.is_empty() {
        return None;
    }
    match notice {
        Notice::Unsupported => return Some("Busca indisponível neste motor".to_owned()),
        Notice::NoPage => return Some("Nenhuma página para pesquisar".to_owned()),
        Notice::None => {}
    }
    match count? {
        0 => Some("Sem resultados".to_owned()),
        1 => Some("1 resultado".to_owned()),
        total => Some(format!("{total} resultados")),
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
    own.notice = Notice::None;
    own.due = None;
    NativeAction::FindEnd
}

/// Keys while the bar is open (and Ctrl+F, which opens it). `None` leaves the key to the page.
pub fn key(own: &mut Own, press: &KeyPress) -> Option<NativeAction> {
    key_at(own, press, Instant::now())
}

pub fn key_at(own: &mut Own, press: &KeyPress, now: Instant) -> Option<NativeAction> {
    let plain = !press.ctrl && !press.alt;
    let opens = (press.key == "f" && press.ctrl && !press.shift && !press.alt)
        || (press.key == "F3" && plain && !own.open);
    if opens {
        open(own);
        own.all = !own.query.is_empty();
        return Some(NativeAction::LayoutChanged);
    }
    if !own.open {
        return None;
    }
    if press.key == "a" && press.ctrl && !press.shift && !press.alt {
        own.all = true;
        return Some(NativeAction::Redraw);
    }
    match press.key {
        "Escape" if plain => Some(close(own)),
        "F3" if plain => {
            own.due = None;
            Some(search(own, press.shift))
        }
        "Enter" if plain => {
            own.due = None;
            Some(search(own, press.shift))
        }
        "Backspace" if plain => {
            if own.all {
                own.query.clear();
                own.all = false;
            } else {
                own.query.pop();
            }
            own.count = None;
            own.notice = Notice::None;
            own.due = Some(now + SEARCH_DELAY);
            Some(NativeAction::Redraw)
        }
        _ => None,
    }
}

/// Typed text becomes the query and schedules a debounced search.
pub fn text(own: &mut Own, typed: &str) -> Option<NativeAction> {
    text_at(own, typed, Instant::now())
}

pub fn text_at(own: &mut Own, typed: &str, now: Instant) -> Option<NativeAction> {
    if !own.open {
        return None;
    }
    if own.all {
        own.query.clear();
        own.all = false;
    }
    own.query.extend(typed.chars().filter(|c| !c.is_control()));
    own.count = None;
    own.notice = Notice::None;
    own.due = Some(now + SEARCH_DELAY);
    Some(NativeAction::Redraw)
}

/// Deadline of the pending debounced search, if any.
pub fn next_due(own: &Own) -> Option<Instant> {
    own.due
}

/// Fires the pending debounced search once `now` reaches its deadline.
pub fn take_due(own: &mut Own, now: Instant) -> Option<NativeAction> {
    let due = own.due?;
    if now < due {
        return None;
    }
    own.due = None;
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
    let h = rect.h.min(BAND_H).max(0.0);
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
    if let (Some(at), Some(label)) = (l.count_at, count_label(&own.query, own.notice, own.count)) {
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
    // F3 with the bar closed opens it, as Ctrl+F does. F3 with the bar open steps the matches
    // even while the address bar has the focus. Enter and Esc stay with the bar.
    let f3_opens = press.key == "F3" && !press.ctrl && !press.alt && !state.parts.findbar.own.open;
    let opens = (press.key == "f" && press.ctrl && !press.shift && !press.alt) || f3_opens;
    if state.omnibox.focused && !opens && press.key != "F3" {
        return None;
    }
    if opens {
        palette::shut(state);
    }
    if opens && state.omnibox.focused {
        state.stash_draft();
        let active = ChromeState::display_url(&state.snap.active_url).to_owned();
        state.omnibox.blur_with(&active);
    }
    key(&mut state.parts.findbar.own, press)
}

/// Closes the bar so the palette can take its place. Some(FindEnd) if the bar was open.
pub(super) fn shut(state: &mut ChromeState) -> Option<NativeAction> {
    let own = &mut state.parts.findbar.own;
    own.open.then(|| close(own))
}

/// Typed text goes to the address bar while it has the focus, even if the find bar is open.
pub fn on_text(state: &mut ChromeState, typed: &str) -> Option<NativeAction> {
    if state.omnibox.focused {
        return None;
    }
    text(&mut state.parts.findbar.own, typed)
}

/// Stores the total the page reported for the current search.
pub fn set_count(state: &mut ChromeState, total: u32) {
    let own = &mut state.parts.findbar.own;
    own.count = Some(total);
    own.notice = Notice::None;
}

/// Records why the active tab could not be searched.
pub fn set_notice(state: &mut ChromeState, notice: Notice) {
    let own = &mut state.parts.findbar.own;
    own.count = None;
    own.notice = notice;
}

/// Records the tab and address now shown. A new tab or a new address drops the pending
/// search, the count and the notice, because they belong to the old page. True if it dropped them.
/// What changed in the tab and address the bar is about.
pub struct ScopeChange {
    pub changed: bool,
    /// The tab that was left while the bar was open. Its highlight must be cleared.
    pub left: Option<u32>,
}

/// A tab change closes the bar and forgets its text, also when it came from a private tab. A
/// new address in the same tab only drops the pending search and the count.
pub fn scope_changed(own: &mut Own, tab: Option<u32>, url: &str) -> ScopeChange {
    if own.scope.0 == tab && own.scope.1 == url {
        return ScopeChange { changed: false, left: None };
    }
    let previous = own.scope.0;
    let tab_changed = previous != tab;
    let known = previous.is_some();
    let left = if tab_changed && known && own.open { previous } else { None };
    own.scope = (tab, url.to_owned());
    if tab_changed && known {
        forget(own);
    } else {
        own.count = None;
        own.notice = Notice::None;
        own.due = None;
    }
    ScopeChange { changed: true, left }
}

/// Closes the bar and forgets its text, count and pending search.
fn forget(own: &mut Own) {
    own.open = false;
    own.query.clear();
    own.count = None;
    own.notice = Notice::None;
    own.due = None;
}

pub fn tick(_anim: &mut Anim, _now: Instant) -> Option<Rect> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_switch_closes_the_bar_and_forgets_the_query() {
        let mut own = Own::default();
        let base = Instant::now();
        assert!(scope_changed(&mut own, Some(1), "https://private.example").changed);
        open(&mut own);
        let _ = text_at(&mut own, "ab", base);
        let change = scope_changed(&mut own, Some(2), "https://other.example");
        assert!(change.changed);
        assert_eq!(change.left, Some(1));
        assert!(!own.open);
        assert_eq!(own.query, "");
    }

    #[test]
    fn first_tab_seen_keeps_a_bar_opened_before_the_scope_was_known() {
        let mut own = Own::default();
        open(&mut own);
        let change = scope_changed(&mut own, Some(7), "https://a.example");
        assert!(change.changed);
        assert_eq!(change.left, None);
        assert!(own.open);
    }

    #[test]
    fn same_tab_keeps_the_bar_and_the_query() {
        let mut own = Own::default();
        let base = Instant::now();
        let _ = scope_changed(&mut own, Some(1), "https://a.example");
        open(&mut own);
        let _ = text_at(&mut own, "ab", base);
        let change = scope_changed(&mut own, Some(1), "https://a.example");
        assert!(!change.changed);
        assert_eq!(change.left, None);
        assert!(own.open);
        assert_eq!(own.query, "ab");
    }

    #[test]
    fn new_address_in_the_same_tab_keeps_the_bar_open() {
        let mut own = Own::default();
        let base = Instant::now();
        let _ = scope_changed(&mut own, Some(1), "https://a.example");
        open(&mut own);
        let _ = text_at(&mut own, "ab", base);
        let change = scope_changed(&mut own, Some(1), "https://b.example");
        assert!(change.changed);
        assert_eq!(change.left, None);
        assert!(own.open);
    }

    #[test]
    fn address_bar_focus_keeps_typing_and_enter_out_of_the_find_bar() {
        let mut state = ChromeState::default();
        let _ = on_key(&mut state, &KeyPress { key: "f", ctrl: true, shift: false, alt: false });
        state.omnibox.focus_with("");
        assert_eq!(on_text(&mut state, "ab"), None);
        assert_eq!(on_key(&mut state, &KeyPress { key: "Enter", ctrl: false, shift: false, alt: false }), None);
        assert_eq!(state.parts.findbar.own.query, "");
    }

    fn press(key: &'static str, ctrl: bool, shift: bool) -> KeyPress {
        KeyPress { key, ctrl, shift, alt: false }
    }

    #[test]
    fn ctrl_f_opens_and_keeps_the_query() {
        let mut own = Own { query: "abc".into(), ..Own::default() };
        assert_eq!(key(&mut own, &press("f", true, false)), Some(NativeAction::LayoutChanged));
        assert!(own.open);
        assert_eq!(own.query, "abc");
    }

    #[test]
    fn closed_bar_ignores_enter_and_typing_but_f3_opens_it() {
        let mut own = Own::default();
        assert_eq!(key(&mut own, &press("F3", false, false)), Some(NativeAction::LayoutChanged));
        assert!(own.open);
        let mut closed = Own::default();
        assert_eq!(key(&mut closed, &press("Enter", false, false)), None);
        assert_eq!(text(&mut closed, "a"), None);
    }

    #[test]
    fn f3_and_enter_go_forward_shift_goes_back() {
        let mut own = Own { open: true, query: "x".into(), ..Own::default() };
        let next = NativeAction::Find { text: "x".into(), backwards: false, clear: false };
        let prev = NativeAction::Find { text: "x".into(), backwards: true, clear: false };
        assert_eq!(key(&mut own, &press("F3", false, false)), Some(next.clone()));
        assert_eq!(key(&mut own, &press("Enter", false, false)), Some(next));
        assert_eq!(key(&mut own, &press("F3", false, true)), Some(prev.clone()));
        assert_eq!(key(&mut own, &press("Enter", false, true)), Some(prev));
    }

    #[test]
    fn escape_closes_and_clears_the_highlight() {
        let mut own = Own { open: true, query: "x".into(), count: Some(3), ..Own::default() };
        let action = key(&mut own, &press("Escape", false, false));
        assert_eq!(action, Some(NativeAction::FindEnd));
        assert!(!own.open);
        assert_eq!(own.count, None);
    }

    #[test]
    fn typing_searches_and_forgets_the_old_count() {
        let base = Instant::now();
        let mut own = Own { open: true, query: String::new(), count: Some(4), notice: Notice::Unsupported, ..Own::default() };
        let action = text_at(&mut own, "ab", base);
        assert_eq!(own.query, "ab");
        assert_eq!(own.count, None);
        assert_eq!(own.notice, Notice::None);
        assert_eq!(action, Some(NativeAction::Redraw));
        assert_eq!(take_due(&mut own, base + SEARCH_DELAY), Some(NativeAction::Find { text: "ab".into(), backwards: false, clear: false }));
    }

    #[test]
    fn empty_query_clears_instead_of_searching() {
        let base = Instant::now();
        let mut own = Own { open: true, query: "a".into(), ..Own::default() };
        let action = key_at(&mut own, &press("Backspace", false, false), base);
        assert_eq!(action, Some(NativeAction::Redraw));
        assert_eq!(take_due(&mut own, base + SEARCH_DELAY), Some(NativeAction::Find { text: String::new(), backwards: false, clear: true }));
    }

    #[test]
    fn typing_waits_for_the_delay() {
        let base = Instant::now();
        let mut own = Own { open: true, ..Own::default() };
        assert_eq!(text_at(&mut own, "a", base), Some(NativeAction::Redraw));
        assert_eq!(take_due(&mut own, base), None);
        assert_eq!(
            take_due(&mut own, base + SEARCH_DELAY),
            Some(NativeAction::Find { text: "a".into(), backwards: false, clear: false })
        );
        assert_eq!(take_due(&mut own, base + SEARCH_DELAY), None);
    }

    #[test]
    fn enter_searches_at_once_and_drops_the_pending_search() {
        let base = Instant::now();
        let mut own = Own { open: true, ..Own::default() };
        assert_eq!(text_at(&mut own, "a", base), Some(NativeAction::Redraw));
        assert_eq!(
            key(&mut own, &press("Enter", false, false)),
            Some(NativeAction::Find { text: "a".into(), backwards: false, clear: false })
        );
        assert_eq!(own.due, None);
    }

    #[test]
    fn escape_drops_the_pending_search() {
        let base = Instant::now();
        let mut own = Own { open: true, ..Own::default() };
        assert_eq!(text_at(&mut own, "a", base), Some(NativeAction::Redraw));
        assert_eq!(key(&mut own, &press("Escape", false, false)), Some(NativeAction::FindEnd));
        assert_eq!(own.due, None);
    }

    #[test]
    fn count_label_states() {
        assert_eq!(count_label("", Notice::None, Some(3)), None);
        assert_eq!(count_label("a", Notice::None, None), None);
        assert_eq!(count_label("a", Notice::None, Some(0)).as_deref(), Some("Sem resultados"));
        assert_eq!(count_label("a", Notice::None, Some(1)).as_deref(), Some("1 resultado"));
        assert_eq!(count_label("a", Notice::None, Some(5)).as_deref(), Some("5 resultados"));
        assert_eq!(count_label("a", Notice::NoPage, Some(5)).as_deref(), Some("Nenhuma página para pesquisar"));
        assert_eq!(count_label("a", Notice::Unsupported, None).as_deref(), Some("Busca indisponível neste motor"));
    }

    #[test]
    fn unsupported_engine_says_so_and_never_shows_zero() {
        let c = Some(0);
        assert_eq!(count_label("a", Notice::Unsupported, c).as_deref(), Some("Busca indisponível neste motor"));
        assert_eq!(count_label("a", Notice::Unsupported, None).as_deref(), Some("Busca indisponível neste motor"));
        assert_eq!(count_label("a", Notice::NoPage, None).as_deref(), Some("Nenhuma página para pesquisar"));
        assert_eq!(count_label("", Notice::Unsupported, None), None);
        assert_eq!(count_label("", Notice::NoPage, None), None);
    }

    #[test]
    fn set_notice_replaces_count_and_set_count_clears_it() {
        let mut state = ChromeState::default();
        state.parts.findbar.own.open = true;
        state.parts.findbar.own.query = "a".into();
        set_notice(&mut state, Notice::Unsupported);
        assert_eq!(state.parts.findbar.own.notice, Notice::Unsupported);
        assert_eq!(state.parts.findbar.own.count, None);
        set_notice(&mut state, Notice::NoPage);
        assert_eq!(state.parts.findbar.own.notice, Notice::NoPage);
        set_count(&mut state, 2);
        assert_eq!(state.parts.findbar.own.notice, Notice::None);
        assert_eq!(state.parts.findbar.own.count, Some(2));
    }

    #[test]
    fn scope_change_drops_pending_search_count_and_notice() {
        let base = Instant::now();
        let mut own = Own { open: true, query: "a".into(), count: Some(2), notice: Notice::NoPage, due: Some(base), ..Own::default() };
        assert!(scope_changed(&mut own, Some(1), "https://a.test/").changed);
        assert_eq!((own.count, own.notice, own.due), (None, Notice::None, None));
        own.due = Some(base);
        assert!(!scope_changed(&mut own, Some(1), "https://a.test/").changed);
        assert_eq!(own.due, Some(base));
        assert!(scope_changed(&mut own, Some(1), "https://b.test/").changed);
    }

    #[test]
    fn leaving_a_private_tab_closes_the_bar_and_clears_the_query() {
        let mut own = Own::default();
        let base = Instant::now();
        let _ = scope_changed(&mut own, Some(9), "https://private.example");
        open(&mut own);
        let _ = text_at(&mut own, "segredo", base);
        let change = scope_changed(&mut own, Some(1), "https://a.example");
        assert!(change.changed);
        assert_eq!(change.left, Some(9));
        assert!(!own.open);
        assert_eq!(own.query, "");
    }

    #[test]
    fn tab_change_while_closed_reports_no_left_tab() {
        let mut own = Own::default();
        let _ = scope_changed(&mut own, Some(1), "https://a.example");
        let change = scope_changed(&mut own, Some(2), "https://b.example");
        assert!(change.changed);
        assert_eq!(change.left, None);
        assert!(!own.open);
    }

    #[test]
    fn same_tab_and_address_changes_nothing() {
        let mut own = Own::default();
        let _ = scope_changed(&mut own, Some(1), "https://a.example");
        open(&mut own);
        let change = scope_changed(&mut own, Some(1), "https://a.example");
        assert!(!change.changed);
        assert!(own.open);
    }
}
