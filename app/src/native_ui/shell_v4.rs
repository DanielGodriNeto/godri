//! The v4 shell: the 40 px strip and the tab row of the `chrome` crate, placed by
//! `layout::Shell::V4`. Opt in with `GODRI_UI_V4=1` until stacks and group
//! suggestions of the classic tab bar have a v4 counterpart.

use super::*;
use godri_chrome::tabbar::v4 as tabs;
use godri_chrome::toolbar::v4 as strip;
use layout::{Layout, Shell};

pub fn from_env(value: Option<&str>) -> Shell {
    match value {
        Some("1") => Shell::V4,
        _ => Shell::Classic,
    }
}

/// Page area: a floating drawer takes width from it, because the page is a child
/// window that would cover the drawer.
pub fn page(at: &Layout) -> Rect {
    let mut page = at.content;
    let d = at.drawer;
    if d.w > 0.0 && d.x < page.right() {
        page.w = (d.x - page.x).max(0.0);
    }
    page
}

/// The drawer in the terms of `sidebar`, whose panel starts one rail right of the rect.
pub fn panel_side(at: &Layout, theme: &Theme) -> Rect {
    let d = at.drawer;
    Rect::new(d.x - theme.rail_w(), d.y, theme.rail_w() + d.w, d.h)
}

/// `None` below 640 px, where the layout gives the rail no width.
fn rail_side(at: &Layout, theme: &Theme) -> Option<Rect> {
    let r = at.rail;
    (r.w > 0.0).then(|| Rect::new(r.x + (r.w - theme.rail_w()) / 2.0, r.y, theme.rail_w(), r.h))
}

fn suggestions(state: &ChromeState, at: &Layout, theme: &Theme) -> Option<Rect> {
    let (omni, _) = strip::omni_rects(&strip::layout(at.toolbar, state, theme));
    toolbar::suggest_below(omni, at.toolbar.bottom(), state)
}

pub fn hit_test(state: &ChromeState, at: &Layout, theme: &Theme, x: f64, y: f64) -> HitTarget {
    if let Some(dd) = suggestions(state, at, theme) {
        let hit = toolbar::suggest_hit(dd, state, x, y);
        if hit != HitTarget::None {
            return hit;
        }
    }
    if at.drawer.contains(x, y) {
        return sidebar::hit_test(panel_side(at, theme), state, theme, x, y);
    }
    let window = [(at.win_min, HitTarget::WinMin), (at.win_max, HitTarget::WinMax), (at.win_close, HitTarget::WinClose)];
    if let Some((_, target)) = window.into_iter().find(|(r, _)| r.contains(x, y)) {
        return target;
    }
    if at.titlebar.contains(x, y) {
        return match strip::hit_test(&strip::layout(at.toolbar, state, theme), x, y) {
            HitTarget::None => HitTarget::DragStrip,
            hit => hit,
        };
    }
    if at.tabs.contains(x, y) {
        return tabs::hit_test(&tabs::layout(at.tabs, state, theme), x, y);
    }
    if let Some(side) = rail_side(at, theme).filter(|_| at.rail.contains(x, y)) {
        return sidebar::hit_test(side, state, theme, x, y);
    }
    if at.statusbar.contains(x, y) {
        return statusbar::hit_test(at.statusbar, state, theme, x, y);
    }
    HitTarget::None
}

