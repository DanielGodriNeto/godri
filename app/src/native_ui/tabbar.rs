//! Native tab strip: logo/workspace buttons, pinned tabs, grouped tab stacks,
//! normal tabs, group-suggestion dot, new-tab button, drag strip and window controls.

use super::canvas::{Align, Canvas, Rect};
use super::theme::{self, Theme};
use super::{ChromeState, ChromeTab, HitTarget};

const PAD_L: f64 = 6.0;
const LOGO_W: f64 = 34.0;
const WORKSPACE_W: f64 = 84.0;
const PIN_SIZE: f64 = 30.0;
const PIN_GAP: f64 = 2.0;
const TAB_H: f64 = 30.0;
const TAB_GAP: f64 = 4.0;
const TAB_MIN: f64 = 72.0;
const TAB_MAX: f64 = 180.0;
const STACK_COMPACT: f64 = 44.0;
const GROUP_DOT_W: f64 = 24.0;
const PLUS_W: f64 = 28.0;
const TAB_LIST_W: f64 = 24.0;
const TAB_LIST_PAD: f64 = 8.0;
const WIN_W: f64 = 46.0;
const GAP: f64 = 4.0;
const CLOSE_W: f64 = 18.0;
const WIN_TOTAL: f64 = WIN_W * 3.0;

#[derive(Clone, Debug)]
struct Slot {
    idx: usize,
    rect: Rect,
    compact: bool,
}

#[derive(Clone, Debug)]
struct StackLine {
    rect: Rect,
    group: String,
}

#[derive(Clone, Debug)]
struct Layout {
    logo: Rect,
    workspace: Rect,
    pinned: Vec<Slot>,
    normal: Vec<Slot>,
    stack_lines: Vec<StackLine>,
    group_note: Option<(Rect, String)>,
    new_tab: Rect,
    tab_list: Rect,
    drag: Rect,
    win_min: Rect,
    win_max: Rect,
    win_close: Rect,
}

fn close_rect(r: Rect) -> Rect {
    Rect::new(r.right() - GAP - CLOSE_W, r.y + (r.h - CLOSE_W) / 2.0, CLOSE_W, CLOSE_W)
}

fn close_visible(state: &ChromeState, tab: &ChromeTab, slot: &Slot) -> bool {
    if tab.pinned || slot.compact || state.snap.tabs.len() <= 1 {
        return false;
    }
    tab.active
        || matches!(
            state.hovered,
            HitTarget::Tab(id) | HitTarget::TabClose(id) if id == tab.id
        )
}

thread_local! {
    static LAYOUT_CACHE: std::cell::RefCell<Option<(u64, u64, Layout)>> =
        std::cell::RefCell::new(None);
}

fn state_fingerprint(state: &ChromeState) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    state.layout_gen.hash(&mut h);
    state.snap.tabs.len().hash(&mut h);
    for t in &state.snap.tabs {
        t.id.hash(&mut h);
        t.active.hash(&mut h);
        t.pinned.hash(&mut h);
        t.group.hash(&mut h);
        t.group_suggested.hash(&mut h);
    }
    h.finish()
}

fn layout(rect: Rect, state: &ChromeState, theme: &Theme) -> Layout {
    let fp = state_fingerprint(state);
    let rb = rect.x.to_bits() ^ rect.y.to_bits().rotate_left(11)
        ^ rect.w.to_bits().rotate_left(23) ^ rect.h.to_bits().rotate_left(37);
    if let Some(l) = LAYOUT_CACHE.with(|c| {
        c.borrow()
            .as_ref()
            .filter(|(f, r, _)| *f == fp && *r == rb)
            .map(|(_, _, l)| l.clone())
    }) {
        return l;
    }
    let l = layout_uncached(rect, state, theme);
    LAYOUT_CACHE.with(|c| *c.borrow_mut() = Some((fp, rb, l.clone())));
    l
}

