//! UI v4 tab line. One slice for the five positions; the shape of `rect` picks
//! the form: a row (top and bottom), a column (left, right and the revealed
//! strip), a 48 px icon column, or the 6 px edge shown while tabs are off.

use std::borrow::Cow;

use crate::contract::{self, Item, ItemFlags, Role};
use crate::state::{ChromeState, ChromeTab, HitTarget, Slot};
use crate::surface::Rect;
use crate::theme::Theme;

/// `Part(Slot::Tabs, EDGE)`: the edge that reveals the hidden tabs.
pub const EDGE: u32 = 0;
/// `Part(Slot::Tabs, SPACE + i)`: the workspace `snap.workspaces[i]`.
pub const SPACE: u32 = 100;
/// Passo em px de uma linha da roda do mouse na coluna de abas.
pub const ROW_STEP: f64 = TAB_H + GAP;

const TAB_H: f64 = 32.0;
const TAB_MIN: f64 = 36.0;
const TAB_MAX: f64 = 180.0;
const ACTIVE_MIN: f64 = 140.0;
const GAP: f64 = 2.0;
const BTN: f64 = 30.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Form {
    Row,
    Column,
    Icons,
    Edge,
}

#[derive(Clone, Debug)]
struct Entry {
    /// Position in `snap.tabs`.
    index: usize,
    id: u32,
    rect: Rect,
    letter: String,
}

#[derive(Clone, Debug)]
pub struct L {
    area: Rect,
    form: Form,
    entries: Vec<Entry>,
    spaces: Vec<(usize, Rect)>,
    /// Text of the single-line button of narrow windows.
    summary: Option<(String, String)>,
    /// The tab named on that button is private.
    summary_private: bool,
    /// Deslocamento vertical efetivo (px) da lista de abas não fixadas.
    scroll_offset: f64,
    max_scroll: f64,
    /// Área visível da lista de abas (recorte do desenho).
    clip: Rect,
    items: Vec<Item>,
}

fn push(items: &mut Vec<Item>, target: HitTarget, rect: Rect, role: Role) {
    let flags = ItemFlags { enabled: true, focusable: true, ..ItemFlags::default() };
    items.push(Item { target, rect, role, flags });
}

/// Indices into `snap.tabs` of the current workspace, pinned tabs first.
fn order(state: &ChromeState) -> Vec<usize> {
    let snap = &state.snap;
    let here = |t: &ChromeTab| snap.workspace.is_empty() || t.workspace == snap.workspace;
    let mut list: Vec<usize> = (0..snap.tabs.len()).filter(|&i| here(&snap.tabs[i])).collect();
    list.sort_by_key(|&i| !snap.tabs[i].pinned);
    list
}

fn letter(title: &str) -> String {
    title.chars().find(|c| c.is_alphanumeric()).map_or_else(String::new, |c| c.to_uppercase().collect())
}

fn add_tab(l: &mut L, state: &ChromeState, index: usize, full: Rect, shown: Rect) {
    let tab = &state.snap.tabs[index];
    push(&mut l.items, HitTarget::Tab(tab.id), shown, Role::Tab);
    if let Some(item) = l.items.last_mut() {
        item.flags.selected = tab.active;
    }
    let closable = !tab.pinned && l.form != Form::Icons && (full.w >= 72.0 || (tab.active && full.w >= 54.0));
    if closable {
        let ch = shown.h.min(18.0);
        let close = Rect::new(shown.right() - 24.0, shown.y + (shown.h - ch) / 2.0, 18.0, ch);
        push(&mut l.items, HitTarget::TabClose(tab.id), close, Role::Button);
    }
    l.entries.push(Entry { index, id: tab.id, rect: full, letter: letter(&tab.title) });
}

fn form_of(rect: Rect) -> Form {
    if rect.w <= 8.0 {
        Form::Edge
    } else if rect.h <= rect.w {
        Form::Row
    } else if rect.w <= 60.0 {
        Form::Icons
    } else {
        Form::Column
    }
}