/// Area a hover over `target` changes. `None` when this shell cannot tell.
pub fn hover_rect(state: &ChromeState, at: &Layout, theme: &Theme, target: &HitTarget) -> Option<Rect> {
    Some(match target {
        HitTarget::WinMin => at.win_min,
        HitTarget::WinMax => at.win_max,
        HitTarget::WinClose => at.win_close,
        // Nothing is drawn differently under the pointer.
        HitTarget::DragStrip => Rect::default(),
        HitTarget::SuggestItem(_) => suggestions(state, at, theme)?,
        HitTarget::PanelClose | HitTarget::PanelItem(_) => at.drawer,
        HitTarget::RailToggle(_) => at.rail,
        HitTarget::ZoomMinus | HitTarget::ZoomReset | HitTarget::ZoomPlus | HitTarget::TileToggle => at.statusbar,
        HitTarget::StartSearch | HitTarget::SpeedDial(_) => startpage::hover_rect(page(at), state, target)?,
        _ => {
            // The close button also lights up its tab.
            let target = match target {
                HitTarget::TabClose(id) => HitTarget::Tab(*id),
                other => other.clone(),
            };
            let bar = strip::layout(at.toolbar, state, theme);
            let row = tabs::layout(at.tabs, state, theme);
            strip::items(&bar).iter().chain(tabs::items(&row)).find(|i| i.target == target)?.rect
        }
    })
}

/// The address bar's zoom chip, drawn only while the page is zoomed.
pub fn zoom_chip(state: &ChromeState, at: &Layout, theme: &Theme) -> Option<Rect> {
    let bar = strip::layout(at.toolbar, state, theme);
    strip::items(&bar).iter().find(|i| i.target == HitTarget::ZoomReset).map(|i| i.rect)
}

/// Everything around the page.
pub fn draw(c: &canvas::Canvas<'_>, state: &ChromeState, at: &Layout, theme: &Theme) {
    strip::remember_labels(c, state);
    let bar = strip::layout(at.toolbar, state, theme);
    c.fill_rect(at.titlebar, theme.chrome);
    strip::draw(c, &bar, state, theme);
    if let Some(brand) = strip::items(&bar).iter().find(|i| i.target == HitTarget::LogoMenu) {
        tabbar::draw_godri_emblem(c, brand.rect, 18.0, theme);
    }
    tabbar::draw_window_controls(c, [at.win_min, at.win_max, at.win_close], state, theme);
    tabs::draw(c, &tabs::layout(at.tabs, state, theme), state, theme);
    if let Some(side) = rail_side(at, theme) {
        sidebar::draw_rail(c, side, state, theme);
    }
    statusbar::draw(c, at.statusbar, state, theme);
    if at.drawer.w > 0.0 {
        let side = panel_side(at, theme);
        c.with_clip(at.drawer, || sidebar::draw_panel(c, side, state, theme));
    }
}

pub fn draw_suggestions(c: &canvas::Canvas<'_>, state: &ChromeState, at: &Layout, theme: &Theme) {
    if let Some(dd) = suggestions(state, at, theme) {
        toolbar::draw_suggestions_at(c, dd, state, theme);
    }
}

pub fn omnibox_dirty(state: &ChromeState, w: f64, h: f64, theme: &Theme) -> Rect {
    let at = state.regions(w, h, theme);
    let below = suggestions(state, &at, theme).map_or(at.titlebar.h, |dd| dd.bottom() + 2.0);
    Rect::new(0.0, 0.0, w, below)
}

/// A workspace chip of the tab row.
pub fn workspace_at(state: &ChromeState, part: u32) -> NativeAction {
    let index = part.checked_sub(tabs::SPACE);
    index
        .and_then(|i| state.snap.workspaces.get(i as usize))
        .map_or(NativeAction::Redraw, |name| NativeAction::SwitchWorkspace(name.clone()))
}

impl ChromeState {
    /// Text area of the address bar in the current shell.
    pub(super) fn omnibox_text_rect(&self, w: f64, h: f64, theme: &Theme) -> Rect {
        match self.shell {
            Shell::Classic => {
                let nav_r = Rect::new(0.0, theme.tabbar_h(), w, theme.toolbar_h());
                toolbar::omnibox_text_rect(nav_r, self, theme)
            }
            Shell::V4 => {
                let at = self.regions(w, h, theme);
                strip::omni_rects(&strip::layout(at.toolbar, self, theme)).1
            }
        }
    }
}

#[cfg(test)]
#[path = "shell_v4_tests.rs"]
mod tests;
