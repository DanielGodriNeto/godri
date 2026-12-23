//! Native tab strip: logo/workspace buttons, pinned tabs, grouped tab stacks,
//! normal tabs, group-suggestion dot, new-tab button, drag strip and window controls.

pub mod v4;
pub mod v4_card;

use crate::icons::{self, Icon};
use crate::state::{ChromeState, ChromeTab, HitTarget};
use crate::surface::{Align, Color, Font, Rect, Surface};
use crate::theme::{self, Theme};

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

/// Title bar badge that says the tab is private: height, full width and padlock-only width.
pub const PRIVATE_BADGE_H: f64 = 20.0;
pub const PRIVATE_BADGE_W: f64 = 96.0;
pub const PRIVATE_BADGE_LOCK_W: f64 = 28.0;
/// Title bars narrower than this keep only the padlock in the badge.
const PRIVATE_BADGE_FULL_MIN_W: f64 = 900.0;

/// Width of the private badge in a title bar this wide.
pub fn private_badge_width(bar_w: f64) -> f64 {
    if bar_w >= PRIVATE_BADGE_FULL_MIN_W { PRIVATE_BADGE_W } else { PRIVATE_BADGE_LOCK_W }
}

/// Room the private badge takes before the window buttons, gap included. Zero outside a private tab.
pub fn private_badge_span(bar_w: f64, private: bool) -> f64 {
    if private { private_badge_width(bar_w) + GAP } else { 0.0 }
}

/// Where the private badge sits: right before the window buttons, vertically centred.
pub fn private_badge_rect(bar: Rect) -> Rect {
    let w = private_badge_width(bar.w);
    let right = bar.right() - WIN_TOTAL - GAP;
    Rect::new(right - w, bar.y + (bar.h - PRIVATE_BADGE_H) * 0.5, w, PRIVATE_BADGE_H)
}

#[derive(Clone, Debug)]
pub struct Slot {
    pub idx: usize,
    pub rect: Rect,
    pub compact: bool,
}

#[derive(Clone, Debug)]
pub struct StackLine {
    pub rect: Rect,
    pub color: Color,
}

#[derive(Clone, Debug)]
pub struct Layout {
    pub logo: Rect,
    pub workspace: Rect,
    pub pinned: Vec<Slot>,
    pub normal: Vec<Slot>,
    pub stack_lines: Vec<StackLine>,
    pub group_note: Option<(Rect, String)>,
    pub new_tab: Rect,
    pub tab_list: Rect,
    pub drag: Rect,
    pub win_min: Rect,
    pub win_max: Rect,
    pub win_close: Rect,
}

fn close_rect(r: Rect) -> Rect {
    Rect::new(r.right() - GAP - CLOSE_W, r.y + (r.h - CLOSE_W) / 2.0, CLOSE_W, CLOSE_W)
}

/// Corner mark for a tab too narrow for the inline lock: top-left, clear of the centred glyph and of the close button.
fn private_corner(slot: Rect) -> Rect {
    Rect::new(slot.x + 2.0, slot.y + 2.0, 9.0, 9.0)
}

