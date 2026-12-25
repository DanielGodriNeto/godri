use super::*;

#[test]
fn content_bounds_accounts_for_rail_and_bars() {
    let state = ChromeState::default();
    let theme = Theme::vivaldi_dark();
    let b = state.content_bounds(1200.0, 800.0, &theme);
    assert_eq!(b.x, theme.rail_w());
    assert_eq!(b.y, theme.tabbar_h() + theme.toolbar_h());
    assert_eq!(b.width, 1200.0 - theme.rail_w());
    assert_eq!(b.height, 800.0 - theme.tabbar_h() - theme.toolbar_h() - theme.statusbar_h());
}

#[test]
fn f4_toggles_the_native_side_panel_and_f5_reloads() {
    let mut state = ChromeState::default();
    let press = |key| KeyPress { key, ctrl: false, shift: false, alt: false };
    assert_eq!(state.on_shortcut(&press("F4")), NativeAction::Redraw);
    assert_eq!(state.active_panel, Some(PanelKind::Bookmarks));
    assert_eq!(state.on_shortcut(&press("F4")), NativeAction::Redraw);
    assert_eq!(state.active_panel, None);
    assert_eq!(state.on_shortcut(&press("F5")), NativeAction::Reload);
}

#[test]
fn resize_with_same_size_and_scale_does_not_invalidate() {
    let mut native = NativeChrome {
        hwnd: windows::Win32::Foundation::HWND(std::ptr::null_mut()),
        px_size: (1200, 800),
        scale: 1.0,
        cursor_xy: (0.0, 0.0),
        modifiers: ModifiersState::empty(),
        theme: Theme::vivaldi_dark(),
        state: ChromeState::default(),
        fonts: Fonts::create(1.0),
        backbuffer: None,
        cache: RefCell::new(GdiCache::default()),
        damage: Damage::default(),
        floating: None,
    };
    // Repeated Resized events with the same physical size/scale must not
    // mark the whole frame dirty (startup repaint twice regression).
    let _ = std::mem::take(&mut native.damage);
    let _ = native.resize(1200, 800, 1.0);
    assert!(!native.damage.has_damage(), "unchanged resize must not invalidate the frame");
    let _ = native.resize(1400, 800, 1.0);
    assert!(native.damage.has_damage(), "a real resize still invalidates");
}

#[test]
fn menu_keyboard_navigation_and_escape() {
    let mut state = ChromeState::default();
    state.open_menu = Some(menus::main_menu());
    state.menu_selected = menus::first_selectable(state.open_menu.as_ref().unwrap());
    assert_eq!(state.menu_selected, Some(0));
    let mods = ModifiersState::empty();
    let down = state.on_winit_key(
        &Key::Named(NamedKey::ArrowDown),
        PhysicalKey::Code(KeyCode::ArrowDown),
        None,
        mods,
    );
    assert_eq!(down, NativeAction::Redraw);
    assert_eq!(state.menu_selected, Some(1));
    let enter = state.on_winit_key(
        &Key::Named(NamedKey::Enter),
        PhysicalKey::Code(KeyCode::Enter),
        None,
        mods,
    );
    assert_eq!(enter, NativeAction::Reload);
    assert!(state.open_menu.is_none());
    assert_eq!(state.menu_selected, None);

    state.open_menu = Some(menus::main_menu());
    let esc = state.on_winit_key(
        &Key::Named(NamedKey::Escape),
        PhysicalKey::Code(KeyCode::Escape),
        None,
        mods,
    );
    assert_eq!(esc, NativeAction::Redraw);
    assert!(state.open_menu.is_none());
}

