use super::*;
use crate::native_ui::layer::Reason;

fn state_with_menu() -> ChromeState {
    let mut state = ChromeState { shell: Shell::V4, ..ChromeState::default() };
    menus::on_click(&mut state, &HitTarget::LogoMenu, 0.0, 0.0, 800.0);
    state
}

fn shown(trigger: Option<HitTarget>, state: &ChromeState) -> Shown {
    Shown { menu: state.open_menu.clone().unwrap(), trigger, tab: state.snap.active_id }
}

#[test]
fn pressing_the_menu_button_again_closes_without_reopening() {
    let mut state = state_with_menu();
    let mut link = Link { shown: Some(shown(Some(HitTarget::LogoMenu), &state)), ..Link::default() };
    assert!(link.press(&mut state, Button::Left, &HitTarget::LogoMenu), "the press is used up");
    assert!(state.open_menu.is_none());
    assert!(!link.press(&mut state, Button::Left, &HitTarget::LogoMenu), "the next one opens again");
}

#[test]
fn a_dismissal_that_arrives_before_the_press_does_not_reopen() {
    let mut state = state_with_menu();
    let mut link = Link { shown: Some(shown(Some(HitTarget::LogoMenu), &state)), ..Link::default() };
    assert_eq!(link.dismissed(&mut state, Some(&HitTarget::LogoMenu)), Some(NativeAction::Redraw));
    assert!(state.open_menu.is_none());
    assert!(link.press(&mut state, Button::Left, &HitTarget::LogoMenu));
    assert!(state.open_menu.is_none());
}

#[test]
fn a_dismissal_elsewhere_eats_no_click() {
    let mut state = state_with_menu();
    let mut link = Link { shown: Some(shown(Some(HitTarget::LogoMenu), &state)), ..Link::default() };
    link.dismissed(&mut state, None);
    assert!(!link.press(&mut state, Button::Left, &HitTarget::LogoMenu));
}

#[test]
fn other_presses_are_not_used_up() {
    let mut state = state_with_menu();
    let mut link = Link { shown: Some(shown(Some(HitTarget::LogoMenu), &state)), ..Link::default() };
    assert!(!link.press(&mut state, Button::Left, &HitTarget::Back));
    assert!(state.open_menu.is_some(), "the classic path closes it");
}

#[test]
fn switching_tab_or_minimizing_closes_the_menu() {
    for (tab, minimized) in [(Some(9), false), (None, true)] {
        let mut state = state_with_menu();
        let mut link = Link { shown: Some(shown(None, &state)), ..Link::default() };
        state.snap.active_id = tab;
        assert_eq!(link.step(&mut state, minimized), Step::Close);
        assert!(state.open_menu.is_none());
    }
}

#[test]
fn the_layer_follows_the_state() {
    let mut state = state_with_menu();
    let mut link = Link::default();
    assert_eq!(link.step(&mut state, false), Step::Open);
    assert_eq!(link.step(&mut state, false), Step::Keep);
    state.open_menu = None;
    assert_eq!(link.step(&mut state, false), Step::Close);
    assert_eq!(link.step(&mut state, false), Step::Keep);
}

#[test]
fn keyboard_and_pointer_drive_the_menu() {
    let mut state = state_with_menu();
    let menu = local(state.open_menu.as_ref().unwrap());
    let key = |vk| Event::Key { vk, ctrl: false, shift: false, alt: false };
    assert_eq!(input(&mut state, &menu, key(0x28)), None, "moving repaints only the layer");
    assert_eq!(state.menu_selected, Some(1));
    let third = menus::entry_rect(&menu, 2).unwrap();
    assert_eq!(input(&mut state, &menu, Event::Move(third.x + 1.0, third.y + 1.0)), None);
    assert_eq!(state.menu_selected, Some(2));
    assert_eq!(input(&mut state, &menu, key(0x0D)), Some(NativeAction::SwapEngine));
    assert!(state.open_menu.is_none());
}

fn key(vk: u16, ctrl: bool, alt: bool) -> Event {
    Event::Key { vk, ctrl, shift: false, alt }
}

