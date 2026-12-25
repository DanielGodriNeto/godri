//! U-C1 command palette. F2 opens it over the page; typing filters a fixed list of commands
//! that already exist. Enter runs the picked one, Esc or F2 closes it and returns the keyboard.

use std::borrow::Cow;
use std::time::{Duration, Instant};

use godri_chrome::contract::{hit, Item, ItemFlags, Role};
use godri_chrome::{Align, Font, Surface};

use super::*;

/// Width of the palette box, in window pixels.
const BOX_W: f64 = 440.0;
/// Height of the query row and of each command row.
const ROW_H: f64 = 30.0;
/// Most rows shown at once; the rest stay reachable by typing.
const MAX_ROWS: usize = 8;
/// Distance from the top of the window to the palette.
pub(super) const TOP: f64 = 64.0;
/// Least space kept between the palette box and the window edges.
const MARGIN: f64 = 8.0;
/// Hit target for the palette box itself, so clicks inside do not close it.
const FRAME: u32 = u32::MAX;

/// A command the palette can run. Each one maps to an action that already exists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    NewTab,
    NewPrivateTab,
    Reload,
    Back,
    Forward,
    Bookmark,
    FocusOmnibox,
    ZoomReset,
}

/// Label, shortcut shown on the right, command. Labels are Portuguese, as in the menus.
pub const COMMANDS: &[(&str, &str, Cmd)] = &[
    ("Nova aba", "Ctrl+T", Cmd::NewTab),
    ("Nova aba privada", "Ctrl+Shift+N", Cmd::NewPrivateTab),
    ("Recarregar", "Ctrl+R", Cmd::Reload),
    ("Voltar", "Alt+←", Cmd::Back),
    ("Avançar", "Alt+→", Cmd::Forward),
    ("Favoritar esta página", "Ctrl+D", Cmd::Bookmark),
    ("Ir para o endereço", "Ctrl+L", Cmd::FocusOmnibox),
    ("Zoom 100%", "Ctrl+0", Cmd::ZoomReset),
];

/// Page focus events this soon after opening are late WebView2 events, not user clicks.
const PAGE_FOCUS_GRACE: Duration = Duration::from_millis(300);

/// State only this slice reads; `ChromeState` holds it.
#[derive(Default)]
pub struct Own {
    pub open: bool,
    pub query: String,
    /// Index into the filtered list, not into `COMMANDS`.
    pub selected: usize,
    /// When F2 opened the palette.
    pub opened_at: Option<Instant>,
    /// Ctrl+A selected the whole query: the next typed text or Backspace replaces it.
    pub all: bool,
}

/// Running animations; empty while idle.
#[derive(Default)]
pub struct Anim;

/// Computed once per change and kept, so paint, clicks and names share it.
#[derive(Clone, Default, PartialEq)]
pub struct L {
    items: Vec<Item>,
    /// Command rows shown, as indexes into `COMMANDS`, in display order.
    shown: Vec<usize>,
    /// The palette box, at the layer's origin; empty when closed.
    frame: Option<Rect>,
    /// What the box shows, so the layer paints without `ChromeState`.
    query: String,
    /// The query is selected: painted lit, and replaced by the next text.
    all: bool,
    selected: usize,
}

impl L {
    /// Size of the box; zero when closed.
    pub fn size(&self) -> (f64, f64) {
        self.frame.map_or((0.0, 0.0), |f| (f.w, f.h))
    }
}

/// Lowercase and without the accents of Portuguese, so "pagina" finds "Página".
fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'ã' | 'â' => 'a',
            'é' | 'ê' => 'e',
            'í' => 'i',
            'ó' | 'ô' | 'õ' => 'o',
            'ú' | 'ü' => 'u',
            'ç' => 'c',
            other => other,
        })
        .collect()
}

/// Indexes into `COMMANDS` whose label contains every word of `query`.
pub fn filter(query: &str) -> Vec<usize> {
    let words: Vec<String> = fold(query).split_whitespace().map(str::to_owned).collect();
    COMMANDS
        .iter()
        .enumerate()
        .filter(|(_, (label, _, _))| {
            let label = fold(label);
            words.iter().all(|w| label.contains(w.as_str()))
        })
        .map(|(i, _)| i)
        .collect()
}