#[test]
fn profile_name_input_types_and_submits_a_create_action() {
    let mut state = ChromeState::default();
    state.profile_name.focus_with("");
    let mods = ModifiersState::empty();
    let act = state.on_winit_key(
        &Key::Character("T".into()),
        PhysicalKey::Code(KeyCode::KeyT),
        Some("T"),
        mods,
    );
    assert_eq!(act, NativeAction::Redraw);
    assert_eq!(state.profile_name.text, "T");
    let act = state.on_winit_key(
        &Key::Named(NamedKey::Space),
        PhysicalKey::Code(KeyCode::Space),
        Some(" "),
        mods,
    );
    assert_eq!(act, NativeAction::Redraw);
    let act = state.on_winit_key(
        &Key::Character("a".into()),
        PhysicalKey::Code(KeyCode::KeyA),
        Some("a"),
        mods,
    );
    assert_eq!(act, NativeAction::Redraw);
    assert_eq!(state.profile_name.text, "T a");
    let act = state.on_winit_key(
        &Key::Named(NamedKey::Enter),
        PhysicalKey::Code(KeyCode::Enter),
        None,
        mods,
    );
    assert_eq!(act, NativeAction::CreateProfile("T a".into()));
    assert!(!state.profile_name.focused);
    assert!(state.profile_name.text.is_empty());
}

#[test]
fn profile_name_input_edits_an_existing_name_and_returns_a_rename_action() {
    let mut state = ChromeState::default();
    let mut p = crate::profiles::default_view(false);
    p.slug = "trabalho".into();
    p.name = "Trabalho".into();
    p.initials = "T".into();
    p.is_default = false;
    state.profiles.push(p);
    state.profile_editing = Some("trabalho".into());
    state.profile_name.focus_with("Trabalho");
    let mods = ModifiersState::empty();
    // The name starts selected; End keeps it and moves the cursor after it.
    state.on_winit_key(&Key::Named(NamedKey::End), PhysicalKey::Code(KeyCode::End), None, mods);
    state.profile_name.push_str("x");
    let act = state.on_winit_key(
        &Key::Named(NamedKey::Enter),
        PhysicalKey::Code(KeyCode::Enter),
        None,
        mods,
    );
    assert_eq!(act, NativeAction::RenameProfile("trabalho".into(), "Trabalhox".into()));
    assert!(state.profile_editing.is_none());
    assert!(!state.profile_name.focused);
    state.profile_remove = Some("trabalho".into());
    let esc = state.on_winit_key(
        &Key::Named(NamedKey::Escape),
        PhysicalKey::Code(KeyCode::Escape),
        None,
        mods,
    );
    assert_eq!(esc, NativeAction::Redraw);
    assert!(state.profile_remove.is_none());
}

#[test]
fn profile_name_input_escape_cancels_without_action() {
    let mut state = ChromeState::default();
    state.profile_name.focus_with("x");
    let act = state.on_winit_key(
        &Key::Named(NamedKey::Escape),
        PhysicalKey::Code(KeyCode::Escape),
        None,
        ModifiersState::empty(),
    );
    assert_eq!(act, NativeAction::Redraw);
    assert!(!state.profile_name.focused);
    assert!(state.profile_name.text.is_empty());
}

#[test]
fn suggestion_click_navigates_and_clears_dropdown() {
    let theme = Theme::vivaldi_dark();
    let mut state = ChromeState::default();
    state.omnibox.focused = true;
    state.omnibox.text = "rus".into();
    state.suggestions = vec!["rust".into(), "ruby".into()];
    let (w, h) = (1200.0, 800.0);
    // Toolbar is 40px tall below the 42px tab bar; suggestions start 4px under it.
    let (x, y) = (300.0, 42.0 + 40.0 + 4.0 + 4.0 + 15.0);
    assert_eq!(state.hit_test(w, h, &theme, x, y), HitTarget::SuggestItem(0));
    let act = state.on_mouse_button(w, h, &theme, x, y, MouseButton::Left, ElementState::Pressed);
    assert_eq!(act, NativeAction::Navigate("rust".into()));
    assert!(state.suggestions.is_empty());
    assert!(!state.omnibox.focused);
    assert_eq!(state.omnibox.text, "rust");
}