fn layout_uncached(rect: Rect, state: &ChromeState, theme: &Theme) -> Layout {
    let _ = theme;
    let h = TAB_H;
    let cy = rect.y + (rect.h - h) / 2.0;

    let win_x = rect.right() - WIN_TOTAL;
    let win_min = Rect::new(win_x, rect.y, WIN_W, rect.h);
    let win_max = Rect::new(win_x + WIN_W, rect.y, WIN_W, rect.h);
    let win_close = Rect::new(win_x + WIN_W * 2.0, rect.y, WIN_W, rect.h);
    let tab_list = Rect::new(
        win_min.x - TAB_LIST_PAD - TAB_LIST_W,
        rect.y + (rect.h - TAB_LIST_W) * 0.5,
        TAB_LIST_W,
        TAB_LIST_W,
    );

    let mut x = rect.x + PAD_L;
    let logo = Rect::new(x, cy, LOGO_W, h);
    x = logo.right() + GAP;
    let workspace = Rect::new(x, cy, WORKSPACE_W, h);
    x = workspace.right() + GAP;

    let tabs = &state.snap.tabs;
    let pinned_indices: Vec<usize> =
        tabs.iter().enumerate().filter(|(_, t)| t.pinned).map(|(i, _)| i).collect();
    let normal_indices: Vec<usize> =
        tabs.iter().enumerate().filter(|(_, t)| !t.pinned).map(|(i, _)| i).collect();

    let pin_y = rect.y + (rect.h - PIN_SIZE) / 2.0;
    let pin_limit = tab_list.x - GAP;
    let mut pinned = Vec::new();
    for &idx in &pinned_indices {
        if x + PIN_SIZE > pin_limit {
            break;
        }
        pinned.push(Slot {
            idx,
            rect: Rect::new(x, pin_y, PIN_SIZE, PIN_SIZE),
            compact: false,
        });
        x += PIN_SIZE + PIN_GAP;
    }
    if !pinned.is_empty() {
        x += 2.0;
    }
    let normal_start_x = x;

    // Find adjacent same-group runs of length >= 2 (multi-tab stacks).
    let n = normal_indices.len();
    let mut in_multi = vec![false; n];
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut p = 0;
    while p < n {
        if let Some(g) = tabs[normal_indices[p]].group.as_deref() {
            let mut e = p + 1;
            while e < n && tabs[normal_indices[e]].group.as_deref() == Some(g) {
                e += 1;
            }
            if e - p >= 2 {
                for q in p..e {
                    in_multi[q] = true;
                }
                runs.push((p, e));
            }
            p = e;
        } else {
            p += 1;
        }
    }

    let suggestion: Option<String> = tabs
        .iter()
        .find(|t| t.group_suggested)
        .map(|t| t.group.clone().unwrap_or_default());
    let dot_space = if suggestion.is_some() { GROUP_DOT_W + GAP } else { 0.0 };
    let tabs_end_x = (tab_list.x - GAP * 2.0 - PLUS_W - dot_space).max(normal_start_x);

    // Measure normal tabs: compact fixed width inside multi-tab stacks for inactive tabs,
    // flexible 72..180 for active stack tabs and single tabs.
    let mut widths = vec![0.0; n];
    let total_gap = TAB_GAP * (n.saturating_sub(1) as f64);
    let mut fixed_total = 0.0;
    let mut flex_count = 0usize;
    for (pos, &idx) in normal_indices.iter().enumerate() {
        let tab = &tabs[idx];
        if in_multi[pos] && !tab.active {
            widths[pos] = STACK_COMPACT;
            fixed_total += STACK_COMPACT;
        } else {
            flex_count += 1;
        }
    }
    if flex_count > 0 {
        let avail = tabs_end_x - normal_start_x - total_gap - fixed_total;
        let share = (avail / flex_count as f64).clamp(TAB_MIN, TAB_MAX);
        for (pos, &idx) in normal_indices.iter().enumerate() {
            if !(in_multi[pos] && !tabs[idx].active) {
                widths[pos] = share;
            }
        }
    }

    let mut normal = Vec::new();
    let mut placed: Vec<Option<Rect>> = vec![None; n];
    let mut nx = normal_start_x;
    for pos in 0..n {
        let idx = normal_indices[pos];
        let w = widths[pos];
        if w <= 0.0 || nx >= tabs_end_x {
            break;
        }
        let clipped = w.min(tabs_end_x - nx);
        if clipped < 1.0 {
            break;
        }
        let r = Rect::new(nx, cy, clipped, h);
        placed[pos] = Some(r);
        normal.push(Slot {
            idx,
            rect: r,
            compact: in_multi[pos] && !tabs[idx].active,
        });
        if clipped < w {
            break;
        }
        nx += w + TAB_GAP;
    }

    let mut stack_lines = Vec::new();
    for &(s, e) in &runs {
        let mut first: Option<Rect> = None;
        let mut last: Option<Rect> = None;
        for pos in s..e {
            if let Some(r) = placed[pos] {
                if first.is_none() {
                    first = Some(r);
                }
                last = Some(r);
            }
        }
        if let (Some(f), Some(l)) = (first, last) {
            if f != l || e - s >= 2 {
                if l.right() - f.x >= 1.0 {
                    let ly = (f.y - 4.0).max(rect.y + 1.0);
                    stack_lines.push(StackLine {
                        rect: Rect::new(f.x, ly, l.right() - f.x, 2.0),
                        group: tabs[normal_indices[s]].group.clone().unwrap_or_default(),
                    });
                }
            }
        }
    }

    let mut cursor = normal
        .last()
        .map(|s| (s.rect.right() + TAB_GAP).min(tabs_end_x))
        .unwrap_or(normal_start_x);

    let group_note = suggestion.map(|group| {
        let r = Rect::new(cursor, cy, GROUP_DOT_W, h);
        cursor = (cursor + GROUP_DOT_W + GAP).min(tabs_end_x);
        (r, group)
    });

    let new_tab = Rect::new(cursor, cy, PLUS_W, h);
    cursor = new_tab.right();
    let drag = Rect::new(cursor, rect.y, (tab_list.x - GAP - cursor).max(0.0), rect.h);

    Layout {
        logo,
        workspace,
        pinned,
        normal,
        stack_lines,
        group_note,
        new_tab,
        tab_list,
        drag,
        win_min,
        win_max,
        win_close,
    }
}

