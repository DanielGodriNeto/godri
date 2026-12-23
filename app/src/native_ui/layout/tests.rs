use super::super::{sidebar, tabbar, ChromeState, PanelKind};
use super::*;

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

#[test]
fn default_layout_has_the_current_numbers() {
    let l = compute(key(1200.0, 800.0));
    assert_eq!(l.titlebar, Rect::new(0.0, 0.0, 1200.0, 42.0));
    assert_eq!(l.tabs, l.titlebar);
    assert_eq!(l.toolbar, Rect::new(0.0, 42.0, 1200.0, 40.0));
    assert_eq!(l.sidebar(), Rect::new(0.0, 82.0, 40.0, 686.0));
    assert_eq!(l.content, Rect::new(40.0, 82.0, 1160.0, 686.0));
    assert_eq!(l.statusbar, Rect::new(0.0, 768.0, 1200.0, 32.0));
    assert_eq!(l.win_min, Rect::new(1062.0, 0.0, 46.0, 42.0));
    assert_eq!(l.win_close, Rect::new(1154.0, 0.0, 46.0, 42.0));
    assert_eq!(l.tabs_menu_x, 950.0);
    assert_eq!(compute(key(200.0, 800.0)).tabs_menu_x, 8.0);

    let compact = compute(LayoutKey { compact: true, drawer_w: 300.0, ..key(1200.0, 800.0) });
    assert_eq!(compact.content, Rect::new(340.0, 72.0, 860.0, 700.0));
    assert_eq!(compact.drawer, Rect::new(40.0, 72.0, 300.0, 700.0));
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
                let drawer_w = sidebar::panel_width(&state);
                let l = compute(LayoutKey { compact, drawer_w, ..key(w, h) });

                let cb = state.content_bounds(w, h, &theme);
                assert_eq!(l.content, snap(Rect::new(cb.x, cb.y, cb.width, cb.height), 1.0));
                assert_eq!(l.sidebar(), snap(state.sidebar_rect(w, h, &theme), 1.0));
                let nav = Rect::new(0.0, theme.tabbar_h(), w, theme.toolbar_h());
                assert_eq!(l.toolbar, snap(nav, 1.0));
                let sb_top = (h - theme.statusbar_h()).max(nav.bottom());
                assert_eq!(l.statusbar, snap(Rect::new(0.0, sb_top, w, theme.statusbar_h()), 1.0));
                let strip = tabbar::layout(l.tabs, &state, &theme);
                assert_eq!(
                    (l.win_min, l.win_max, l.win_close),
                    (snap(strip.win_min, 1.0), snap(strip.win_max, 1.0), snap(strip.win_close, 1.0))
                );
            }
        }
    }
}

#[test]
fn insets_shrink_only_the_page() {
    let base = compute(key(1000.0, 800.0));
    let l = compute(LayoutKey { inset_top: 36.0, ..key(1000.0, 800.0) });
    assert_eq!(l.content, Rect::new(40.0, 118.0, 960.0, 650.0));
    assert_eq!(l.banner, Rect::new(40.0, 82.0, 960.0, 36.0));
    assert_eq!(Layout { content: base.content, banner: base.banner, ..l }, base);
    let huge = compute(LayoutKey { inset_top: 9999.0, ..key(1000.0, 800.0) });
    assert_eq!(huge.content.h, 1.0);
}

#[test]
fn the_same_key_is_computed_once() {
    let cache = Cache::default();
    let first = cache.get(key(1000.0, 800.0));
    assert_eq!(cache.get(key(1000.0, 800.0)), first);
    assert_eq!(cache.computed.get(), 1);
    cache.get(key(1001.0, 800.0));
    assert_eq!(cache.computed.get(), 2);
}

#[test]
fn fullscreen_gives_the_whole_window_to_the_page() {
    let l = compute(LayoutKey { fullscreen: true, drawer_w: 300.0, ..key(1280.0, 800.0) });
    assert_eq!(l.content, Rect::new(0.0, 0.0, 1280.0, 800.0));
    assert_eq!((l.banner.h, l.foot.h), (0.0, 0.0));
    let rest = Layout { content: Rect::default(), banner: Rect::default(), foot: Rect::default(), ..l };
    assert_eq!(Layout { tabs_menu_x: 0.0, ..rest }, Layout::default());
}

/// Both engines place the page with winit logical values: the physical window
/// must end exactly where the status bar is painted.
#[test]
fn the_page_ends_on_the_status_bar_pixel_at_every_scale() {
    use winit::dpi::{LogicalPosition, LogicalSize};
    for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
        for physical_h in 600..700u32 {
            let l = compute(LayoutKey { scale, ..key(1500.0 / scale, f64::from(physical_h) / scale) });
            let c = l.content;
            let pos = LogicalPosition::new(c.x, c.y).to_physical::<i32>(scale);
            let size = LogicalSize::new(c.w, c.h).to_physical::<i32>(scale);
            let status = (l.statusbar.y * scale).round() as i32;
            assert_eq!(pos.y + size.height, status, "{scale} {physical_h}");
        }
    }
}

#[test]
fn tabs_position_from_setting_converts_exact_values() {
    assert_eq!(TabsPosition::from_setting(Some("top")), TabsPosition::Top);
    assert_eq!(TabsPosition::from_setting(Some("bottom")), TabsPosition::Bottom);
    assert_eq!(TabsPosition::from_setting(Some("left")), TabsPosition::Left);
    assert_eq!(TabsPosition::from_setting(Some("right")), TabsPosition::Right);
    assert_eq!(TabsPosition::from_setting(None), TabsPosition::Top);
    assert_eq!(TabsPosition::from_setting(Some("")), TabsPosition::Top);
    assert_eq!(TabsPosition::from_setting(Some("unknown")), TabsPosition::Top);
    assert_eq!(TabsPosition::from_setting(Some("off")), TabsPosition::Top);
    assert_eq!(TabsPosition::from_setting(Some("Left")), TabsPosition::Top);
}

#[test]
fn tabs_position_from_settings_reads_json_key() {
    let settings = |v: serde_json::Value| crate::settings::Settings::from_value(v).unwrap();
    assert_eq!(TabsPosition::from_settings(&settings(serde_json::json!({"tabPosition": "left"}))), TabsPosition::Left);
    assert_eq!(TabsPosition::from_settings(&settings(serde_json::json!({"tabPosition": "off"}))), TabsPosition::Top);
    assert_eq!(TabsPosition::from_settings(&settings(serde_json::json!({}))), TabsPosition::Top);
}

#[test]
fn classic_ignores_tabs_position() {
    let top = compute(LayoutKey { tabs: TabsPosition::Top, ..key(1280.0, 800.0) });
    let left = compute(LayoutKey { tabs: TabsPosition::Left, ..key(1280.0, 800.0) });
    assert_eq!(top, left);
}