fn tab_snap(id: u32, url: &str) -> ChromeSnapshot {
    ChromeSnapshot { active_id: Some(id), active_url: url.into(), ..Default::default() }
}

fn typing_on(id: u32, url: &str) -> ChromeState {
    let mut state = ChromeState::default();
    state.apply_snapshot(tab_snap(id, url));
    state.omnibox.focus_with("segredo");
    state.suggestions = vec!["segredo da aba".into()];
    state
}

#[test]
fn tab_switch_drops_the_previous_tab_omnibox_text() {
    for (from, to) in [("https://privada.example/", "https://comum.example/"), ("https://comum.example/", "https://privada.example/")] {
        let mut state = typing_on(1, from);
        let seq = state.suggest_seq;
        state.apply_snapshot(tab_snap(2, to));
        assert_eq!(state.omnibox.text, to);
        assert!(!state.omnibox.focused);
        assert!(state.suggestions.is_empty());
        assert_ne!(state.suggest_seq, seq, "a late reply must be dropped");
    }
}

#[test]
fn closing_the_tab_being_typed_in_drops_its_text() {
    let mut state = typing_on(2, "https://b.example/");
    state.apply_snapshot(tab_snap(1, "https://a.example/"));
    assert_eq!(state.omnibox.text, "https://a.example/");
    assert!(state.suggestions.is_empty());
}

#[test]
fn switching_to_a_blank_tab_keeps_an_empty_omnibox_ready() {
    let mut state = typing_on(1, "https://a.example/");
    state.apply_snapshot(tab_snap(2, "godri://start"));
    assert!(state.omnibox.focused);
    assert_eq!(state.omnibox.text, "");
    assert!(state.suggestions.is_empty());
}

#[test]
fn ctrl_t_leaves_the_new_tab_omnibox_ready_to_type() {
    for typing in [true, false] {
        let mut state = ChromeState::default();
        state.apply_snapshot(tab_snap(1, "https://a.example/"));
        if typing {
            state.omnibox.focus_with("segredo");
        }
        let act = key(&mut state, Key::Character("t".into()), KeyCode::KeyT, Some("t"), ModifiersState::CONTROL);
        assert_eq!(act, NativeAction::NewTab(None));
        state.apply_snapshot(tab_snap(2, "godri://start"));
        assert!(state.omnibox.focused);
        assert_eq!(state.omnibox.text, "");
    }
}

fn chrome_tab(id: u32, url: &str, active: bool) -> ChromeTab {
    ChromeTab {
        id,
        url: url.into(),
        active,
        title: String::new(),
        loading: false,
        pinned: false,
        hibernated: false,
        audible: false,
        muted: false,
        tiled: false,
        private: false,
        group: None,
        group_suggested: false,
        workspace: String::new(),
        zoom: 1.0,
        blocked: 0,
        engine: "native",
    }
}

fn tabs_snap(active: u32, tabs: &[(u32, &str)]) -> ChromeSnapshot {
    ChromeSnapshot {
        tabs: tabs.iter().map(|&(id, url)| chrome_tab(id, url, id == active)).collect(),
        active_id: Some(active),
        active_url: tabs.iter().find(|t| t.0 == active).map_or_else(String::new, |t| t.1.into()),
        ..Default::default()
    }
}