pub fn accepts_wheel(rect: Rect) -> bool {
    matches!(form_of(rect), Form::Column | Form::Icons)
}

pub fn layout(rect: Rect, state: &ChromeState, _theme: &Theme) -> L {
    let form = form_of(rect);
    let mut l = L {
        area: rect,
        form,
        entries: Vec::new(),
        spaces: Vec::new(),
        summary: None,
        summary_private: false,
        scroll_offset: 0.0,
        max_scroll: 0.0,
        clip: rect,
        items: Vec::new(),
    };
    match form {
        Form::Edge => push(&mut l.items, HitTarget::Part(Slot::Tabs, EDGE), rect, Role::Button),
        Form::Row => row(&mut l, state),
        Form::Column | Form::Icons => column(&mut l, state),
    }
    l
}

/// Rola a coluna de abas em `delta` px; desativa `tab_reveal` e retorna se moveu.
pub fn scroll_by(state: &mut ChromeState, rect: Rect, theme: &Theme, delta: f64) -> bool {
    let l = layout(rect, state, theme);
    if !matches!(l.form, Form::Column | Form::Icons) {
        return false;
    }
    let next = (l.scroll_offset + delta).clamp(0.0, l.max_scroll);
    state.tab_reveal = false;
    state.tab_offset = next;
    (next - l.scroll_offset).abs() > 0.001
}

/// Workspace chips up to `limit` (right edge of a row or column, bottom of the
/// icon column). A row and the icon column drop what does not fit, but always
/// keep room for the current one; a column wraps. Returns the point after the last.
fn chips(l: &mut L, state: &ChromeState, mut x: f64, mut y: f64, limit: f64) -> (f64, f64) {
    let left = x;
    let only_current = l.form == Form::Row && l.area.w < 900.0;
    let inner = l.area.w - 8.0;
    let width = |l: &L, name: &str| match l.form {
        Form::Icons => inner,
        _ => (name.chars().count() as f64 * 7.4 + 16.0).min((limit - left).max(0.0)),
    };
    let current_name = state.snap.workspaces.iter().find(|n| **n == state.snap.workspace);
    // Room still owed to the current workspace, along the axis that runs out.
    let mut reserved = current_name.map_or(0.0, |n| match l.form {
        Form::Row => width(l, n) + GAP,
        Form::Icons => 26.0 + GAP,
        _ => 0.0,
    });
    for (i, name) in state.snap.workspaces.iter().enumerate() {
        let current = *name == state.snap.workspace;
        if only_current && !current {
            continue;
        }
        let w = width(l, name);
        if current {
            reserved = 0.0;
        }
        match l.form {
            Form::Row if x + w + reserved > limit => continue,
            Form::Icons if y + 26.0 + reserved > limit => continue,
            Form::Column if x + w > limit => {
                x = left;
                y += 28.0;
            }
            _ => {}
        }
        let r = Rect::new(x, y, w, 26.0);
        let target = if current { HitTarget::WorkspaceBtn } else { HitTarget::Part(Slot::Tabs, SPACE + i as u32) };
        push(&mut l.items, target, r, Role::Button);
        l.spaces.push((i, r));
        if l.form == Form::Icons {
            y += 26.0 + GAP;
        } else {
            x += w + GAP;
        }
    }
    (x, y)
}

