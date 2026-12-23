//! Geometry of the v4 window, with the numbers of `guia/mockup/v4`: one 40 px
//! strip, the tab row or side tabs, rail, drawer and Mesa on the right.

use super::{Layout, LayoutKey, Rect, TabsPosition};

const STRIP_H: f64 = 40.0;
const STATUS_H: f64 = 24.0;
const ROW_H: f64 = 38.0;
const ROW_H_COMPACT: f64 = 34.0;
const RAIL_W: f64 = 40.0;
const VTABS_COLLAPSED_W: f64 = 48.0;
/// With tabs off, this strip at the window edge reveals them.
const EDGE_W: f64 = 6.0;
const WIN_BUTTON_W: f64 = 36.0;
/// One button plus the strip padding, so the close target reaches the corner.
const WIN_CLOSE_W: f64 = 42.0;
const DRAWER_MARGIN: f64 = 6.0;
const DRAWER_FLOAT_RIGHT: f64 = 62.0;
const MESA_W: f64 = 360.0;
const MESA_MARGIN: f64 = 8.0;
/// The drawer and a pushing Mesa give way before the page gets narrower.
const MIN_PAGE_W: f64 = 320.0;
const MIN_PUSH_W: f64 = 280.0;

/// Width breakpoints of the mockup: xs, s, m, l and xl.
const S_FROM: f64 = 640.0;
const M_FROM: f64 = 900.0;
const L_FROM: f64 = 1100.0;
const XL_FROM: f64 = 1440.0;