#[test]
fn private_draft_never_leaves_its_tab() {
    for normal in ["https://comum.example/", "godri://start"] {
        let tabs = [(1, "https://privada.example/"), (2, normal)];
        let mut state = ChromeState::default();
        state.apply_snapshot(tabs_snap(1, &tabs));
        state.omnibox.focus_with("segredo");
        state.suggestions = vec!["segredo da aba".into()];
        let pending = state.suggest_seq;
        state.apply_snapshot(tabs_snap(2, &tabs));
        assert!(state.suggestions.is_empty());
        assert_ne!(state.suggest_seq, pending, "a late reply must be dropped");
        if !state.omnibox.focused {
            key(&mut state, Key::Character("l".into()), KeyCode::KeyL, Some("l"), ModifiersState::CONTROL);
        }
        key(&mut state, Key::Character("x".into()), KeyCode::KeyX, Some("x"), ModifiersState::empty());
        let act = key(&mut state, Key::Named(NamedKey::Enter), KeyCode::Enter, None, ModifiersState::empty());
        assert_eq!(act, NativeAction::Navigate("x".into()));
        assert!(state.suggestions.is_empty());
        // Back on the private tab its own draft is still there.
        state.apply_snapshot(tabs_snap(1, &tabs));
        assert_eq!(state.omnibox.text, "segredo");
        assert!(state.omnibox.focused);
    }
}

#[test]
fn draft_dies_with_the_tab_or_with_its_navigation() {
    let (a, b) = ((1, "https://a.example/"), (2, "https://b.example/"));
    for after in [vec![b], vec![(1, "https://a.example/outra"), b]] {
        let mut state = ChromeState::default();
        state.apply_snapshot(tabs_snap(1, &[a, b]));
        state.omnibox.focus_with("segredo");
        state.apply_snapshot(tabs_snap(2, &[a, b]));
        state.apply_snapshot(tabs_snap(2, &after));
        state.apply_snapshot(tabs_snap(1, &[a, b]));
        assert_eq!(state.omnibox.text, a.1);
    }
}

#[test]
fn ime_commit_that_arrives_after_a_tab_switch_is_dropped() {
    let mut state = typing_on(1, "https://a.example/");
    state.apply_snapshot(tab_snap(2, "godri://start"));
    assert!(std::mem::take(&mut state.ime_reset), "the window must cancel the composition");
    assert_eq!(state.on_ime_preedit("x"), NativeAction::None);
    assert_eq!(state.on_ime_commit("xy"), NativeAction::None);
    assert_eq!(state.omnibox.text, "");
    state.on_ime_enabled();
    state.on_ime_commit("xy");
    assert_eq!(state.omnibox.text, "xy");
}

#[test]
fn same_tab_snapshot_keeps_what_the_user_typed() {
    let mut state = typing_on(1, "https://a.example/");
    let seq = state.suggest_seq;
    state.apply_snapshot(tab_snap(1, "https://a.example/redirect"));
    assert!(state.omnibox.focused);
    assert_eq!(state.omnibox.text, "segredo");
    assert_eq!(state.suggestions.len(), 1);
    assert_eq!(state.suggest_seq, seq);
}

fn key(state: &mut ChromeState, logical: Key, code: KeyCode, text: Option<&str>, mods: ModifiersState) -> NativeAction {
    state.on_winit_key(&logical, PhysicalKey::Code(code), text, mods)
}

#[test]
fn omnibox_keyboard_edits_selection_home_end_delete_and_utf8() {
    let mut state = ChromeState::default();
    let mods = ModifiersState::empty();
    let shift = ModifiersState::SHIFT;
    state.omnibox.focus_with("abc");
    state.omnibox.end(false);
    assert_eq!(key(&mut state, Key::Named(NamedKey::ArrowLeft), KeyCode::ArrowLeft, None, mods), NativeAction::Redraw);
    assert_eq!(state.omnibox.cursor, 2);
    key(&mut state, Key::Named(NamedKey::ArrowLeft), KeyCode::ArrowLeft, None, shift);
    assert_eq!(state.omnibox.selected_text(), "b");
    key(&mut state, Key::Character("X".into()), KeyCode::KeyX, Some("X"), mods);
    assert_eq!(state.omnibox.text, "aXc");
    key(&mut state, Key::Named(NamedKey::Home), KeyCode::Home, None, mods);
    assert_eq!(state.omnibox.cursor, 0);
    key(&mut state, Key::Named(NamedKey::Delete), KeyCode::Delete, None, mods);
    assert_eq!(state.omnibox.text, "Xc");
    key(&mut state, Key::Named(NamedKey::End), KeyCode::End, None, shift);
    assert_eq!(state.omnibox.selected_text(), "Xc");

    // Combining accent and emoji are deleted as single graphemes.
    state.omnibox.focus_with("e\u{301}😀");
    state.omnibox.end(false);
    key(&mut state, Key::Named(NamedKey::Backspace), KeyCode::Backspace, None, mods);
    assert_eq!(state.omnibox.text, "e\u{301}");
    key(&mut state, Key::Named(NamedKey::Backspace), KeyCode::Backspace, None, mods);
    assert_eq!(state.omnibox.text, "");
    assert_eq!(state.omnibox.cursor, 0);
}

