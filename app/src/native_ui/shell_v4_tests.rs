use super::*;

fn state(url: &str) -> ChromeState {
    let mut state = ChromeState { shell: Shell::V4, ..ChromeState::default() };
    state.snap.active_url = url.into();
    state
}

fn mid(r: Rect) -> (f64, f64) {
    (r.x + r.w / 2.0, r.y + r.h / 2.0)
}

#[test]
fn only_the_value_one_turns_the_shell_on() {
    assert_eq!(from_env(Some("1")), Shell::V4);
    assert_eq!(from_env(Some("0")), Shell::Classic);
    assert_eq!(from_env(None), Shell::Classic);
}

#[test]
fn window_buttons_and_strip_answer_at_every_width() {
    let theme = Theme::koi_dark();
    let state = state("https://a.test/");
    for w in [390.0, 640.0, 1000.0, 1440.0] {
        let at = state.regions(w, 700.0, &theme);
        for (r, want) in [(at.win_min, HitTarget::WinMin), (at.win_close, HitTarget::WinClose)] {
            let (x, y) = mid(r);
            assert_eq!(state.hit_test(w, 700.0, &theme, x, y), want, "width {w}");
        }
        let (x, y) = mid(state.omnibox_text_rect(w, 700.0, &theme));
        assert_eq!(state.hit_test(w, 700.0, &theme, x, y), HitTarget::Omnibox, "width {w}");
    }
}

#[test]
fn the_page_starts_under_the_strip_and_the_tab_row() {
    let theme = Theme::koi_dark();
    let state = state("https://a.test/");
    let page = state.content_bounds(1200.0, 800.0, &theme);
    assert_eq!((page.x, page.y), (0.0, 78.0));
}

#[test]
fn an_open_drawer_is_never_under_the_page() {
    let theme = Theme::koi_dark();
    for w in [390.0, 1000.0, 1600.0] {
        let mut state = state("https://a.test/");
        state.active_panel = Some(PanelKind::History);
        let at = state.regions(w, 700.0, &theme);
        let page = state.content_bounds(w, 700.0, &theme);
        assert!(page.x + page.width <= at.drawer.x.max(page.x), "width {w}");
        let (x, y) = (at.drawer.right() - 24.0, at.drawer.y + 19.0);
        if w >= 640.0 {
            assert_eq!(state.hit_test(w, 700.0, &theme, x, y), HitTarget::PanelClose, "width {w}");
        }
    }
}

#[test]
fn a_narrow_window_has_no_rail_and_reaches_its_panels_through_the_menu() {
    let theme = Theme::koi_dark();
    for want in [PanelKind::Bookmarks, PanelKind::History, PanelKind::Downloads, PanelKind::Settings] {
        let mut state = state("https://a.test/");
        assert_eq!(rail_side(&state.regions(500.0, 700.0, &theme), &theme), None);
        menus::on_click(&mut state, &HitTarget::LogoMenu, 0.0, 0.0, 500.0);
        let menu = state.open_menu.as_ref().expect("menu");
        let index = menu.entries.iter().position(|e| e.label == want.label()).expect("panel entry");
        menus::on_click(&mut state, &HitTarget::MenuItem(index), 0.0, 0.0, 500.0);
        assert_eq!(state.active_panel, Some(want));
        assert!(state.regions(500.0, 700.0, &theme).drawer.w > 0.0);
    }
}

fn chrome(state: ChromeState) -> NativeChrome {
    NativeChrome {
        hwnd: windows::Win32::Foundation::HWND(std::ptr::null_mut()),
        px_size: (1200, 800),
        scale: 1.0,
        cursor_xy: (0.0, 0.0),
        modifiers: ModifiersState::empty(),
        theme: Theme::koi_dark(),
        state,
        fonts: Fonts::create(1.0),
        backbuffer: None,
        cache: RefCell::new(GdiCache::default()),
        damage: Damage::default(),
        floating: None,
    }
}

#[test]
fn hover_repaints_only_the_previous_and_the_new_target() {
    let mut native = chrome(state("godri://start"));
    let at = native.state.regions(1200.0, 800.0, &native.theme);
    for (r, want) in [(at.win_min, vec![at.win_min]), (at.win_close, vec![at.win_min, at.win_close])] {
        let (x, y) = mid(r);
        assert!(native.set_cursor(x, y));
        let damage = std::mem::take(&mut native.damage);
        assert!(!damage.full);
        assert_eq!(damage.rects, want);
    }
}