/// The action a command runs.
pub fn action(cmd: Cmd) -> NativeAction {
    match cmd {
        Cmd::NewTab => NativeAction::NewTab(None),
        Cmd::NewPrivateTab => NativeAction::NewPrivateTab,
        Cmd::Reload => NativeAction::Reload,
        Cmd::Back => NativeAction::Back,
        Cmd::Forward => NativeAction::Forward,
        Cmd::Bookmark => NativeAction::Bookmark,
        Cmd::FocusOmnibox => NativeAction::FocusOmnibox,
        Cmd::ZoomReset => NativeAction::ZoomReset,
    }
}

/// Moves the selection by `step`, stopping at both ends of `count` rows.
pub fn step_selection(selected: usize, count: usize, forward: bool) -> usize {
    match (count, forward) {
        (0, _) => 0,
        (n, true) => (selected + 1).min(n - 1),
        (_, false) => selected.saturating_sub(1),
    }
}

fn close(own: &mut Own) {
    own.open = false;
    own.opened_at = None;
    own.query.clear();
    own.selected = 0;
    own.all = false;
}

/// Closes the palette so the find bar can take its place.
pub(super) fn shut(state: &mut ChromeState) {
    close(&mut state.parts.palette.own);
}

/// Closes the palette when the page takes the focus, for example after a click in the page.
/// Focus events within `PAGE_FOCUS_GRACE` of opening are late and ignored. True if it closed.
pub fn dismiss(state: &mut ChromeState, now: Instant) -> bool {
    let own = &mut state.parts.palette.own;
    if !own.open || own.opened_at.is_some_and(|at| now.saturating_duration_since(at) < PAGE_FOCUS_GRACE) {
        return false;
    }
    close(own);
    true
}

/// The page window lays out nothing for the palette: it is a layer (`floating.rs`).
pub fn layout(_rect: Rect, _state: &ChromeState, _theme: &Theme) -> L {
    L::default()
}

/// The box for the layer window, `width` wide, with its top-left corner at (0, 0).
/// A window narrower than the box makes the box narrower, so it stays inside the window.
pub fn layer_layout(width: f64, state: &ChromeState) -> L {
    let own = &state.parts.palette.own;
    if !own.open {
        return L::default();
    }
    let shown: Vec<usize> = filter(&own.query).into_iter().take(MAX_ROWS).collect();
    let box_w = BOX_W.min((width - 2.0 * MARGIN).max(0.0));
    let height = ROW_H * (1.0 + shown.len() as f64) + 8.0;
    let frame = Rect::new(0.0, 0.0, box_w, height);
    let mut items = Vec::with_capacity(shown.len() + 1);
    items.push(Item {
        target: HitTarget::Part(Slot::Palette, FRAME),
        rect: frame,
        role: Role::TextInput,
        flags: ItemFlags { enabled: true, selected: false, checked: false, focusable: false },
    });
    items.extend(shown.iter().enumerate().map(|(row, &cmd)| {
        let target = HitTarget::Part(Slot::Palette, cmd as u32);
        // Lit by the keyboard selection or by the pointer, as the main window's own rows are.
        let lit = row == own.selected || state.hovered == target;
        Item {
            target,
            rect: Rect::new(4.0, 4.0 + ROW_H * (row as f64 + 1.0), box_w - 8.0, ROW_H),
            role: Role::ListItem,
            flags: ItemFlags { enabled: true, selected: lit, checked: false, focusable: false },
        }
    }));
    L { items, shown, frame: Some(frame), query: own.query.clone(), all: own.all, selected: own.selected }
}

pub fn items(l: &L) -> &[Item] {
    &l.items
}

pub fn item_name<'a>(_l: &'a L, _state: &'a ChromeState, target: HitTarget) -> Cow<'a, str> {
    match target {
        HitTarget::Part(Slot::Palette, FRAME) => Cow::Borrowed("Buscar comando"),
        HitTarget::Part(Slot::Palette, cmd) => Cow::Borrowed(COMMANDS.get(cmd as usize).map_or("", |c| c.0)),
        _ => Cow::Borrowed(""),
    }
}

pub fn hit_test(l: &L, x: f64, y: f64) -> HitTarget {
    hit(items(l), x, y)
}

pub fn draw<S: Surface + ?Sized>(c: &S, l: &L, _state: &ChromeState, theme: &Theme) {
    paint(c, l, theme);
}

