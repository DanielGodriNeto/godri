//! Numbers read from `guia/mockup/v4`, not from the implementation.

use super::*;

const POSITIONS: [TabsPosition; 5] = [
    TabsPosition::Top,
    TabsPosition::Left,
    TabsPosition::Bottom,
    TabsPosition::Right,
    TabsPosition::Off,
];

fn key(width: f64, height: f64) -> LayoutKey {
    LayoutKey { width, height, shell: Shell::V4, ..LayoutKey::default() }
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect::new(x, y, w, h)
}

#[test]
fn default_window_at_1280_by_800() {
    let l = compute(key(1280.0, 800.0));
    assert_eq!(l.titlebar, rect(0.0, 0.0, 1280.0, 40.0));
    assert_eq!(l.win_min, rect(1166.0, 0.0, 36.0, 40.0));
    assert_eq!(l.win_max, rect(1202.0, 0.0, 36.0, 40.0));
    assert_eq!(l.win_close, rect(1238.0, 0.0, 42.0, 40.0));
    assert_eq!(l.toolbar, rect(0.0, 0.0, 1166.0, 40.0));
    assert_eq!(l.tabs, rect(0.0, 40.0, 1280.0, 38.0));
    assert_eq!(l.rail, rect(1240.0, 78.0, 40.0, 698.0));
    assert_eq!(l.content, rect(0.0, 78.0, 1240.0, 698.0));
    assert_eq!(l.statusbar, rect(0.0, 776.0, 1280.0, 24.0));
    assert_eq!((l.drawer, l.mesa, l.foot.h), (Rect::default(), Rect::default(), 0.0));
    assert_eq!(compute(LayoutKey { compact: true, ..key(1280.0, 800.0) }).tabs.h, 34.0);
}

#[test]
fn each_tab_position_at_1280_by_800() {
    let at = |tabs, vtabs_w| compute(LayoutKey { tabs, vtabs_w, ..key(1280.0, 800.0) });
    let left = at(TabsPosition::Left, 232.0);
    assert_eq!(left.tabs, rect(0.0, 40.0, 232.0, 736.0));
    assert_eq!(left.content, rect(232.0, 40.0, 1008.0, 736.0));
    assert_eq!(left.rail, rect(1240.0, 40.0, 40.0, 736.0));
    assert_eq!(at(TabsPosition::Left, 48.0).content, rect(48.0, 40.0, 1192.0, 736.0));
    let right = at(TabsPosition::Right, 232.0);
    assert_eq!(right.tabs, rect(1048.0, 40.0, 232.0, 736.0));
    assert_eq!(right.rail, rect(1008.0, 40.0, 40.0, 736.0));
    assert_eq!(right.content, rect(0.0, 40.0, 1008.0, 736.0));
    let bottom = at(TabsPosition::Bottom, 232.0);
    assert_eq!(bottom.tabs, rect(0.0, 738.0, 1280.0, 38.0));
    assert_eq!(bottom.content, rect(0.0, 40.0, 1240.0, 698.0));
    let off = at(TabsPosition::Off, 232.0);
    assert_eq!((off.tabs, off.content), (Rect::default(), rect(0.0, 40.0, 1240.0, 736.0)));
}

#[test]
fn drawer_mesa_and_agent_footer_at_1280_by_800() {
    let base = key(1280.0, 800.0);
    let drawer = compute(LayoutKey { drawer_w: 328.0, ..base });
    assert_eq!(drawer.drawer, rect(890.0, 46.0, 328.0, 724.0));
    assert_eq!(drawer.content, compute(base).content);
    let float = compute(LayoutKey { mesa_open: true, ..base });
    assert_eq!(float.mesa, rect(872.0, 86.0, 360.0, 682.0));
    assert_eq!(float.content, compute(base).content);
    let push = compute(LayoutKey { mesa_open: true, mesa_push_w: 400.0, ..base });
    assert_eq!(push.mesa, rect(840.0, 78.0, 400.0, 698.0));
    assert_eq!(push.content, rect(0.0, 78.0, 840.0, 698.0));
    let foot = compute(LayoutKey { foot_h: 36.0, ..base });
    assert_eq!(foot.content, rect(0.0, 78.0, 1240.0, 662.0));
    assert_eq!(foot.foot, rect(0.0, 740.0, 1240.0, 36.0));
}