fn row(l: &mut L, state: &ChromeState) {
    let area = l.area;
    let y = area.y + (area.h - TAB_H) / 2.0;
    let button_y = area.y + (area.h - BTN) / 2.0;
    let limit = area.x + area.w * 0.4;
    let (x, _) = chips(l, state, area.x + 8.0, area.y + (area.h - 26.0) / 2.0, limit);
    let x = if x > area.x + 8.0 { x + 4.0 } else { x };
    let mut end = area.right() - 8.0 - BTN;
    push(&mut l.items, HitTarget::NewTab, Rect::new(end, button_y, BTN, BTN), Role::Button);
    let list = order(state);

    if area.w < 640.0 {
        let r = Rect::new(x, y, (end - 4.0 - x).max(0.0), TAB_H);
        push(&mut l.items, HitTarget::TabListBtn, r, Role::Button);
        let title = list.iter().map(|&i| &state.snap.tabs[i]).find(|t| t.active);
        l.summary_private = title.is_some_and(|t| t.private);
        let title = title.map_or_else(String::new, |t| t.title.clone());
        l.summary = Some((title, format!("{} abas", list.len())));
        return;
    }

    end -= BTN + GAP;
    push(&mut l.items, HitTarget::TabListBtn, Rect::new(end, button_y, BTN, BTN), Role::Button);
    let room = (end - 6.0 - x).max(0.0);
    let tabs = &state.snap.tabs;
    let pins = list.iter().filter(|&&i| tabs[i].pinned).count();
    let loose = list.len() - pins;
    let free = room - pins as f64 * (TAB_H + GAP);
    let mut width = ((free + GAP) / loose.max(1) as f64 - GAP).clamp(TAB_MIN, TAB_MAX);
    let mut active_width = width;
    let active_loose = list.iter().any(|&i| tabs[i].active && !tabs[i].pinned);
    if active_loose && width < ACTIVE_MIN {
        active_width = ACTIVE_MIN.min(room);
        let others = (loose - 1).max(1) as f64;
        width = ((free - active_width) / others - GAP).clamp(TAB_MIN, TAB_MAX);
    }
    let widths: Vec<f64> = list
        .iter()
        .map(|&i| match (tabs[i].pinned, tabs[i].active) {
            (true, _) => TAB_H,
            (false, true) => active_width,
            (false, false) => width,
        })
        .collect();
    let mut at = x;
    for k in first_shown(&widths, list.iter().position(|&i| tabs[i].active), room)..list.len() {
        if at + widths[k] > x + room + 0.01 {
            break;
        }
        let r = Rect::new(at, y, widths[k], TAB_H);
        add_tab(l, state, list[k], r, r);
        at += widths[k] + GAP;
    }
}

/// First entry to show so that the active one fits in `room`.
fn first_shown(sizes: &[f64], active: Option<usize>, room: f64) -> usize {
    let Some(active) = active else { return 0 };
    let mut first = 0;
    while first < active && sizes[first..=active].iter().map(|s| s + GAP).sum::<f64>() - GAP > room {
        first += 1;
    }
    first
}