#[test]
fn omnibox_enter_and_alt_enter_still_navigate() {
    let mut state = ChromeState::default();
    state.omnibox.focus_with("example.com");
    let act = key(&mut state, Key::Named(NamedKey::Enter), KeyCode::Enter, None, ModifiersState::empty());
    assert_eq!(act, NativeAction::Navigate("example.com".into()));
    assert!(!state.omnibox.focused);

    state.omnibox.focus_with("termo");
    let act = key(&mut state, Key::Named(NamedKey::Enter), KeyCode::Enter, None, ModifiersState::ALT);
    assert_eq!(act, NativeAction::Navigate("termo".into()));
    assert!(!state.omnibox.focused);
}

#[test]
fn ime_preedit_commit_and_disable_keep_indices_safe() {
    let mut state = ChromeState::default();
    state.omnibox.focus_with("ab");
    state.omnibox.end(false);
    key(&mut state, Key::Named(NamedKey::ArrowLeft), KeyCode::ArrowLeft, None, ModifiersState::empty());
    assert_eq!(state.on_ime_preedit("にほ"), NativeAction::Redraw);
    assert_eq!(state.omnibox.text, "ab");
    assert_eq!(state.omnibox.cursor, 1);
    assert_eq!(state.omnibox.display_text(), "aにほb");
    assert_eq!(state.on_ime_commit("日本"), NativeAction::Redraw);
    assert_eq!(state.omnibox.text, "a日本b");
    assert_eq!(state.omnibox.preedit, "");
    assert!(state.omnibox.text.is_char_boundary(state.omnibox.cursor));

    state.omnibox.focus_with("abc");
    assert_eq!(state.on_ime_preedit("x"), NativeAction::Redraw);
    assert_eq!(state.on_ime_disabled(), NativeAction::Redraw);
    assert_eq!(state.omnibox.preedit, "");
    assert_eq!(state.on_ime_disabled(), NativeAction::None);
    assert_eq!(state.on_ime_commit("ç"), NativeAction::Redraw);
    assert_eq!(state.omnibox.text, "ç");
    assert_eq!(state.on_ime_commit(""), NativeAction::None);
}

#[test]
fn omnibox_double_click_selects_word() {
    let theme = Theme::vivaldi_dark();
    let mut state = ChromeState::default();
    state.omnibox.focus_with("hello world");
    let (w, h) = (1200.0, 800.0);
    let nav_r = Rect::new(0.0, theme.tabbar_h(), w, theme.toolbar_h());
    let tr = toolbar::omnibox_text_rect(nav_r, &state, &theme);
    let measure = |s: &str| s.chars().count() as f64 * 10.0;
    let (x, y) = (tr.x + 68.0, tr.y + tr.h / 2.0);
    let first = state.on_mouse_button_with(w, h, &theme, x, y, MouseButton::Left, ElementState::Pressed, &measure);
    assert_eq!(first, NativeAction::Redraw);
    assert!(!state.omnibox.has_selection());
    let second = state.on_mouse_button_with(w, h, &theme, x, y, MouseButton::Left, ElementState::Pressed, &measure);
    assert_eq!(second, NativeAction::Redraw);
    assert_eq!(state.omnibox.selected_text(), "world");
}