fn press_on_menu(event: Event) -> (ChromeState, Option<NativeAction>) {
    let mut state = state_with_menu();
    state.snap.active_id = Some(7);
    let menu = local(state.open_menu.as_ref().unwrap());
    let act = input(&mut state, &menu, event);
    (state, act)
}

#[test]
fn a_shortcut_with_a_menu_open_closes_it_and_runs() {
    for (event, expected) in [
        (key(0x54, true, false), NativeAction::NewTab(None)),
        (key(0x57, true, false), NativeAction::CloseTab(7)),
        (key(0x52, true, false), NativeAction::Reload),
        (key(0x74, false, false), NativeAction::Reload),
        (key(0x73, false, true), NativeAction::WinClose),
    ] {
        let (state, act) = press_on_menu(event.clone());
        assert_eq!(act, Some(expected), "{event:?}");
        assert!(state.open_menu.is_none(), "{event:?}");
    }
}

#[test]
fn alt_gr_and_a_digit_do_not_switch_tabs() {
    let (state, act) = press_on_menu(key(0x32, true, true));
    assert_eq!(act, Some(NativeAction::Redraw));
    assert!(state.open_menu.is_none());
}

#[test]
fn the_window_takes_the_keyboard_only_for_the_address_bar() {
    let new_tab = [NativeAction::NewTab(None)];
    assert!(keyboard_goes_to_bar(&[NativeAction::FocusOmnibox], true, true));
    assert!(keyboard_goes_to_bar(&new_tab, false, true));
    assert!(keyboard_goes_to_bar(&[NativeAction::Redraw], false, true));
    assert!(!keyboard_goes_to_bar(&[NativeAction::Reload], true, true), "the page keeps it");
    assert!(!keyboard_goes_to_bar(&[NativeAction::Reload], false, false));
}

#[test]
fn a_key_without_shortcut_only_closes_the_menu() {
    let (state, act) = press_on_menu(key(0x58, false, false));
    assert_eq!(act, Some(NativeAction::Redraw));
    assert!(state.open_menu.is_none());
}

#[test]
fn a_modifier_alone_keeps_the_menu_for_the_chord() {
    for vk in [0x10, 0x11, 0x12] {
        let (state, act) = press_on_menu(key(vk, false, false));
        assert_eq!(act, None);
        assert!(state.open_menu.is_some(), "{vk:#x}");
    }
}

fn chrome_on(hwnd: HWND, floating: Option<Floating>) -> NativeChrome {
    NativeChrome {
        hwnd,
        px_size: (800, 600),
        scale: 1.0,
        cursor_xy: (0.0, 0.0),
        modifiers: Default::default(),
        theme: Theme::koi_dark(),
        state: state_with_menu(),
        fonts: crate::native_ui::canvas::Fonts::create(1.0),
        backbuffer: None,
        cache: Default::default(),
        damage: Default::default(),
        floating,
    }
}

#[test]
fn without_a_layer_no_press_is_used_up() {
    let mut chrome = chrome_on(HWND::default(), None);
    assert!(!chrome.layer_press(MouseButton::Left));
    assert!(chrome.state.open_menu.is_some(), "Classic closes its own menu");
    chrome.fonts.destroy();
}

#[test]
fn releasing_on_a_row_runs_it() {
    let mut state = state_with_menu();
    let menu = local(state.open_menu.as_ref().unwrap());
    let row = menus::entry_rect(&menu, 1).unwrap();
    let up = Event::Up(Button::Left, row.x + 1.0, row.y + 1.0);
    assert_eq!(input(&mut state, &menu, up), Some(NativeAction::Reload));
    assert!(state.open_menu.is_none());
}

