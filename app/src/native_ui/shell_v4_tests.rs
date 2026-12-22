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