/// Paints the box from its layout alone: the layer window has no `ChromeState`.
pub(super) fn paint<S: Surface + ?Sized>(c: &S, l: &L, theme: &Theme) {
    let Some(frame) = l.frame else { return };
    c.round_rect(frame, 8.0, theme.bg2, Some(theme.line));
    let query_row = Rect::new(frame.x + 12.0, frame.y + 4.0, frame.w - 24.0, ROW_H);
    let shown_query = if l.query.is_empty() { "Digite um comando" } else { l.query.as_str() };
    let query_color = if l.query.is_empty() { theme.text3 } else { theme.text };
    if l.all && !l.query.is_empty() {
        c.round_rect(query_row, 4.0, theme.bg3, None);
    }
    c.text(Font::Ui, shown_query, query_row, query_color, Align::Left);
    for (row, item) in l.items.iter().filter(|i| i.target != HitTarget::Part(Slot::Palette, FRAME)).enumerate() {
        if item.flags.selected {
            c.round_rect(item.rect, 6.0, theme.bg3, None);
        }
        let label_rect = Rect::new(item.rect.x + 10.0, item.rect.y, item.rect.w - 20.0, item.rect.h);
        c.text(Font::Ui, item_label(l, item), label_rect, theme.text, Align::Left);
        if let Some(cmd) = l.shown.get(row).and_then(|&i| COMMANDS.get(i)) {
            c.text(Font::Small, cmd.1, label_rect, theme.text3, Align::Right);
        }
    }
}

fn item_label(l: &L, item: &Item) -> &'static str {
    match item.target {
        HitTarget::Part(Slot::Palette, cmd) if l.shown.contains(&(cmd as usize)) => {
            COMMANDS.get(cmd as usize).map_or("", |c| c.0)
        }
        _ => "",
    }
}

/// Runs the command at `index` into `COMMANDS` and closes the palette.
fn run(state: &mut ChromeState, index: usize) -> Option<NativeAction> {
    let (_, _, cmd) = *COMMANDS.get(index)?;
    close(&mut state.parts.palette.own);
    if matches!(cmd, Cmd::NewTab | Cmd::NewPrivateTab) {
        state.open_new_tab_bar();
    }
    Some(action(cmd))
}

/// Clicks inside the box stay open; command rows run; clicks outside close the palette.
pub fn on_click(state: &mut ChromeState, target: &HitTarget) -> Option<NativeAction> {
    if !state.parts.palette.own.open {
        return None;
    }
    match target {
        HitTarget::Part(Slot::Palette, FRAME) => Some(NativeAction::Redraw),
        HitTarget::Part(Slot::Palette, cmd) => run(state, *cmd as usize),
        _ => {
            close(&mut state.parts.palette.own);
            Some(NativeAction::Redraw)
        }
    }
}

/// F2 toggles the palette. While it is open, Esc, Enter, the arrows and Backspace work on it.
pub fn on_key(state: &mut ChromeState, press: &KeyPress) -> Option<NativeAction> {
    let plain = !press.ctrl && !press.alt && !press.shift;
    if press.key == "F2" && plain {
        if state.parts.palette.own.open {
            close(&mut state.parts.palette.own);
            return Some(NativeAction::Redraw);
        }
        // The find bar and the palette never show together: opening the palette closes the bar.
        let closed_bar = findbar::shut(state);
        let own = &mut state.parts.palette.own;
        own.open = true;
        own.opened_at = Some(Instant::now());
        return Some(closed_bar.unwrap_or(NativeAction::Redraw));
    }
    let own = &mut state.parts.palette.own;
    if !own.open {
        return None;
    }
    if press.key == "a" && press.ctrl && !press.shift && !press.alt {
        own.all = true;
        return Some(NativeAction::Redraw);
    }
    match press.key {
        "Escape" => {
            close(own);
            Some(NativeAction::Redraw)
        }
        "ArrowDown" => {
            own.selected = step_selection(own.selected, filter(&own.query).len().min(MAX_ROWS), true);
            Some(NativeAction::Redraw)
        }
        "ArrowUp" => {
            own.selected = step_selection(own.selected, filter(&own.query).len().min(MAX_ROWS), false);
            Some(NativeAction::Redraw)
        }
        "Backspace" => {
            if own.all {
                own.query.clear();
                own.all = false;
            } else {
                own.query.pop();
            }
            own.selected = 0;
            Some(NativeAction::Redraw)
        }
        "Enter" => {
            let index = filter(&own.query).get(own.selected).copied();
            match index {
                Some(i) => run(state, i),
                None => {
                    close(&mut state.parts.palette.own);
                    Some(NativeAction::Redraw)
                }
            }
        }
        _ => None,
    }
}

/// Typed text goes into the query while the palette is open.
pub fn on_text(state: &mut ChromeState, text: &str) -> Option<NativeAction> {
    let own = &mut state.parts.palette.own;
    if !own.open {
        return None;
    }
    if own.all {
        own.query.clear();
        own.all = false;
    }
    own.query.extend(text.chars().filter(|c| !c.is_control()));
    own.selected = 0;
    Some(NativeAction::Redraw)
}

