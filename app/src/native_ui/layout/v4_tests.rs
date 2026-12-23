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
    // Off (tabs.js:323-325): a 6 px edge reveals the side tabs over the page.
    assert_eq!((off.tabs, off.content), (Rect::default(), rect(6.0, 40.0, 1234.0, 736.0)));
    assert_eq!(off.edge, rect(0.0, 40.0, 6.0, 736.0));
    assert_eq!(off.tabs_reveal, rect(0.0, 40.0, 232.0, 736.0));
    assert_eq!(left.edge, Rect::default());
    assert_eq!(left.tabs_reveal, Rect::default());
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
fn a_pushing_mesa_sits_right_of_the_docked_drawer() {
    // agent.js placeMesa inserts the Mesa before the rail: page | drawer | Mesa | rail.
    let l = compute(LayoutKey { drawer_w: 328.0, mesa_open: true, mesa_push_w: 400.0, ..key(1440.0, 800.0) });
    assert_eq!(l.content, rect(0.0, 78.0, 666.0, 698.0));
    assert_eq!(l.drawer, rect(666.0, 84.0, 328.0, 686.0));
    assert_eq!(l.mesa, rect(1000.0, 78.0, 400.0, 698.0));
    assert_eq!(l.rail.x, 1400.0);
}

#[test]
fn the_reserved_band_has_its_own_rectangle() {
    let l = compute(LayoutKey { inset_top: 44.0, ..key(1280.0, 800.0) });
    assert_eq!(l.banner, rect(0.0, 78.0, 1240.0, 44.0));
    assert_eq!(l.content, rect(0.0, 122.0, 1240.0, 654.0));
}

#[test]
fn fullscreen_keeps_the_agent_footer_and_the_reserved_band() {
    // "Stop AI" and security notices must never disappear under the page window.
    let l = compute(LayoutKey { fullscreen: true, inset_top: 44.0, foot_h: 36.0, ..key(1280.0, 800.0) });
    assert_eq!(l.banner, rect(0.0, 0.0, 1280.0, 44.0));
    assert_eq!(l.content, rect(0.0, 44.0, 1280.0, 720.0));
    assert_eq!(l.foot, rect(0.0, 764.0, 1280.0, 36.0));
    assert_eq!((l.tabs, l.rail, l.statusbar), Default::default());
}

#[test]
fn flow_regions_tile_the_window_without_gap_or_overlap() {
    for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
        let px = |v: f64| (v * scale).round() / scale;
        for width in 640..=1920 {
            for tabs in POSITIONS {
                for fullscreen in [false, true] {
                    for (drawer_w, mesa_open, mesa_push_w) in [(0.0, false, 0.0), (328.0, true, 0.0), (328.0, true, 400.0)] {
                        let k = LayoutKey {
                            scale, tabs, fullscreen, drawer_w, mesa_open, mesa_push_w,
                            inset_top: 44.0, foot_h: 36.0,
                            ..key(px(f64::from(width)), px(801.0))
                        };
                        check_tiling(k, compute(k));
                    }
                }
            }
        }
    }
}

fn check_tiling(k: LayoutKey, l: Layout) {
    let mut flow = vec![l.banner, l.content, l.foot];
    if !k.fullscreen {
        flow.extend([l.titlebar, l.tabs, l.rail, l.edge, l.statusbar]);
        let body_h = l.banner.h + l.content.h + l.foot.h;
        let pushes = l.mesa.w > 0.0 && (l.mesa.h - body_h).abs() < 1e-6;
        if pushes {
            flow.push(l.mesa);
        }
        // A docked drawer floats inside its own column, between the page and what follows.
        if l.drawer.w > 0.0 && k.width >= 1440.0 {
            let next = if pushes { l.mesa.x } else { l.rail.x };
            let column = Rect::new(l.content.right(), l.banner.y, next - l.content.right(), body_h);
            let inside = l.drawer.x >= column.x - 1e-6 && l.drawer.right() <= column.right() + 1e-6;
            assert!(inside, "{k:?}: {:?} outside {column:?}", l.drawer);
            flow.push(column);
        }
    }
    for (i, a) in flow.iter().enumerate() {
        for b in &flow[i + 1..] {
            assert!(!overlaps(*a, *b), "{k:?}: {a:?} {b:?}");
        }
    }
    let covered: f64 = flow.iter().map(|r| r.w * r.h).sum();
    assert!((covered - k.width * k.height).abs() < 1e-3, "{k:?}: gap of {}", k.width * k.height - covered);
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
        l.drawer, l.mesa, l.foot, l.content, l.statusbar, l.banner, l.edge, l.tabs_reveal,
    ];
    for r in all {
        let inside = r.x >= 0.0 && r.y >= 0.0 && r.right() <= k.width + 1e-6 && r.bottom() <= k.height + 1e-6;
        assert!(inside && r.w >= 0.0 && r.h >= 0.0, "{k:?}: {r:?}");
    }
    // A floating drawer or Mesa covers the page on purpose.
    let mut flow = vec![l.tabs, l.rail, l.foot, l.content, l.statusbar, l.titlebar, l.banner, l.edge];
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

#[test]
fn drawer_and_mesa_keep_clear_of_the_tabs_in_every_position() {
    let cases = [(1280.0, 800.0, 1.0), (640.0, 480.0, 1.0), (500.0, 400.0, 1.0), (1280.0, 800.0, 1.5)];
    for (w, h, scale) in cases {
        for tabs in [TabsPosition::Top, TabsPosition::Bottom, TabsPosition::Left, TabsPosition::Right] {
            for mesa_open in [false, true] {
                let k = LayoutKey { tabs, scale, drawer_w: 328.0, mesa_open, ..key(w, h) };
                let l = compute(k);
                assert!(!overlaps(l.drawer, l.tabs), "{k:?}: drawer {:?} over tabs {:?}", l.drawer, l.tabs);
                assert!(!overlaps(l.mesa, l.tabs), "{k:?}: mesa {:?} over tabs {:?}", l.mesa, l.tabs);
                for r in [l.drawer, l.mesa] {
                    assert!(r.w >= 0.0 && r.h >= 0.0, "{k:?}: negative size {r:?}");
                    assert!(
                        r.x >= 0.0 && r.y >= 0.0 && r.right() <= w + 1e-6 && r.bottom() <= h + 1e-6,
                        "{k:?}: {r:?} outside window"
                    );
                }
            }
        }
    }
}

#[test]
fn tab_position_tiling_at_standard_small_and_scaled_windows() {
    let cases = [
        (1280.0, 800.0, 1.0),
        (640.0, 480.0, 1.0),
        (500.0, 400.0, 1.0),
        (1280.0, 800.0, 1.5),
    ];
    for (w, h, scale) in cases {
        for tabs in [TabsPosition::Top, TabsPosition::Bottom, TabsPosition::Left, TabsPosition::Right] {
            let k = LayoutKey { tabs, scale, ..key(w, h) };
            let l = compute(k);
            assert!(!overlaps(l.tabs, l.content), "{k:?}: tabs {:?} overlaps content {:?}", l.tabs, l.content);
            for r in [l.tabs, l.content] {
                assert!(
                    r.x >= 0.0 && r.y >= 0.0 && r.right() <= w + 1e-6 && r.bottom() <= h + 1e-6,
                    "{k:?}: {r:?} outside window"
                );
            }
            check_tiling(k, l);
        }
    }
}