/// Real windows. Only on a hidden desktop, with `GODRI_LAYER_LIVE=1`.
#[test]
#[ignore]
fn live_menu_layer_on_hidden_desktop() {
    use windows::core::w;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetActiveWindow, SetFocus};
    use windows::Win32::UI::WindowsAndMessaging::*;

    assert_eq!(std::env::var("GODRI_LAYER_LIVE").as_deref(), Ok("1"), "run only on a hidden desktop");
    let pump = || {
        for _ in 0..5 {
            // SAFETY: plain message pump of this thread.
            unsafe {
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&msg);
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    };
    // SAFETY: test-only window on this thread.
    let owner = unsafe {
        let owner = CreateWindowExW(
            WINDOW_EX_STYLE(0), w!("STATIC"), w!("floating-test"), WS_OVERLAPPEDWINDOW,
            100, 100, 800, 600, None, None, None, None,
        )
        .unwrap();
        let _ = ShowWindow(owner, SW_SHOWNORMAL);
        // The first show of a process follows STARTUPINFO, which may say minimized.
        let _ = ShowWindow(owner, SW_RESTORE);
        let _ = SetFocus(Some(owner));
        owner
    };
    let theme = Theme::koi_dark();
    let mut floating = Floating::new(owner, 1.0, true, || {});
    let mut state = state_with_menu();
    floating.sync(&mut state, &theme, false);
    pump();
    // SAFETY: plain query.
    let layer = unsafe { GetFocus() };
    assert!(floating.host.handle(Kind::Menu).is_some(), "the menu is on a layer");
    assert_ne!(layer, owner, "the menu takes the keyboard");
    // Whatever the real cursor hovered so far.
    floating.drain(&mut state, None);
    let next = menus::step_selection(state.open_menu.as_ref().unwrap(), state.menu_selected, 1);
    // SAFETY: live window of this thread.
    unsafe {
        let _ = PostMessageW(Some(layer), WM_KEYDOWN, windows::Win32::Foundation::WPARAM(0x28), Default::default());
    }
    pump();
    assert!(floating.drain(&mut state, None).is_empty());
    assert_eq!(state.menu_selected, next, "the key reached the app");
    // SAFETY: as above.
    unsafe {
        let _ = SetFocus(Some(owner));
        let _ = SetActiveWindow(owner);
    }
    pump();
    assert_eq!(floating.drain(&mut state, None), vec![NativeAction::Redraw]);
    assert!(state.open_menu.is_none(), "clicking outside closes: {:?}", Reason::Outside);
    state = state_with_menu();
    floating.sync(&mut state, &theme, false);
    pump();
    floating.drain(&mut state, None);
    // SAFETY: plain query, then a post to that live window.
    unsafe {
        let _ = PostMessageW(Some(GetFocus()), WM_KEYDOWN, windows::Win32::Foundation::WPARAM(0x74), Default::default());
    }
    pump();
    assert_eq!(floating.drain(&mut state, None), vec![NativeAction::Reload], "F5 reaches the app");
    floating.sync(&mut state, &theme, false);
    pump();
    // SAFETY: plain query.
    assert_eq!(unsafe { GetFocus() }, owner, "the keyboard goes back");
    state = state_with_menu();
    floating.sync(&mut state, &theme, false);
    floating.sync(&mut state, &theme, true);
    assert!(floating.host.handle(Kind::Menu).is_none(), "minimizing closes the layer");
    drop(floating);
    // SAFETY: test-only child standing for the page.
    let page = unsafe {
        let page = CreateWindowExW(
            WINDOW_EX_STYLE(0), w!("STATIC"), w!("page"), WS_CHILD | WS_VISIBLE,
            0, 100, 400, 300, Some(owner), None, None, None,
        )
        .unwrap();
        let _ = SetFocus(Some(page));
        page
    };
    let mut chrome = chrome_on(owner, Some(Floating::new(owner, 1.0, true, || {})));
    chrome.sync_layers();
    pump();
    chrome.layer_events();
    // SAFETY: plain query, then a post to that live window.
    unsafe {
        assert_ne!(GetFocus(), page, "the menu took the keyboard from the page");
        let _ = PostMessageW(Some(GetFocus()), WM_KEYDOWN, windows::Win32::Foundation::WPARAM(0x75), Default::default());
    }
    pump();
    let acts = chrome.layer_events();
    assert_eq!(acts, vec![NativeAction::FocusOmnibox]);
    chrome.focus_bar(&acts, false);
    chrome.sync_layers();
    pump();
    // SAFETY: plain query.
    assert_eq!(unsafe { GetFocus() }, owner, "typing goes to the address bar, not the page");
    chrome.fonts.destroy();
    // SAFETY: the host is dropped first.
    drop(chrome);
    unsafe {
        let _ = DestroyWindow(owner);
    }
}