fn draw_godri_emblem(c: &Canvas<'_>, box_rect: Rect, side: f64, theme: &Theme) {
    let x = box_rect.x + (box_rect.w - side) * 0.5;
    let y = box_rect.y + (box_rect.h - side) * 0.5;
    let outer = Rect::new(x, y, side, side);
    let r = (side * 0.24).max(2.5);
    c.round_rect(outer, r, theme.bg2, Some(theme.line_strong));

    let pad = side * 0.14;
    let gap = (side * 0.08).max(1.0);
    let q = ((side - pad * 2.0 - gap) * 0.5).max(2.0);
    let qr = (q * 0.35).max(1.0);
    let qx = x + pad;
    let qy = y + pad;
    c.round_rect(Rect::new(qx, qy, q, q), qr, theme::rgb(0xe8, 0x5d, 0x75), None);
    c.round_rect(Rect::new(qx + q + gap, qy, q, q), qr, theme::rgb(0xf5, 0xb8, 0x41), None);
    c.round_rect(Rect::new(qx, qy + q + gap, q, q), qr, theme::rgb(0x3e, 0xcf, 0x8e), None);
    c.round_rect(Rect::new(qx + q + gap, qy + q + gap, q, q), qr, theme::rgb(0x4d, 0x7c, 0xfe), None);

    let cx = x + side * 0.5;
    let cy = y + side * 0.5;
    c.circle(cx, cy, (side * 0.2).max(2.0), Some(theme.bg0), Some((theme.text, 1.0)));
}

fn tab_glyph(tab: &ChromeTab) -> Option<String> {
    tab.title
        .chars()
        .find(|c| c.is_alphanumeric())
        .or_else(|| tab.url.chars().find(|c| c.is_alphanumeric()))
        .map(|c| c.to_uppercase().collect::<String>())
}

fn draw_tab_monogram(c: &Canvas<'_>, tab: &ChromeTab, rect: Rect, color: windows::Win32::Foundation::COLORREF) {
    if let Some(glyph) = tab_glyph(tab) {
        c.text(c.fonts.bold, &glyph, rect, color, Align::Center);
    } else {
        let side = rect.w.min(rect.h).clamp(12.0, 18.0);
        let ir = Rect::new(rect.x + (rect.w - side) * 0.5, rect.y + (rect.h - side) * 0.5, side, side);
        super::icons::draw(c, super::icons::Icon::Globe, ir, color);
    }
}

