//! Single source of the native UI geometry. All values are logical pixels:
//! the caller divides the physical size by the DPI scale once, and `canvas`
//! rounds back to physical pixels.

use super::canvas::Rect;
use super::theme::Theme;

/// Width of one window control; mirrors the private `WIN_W` of `tabbar`.
const WIN_W: f64 = 46.0;
/// Preferred width of the vertical tab strip.
const VTABS_W: f64 = 200.0;
/// The tab list menu opens this far from the right edge, never left of `MENU_MIN_X`.
const TABS_MENU_FROM_RIGHT: f64 = 250.0;
const MENU_MIN_X: f64 = 8.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TabsPosition {
    #[default]
    Top,
    Left,
    Bottom,
    Right,
    Off,
}

/// Everything the geometry depends on. Equal keys give equal layouts.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LayoutKey {
    pub width: f64,
    pub height: f64,
    pub compact: bool,
    /// `sidebar::panel_width(state)`: zero while the side panel is closed.
    pub panel_w: f64,
    pub tabs: TabsPosition,
    /// Height taken from the top of the page (find bar, permission prompt).
    pub inset_top: f64,
    /// Width taken from the right of the page (drawer).
    pub inset_right: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    /// First row, present in every tab position: it holds the window controls.
    pub titlebar: Rect,
    /// Title bar minus the window controls. With tabs on top the strip lies
    /// over it and `tabbar` decides what is left to drag.
    pub drag: Rect,
    pub win_min: Rect,
    pub win_max: Rect,
    pub win_close: Rect,
    /// Tab strip; empty when off. On top it is the whole title bar row.
    pub tabs: Rect,
    pub toolbar: Rect,
    /// Icon rail plus the open side panel.
    pub sidebar: Rect,
    /// Visible part of the side panel, right of the rail.
    pub panel: Rect,
    /// Page area (a child HWND, so GDI paint under it is hidden).
    pub content: Rect,
    pub statusbar: Rect,
    pub tabs_menu_x: f64,
}

pub fn compute(key: LayoutKey) -> Layout {
    let theme = Theme { compact: key.compact, ..Theme::vivaldi_dark() };
    let LayoutKey { width, height, .. } = key;
    let (title_h, rail_w, status_h) = (theme.tabbar_h(), theme.rail_w(), theme.statusbar_h());

    let titlebar = Rect::new(0.0, 0.0, width, title_h);
    let win_x = width - WIN_W * 3.0;
    let win_button = |i: f64| Rect::new(win_x + WIN_W * i, 0.0, WIN_W, title_h);
    let drag = Rect::new(0.0, 0.0, win_x.max(0.0), title_h);

    let toolbar = Rect::new(0.0, title_h, width, theme.toolbar_h());
    let top = title_h + theme.toolbar_h();
    let status_top = (height - status_h).max(top);
    let statusbar = Rect::new(0.0, status_top, width, status_h);
    // The body keeps at least 1 px even when the window is shorter than the bars.
    let mut bottom = (height - status_h).max(top + 1.0);

    // A vertical strip shrinks before it lets the sidebar or the page overlap it.
    let vtabs_w = match key.tabs {
        TabsPosition::Left | TabsPosition::Right => {
            VTABS_W.min((width - rail_w - key.panel_w - 1.0).max(0.0))
        }
        _ => 0.0,
    };
    let body_x = if key.tabs == TabsPosition::Left { vtabs_w } else { 0.0 };
    let body_right = if key.tabs == TabsPosition::Right { width - vtabs_w } else { width };
    if key.tabs == TabsPosition::Bottom {
        bottom = (bottom - title_h).max(top + 1.0);
    }

    let tabs = match key.tabs {
        TabsPosition::Top => titlebar,
        TabsPosition::Left => Rect::new(0.0, top, vtabs_w, bottom - top),
        TabsPosition::Right => Rect::new(body_right, top, vtabs_w, bottom - top),
        TabsPosition::Bottom => Rect::new(0.0, bottom, width, title_h),
        TabsPosition::Off => Rect::default(),
    };

    let side_w = (rail_w + key.panel_w).min((body_right - body_x).max(0.0));
    let sidebar = Rect::new(body_x, top, side_w, bottom - top);
    let panel_x = body_x + rail_w;
    let panel = Rect::new(panel_x, top, (sidebar.right() - panel_x).max(0.0), sidebar.h);

    let left = body_x + (rail_w + key.panel_w);
    let content = Rect::new(
        left,
        top + key.inset_top,
        (body_right - left - key.inset_right).max(1.0),
        (bottom - top - key.inset_top).max(1.0),
    );

    Layout {
        titlebar,
        drag,
        win_min: win_button(0.0),
        win_max: win_button(1.0),
        win_close: win_button(2.0),
        tabs,
        toolbar,
        sidebar,
        panel,
        content,
        statusbar,
        tabs_menu_x: (width - TABS_MENU_FROM_RIGHT).max(MENU_MIN_X),
    }
}

#[cfg(test)]
mod tests;
