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