/// Area to repaint while an animation runs; `None` when still.
pub fn tick(_anim: &mut Anim, _now: Instant) -> Option<Rect> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(query: &str) -> Vec<&'static str> {
        filter(query).into_iter().map(|i| COMMANDS[i].0).collect()
    }

    #[test]
    fn empty_query_lists_every_command_in_order() {
        assert_eq!(filter("").len(), COMMANDS.len());
        assert_eq!(filter("   ").len(), COMMANDS.len());
    }

    #[test]
    fn filter_ignores_case_and_accents() {
        assert_eq!(labels("PAGINA"), vec!["Favoritar esta página"]);
        assert_eq!(labels("favoritar"), vec!["Favoritar esta página"]);
    }

    #[test]
    fn every_word_must_match() {
        assert_eq!(labels("nova privada"), vec!["Nova aba privada"]);
        assert!(labels("nova zoom").is_empty());
    }

    #[test]
    fn unknown_text_shows_nothing() {
        assert!(filter("xyzzy").is_empty());
    }

    #[test]
    fn selection_stops_at_both_ends() {
        assert_eq!(step_selection(0, 3, false), 0);
        assert_eq!(step_selection(2, 3, true), 2);
        assert_eq!(step_selection(0, 3, true), 1);
        assert_eq!(step_selection(0, 0, true), 0);
    }

    #[test]
    fn every_command_has_an_action() {
        for (_, _, cmd) in COMMANDS {
            let _ = action(*cmd);
        }
    }

    fn key(k: &'static str) -> KeyPress {
        KeyPress { key: k, ctrl: false, shift: false, alt: false }
    }

    fn ctrl_a() -> KeyPress {
        KeyPress { key: "a", ctrl: true, shift: false, alt: false }
    }

    #[test]
    fn ctrl_a_then_typing_replaces_the_query() {
        let mut state = ChromeState::default();
        on_key(&mut state, &key("F2"));
        on_text(&mut state, "abc");
        assert_eq!(on_key(&mut state, &ctrl_a()), Some(NativeAction::Redraw));
        assert!(state.parts.palette.own.all, "the query is selected");
        on_text(&mut state, "x");
        assert_eq!(state.parts.palette.own.query, "x");
        assert!(!state.parts.palette.own.all);
    }

    #[test]
    fn ctrl_a_then_backspace_clears_the_query() {
        let mut state = ChromeState::default();
        on_key(&mut state, &key("F2"));
        on_text(&mut state, "abc");
        on_key(&mut state, &ctrl_a());
        on_key(&mut state, &key("Backspace"));
        assert_eq!(state.parts.palette.own.query, "");
    }

    #[test]
    fn backspace_without_select_all_removes_one_letter() {
        let mut state = ChromeState::default();
        on_key(&mut state, &key("F2"));
        on_text(&mut state, "abc");
        on_key(&mut state, &key("Backspace"));
        assert_eq!(state.parts.palette.own.query, "ab");
    }

    #[test]
    fn f2_opens_then_closes_palette() {
        let mut state = ChromeState::default();
        assert!(!state.parts.palette.own.open);
        assert_eq!(on_key(&mut state, &key("F2")), Some(NativeAction::Redraw));
        assert!(state.parts.palette.own.open);
        assert_eq!(on_key(&mut state, &key("F2")), Some(NativeAction::Redraw));
        assert!(!state.parts.palette.own.open);
    }

    #[test]
    fn escape_closes_palette() {
        let mut state = ChromeState::default();
        state.parts.palette.own.open = true;
        assert_eq!(on_key(&mut state, &key("Escape")), Some(NativeAction::Redraw));
        assert!(!state.parts.palette.own.open);
    }

    #[test]
    fn arrow_down_then_enter_runs_second_filtered_command() {
        let mut state = ChromeState::default();
        state.parts.palette.own.open = true;
        state.parts.palette.own.query = "nova".to_owned();
        let expected = action(COMMANDS[filter("nova")[1]].2);
        assert_eq!(on_key(&mut state, &key("ArrowDown")), Some(NativeAction::Redraw));
        assert_eq!(on_key(&mut state, &key("Enter")), Some(expected));
        assert!(!state.parts.palette.own.open);
    }

    #[test]
    fn click_outside_closes_palette() {
        let mut state = ChromeState::default();
        state.parts.palette.own.open = true;
        assert_eq!(on_click(&mut state, &HitTarget::None), Some(NativeAction::Redraw));
        assert!(!state.parts.palette.own.open);
    }

    #[test]
    fn click_frame_keeps_palette_open() {
        let mut state = ChromeState::default();
        state.parts.palette.own.open = true;
        assert_eq!(on_click(&mut state, &HitTarget::Part(Slot::Palette, FRAME)), Some(NativeAction::Redraw));
        assert!(state.parts.palette.own.open);
    }

    #[test]
    fn click_command_row_runs_its_action() {
        let mut state = ChromeState::default();
        state.parts.palette.own.open = true;
        let expected = action(COMMANDS[0].2);
        assert_eq!(on_click(&mut state, &HitTarget::Part(Slot::Palette, 0)), Some(expected));
        assert!(!state.parts.palette.own.open);
    }

    #[test]
    fn page_focus_closes_an_open_palette() {
        let mut state = ChromeState::default();
        state.parts.palette.own.open = true;
        assert!(dismiss(&mut state, Instant::now()));
        assert!(!state.parts.palette.own.open);
    }

    #[test]
    fn page_focus_on_a_closed_palette_reports_nothing() {
        let mut state = ChromeState::default();
        assert!(!dismiss(&mut state, Instant::now()));
    }

    #[test]
    fn late_page_focus_right_after_opening_is_ignored() {
        let base = Instant::now();
        let mut state = ChromeState::default();
        state.parts.palette.own.open = true;
        state.parts.palette.own.opened_at = Some(base);
        assert!(!dismiss(&mut state, base + Duration::from_millis(299)));
        assert!(state.parts.palette.own.open);
        assert!(dismiss(&mut state, base + Duration::from_millis(300)));
        assert!(!state.parts.palette.own.open);
    }

    #[test]
    fn new_tab_commands_open_a_tab_and_focus_the_bar() {
        let mut state = ChromeState::default();
        state.parts.palette.own.open = true;
        assert_eq!(on_key(&mut state, &key("Enter")), Some(NativeAction::NewTab(None)));
        assert!(state.omnibox.focused);
        state.parts.palette.own.open = true;
        state.parts.palette.own.selected = 1;
        assert_eq!(on_key(&mut state, &key("Enter")), Some(NativeAction::NewPrivateTab));
    }

    #[test]
    fn zoom_reset_command_goes_to_the_default_zoom_like_ctrl_0() {
        assert_eq!(action(Cmd::ZoomReset), NativeAction::ZoomReset);
    }
}