#[test]
fn no_v4_hover_target_falls_back_to_the_whole_window() {
    let mut native = chrome(state("godri://start"));
    native.state.active_panel = Some(PanelKind::History);
    let at = native.state.regions(1200.0, 800.0, &native.theme);
    let mut seen = 0;
    for y in (2..800).step_by(6) {
        for x in (2..1200).step_by(6) {
            let target = native.state.hit_test(1200.0, 800.0, &native.theme, x as f64, y as f64);
            if target == HitTarget::None {
                continue;
            }
            seen += 1;
            let r = native.dirty_for_target(&target);
            assert!(r.w < 1200.0 || r.h < at.content.h, "{target:?} repaints {r:?}");
        }
    }
    assert!(seen > 0);
}

#[test]
fn leaving_the_address_bar_zoom_chip_repaints_it() {
    let mut native = chrome(state("https://a.test/"));
    native.state.snap.zoom_pct = 150;
    let at = native.state.regions(1200.0, 800.0, &native.theme);
    let bar = godri_chrome::toolbar::v4::layout(at.toolbar, &native.state, &native.theme);
    let chip = godri_chrome::toolbar::v4::items(&bar).iter().find(|i| i.target == HitTarget::ZoomReset).expect("chip").rect;
    let (x, y) = mid(chip);
    assert!(native.set_cursor(x, y));
    assert_eq!(native.state.hovered, HitTarget::ZoomReset);
    native.damage = Damage::default();
    let drag = (0..1200)
        .step_by(4)
        .map(|x| (x as f64, at.titlebar.y + 1.0))
        .find(|&(x, y)| native.state.hit_test(1200.0, 800.0, &native.theme, x, y) == HitTarget::DragStrip)
        .expect("drag strip");
    assert!(native.set_cursor(drag.0, drag.1));
    assert!(!native.damage.full);
    assert_eq!(native.damage.rects, vec![at.statusbar, chip]);
}

#[test]
fn a_cursor_leaving_the_v4_window_repaints_the_hovered_target() {
    let mut native = chrome(state("godri://start"));
    let at = native.state.regions(1200.0, 800.0, &native.theme);
    let (x, y) = mid(at.win_min);
    assert!(native.set_cursor(x, y));
    native.damage = Damage::default();
    assert!(native.cursor_left());
    assert_eq!(native.state.hovered, HitTarget::None);
    assert_eq!(native.damage.rects, vec![at.win_min]);
    assert!(!native.cursor_left());

    native.state.shell = Shell::Classic;
    native.state.hovered = HitTarget::WinMin;
    assert!(!native.cursor_left());
    assert_eq!(native.state.hovered, HitTarget::WinMin);
}

#[test]
fn a_new_memory_sample_repaints_only_its_status_bar_area() {
    let mut native = chrome(state("godri://start"));
    let at = native.state.regions(1200.0, 800.0, &native.theme);
    let area = native.memory_area().expect("shown in the v4 status bar");
    assert!(native.set_memory_mb(612));
    assert_eq!(native.state.snap.memory_mb, 612);
    assert!(!native.damage.full);
    assert_eq!(native.damage.rects, vec![area]);
    assert!(area.y >= at.statusbar.y && area.bottom() <= at.statusbar.bottom());
    assert!(area.w < at.statusbar.w);
    native.damage = Damage::default();
    assert!(!native.set_memory_mb(612), "same number, nothing to repaint");
    assert!(!native.damage.has_damage());
}

#[test]
fn memory_is_not_sampled_when_the_v4_number_is_not_on_screen() {
    let mut classic = chrome(state("godri://start"));
    classic.state.shell = Shell::Classic;
    assert_eq!(classic.memory_area(), None);
    assert!(!classic.set_memory_mb(612));
    assert!(!classic.damage.has_damage());
    let mut narrow = chrome(state("godri://start"));
    narrow.px_size = (300, 800);
    assert_eq!(narrow.memory_area(), None, "the label is pushed off a very narrow bar");
}

#[test]
fn only_a_restore_from_minimized_counts_as_one() {
    let mut native = chrome(state("godri://start"));
    assert!(!native.restores(1000, 700), "a plain resize");
    native.resize(0, 0, 1.0);
    assert!(!native.restores(0, 0));
    assert!(native.restores(1200, 800));
}

#[test]
fn only_the_v4_shell_shows_the_process_tree_memory() {
    let mut native = chrome(state("godri://start"));
    assert_eq!(native.memory_label_mb(900, 200), 900);
    assert_eq!(native.memory_label_mb(0, 200), 200, "before the first sample");
    native.state.shell = Shell::Classic;
    assert_eq!(native.memory_label_mb(900, 200), 200, "Classic keeps the app number");
}