fn fill_rounded_top(c: &Canvas<'_>, r: Rect, color: windows::Win32::Foundation::COLORREF) {
    let radius = 6.0;
    c.round_rect(r, radius, color, None);
    if r.h > radius {
        c.fill_rect(Rect::new(r.x, r.y + radius, r.w, r.h - radius), color);
    }
}

pub fn draw(c: &Canvas<'_>, rect: Rect, state: &ChromeState, theme: &Theme) {
    c.fill_rect(rect, theme.bg0);
    let l = layout(rect, state, theme);
    let tabs = &state.snap.tabs;

    // Logo button.
    if state.hovered == HitTarget::LogoMenu {
        c.round_rect(l.logo, 6.0, theme.bg3, None);
    }
    draw_godri_emblem(c, l.logo, 18.0, theme);

    // Workspace button.
    if state.hovered == HitTarget::WorkspaceBtn {
        c.round_rect(l.workspace, 6.0, theme.bg3, None);
    }
    let ws = if state.snap.workspace.is_empty() { "Geral" } else { state.snap.workspace.as_str() };
    let ws_icon = Rect::new(l.workspace.x + 6.0, l.workspace.y + (l.workspace.h - 14.0) * 0.5, 14.0, 14.0);
    super::icons::draw(c, super::icons::Icon::Layers, ws_icon, theme.text2);
    let ws_text = Rect::new(l.workspace.x + 22.0, l.workspace.y, (l.workspace.w - 38.0).max(0.0), l.workspace.h);
    c.text(c.fonts.small, ws, ws_text, theme.text2, Align::Left);
    let ws_arrow = Rect::new(l.workspace.right() - 16.0, l.workspace.y + (l.workspace.h - 14.0) * 0.5, 14.0, 14.0);
    super::icons::draw(c, super::icons::Icon::ChevronDown, ws_arrow, theme.text3);

    // Stack color lines.
    for line in &l.stack_lines {
        let color = theme::group_color(&line.group);
        c.fill_rect(line.rect, color);
    }

    // Pinned tabs.
    for slot in &l.pinned {
        let tab = &tabs[slot.idx];
        let hovered = matches!(state.hovered, HitTarget::Tab(id) | HitTarget::TabClose(id) if id == tab.id);
        let bg = if tab.active { theme.bg3 } else if hovered { theme.bg4 } else { theme.bg1 };
        c.round_rect(slot.rect, 6.0, bg, None);
        let color = if tab.active { theme.text } else { theme.text2 };
        draw_tab_monogram(c, tab, slot.rect, color);
        if tab.loading || tab.audible {
            let dot_color = if tab.loading {
                theme.accent
            } else if tab.muted {
                theme.text3
            } else {
                theme.accent
            };
            let dot = Rect::new(slot.rect.right() - 9.0, slot.rect.bottom() - 9.0, 5.0, 5.0);
            c.round_rect(dot, 2.5, dot_color, None);
        }
    }

    // Normal tabs.
    for slot in &l.normal {
        let tab = &tabs[slot.idx];
        let hovered = matches!(state.hovered, HitTarget::Tab(id) | HitTarget::TabClose(id) if id == tab.id);
        let bg = if tab.active { theme.bg3 } else if hovered { theme.bg4 } else { theme.bg1 };
        fill_rounded_top(c, slot.rect, bg);
        let fg = if tab.active { theme.text } else { theme.text2 };

        if slot.compact {
            draw_tab_monogram(c, tab, slot.rect, fg);
            if tab.loading || tab.audible {
                let dot_color = if tab.loading {
                    theme.accent
                } else if tab.muted {
                    theme.text3
                } else {
                    theme.accent
                };
                let dot = Rect::new(slot.rect.right() - 9.0, slot.rect.bottom() - 9.0, 5.0, 5.0);
                c.round_rect(dot, 2.5, dot_color, None);
            }
            continue;
        }

        let mut left = slot.rect.x + 8.0;
        if tab.loading {
            let dot = Rect::new(left, slot.rect.y + (slot.rect.h - 6.0) / 2.0, 6.0, 6.0);
            c.round_rect(dot, 3.0, theme.accent, None);
            left += 14.0;
        } else if tab.audible {
            let snd = Rect::new(left, slot.rect.y + (slot.rect.h - 12.0) * 0.5, 12.0, 12.0);
            let color = if tab.muted { theme.text3 } else { theme.accent };
            super::icons::draw(c, if tab.muted { super::icons::Icon::Muted } else { super::icons::Icon::Sound }, snd, color);
            left += 14.0;
        } else if tab.url.starts_with("godri://start") {
            let fav = Rect::new(left, slot.rect.y + (slot.rect.h - 14.0) * 0.5, 14.0, 14.0);
            draw_godri_emblem(c, fav, 14.0, theme);
            left += 19.0;
        }

        let show_close = close_visible(state, tab, slot);
        let right = if show_close { slot.rect.right() - 24.0 } else { slot.rect.right() - 6.0 };
        let title_rect = Rect::new(left, slot.rect.y, (right - left).max(0.0), slot.rect.h);
        let title = if tab.title.is_empty() { tab.url.as_str() } else { tab.title.as_str() };
        c.text(c.fonts.ui, title, title_rect, fg, Align::Left);

        if show_close {
            let cr = close_rect(slot.rect);
            if state.hovered == HitTarget::TabClose(tab.id) {
                c.round_rect(cr, 4.0, theme.bg4, None);
            }
            let x_color = if state.hovered == HitTarget::TabClose(tab.id) { theme.text } else { theme.text3 };
            super::icons::draw(c, super::icons::Icon::Close, cr, x_color);
        }
    }

    // Group suggestion dot.
    if let Some((r, _group)) = &l.group_note {
        if matches!(&state.hovered, HitTarget::GroupNote(_)) {
            c.round_rect(*r, 6.0, theme.bg3, None);
        }
        let icon_r = Rect::new(r.x + (r.w - 16.0) * 0.5, r.y + (r.h - 16.0) * 0.5, 16.0, 16.0);
        super::icons::draw(c, super::icons::Icon::GroupNote, icon_r, theme.text2);
        let dot = Rect::new(r.right() - 10.0, r.y + 4.0, 5.0, 5.0);
        c.round_rect(dot, 2.5, theme.accent, None);
    }

    // New tab '+'.
    if state.hovered == HitTarget::NewTab {
        c.round_rect(l.new_tab, 6.0, theme.bg3, None);
    }
    super::icons::draw(c, super::icons::Icon::Plus, l.new_tab, theme.text2);

    // Subtle circular open-tabs dropdown ('v') before window controls.
    let tl_fill = if state.hovered == HitTarget::TabListBtn { theme.bg3 } else { theme.bg1 };
    c.round_rect(l.tab_list, l.tab_list.w * 0.5, tl_fill, Some(theme.line));
    let tl_icon = Rect::new(l.tab_list.x + 4.0, l.tab_list.y + 4.0, (l.tab_list.w - 8.0).max(8.0), (l.tab_list.h - 8.0).max(8.0));
    super::icons::draw(c, super::icons::Icon::ChevronDown, tl_icon, theme.text2);

    // Window controls.
    let controls = [
        (l.win_min, super::icons::Icon::Minimize, HitTarget::WinMin),
        (
            l.win_max,
            if state.snap.maximized { super::icons::Icon::Restore } else { super::icons::Icon::Maximize },
            HitTarget::WinMax,
        ),
        (l.win_close, super::icons::Icon::Close, HitTarget::WinClose),
    ];
    for (r, icon, target) in controls {
        let hovered = state.hovered == target;
        if hovered {
            let bg = if target == HitTarget::WinClose { theme.danger } else { theme.bg3 };
            c.fill_rect(r, bg);
        }
        let color = if hovered { theme.text } else { theme.text2 };
        let ir = Rect::new(r.x + (r.w - 18.0) * 0.5, r.y + (r.h - 18.0) * 0.5, 18.0, 18.0);
        super::icons::draw(c, icon, ir, color);
    }
}