#[test]
fn paint_clicks_and_page_share_one_layout_per_change() {
    let theme = Theme::koi_dark();
    let mut state = ChromeState::default();
    let page = state.content_bounds(1200.0, 800.0, &theme);
    for x in [10.0, 300.0, 900.0] {
        state.hit_test(1200.0, 800.0, &theme, x, 400.0);
    }
    assert_eq!(state.regions(1200.0, 800.0, &theme).content.x, page.x);
    assert_eq!(state.layout.computed.get(), 1);
    state.active_panel = Some(PanelKind::Bookmarks);
    let pushed = state.content_bounds(1200.0, 800.0, &theme);
    assert!(pushed.x > page.x);
    state.sidebar_rect(1200.0, 800.0, &theme);
    assert_eq!(state.layout.computed.get(), 2);
}

#[test]
fn ctrl_k_ctrl_shift_n_and_ctrl_d_map_to_native_actions() {
    let mut state = ChromeState::default();
    let k = KeyPress { key: "k", ctrl: true, shift: false, alt: false };
    assert_eq!(state.on_shortcut(&k), NativeAction::FocusOmnibox);
    let n = KeyPress { key: "n", ctrl: true, shift: true, alt: false };
    assert_eq!(state.on_shortcut(&n), NativeAction::NewPrivateTab);
    let d = KeyPress { key: "d", ctrl: true, shift: false, alt: false };
    assert_eq!(state.on_shortcut(&d), NativeAction::Bookmark);
}

#[test]
fn ctrl_f_keeps_the_typed_address_and_ctrl_l_brings_it_back() {
    let (a, b) = ((1, "https://a.example/"), (2, "https://b.example/"));
    let tabs = [a, b];
    let mut state = ChromeState::default();
    state.apply_snapshot(tabs_snap(1, &tabs));
    state.omnibox.focus_with("segredo");
    let _ = state.on_shortcut(&KeyPress { key: "f", ctrl: true, shift: false, alt: false });
    assert!(!state.omnibox.focused);
    assert!(state.parts.findbar.own.open);
    let _ = state.on_shortcut(&KeyPress { key: "l", ctrl: true, shift: false, alt: false });
    assert!(state.omnibox.focused);
    assert_eq!(state.omnibox.text, "segredo");
    // A draft never shows in another tab.
    let _ = state.on_shortcut(&KeyPress { key: "f", ctrl: true, shift: false, alt: false });
    state.apply_snapshot(tabs_snap(2, &tabs));
    assert_eq!(state.omnibox.text, b.1);
}

type Step = fn(&mut ChromeState);

fn press(key: &'static str, ctrl: bool) -> KeyPress {
    KeyPress { key, ctrl, shift: false, alt: false }
}

fn f2(s: &mut ChromeState) {
    let _ = s.on_shortcut(&press("F2", false));
}

fn ctrl_f(s: &mut ChromeState) {
    let _ = s.on_shortcut(&press("f", true));
}

fn ctrl_l(s: &mut ChromeState) {
    let _ = s.on_shortcut(&press("l", true));
}

fn esc(s: &mut ChromeState) {
    let _ = s.on_shortcut(&press("Escape", false));
}

fn click_address(s: &mut ChromeState) {
    s.focus_address();
}

fn switch_tab(s: &mut ChromeState) {
    // What the window does on a tab change: the bar's scope moves to the other tab.
    let _ = findbar::scope_changed(&mut s.parts.findbar.own, Some(2), "https://b.example/");
}

fn floating_menu(s: &mut ChromeState) {
    s.open_menu = Some(menus::OpenMenu::new(Rect::new(0.0, 0.0, 100.0, 100.0), Vec::new()));
}