pub(super) fn compute(key: LayoutKey) -> Layout {
    let (w, h) = (key.width.max(0.0), key.height.max(0.0));
    let xs = w < S_FROM;
    let title_h = STRIP_H.min(h);
    let status_h = STATUS_H.min(h - title_h);
    let status_top = h - status_h;

    // A narrow window has no room for side tabs: they become a row.
    let position = match key.tabs {
        TabsPosition::Bottom => TabsPosition::Bottom,
        _ if xs => TabsPosition::Top,
        other => other,
    };
    let wanted_row = if key.compact { ROW_H_COMPACT } else { ROW_H };
    let row_h = match position {
        TabsPosition::Top | TabsPosition::Bottom => wanted_row.min(status_top - title_h),
        _ => 0.0,
    };
    let body_top = title_h + if position == TabsPosition::Top { row_h } else { 0.0 };
    let body_bottom = status_top - if position == TabsPosition::Bottom { row_h } else { 0.0 };
    let body_h = body_bottom - body_top;

    let rail_w = if xs { 0.0 } else { RAIL_W };
    let collapsed = (S_FROM..L_FROM).contains(&w);
    let wanted = if collapsed { key.vtabs_w.min(VTABS_COLLAPSED_W) } else { key.vtabs_w };
    let side_w = wanted.min(w - rail_w).max(0.0);
    let vtabs_w = match position {
        TabsPosition::Left | TabsPosition::Right => side_w,
        _ => 0.0,
    };
    let off = position == TabsPosition::Off;
    let edge_w = if off { EDGE_W.min(w - rail_w).max(0.0) } else { 0.0 };

    // Width shared by the page, a docked drawer and a pushing Mesa.
    let free = (w - rail_w - vtabs_w - edge_w).max(0.0);
    let docked = key.drawer_w > 0.0
        && w >= XL_FROM
        && free - key.drawer_w - DRAWER_MARGIN >= MIN_PAGE_W;
    let drawer_flow = if docked { key.drawer_w + DRAWER_MARGIN } else { 0.0 };
    let fit = key.mesa_push_w.min(free - drawer_flow - MIN_PAGE_W);
    let push = if key.mesa_open && w >= L_FROM && fit >= MIN_PUSH_W { fit } else { 0.0 };

    let left = if position == TabsPosition::Left { vtabs_w } else { edge_w };
    let center = Rect::new(left, body_top, free - drawer_flow - push, body_h);

    let tabs = match position {
        TabsPosition::Top => Rect::new(0.0, title_h, w, row_h),
        TabsPosition::Bottom => Rect::new(0.0, body_bottom, w, row_h),
        TabsPosition::Left => Rect::new(0.0, body_top, vtabs_w, body_h),
        TabsPosition::Right => Rect::new(w - vtabs_w, body_top, vtabs_w, body_h),
        TabsPosition::Off => Rect::default(),
    };
    let rail_right = w - if position == TabsPosition::Right { vtabs_w } else { 0.0 };
    let rail = Rect::new(rail_right - rail_w, body_top, rail_w, body_h);

    let drawer = if key.drawer_w <= 0.0 {
        Rect::default()
    } else if docked {
        let x = center.right();
        Rect::new(x, body_top + DRAWER_MARGIN, key.drawer_w, body_h - 2.0 * DRAWER_MARGIN)
    } else {
        // Floating over the page, from under the strip to above the status bar.
        // It keeps clear of the side tabs and of the rail, and of the bottom tab row.
        let mut right = if xs { w - DRAWER_MARGIN } else { w - DRAWER_FLOAT_RIGHT };
        if position == TabsPosition::Right {
            right = right.min(rail.x - DRAWER_MARGIN);
        }
        let max_w = (right - (left + DRAWER_MARGIN)).max(0.0);
        let width = if xs { max_w } else { key.drawer_w.min(max_w) };
        // Under the tab row when the tabs are on top.
        let top = body_top + DRAWER_MARGIN;
        let bottom = (if position == TabsPosition::Bottom { body_bottom } else { status_top }) - DRAWER_MARGIN;
        Rect::new(right - width, top, width, (bottom - top).max(0.0))
    };

    let mesa = if !key.mesa_open {
        Rect::default()
    } else if push > 0.0 {
        Rect::new(center.right() + drawer_flow, body_top, push, body_h)
    } else {
        let right = center.right() - MESA_MARGIN;
        let widest = center.x + MESA_MARGIN;
        let x = if w < M_FROM { widest } else { (right - MESA_W).max(widest) };
        Rect::new(x, body_top + MESA_MARGIN, right - x, body_h - 2.0 * MESA_MARGIN)
    };

    let inset = key.inset_top.min(center.h).max(0.0);
    let foot_h = key.foot_h.min(center.h - inset).max(0.0);
    let content = Rect::new(center.x, center.y + inset, center.w, center.h - inset - foot_h);
    let foot = Rect::new(center.x, center.bottom() - foot_h, center.w, foot_h);

    let close = Rect::new(w - WIN_CLOSE_W, 0.0, WIN_CLOSE_W, title_h);
    let max = Rect::new(close.x - WIN_BUTTON_W, 0.0, WIN_BUTTON_W, title_h);
    let min = Rect::new(max.x - WIN_BUTTON_W, 0.0, WIN_BUTTON_W, title_h);
    // Navigation and address share the strip with the window controls.
    let toolbar = Rect::new(0.0, 0.0, min.x, title_h);

    let layout = Layout {
        titlebar: Rect::new(0.0, 0.0, w, title_h),
        drag: toolbar,
        win_min: min,
        win_max: max,
        win_close: close,
        tabs,
        toolbar,
        rail,
        drawer,
        mesa,
        foot,
        content,
        banner: Rect::new(center.x, center.y, center.w, inset),
        edge: if off { Rect::new(0.0, body_top, edge_w, body_h) } else { Rect::default() },
        tabs_reveal: if off { Rect::new(0.0, body_top, side_w, body_h) } else { Rect::default() },
        statusbar: Rect::new(0.0, status_top, w, status_h),
        tabs_menu_x: 0.0,
    };
    layout.map(|r| clip(r, w, h))
}

/// No region leaves the window or has a negative size.
fn clip(r: Rect, w: f64, h: f64) -> Rect {
    let (x, y) = (r.x.clamp(0.0, w), r.y.clamp(0.0, h));
    Rect::new(x, y, (r.right().clamp(0.0, w) - x).max(0.0), (r.bottom().clamp(0.0, h) - y).max(0.0))
}
