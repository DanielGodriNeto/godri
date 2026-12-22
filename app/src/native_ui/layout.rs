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
mod tests {
    use super::super::{sidebar, tabbar, ChromeState, PanelKind};
    use super::*;

    const POSITIONS: [TabsPosition; 5] = [
        TabsPosition::Top,
        TabsPosition::Left,
        TabsPosition::Bottom,
        TabsPosition::Right,
        TabsPosition::Off,
    ];
    /// Logical sizes, including the fractional ones produced by 125/150/175% DPI.
    const SIZES: [(f64, f64); 8] = [
        (390.0, 800.0),
        (640.0, 800.0),
        (1000.0, 800.0),
        (1200.0, 800.0),
        (1536.0 / 1.25, 864.0 / 1.25),
        (1000.0 / 1.5, 701.0 / 1.5),
        (1366.0 / 1.75, 768.0 / 1.75),
        (200.0, 60.0),
    ];

    fn key(width: f64, height: f64) -> LayoutKey {
        LayoutKey { width, height, ..LayoutKey::default() }
    }

    fn overlaps(a: Rect, b: Rect) -> bool {
        a.w > 0.0 && a.h > 0.0 && b.w > 0.0 && b.h > 0.0
            && a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
    }

    #[test]
    fn default_layout_has_the_current_numbers() {
        let l = compute(key(1200.0, 800.0));
        assert_eq!(l.titlebar, Rect::new(0.0, 0.0, 1200.0, 42.0));
        assert_eq!(l.tabs, l.titlebar);
        assert_eq!(l.toolbar, Rect::new(0.0, 42.0, 1200.0, 40.0));
        assert_eq!(l.sidebar, Rect::new(0.0, 82.0, 40.0, 686.0));
        assert_eq!(l.content, Rect::new(40.0, 82.0, 1160.0, 686.0));
        assert_eq!(l.statusbar, Rect::new(0.0, 768.0, 1200.0, 32.0));
        assert_eq!(l.win_min, Rect::new(1062.0, 0.0, 46.0, 42.0));
        assert_eq!(l.win_close, Rect::new(1154.0, 0.0, 46.0, 42.0));
        assert_eq!(l.tabs_menu_x, 950.0);
        assert_eq!(compute(key(200.0, 800.0)).tabs_menu_x, 8.0);

        let compact = compute(LayoutKey { compact: true, panel_w: 300.0, ..key(1200.0, 800.0) });
        assert_eq!(compact.content, Rect::new(340.0, 72.0, 860.0, 700.0));
        assert_eq!(compact.panel, Rect::new(40.0, 72.0, 300.0, 700.0));
    }

    #[test]
    fn default_layout_matches_the_current_code_bit_for_bit() {
        for (w, h) in SIZES {
            for compact in [false, true] {
                for active_panel in [None, Some(PanelKind::Notes)] {
                    let theme = Theme { compact, ..Theme::vivaldi_dark() };
                    let state = ChromeState {
                        active_panel,
                        ..Default::default()
                    };
                    let panel_w = sidebar::panel_width(&state);
                    let l = compute(LayoutKey { compact, panel_w, ..key(w, h) });

                    let cb = state.content_bounds(w, h, &theme);
                    assert_eq!(l.content, Rect::new(cb.x, cb.y, cb.width, cb.height));
                    assert_eq!(l.sidebar, state.sidebar_rect(w, h, &theme));
                    let nav = Rect::new(0.0, theme.tabbar_h(), w, theme.toolbar_h());
                    assert_eq!(l.toolbar, nav);
                    let sb_top = (h - theme.statusbar_h()).max(nav.bottom());
                    assert_eq!(l.statusbar, Rect::new(0.0, sb_top, w, theme.statusbar_h()));
                    let strip = tabbar::layout(l.tabs, &state, &theme);
                    assert_eq!(
                        (l.win_min, l.win_max, l.win_close),
                        (strip.win_min, strip.win_max, strip.win_close)
                    );
                }
            }
        }
    }

    #[test]
    fn no_position_overlaps_at_narrow_and_wide_widths() {
        for width in [390.0, 640.0, 1000.0] {
            for tabs in POSITIONS {
                for panel_w in [0.0, 300.0] {
                    let l = compute(LayoutKey { tabs, panel_w, ..key(width, 800.0) });
                    let mut areas = vec![l.titlebar, l.toolbar, l.sidebar, l.content, l.statusbar];
                    if tabs != TabsPosition::Top {
                        areas.push(l.tabs);
                    }
                    for (i, a) in areas.iter().enumerate() {
                        for b in &areas[i + 1..] {
                            // A vertical strip gives way before the 1 px minimum page can reach it.
                            assert!(!overlaps(*a, *b), "{tabs:?} {width} {panel_w}: {a:?} {b:?}");
                        }
                    }
                    for r in [l.win_min, l.win_max, l.win_close] {
                        assert!(!overlaps(r, l.drag));
                    }
                    assert_eq!(l.win_close.right(), width);
                    assert_eq!(l.tabs.w == 0.0, tabs == TabsPosition::Off || (panel_w > 0.0 && width < 341.0));
                }
            }
        }
    }

    #[test]
    fn each_position_puts_the_strip_on_its_side() {
        let at = |tabs| compute(LayoutKey { tabs, ..key(1000.0, 800.0) });
        let l = at(TabsPosition::Left);
        assert_eq!(l.tabs, Rect::new(0.0, 82.0, 200.0, 686.0));
        assert_eq!((l.sidebar.x, l.panel.x, l.content.x, l.content.w), (200.0, 240.0, 240.0, 760.0));
        let r = at(TabsPosition::Right);
        assert_eq!(r.tabs, Rect::new(800.0, 82.0, 200.0, 686.0));
        assert_eq!((r.sidebar.x, r.content.x, r.content.w), (0.0, 40.0, 760.0));
        let b = at(TabsPosition::Bottom);
        assert_eq!(b.tabs, Rect::new(0.0, 726.0, 1000.0, 42.0));
        assert_eq!((b.content.bottom(), b.sidebar.bottom()), (726.0, 726.0));
        assert_eq!(at(TabsPosition::Off).tabs, Rect::default());
        assert_eq!(at(TabsPosition::Off).content, at(TabsPosition::Top).content);
    }

    #[test]
    fn insets_shrink_only_the_page() {
        let base = compute(key(1000.0, 800.0));
        let l = compute(LayoutKey { inset_top: 36.0, inset_right: 320.0, ..key(1000.0, 800.0) });
        assert_eq!(l.content, Rect::new(40.0, 118.0, 640.0, 650.0));
        assert_eq!(Layout { content: base.content, ..l }, base);
        let huge = compute(LayoutKey { inset_top: 9999.0, inset_right: 9999.0, ..key(1000.0, 800.0) });
        assert_eq!((huge.content.w, huge.content.h), (1.0, 1.0));
    }
}