#[test]
fn the_keyboard_follows_the_open_layers_in_every_transition() {
    use super::state::{keyboard_home, KeyboardHome as H};
    let cases: [(&str, Vec<Step>, H); 10] = [
        ("F2 -> Ctrl+F", vec![f2, ctrl_f], H::Ui),
        ("Ctrl+F -> F2", vec![ctrl_f, f2], H::Ui),
        ("Ctrl+F -> Esc", vec![ctrl_f, esc], H::Page),
        ("F2 -> Esc", vec![f2, esc], H::Page),
        ("Ctrl+L -> Ctrl+F -> Esc", vec![ctrl_l, ctrl_f, esc], H::Page),
        ("Ctrl+F -> click on the address", vec![ctrl_f, click_address], H::Ui),
        ("Ctrl+F -> tab switch", vec![ctrl_f, switch_tab], H::Page),
        ("Ctrl+F with a floating layer", vec![floating_menu, ctrl_f], H::Ui),
        ("Ctrl+L alone", vec![ctrl_l], H::Ui),
        ("nothing open", vec![], H::Page),
    ];
    for (name, steps, expected) in cases {
        let mut s = ChromeState::default();
        s.apply_snapshot(tabs_snap(1, &[(1, "https://a.example/")]));
        let _ = findbar::scope_changed(&mut s.parts.findbar.own, Some(1), "https://a.example/");
        for step in steps {
            step(&mut s);
        }
        assert_eq!(keyboard_home(s.layers()), expected, "transition: {name}");
    }
}

#[test]
fn the_keyboard_moves_only_when_its_owner_changes() {
    use super::state::KeyboardHome as H;
    let mut s = ChromeState::default();
    s.apply_snapshot(tabs_snap(1, &[(1, "https://a.example/")]));
    let _ = findbar::scope_changed(&mut s.parts.findbar.own, Some(1), "https://a.example/");
    assert_eq!(s.keyboard_move(), None, "nothing open keeps the page");
    ctrl_f(&mut s);
    assert_eq!(s.keyboard_move(), Some(H::Ui), "opening a layer moves the keyboard once");
    assert_eq!(s.keyboard_move(), None, "a repeated Ui action does not refocus");
    assert_eq!(s.keyboard_move(), None, "a repeated Ui action does not refocus");
    esc(&mut s);
    assert_eq!(s.keyboard_move(), Some(H::Page), "closing the last layer returns the keyboard");
    assert_eq!(s.keyboard_move(), None, "a repeated Page action does not refocus");
}

#[test]
fn enter_on_the_address_drops_the_old_draft() {
    let mut s = ChromeState::default();
    s.apply_snapshot(tabs_snap(1, &[(1, "https://a.example/")]));
    s.omnibox.focus_with("https://a.example/");
    s.omnibox.set_text("old draft");
    s.stash_draft();
    s.omnibox.focus_with("https://a.example/");
    let act = s.on_winit_key(
        &Key::Named(NamedKey::Enter),
        PhysicalKey::Code(KeyCode::Enter),
        None,
        ModifiersState::empty(),
    );
    assert!(matches!(act, NativeAction::Navigate(_)));
    s.focus_address();
    assert_eq!(s.omnibox.text, "https://a.example/");
}

#[test]
fn a_pick_from_the_suggestions_navigates_and_leaves_the_bar() {
    let mut s = ChromeState::default();
    s.apply_snapshot(tabs_snap(1, &[(1, "https://a.example/")]));
    s.omnibox.focus_with("ru");
    s.suggestions = vec!["rust".into(), "ruby".into()];
    assert_eq!(s.pick_suggestion(1), NativeAction::Navigate("ruby".into()));
    assert!(s.suggestions.is_empty());
    assert!(!s.omnibox.focused);
    assert_eq!(s.omnibox.text, "ruby");
    assert_eq!(s.pick_suggestion(5), NativeAction::Redraw, "a row that is gone does nothing");
}