#[cfg(test)]
mod layer_tests {
    use super::*;

    fn open_state() -> ChromeState {
        let mut state = ChromeState::default();
        state.parts.palette.own.open = true;
        state
    }

    #[test]
    fn the_box_stays_inside_the_window_at_any_width() {
        let state = open_state();
        for width in [120.0, 300.0, 440.0, 1200.0] {
            let frame = layer_layout(width, &state).frame.expect("an open palette has a box");
            assert!(frame.x >= 0.0 && frame.right() <= width, "width {width}: {frame:?}");
        }
    }

    #[test]
    fn a_closed_palette_has_no_box() {
        assert_eq!(layer_layout(1200.0, &ChromeState::default()).size(), (0.0, 0.0));
    }

    #[test]
    fn the_row_under_the_pointer_is_lit_and_only_a_change_repaints() {
        let mut state = open_state();
        let third = HitTarget::Part(Slot::Palette, 2);
        let third_again = third.clone();
        let before = layer_layout(1200.0, &state);
        state.hovered = third.clone();
        let on = layer_layout(1200.0, &state);
        let lit = |l: &L| items(l).iter().any(|i| i.target == third_again && i.flags.selected);
        assert!(lit(&on), "the hovered row is lit");
        assert!(!lit(&before), "not lit before the pointer comes");
        assert!(on == layer_layout(1200.0, &state), "same target, same layout: no repaint");
        assert!(on != before, "a new target changes the layout");
    }

    #[test]
    fn a_selected_query_is_lit_in_the_layer() {
        let mut state = open_state();
        assert!(!layer_layout(1200.0, &state).all);
        state.parts.palette.own.all = true;
        state.parts.palette.own.query = "abc".into();
        assert!(layer_layout(1200.0, &state).all);
    }

    #[test]
    fn the_page_window_lays_out_no_palette() {
        let theme = Theme::koi_dark();
        let l = layout(Rect::new(0.0, 0.0, 1200.0, 800.0), &open_state(), &theme);
        assert!(items(&l).is_empty());
    }
}