fn column(l: &mut L, state: &ChromeState) {
    let area = l.area;
    let icons = l.form == Form::Icons;
    let pad = if icons { 4.0 } else { 6.0 };
    let inner = area.w - pad * 2.0;
    let left = area.x + pad;
    let mut y = area.y + 8.0;
    // New tab and tab list sit at the bottom, stacked in the icon column.
    let mut bottom = area.bottom() - 8.0 - TAB_H;
    let half = if icons { inner } else { (inner - GAP) / 2.0 };
    push(&mut l.items, HitTarget::NewTab, Rect::new(left, bottom, half, TAB_H), Role::Button);
    let other = if icons {
        bottom -= TAB_H + GAP;
        Rect::new(left, bottom, half, TAB_H)
    } else {
        Rect::new(left + half + GAP, bottom, half, TAB_H)
    };
    push(&mut l.items, HitTarget::TabListBtn, other, Role::Button);
    let end = bottom - 6.0;

    if icons {
        let limit = end.min(area.y + area.h * 0.4);
        let (_, next) = chips(l, state, left, y, limit);
        if !l.spaces.is_empty() {
            y = next - GAP + 6.0;
        }
    } else {
        let (_, last) = chips(l, state, left, y, area.right() - pad);
        if !l.spaces.is_empty() {
            y = last + 26.0 + 6.0;
        }
    }

    let list = order(state);
    let tabs = &state.snap.tabs;
    let grid = if icons { 0 } else { list.iter().filter(|&&i| tabs[i].pinned).count() };
    let cell = (inner - 3.0 * 4.0) / 4.0;
    let grid_rows = grid.div_ceil(4);
    let pinned_h = if grid > 0 { grid_rows as f64 * (TAB_H + 4.0) + 2.0 } else { 0.0 };
    let top = y;
    let viewport = (end - top).max(0.0);
    let step = TAB_H + GAP;
    let n = list.len() - grid;
    let content = if n > 0 {
        pinned_h + n as f64 * step - GAP
    } else if grid > 0 {
        (grid_rows - 1) as f64 * (TAB_H + 4.0) + TAB_H
    } else {
        0.0
    };
    let max = (content - viewport).max(0.0);
    let mut offset = state.tab_offset.clamp(0.0, max);
    if state.tab_reveal {
        if let Some(p) = list.iter().position(|&i| tabs[i].active) {
            let a = if p < grid { (p / 4) as f64 * (TAB_H + 4.0) } else { pinned_h + (p - grid) as f64 * step };
            let b = a + TAB_H;
            if a - offset < 0.0 {
                offset = a;
            } else if b - offset > viewport {
                offset = b - viewport;
            }
            offset = offset.clamp(0.0, max);
        }
    }
    l.scroll_offset = offset;
    l.max_scroll = max;
    l.clip = Rect::new(area.x, top, area.w, viewport);
    let bottom_edge = top + viewport;
    for (p, &index) in list.iter().enumerate() {
        let (x, w, a) = if p < grid {
            let (col, line) = ((p % 4) as f64, (p / 4) as f64);
            (left + col * (cell + 4.0), cell, line * (TAB_H + 4.0))
        } else {
            (left, inner, pinned_h + (p - grid) as f64 * step)
        };
        let full = Rect::new(x, top + a - offset, w, TAB_H);
        let vis_top = full.y.max(top);
        let vis_bot = full.bottom().min(bottom_edge);
        if vis_bot - vis_top <= 0.01 {
            continue;
        }
        let shown = Rect::new(x, vis_top, w, vis_bot - vis_top);
        add_tab(l, state, index, full, shown);
    }
}

pub fn items(l: &L) -> &[Item] {
    &l.items
}

pub fn hit_test(l: &L, x: f64, y: f64) -> HitTarget {
    contract::hit(&l.items, x, y)
}

pub fn item_name<'a>(l: &'a L, state: &'a ChromeState, target: HitTarget) -> Cow<'a, str> {
    let tab = |id| l.entries.iter().find(|e| e.id == id).and_then(|e| state.snap.tabs.get(e.index));
    match target {
        HitTarget::Tab(id) => tab(id).map_or(Cow::Borrowed(""), |t| {
            if t.private {
                Cow::Owned(format!("{}, aba privada", t.title))
            } else {
                Cow::Borrowed(t.title.as_str())
            }
        }),
        HitTarget::TabClose(id) => tab(id).map_or(Cow::Borrowed("Fechar aba"), |t| Cow::Owned(format!("Fechar {}", t.title))),
        HitTarget::NewTab => Cow::Borrowed("Nova aba"),
        HitTarget::TabListBtn => match &l.summary {
            Some((_, count)) => {
                let private = if l.summary_private { ", aba privada" } else { "" };
                Cow::Owned(format!("Lista de abas, {count}{private}"))
            }
            None => Cow::Borrowed("Lista de abas"),
        },
        HitTarget::WorkspaceBtn => Cow::Borrowed(state.snap.workspace.as_str()),
        HitTarget::Part(Slot::Tabs, EDGE) => Cow::Borrowed("Mostrar abas"),
        HitTarget::Part(Slot::Tabs, n) => Cow::Borrowed(
            state.snap.workspaces.get(n.saturating_sub(SPACE) as usize).map_or("", String::as_str),
        ),
        _ => Cow::Borrowed(""),
    }
}

#[path = "v4_draw.rs"]
mod paint;
pub use paint::draw;

#[cfg(test)]
#[path = "v4_tests.rs"]
mod tests;