#[test]
fn arrows_move_the_highlight_and_enter_takes_the_highlighted_row() {
    let mut s = ChromeState::default();
    s.apply_snapshot(tabs_snap(1, &[(1, "https://a.example/")]));
    s.omnibox.focus_with("ru");
    s.suggestions = vec!["rust".into(), "ruby".into()];
    assert_eq!(winit_press(&mut s, Key::Named(NamedKey::ArrowDown), KeyCode::ArrowDown, None, false), NativeAction::Redraw);
    assert_eq!(s.hovered, HitTarget::SuggestItem(0));
    winit_press(&mut s, Key::Named(NamedKey::ArrowDown), KeyCode::ArrowDown, None, false);
    assert_eq!(s.hovered, HitTarget::SuggestItem(1));
    winit_press(&mut s, Key::Named(NamedKey::ArrowDown), KeyCode::ArrowDown, None, false);
    assert_eq!(s.hovered, HitTarget::SuggestItem(0), "the list wraps");
    winit_press(&mut s, Key::Named(NamedKey::ArrowUp), KeyCode::ArrowUp, None, false);
    assert_eq!(s.hovered, HitTarget::SuggestItem(1), "up wraps to the last row");
    assert_eq!(winit_press(&mut s, Key::Named(NamedKey::Enter), KeyCode::Enter, None, false), NativeAction::Navigate("ruby".into()));
    assert!(s.suggestions.is_empty());
    assert_eq!(s.hovered, HitTarget::None);
}

#[test]
fn a_new_list_drops_the_highlight_of_the_old_one() {
    let mut s = ChromeState::default();
    s.suggestions = vec!["a".into(), "b".into()];
    s.hovered = HitTarget::SuggestItem(1);
    s.set_suggestions(&["c".into()]);
    assert_eq!(s.hovered, HitTarget::None);
    assert_eq!(s.suggestions, vec!["c".to_string()]);
}

/// The real key path of the interface window: winit keys, not the shortcut table.
fn winit_press(s: &mut ChromeState, logical: Key, code: KeyCode, text: Option<&str>, ctrl: bool) -> NativeAction {
    let mods = if ctrl { ModifiersState::CONTROL } else { ModifiersState::empty() };
    s.on_winit_key(&logical, PhysicalKey::Code(code), text, mods)
}

#[test]
fn f2_from_the_interface_opens_the_palette_and_takes_the_text() {
    let mut s = ChromeState::default();
    s.apply_snapshot(tabs_snap(1, &[(1, "https://a.example/")]));
    let _ = winit_press(&mut s, Key::Named(NamedKey::F2), KeyCode::F2, None, false);
    assert!(s.parts.palette.own.open, "F2 through on_winit_key must open the palette");
    let _ = winit_press(&mut s, Key::Character("a".into()), KeyCode::KeyA, Some("a"), false);
    assert_eq!(s.parts.palette.own.query, "a", "typed text must reach the palette");
    assert!(s.parts.findbar.own.query.is_empty());
}

#[test]
fn ctrl_f_from_the_interface_opens_the_find_bar() {
    let mut s = ChromeState::default();
    s.apply_snapshot(tabs_snap(1, &[(1, "https://a.example/")]));
    let _ = winit_press(&mut s, Key::Character("f".into()), KeyCode::KeyF, None, true);
    assert!(s.parts.findbar.own.open, "Ctrl+F through on_winit_key must open the find bar");
}

#[test]
fn f2_then_ctrl_f_then_text_through_the_interface_keys() {
    let mut s = ChromeState::default();
    s.apply_snapshot(tabs_snap(1, &[(1, "https://a.example/")]));
    let _ = winit_press(&mut s, Key::Named(NamedKey::F2), KeyCode::F2, None, false);
    let _ = winit_press(&mut s, Key::Character("f".into()), KeyCode::KeyF, None, true);
    let _ = winit_press(&mut s, Key::Character("a".into()), KeyCode::KeyA, Some("a"), false);
    assert!(s.parts.findbar.own.open && !s.parts.palette.own.open);
    assert_eq!(s.parts.findbar.own.query, "a");
}