/// Padlock as a solid body with a square shackle. At 12-14 px a stroked outline
/// would drop to 1 px, so the body is filled and the shackle is 2 px.
fn draw_lock<S: Surface + ?Sized>(c: &S, r: Rect, color: Color) {
    let body_y = r.y + r.h * 0.45;
    c.round_rect(Rect::new(r.x, body_y, r.w, r.h - (body_y - r.y)), 1.0, color, None);
    let (x0, x1, top) = (r.x + r.w * 0.25, r.x + r.w * 0.75, r.y + 1.0);
    c.polyline(&[(x0, body_y), (x0, top), (x1, top), (x1, body_y)], color, 2.0);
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

pub fn layout(rect: Rect, state: &ChromeState, theme: &Theme) -> Layout {
    let _ = theme;
    let h = TAB_H;
    let cy = rect.y + (rect.h - h) / 2.0;

    let win_x = rect.right() - WIN_TOTAL;
    let win_min = Rect::new(win_x, rect.y, WIN_W, rect.h);
    let win_max = Rect::new(win_x + WIN_W, rect.y, WIN_W, rect.h);
    let win_close = Rect::new(win_x + WIN_W * 2.0, rect.y, WIN_W, rect.h);
    // The private badge sits between the tab list and the window buttons; the tab list moves left of it.
    let badge_span = private_badge_span(rect.w, state.snap.active_private);
    let tab_list = Rect::new(
        win_min.x - TAB_LIST_PAD - TAB_LIST_W - badge_span,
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
    let pin_y = rect.y + (rect.h - PIN_SIZE) / 2.0;
    let pin_limit = tab_list.x - GAP;
    let mut pinned = Vec::new();
    for (idx, tab) in tabs.iter().enumerate() {
        if !tab.pinned {
            continue;
        }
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
    let n = tabs.iter().filter(|t| !t.pinned).count();

    // Find adjacent same-group runs of length >= 2 (multi-tab stacks) in one
    // pass over the non-pinned tabs, without materialising an index vector.
    let mut in_multi = vec![false; n];
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut pos = 0usize;
    let mut normal_iter = tabs.iter().filter(|t| !t.pinned).peekable();
    while let Some(tab) = normal_iter.next() {
        if let Some(g) = tab.group.as_deref() {
            let start = pos;
            pos += 1;
            while let Some(next) = normal_iter.peek() {
                if next.group.as_deref() == Some(g) {
                    pos += 1;
                    normal_iter.next();
                } else {
                    break;
                }
            }
            if pos - start >= 2 {
                for flag in &mut in_multi[start..pos] {
                    *flag = true;
                }
                runs.push((start, pos));
            }
        } else {
            pos += 1;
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
    let total_gap = TAB_GAP * (n.saturating_sub(1) as f64);
    let mut fixed_total = 0.0;
    let mut flex_count = 0usize;
    for (pos, tab) in tabs.iter().filter(|t| !t.pinned).enumerate() {
        if in_multi[pos] && !tab.active {
            fixed_total += STACK_COMPACT;
        } else {
            flex_count += 1;
        }
    }
    let share = if flex_count > 0 {
        ((tabs_end_x - normal_start_x - total_gap - fixed_total) / flex_count as f64)
            .clamp(TAB_MIN, TAB_MAX)
    } else {
        0.0
    };

    let mut normal = Vec::new();
    let mut nx = normal_start_x;
    let mut normal_pos = 0usize;
    for (idx, tab) in tabs.iter().enumerate() {
        if tab.pinned {
            continue;
        }
        let compact = in_multi[normal_pos] && !tab.active;
        let w = if compact { STACK_COMPACT } else { share };
        if w <= 0.0 || nx >= tabs_end_x {
            break;
        }
        let clipped = w.min(tabs_end_x - nx);
        if clipped < 1.0 {
            break;
        }
        normal.push(Slot {
            idx,
            rect: Rect::new(nx, cy, clipped, h),
            compact,
        });
        normal_pos += 1;
        if clipped < w {
            break;
        }
        nx += w + TAB_GAP;
    }

    let mut stack_lines = Vec::new();
    for &(s, e) in &runs {
        let Some(first) = normal.get(s) else { continue };
        let last = if e <= normal.len() {
            &normal[e - 1]
        } else {
            normal.last().unwrap_or(first)
        };
        let f = first.rect;
        let l = last.rect;
        if f != l || e - s >= 2 {
            if l.right() - f.x >= 1.0 {
                let ly = (f.y - 4.0).max(rect.y + 1.0);
                let group = tabs[first.idx].group.as_deref().unwrap_or("");
                stack_lines.push(StackLine {
                    rect: Rect::new(f.x, ly, l.right() - f.x, 2.0),
                    color: theme::group_color(group),
                });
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

pub fn draw_godri_emblem<S: Surface + ?Sized>(c: &S, box_rect: Rect, side: f64, theme: &Theme) {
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

/// Fallback favicon when a tab has no site icon: the globe drawn at 14 px, centred in `slot`.
fn draw_fallback_favicon<S: Surface + ?Sized>(c: &S, slot: Rect, color: Color) {
    icons::draw_centered(c, Icon::Globe, slot, icons::TAB_ICON_PX, color);
}

fn fill_rounded_top<S: Surface + ?Sized>(c: &S, r: Rect, color: Color) {
    let radius = 6.0;
    c.round_rect(r, radius, color, None);
    if r.h > radius {
        c.fill_rect(Rect::new(r.x, r.y + radius, r.w, r.h - radius), color);
    }
}

pub fn draw<S: Surface + ?Sized>(c: &S, rect: Rect, state: &ChromeState, theme: &Theme) {
    c.fill_rect(rect, theme.chrome2);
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
    let ws_icon = Rect::new(l.workspace.x + 4.0, l.workspace.y, icons::TAB_ICON_PX, l.workspace.h);
    icons::draw_centered(c, Icon::Layers, ws_icon, icons::TAB_ICON_PX, theme.text2);
    let ws_text = Rect::new(l.workspace.x + 24.0, l.workspace.y, (l.workspace.w - 46.0).max(0.0), l.workspace.h);
    c.text(Font::Small, ws, ws_text, theme.text2, Align::Left);
    let ws_arrow = Rect::new(l.workspace.right() - 22.0, l.workspace.y, icons::TAB_ICON_PX, l.workspace.h);
    icons::draw_centered(c, Icon::ChevronDown, ws_arrow, icons::TAB_ICON_PX, theme.text3);

    // Stack color lines.
    for line in &l.stack_lines {
        c.fill_rect(line.rect, line.color);
    }

    // Pinned tabs.
    for slot in &l.pinned {
        let tab = &tabs[slot.idx];
        let hovered = matches!(state.hovered, HitTarget::Tab(id) | HitTarget::TabClose(id) if id == tab.id);
        let bg = if tab.active { theme.bg3 } else if hovered { theme.bg4 } else { theme.bg1 };
        c.round_rect(slot.rect, 6.0, bg, None);
        let color = if tab.active { theme.text } else { theme.text2 };
        draw_fallback_favicon(c, slot.rect, color);
        if tab.private {
            draw_lock(c, private_corner(slot.rect), theme.text2);
        }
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
            draw_fallback_favicon(c, slot.rect, fg);
            if tab.private {
                draw_lock(c, private_corner(slot.rect), theme.text2);
            }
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
            let snd = Rect::new(left, slot.rect.y, icons::TAB_ICON_PX, slot.rect.h);
            let color = if tab.muted { theme.text3 } else { theme.accent };
            icons::draw_centered(c, Icon::Sound, snd, icons::TAB_ICON_PX, color);
            left += 20.0;
        } else if tab.url.starts_with("godri://start") {
            let fav = Rect::new(left, slot.rect.y + (slot.rect.h - 14.0) * 0.5, 14.0, 14.0);
            draw_godri_emblem(c, fav, 14.0, theme);
            left += 19.0;
        }
        if tab.private {
            let lock = Rect::new(left, slot.rect.y + (slot.rect.h - 14.0) * 0.5, 12.0, 14.0);
            draw_lock(c, lock, if tab.active { theme.text } else { theme.text2 });
            left += 16.0;
        }

        let show_close = close_visible(state, tab, slot);
        let right = if show_close { slot.rect.right() - 24.0 } else { slot.rect.right() - 6.0 };
        let title_rect = Rect::new(left, slot.rect.y, (right - left).max(0.0), slot.rect.h);
        let title = if tab.title.is_empty() { tab.url.as_str() } else { tab.title.as_str() };
        c.text(Font::Ui, title, title_rect, fg, Align::Left);

        if show_close {
            let cr = close_rect(slot.rect);
            if state.hovered == HitTarget::TabClose(tab.id) {
                c.round_rect(cr, 4.0, theme.bg4, None);
            }
            let x_color = if state.hovered == HitTarget::TabClose(tab.id) { theme.text } else { theme.text3 };
            icons::draw_centered(c, Icon::Close, cr, icons::TAB_ICON_PX, x_color);
        }
    }

    // Group suggestion dot.
    if let Some((r, _group)) = &l.group_note {
        if matches!(&state.hovered, HitTarget::GroupNote(_)) {
            c.round_rect(*r, 6.0, theme.bg3, None);
        }
        icons::draw(c, Icon::GroupNote, *r, theme.text2);
        let dot = Rect::new(r.right() - 10.0, r.y + 4.0, 5.0, 5.0);
        c.round_rect(dot, 2.5, theme.accent, None);
    }

    // New tab '+'.
    if state.hovered == HitTarget::NewTab {
        c.round_rect(l.new_tab, 6.0, theme.bg3, None);
    }
    icons::draw_centered(c, Icon::Plus, l.new_tab, icons::TAB_ICON_PX, theme.text2);

    // Subtle circular open-tabs dropdown ('v') before window controls.
    let tl_fill = if state.hovered == HitTarget::TabListBtn { theme.bg3 } else { theme.bg1 };
    c.round_rect(l.tab_list, l.tab_list.w * 0.5, tl_fill, Some(theme.line));
    icons::draw_centered(c, Icon::ChevronDown, l.tab_list, icons::TAB_ICON_PX, theme.text2);

    draw_window_controls(c, [l.win_min, l.win_max, l.win_close], state, theme);
}

/// Minimize, maximize and close; the v4 shell paints the same ones.
pub fn draw_window_controls<S: Surface + ?Sized>(c: &S, [min, max, close]: [Rect; 3], state: &ChromeState, theme: &Theme) {
    // Window controls.
    let controls = [
        (min, Icon::Minimize, HitTarget::WinMin),
        (
            max,
            if state.snap.maximized { Icon::Restore } else { Icon::Maximize },
            HitTarget::WinMax,
        ),
        (close, Icon::Close, HitTarget::WinClose),
    ];
    for (r, icon, target) in controls {
        let hovered = state.hovered == target;
        if hovered {
            let bg = if target == HitTarget::WinClose { theme.danger } else { theme.bg3 };
            c.fill_rect(r, bg);
        }
        let color = match (hovered, target) {
            (true, HitTarget::WinClose) => theme.on_accent,
            (true, _) => theme.text,
            (false, _) => theme.text2,
        };
        icons::draw_centered(c, icon, r, icons::TAB_ICON_PX, color);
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
    use crate::{ChromeSnapshot, ChromeTab};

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
    fn private_badge_never_overlaps_tab_list_or_window_buttons() {
        for width in [1200.0, 900.0, 640.0, 480.0] {
            let r = Rect::new(0.0, 0.0, width, 42.0);
            let theme = Theme::vivaldi_dark();
            let mut a = tab(1, "A");
            a.active = true;
            a.private = true;
            let mut state = state_with(vec![a]);
            state.snap.active_private = true;
            let l = layout(r, &state, &theme);
            let badge = private_badge_rect(r);
            assert!(badge.x >= l.tab_list.right(), "badge over tab list at width {width}");
            assert!(badge.right() <= l.win_min.x, "badge over window buttons at width {width}");
            assert!(badge.y >= r.y && badge.bottom() <= r.bottom(), "badge out of bar at width {width}");
        }
    }

    #[test]
    fn narrow_title_bar_keeps_only_the_padlock_width() {
        assert_eq!(private_badge_width(1200.0), PRIVATE_BADGE_W);
        assert_eq!(private_badge_width(640.0), PRIVATE_BADGE_LOCK_W);
        assert_eq!(private_badge_span(1200.0, false), 0.0);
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
        assert_eq!(l.stack_lines[0].color, theme::group_color("Work"));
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

    #[test]
    fn private_corner_stays_inside_slot_and_clear_of_center() {
        let slot = Rect::new(0.0, 0.0, 44.0, 30.0);
        let corner = private_corner(slot);
        assert!(corner.x >= slot.x && corner.y >= slot.y);
        assert!(corner.right() <= slot.right() && corner.bottom() <= slot.bottom());
        assert!(corner.right() <= slot.x + slot.w / 2.0 - 6.0);
    }
}