pub fn hit_test(rect: Rect, state: &ChromeState, theme: &Theme, x: f64, y: f64) -> HitTarget {
    if !rect.contains(x, y) {
        return HitTarget::None;
    }
    let l = layout(rect, state, theme);

    if l.win_close.contains(x, y) {
        return HitTarget::WinClose;
    }
    if l.win_max.contains(x, y) {
        return HitTarget::WinMax;
    }
    if l.win_min.contains(x, y) {
        return HitTarget::WinMin;
    }

    if l.logo.contains(x, y) {
        return HitTarget::LogoMenu;
    }
    if l.workspace.contains(x, y) {
        return HitTarget::WorkspaceBtn;
    }

    for slot in l.pinned.iter().chain(l.normal.iter()) {
        let tab = &state.snap.tabs[slot.idx];
        if close_visible(state, tab, slot) {
            let cr = close_rect(slot.rect);
            if cr.contains(x, y) {
                return HitTarget::TabClose(tab.id);
            }
        }
        if slot.rect.contains(x, y) {
            return HitTarget::Tab(tab.id);
        }
    }

    if let Some((r, group)) = &l.group_note {
        if r.contains(x, y) {
            return HitTarget::GroupNote(group.clone());
        }
    }
    if l.new_tab.contains(x, y) {
        return HitTarget::NewTab;
    }
    if l.tab_list.contains(x, y) {
        return HitTarget::TabListBtn;
    }
    HitTarget::DragStrip
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native_ui::{ChromeSnapshot, ChromeTab};

    fn tab(id: u32, title: &str) -> ChromeTab {
        ChromeTab {
            id,
            title: title.into(),
            url: format!("https://example.com/{id}"),
            active: false,
            loading: false,
            pinned: false,
            hibernated: false,
            audible: false,
            muted: false,
            tiled: false,
            private: false,
            group: None,
            group_suggested: false,
            workspace: "Geral".into(),
            zoom: 1.0,
            blocked: 0,
            engine: "servo",
        }
    }

    fn state_with(tabs: Vec<ChromeTab>) -> ChromeState {
        let mut state = ChromeState::default();
        state.snap = ChromeSnapshot {
            active_id: tabs.iter().find(|t| t.active).map(|t| t.id),
            workspace: "Geral".into(),
            tabs,
            ..ChromeSnapshot::default()
        };
        state
    }

    fn bar() -> (Rect, Theme) {
        (Rect::new(0.0, 0.0, 1200.0, 42.0), Theme::vivaldi_dark())
    }

    #[test]
    fn logo_and_workspace_buttons_have_expected_widths() {
        let (r, theme) = bar();
        let state = state_with(vec![tab(1, "A")]);
        let l = layout(r, &state, &theme);
        assert_eq!(l.logo.w, 34.0);
        assert_eq!(l.workspace.w, 84.0);
        assert_eq!(hit_test(r, &state, &theme, l.logo.x + 10.0, l.logo.y + 10.0), HitTarget::LogoMenu);
        assert_eq!(hit_test(r, &state, &theme, l.workspace.x + 10.0, l.workspace.y + 10.0), HitTarget::WorkspaceBtn);
    }

    #[test]
    fn pinned_tabs_are_30px_squares_before_normal_tabs() {
        let (r, theme) = bar();
        let mut p = tab(1, "Pinned");
        p.pinned = true;
        let mut n = tab(2, "Normal");
        n.active = true;
        let state = state_with(vec![n, p]);
        let l = layout(r, &state, &theme);
        assert_eq!(l.pinned.len(), 1);
        assert_eq!(l.pinned[0].rect.w, 30.0);
        assert_eq!(l.pinned[0].rect.h, 30.0);
        assert_eq!(l.normal.len(), 1);
        assert!(l.pinned[0].rect.right() <= l.normal[0].rect.x);
        let pt = hit_test(r, &state, &theme, l.pinned[0].rect.x + 5.0, l.pinned[0].rect.y + 5.0);
        assert_eq!(pt, HitTarget::Tab(1));
    }

    #[test]
    fn stack_collapses_inactive_tabs_and_keeps_active_full_width() {
        let (r, theme) = bar();
        let mut a = tab(1, "A");
        a.group = Some("Work".into());
        let mut b = tab(2, "B");
        b.group = Some("Work".into());
        b.active = true;
        let mut c = tab(3, "C");
        c.group = Some("Work".into());
        let state = state_with(vec![a, b, c]);
        let l = layout(r, &state, &theme);
        assert_eq!(l.normal.len(), 3);
        assert_eq!(l.normal[0].rect.w, 44.0);
        assert!(l.normal[1].rect.w >= 72.0 && l.normal[1].rect.w <= 180.0);
        assert_eq!(l.normal[2].rect.w, 44.0);
        assert_eq!(l.stack_lines.len(), 1);
        assert_eq!(l.stack_lines[0].rect.h, 2.0);
        assert_eq!(l.stack_lines[0].group, "Work");
        let p = hit_test(r, &state, &theme, l.normal[0].rect.x + 2.0, l.normal[0].rect.y + 2.0);
        assert_eq!(p, HitTarget::Tab(1));
    }

    #[test]
    fn close_button_appears_only_for_active_or_hovered_with_multiple_tabs() {
        let (r, theme) = bar();
        let mut a = tab(1, "A");
        a.active = true;
        let b = tab(2, "B");
        let mut state = state_with(vec![a, b]);
        let l = layout(r, &state, &theme);
        let ar = l.normal[0].rect;
        let cr = close_rect(ar);
        assert_eq!(hit_test(r, &state, &theme, cr.x + 4.0, cr.y + 4.0), HitTarget::TabClose(1));
        // Inactive, not hovered: close is not hit.
        let br = l.normal[1].rect;
        let bcr = close_rect(br);
        assert_eq!(hit_test(r, &state, &theme, bcr.x + 4.0, bcr.y + 4.0), HitTarget::Tab(2));
        // Hovered inactive: close appears.
        state.hovered = HitTarget::Tab(2);
        let l2 = layout(r, &state, &theme);
        let br2 = l2.normal[1].rect;
        let bcr2 = close_rect(br2);
        assert_eq!(hit_test(r, &state, &theme, bcr2.x + 4.0, bcr2.y + 4.0), HitTarget::TabClose(2));
        // Single tab: no close.
        let mut only = state_with(vec![tab(9, "Only")]);
        only.snap.tabs[0].active = true;
        let l3 = layout(r, &only, &theme);
        let or = l3.normal[0].rect;
        let ocr = close_rect(or);
        assert_eq!(hit_test(r, &only, &theme, ocr.x + 4.0, ocr.y + 4.0), HitTarget::Tab(9));
    }

    #[test]
    fn group_suggestion_dot_new_tab_drag_strip_and_window_controls() {
        let (r, theme) = bar();
        let mut a = tab(1, "A");
        a.active = true;
        a.group = Some("Rust".into());
        a.group_suggested = true;
        let state = state_with(vec![a]);
        let l = layout(r, &state, &theme);
        assert!(l.group_note.is_some());
        let (gr, name) = l.group_note.as_ref().unwrap();
        assert_eq!(name, "Rust");
        assert_eq!(hit_test(r, &state, &theme, gr.x + 2.0, gr.y + 2.0), HitTarget::GroupNote("Rust".into()));

        assert_eq!(hit_test(r, &state, &theme, l.new_tab.x + 2.0, l.new_tab.y + 2.0), HitTarget::NewTab);
        assert_eq!(l.win_min.w, 46.0);
        assert_eq!(l.win_max.w, 46.0);
        assert_eq!(l.win_close.w, 46.0);
        assert_eq!(hit_test(r, &state, &theme, l.win_min.x + 2.0, l.win_min.y + 2.0), HitTarget::WinMin);
        assert_eq!(hit_test(r, &state, &theme, l.win_max.x + 2.0, l.win_max.y + 2.0), HitTarget::WinMax);
        assert_eq!(hit_test(r, &state, &theme, l.win_close.x + 2.0, l.win_close.y + 2.0), HitTarget::WinClose);

        // Empty right area is the drag strip.
        let dx = (l.new_tab.right() + l.drag.right()) / 2.0;
        assert!(l.drag.w > 0.0);
        assert_eq!(hit_test(r, &state, &theme, dx, 10.0), HitTarget::DragStrip);
        assert_eq!(hit_test(r, &state, &theme, -5.0, -5.0), HitTarget::None);
    }
}