#[test]
fn the_drawer_docks_from_1440() {
    let l = compute(LayoutKey { drawer_w: 328.0, ..key(1440.0, 800.0) });
    assert_eq!(l.content, rect(0.0, 78.0, 1066.0, 698.0));
    assert_eq!(l.drawer, rect(1066.0, 84.0, 328.0, 686.0));
    assert_eq!(l.rail.x, 1400.0);
}

#[test]
fn narrow_windows_at_640_and_below() {
    let l = compute(key(640.0, 800.0));
    assert_eq!(l.content, rect(0.0, 78.0, 600.0, 698.0));
    let left = compute(LayoutKey { tabs: TabsPosition::Left, ..key(640.0, 800.0) });
    assert_eq!(left.tabs, rect(0.0, 40.0, 48.0, 736.0));
    assert_eq!(left.content, rect(48.0, 40.0, 552.0, 736.0));
    let open = LayoutKey { drawer_w: 328.0, mesa_open: true, mesa_push_w: 400.0, ..key(640.0, 800.0) };
    let l = compute(open);
    assert_eq!(l.drawer, rect(250.0, 46.0, 328.0, 724.0));
    assert_eq!(l.mesa, rect(8.0, 86.0, 584.0, 682.0));
    assert_eq!(l.content.w, 600.0);
    let xs = compute(LayoutKey { width: 600.0, tabs: TabsPosition::Left, ..open });
    assert_eq!(xs.rail.w, 0.0);
    assert_eq!(xs.tabs, rect(0.0, 40.0, 600.0, 38.0));
    assert_eq!(xs.drawer, rect(6.0, 46.0, 588.0, 724.0));
}

fn overlaps(a: Rect, b: Rect) -> bool {
    // Snapped neighbours may differ by a rounding error far below one pixel.
    let e = 1e-6;
    a.w > e && a.h > e && b.w > e && b.h > e
        && a.x + e < b.right() && b.x + e < a.right()
        && a.y + e < b.bottom() && b.y + e < a.bottom()
}

#[test]
fn every_size_position_and_scale_stays_inside_the_window_without_overlap() {
    let widths = [200, 390, 640, 899, 900, 1100, 1439, 1440, 2560];
    let heights = [40, 60, 200, 600, 1440];
    for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
        for (pw, ph) in widths.iter().flat_map(|w| heights.map(|h| (*w, h))) {
            // Window sizes are whole physical pixels.
            let (w, h) = ((f64::from(pw) * scale).round() / scale, (f64::from(ph) * scale).round() / scale);
            for tabs in POSITIONS {
                for (drawer_w, mesa_open, mesa_push_w, foot_h) in [
                    (0.0, false, 0.0, 0.0),
                    (328.0, true, 0.0, 36.0),
                    (328.0, true, 400.0, 36.0),
                ] {
                    let k = LayoutKey {
                        scale, tabs, drawer_w, mesa_open, mesa_push_w, foot_h,
                        ..key(w, h)
                    };
                    check(k, compute(k));
                }
            }
        }
    }
}

fn check(k: LayoutKey, l: Layout) {
    let all = [
        l.titlebar, l.drag, l.win_min, l.win_max, l.win_close, l.tabs, l.toolbar, l.rail,
        l.drawer, l.mesa, l.foot, l.content, l.statusbar,
    ];
    for r in all {
        let inside = r.x >= 0.0 && r.y >= 0.0 && r.right() <= k.width + 1e-6 && r.bottom() <= k.height + 1e-6;
        assert!(inside && r.w >= 0.0 && r.h >= 0.0, "{k:?}: {r:?}");
    }
    // A floating drawer or Mesa covers the page on purpose.
    let mut flow = vec![l.tabs, l.rail, l.foot, l.content, l.statusbar, l.titlebar];
    if k.width >= 1440.0 {
        flow.push(l.drawer);
    }
    if l.mesa.w > 0.0 && l.mesa.h == l.content.h + l.foot.h && l.mesa.x >= l.content.right() - 1e-6 {
        flow.push(l.mesa);
    }
    for (i, a) in flow.iter().enumerate() {
        for b in &flow[i + 1..] {
            assert!(!overlaps(*a, *b), "{k:?}: {a:?} {b:?}");
        }
    }
    for button in [l.win_min, l.win_max, l.win_close] {
        assert!(!overlaps(button, l.toolbar), "{k:?}");
    }
}
