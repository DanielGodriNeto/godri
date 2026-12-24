use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Instant;

use super::*;
use crate::native_ui::ask::Target;
use crate::native_ui::layer::Reason;
use crate::permissions::{
    deny_all, Answer, Asker, Decision, Hub, Kind as Wanted, Outcome as PermOutcome, Permissions,
    Prompt, Resolve, ASK_TTL,
};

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

fn ask_room() -> Room {
    Room { client: (800.0, 600.0), scale: 1.0 }
}

fn ask_measure(s: &str) -> f64 {
    s.chars().count() as f64 * 7.0
}

fn ask_prompt(id: u64, origin: &str) -> Prompt {
    Prompt { id, origin: origin.into(), kind: Wanted::Camera, can_remember: true, top_origin: None }
}

fn ask_key(vk: u16, shift: bool) -> Event {
    Event::Key { vk, ctrl: false, shift, alt: false }
}

fn rect_mid(r: Rect) -> (f64, f64) {
    (r.x + r.w / 2.0, r.y + r.h / 2.0)
}

fn fake_resolve(calls: &Rc<RefCell<Vec<Decision>>>) -> Resolve {
    let calls = Rc::clone(calls);
    Box::new(move |d| calls.borrow_mut().push(d))
}

fn ask_hub(
    hub: &mut Hub<Resolve>,
    view: u64,
    origin: &str,
    now: Instant,
    calls: &Rc<RefCell<Vec<Decision>>>,
) -> Prompt {
    match hub.request_from(Asker::Tab, view, origin, origin, Wanted::Camera, fake_resolve(calls), now) {
        PermOutcome::Asked(p) => p,
        _ => panic!("expected Asked"),
    }
}

#[test]
fn closing_key_emits_only_one_answer_and_does_not_leak_to_page_bar_or_next_prompt() {
    let theme = Theme::koi_dark();
    let p1 = ask_prompt(1, "https://a.example");
    let p2 = ask_prompt(2, "https://b.example");
    let closers = ["enter", "space", "esc", "click_block"];

    for closer in closers {
        let mut floating = Floating::new(HWND::default(), 1.0, false, || {});
        let mut state = ChromeState {
            shell: Shell::V4,
            permission_prompt: Some(p1.clone()),
            ..ChromeState::default()
        };
        assert_eq!(
            floating.asking.sync(state.permission_prompt.as_ref(), ask_room(), &theme, &ask_measure),
            Change::Open
        );
        let h = floating.host.fake_handle(Kind::Permission);
        floating.ask = Some(h);
        let block = rect_mid(floating.asking.card.as_ref().unwrap().layout.block);

        match closer {
            "enter" => floating.host.push_test_event(h, ask_key(0x0D, false)),
            "space" => floating.host.push_test_event(h, ask_key(0x20, false)),
            "esc" => floating.host.push_test_event(h, Event::Dismissed(Reason::Esc)),
            "click_block" => {
                floating.host.push_test_event(h, Event::Down(Button::Left, block.0, block.1));
                floating.host.push_test_event(h, Event::Up(Button::Left, block.0, block.1));
            }
            _ => unreachable!(),
        }
        // Follow-up repeats, characters, button release and late Esc in the same drain.
        floating.host.push_test_event(h, ask_key(0x0D, false));
        floating.host.push_test_event(h, ask_key(0x20, false));
        floating.host.push_test_event(h, Event::Char(' '));
        floating.host.push_test_event(h, Event::Char('\r'));
        floating.host.push_test_event(h, Event::Up(Button::Left, block.0, block.1));
        floating.host.push_test_event(h, Event::Dismissed(Reason::Esc));

        let actions = floating.drain(&mut state, None);
        assert_eq!(
            actions,
            vec![NativeAction::PermissionAnswer { id: 1, allow: false, remember: false }],
            "{closer}: only the current prompt answer is emitted, once"
        );
        assert!(state.permission_prompt.is_none(), "{closer}");

        // If the next prompt arrives before sync_ask reopens the card, stale input answers nothing.
        state.permission_prompt = Some(p2.clone());
        floating.host.push_test_event(h, ask_key(0x0D, false));
        floating.host.push_test_event(h, ask_key(0x20, false));
        floating.host.push_test_event(h, Event::Char(' '));
        floating.host.push_test_event(h, Event::Up(Button::Left, block.0, block.1));
        floating.host.push_test_event(h, Event::Dismissed(Reason::Esc));

        let next_actions = floating.drain(&mut state, None);
        assert!(next_actions.is_empty(), "{closer}: must not answer the next prompt");
        assert_eq!(state.permission_prompt.as_ref().map(|p| p.id), Some(2), "{closer}");
    }
}

#[test]
fn pending_hub_to_ask_to_resolve_once_in_classic_and_v4() {
    let theme = Theme::koi_dark();
    let t0 = Instant::now();

    for shell in [Shell::Classic, Shell::V4] {
        for (allow, expected) in [(false, Decision::Block), (true, Decision::Allow)] {
            let calls: Rc<RefCell<Vec<Decision>>> = Rc::default();
            let mut hub: Hub<Resolve> = Hub::new(Permissions::default(), None);
            let prompt = ask_hub(&mut hub, 1, "https://a.example/page", t0, &calls);
            assert!(calls.borrow().is_empty(), "{shell:?}: pending until user answers");

            let state = ChromeState {
                shell,
                permission_prompt: hub.current_prompt_for(1).cloned(),
                ..ChromeState::default()
            };
            let mut asking = Asking::default();
            assert_eq!(asking.sync(state.permission_prompt.as_ref(), ask_room(), &theme, &ask_measure), Change::Open);
            assert!(calls.borrow().is_empty(), "{shell:?}: opening never resolves");

            if allow {
                assert_eq!(asking.event(state.permission_prompt.as_ref(), ask_key(0x09, true)), Outcome::Repaint);
            }
            let out = asking.event(state.permission_prompt.as_ref(), ask_key(0x0D, false));
            let Outcome::Answer { id, allow: ans_allow, remember } = out else {
                panic!("{shell:?}: expected Answer, got {out:?}");
            };
            assert_eq!((id, ans_allow, remember), (prompt.id, allow, false));

            let (decision, resolve, _notice) = hub
                .answer_with_notice(1, id, Answer { allow: ans_allow, remember }, t0)
                .expect("pending prompt resolves");
            resolve(decision);
            assert_eq!(*calls.borrow(), vec![expected], "{shell:?}");
            assert!(hub.answer_with_notice(1, id, Answer { allow: true, remember: false }, t0).is_none());
            assert_eq!(calls.borrow().len(), 1, "{shell:?}: resolved exactly once");
        }
    }
}

#[test]
fn minimized_window_hides_ask_and_restore_keeps_pending_until_answer_or_expire() {
    let theme = Theme::koi_dark();
    let t0 = Instant::now();
    let calls: Rc<RefCell<Vec<Decision>>> = Rc::default();
    let mut hub: Hub<Resolve> = Hub::new(Permissions::default(), None);
    let prompt = ask_hub(&mut hub, 1, "https://a.example/", t0, &calls);
    let state = ChromeState {
        shell: Shell::V4,
        permission_prompt: hub.current_prompt_for(1).cloned(),
        ..ChromeState::default()
    };

    // Minimized Floating::sync_ask filters the prompt out and never opens a layer.
    let mut floating = Floating::new(HWND::default(), 1.0, false, || {});
    floating.sync_ask(&state, &theme, true, ask_room(), 80.0, &ask_measure);
    assert!(floating.ask.is_none());
    assert!(floating.asking.card.is_none());
    assert_eq!(hub.current_prompt_for(1), Some(&prompt));
    assert!(calls.borrow().is_empty());

    // Still minimized on the next turn: no measure, no layer, nothing answered.
    let measured = Cell::new(0_u32);
    let counting = |s: &str| {
        measured.set(measured.get() + 1);
        ask_measure(s)
    };
    floating.sync_ask(&state, &theme, true, ask_room(), 80.0, &counting);
    assert_eq!(measured.get(), 0, "a minimized request is not measured");
    assert!(calls.borrow().is_empty());

    // If it expires unanswered, it is denied, never granted.
    deny_all(hub.expire(t0 + ASK_TTL));
    assert_eq!(*calls.borrow(), vec![Decision::Block]);
    assert_eq!(hub.current_prompt_for(1), None);
    floating.sync_ask(&ChromeState { shell: Shell::V4, ..ChromeState::default() }, &theme, false, ask_room(), 80.0, &counting);
    assert!(floating.asking.card.is_none(), "an expired request leaves no card");
    assert_eq!(*calls.borrow(), vec![Decision::Block], "resolved once");
}

#[test]
fn no_text_is_measured_and_no_dc_is_needed_without_a_request() {
    let theme = Theme::koi_dark();
    let mut floating = Floating::new(HWND::default(), 1.0, false, || {});
    let idle = ChromeState { shell: Shell::V4, ..ChromeState::default() };
    let shown = ChromeState { shell: Shell::V4, permission_prompt: Some(ask_prompt(7, "https://a.example")), ..ChromeState::default() };

    assert!(!Floating::measures_ask(&idle, false), "no request, no measure");
    assert!(!Floating::measures_ask(&shown, true), "a minimized request is not measured");
    assert!(Floating::measures_ask(&shown, false));

    let measured = Cell::new(0_u32);
    let counting = |s: &str| {
        measured.set(measured.get() + 1);
        ask_measure(s)
    };
    floating.sync_ask(&idle, &theme, false, ask_room(), 0.0, &counting);
    assert_eq!(measured.get(), 0, "zero measures without a request");
    assert!(floating.ask.is_none());
}

#[test]
fn expire_tab_switch_navigation_and_close_never_grant() {
    let theme = Theme::koi_dark();
    let t0 = Instant::now();

    // Expiration.
    let calls: Rc<RefCell<Vec<Decision>>> = Rc::default();
    let mut hub: Hub<Resolve> = Hub::new(Permissions::default(), None);
    let p = ask_hub(&mut hub, 1, "https://expire.example/", t0, &calls);
    assert_eq!(hub.answer_from(1, p.id, Answer { allow: true, remember: true }, t0 + ASK_TTL).map(|(d, r)| { r(d); d }), Some(Decision::Block));
    assert_eq!(*calls.borrow(), vec![Decision::Block]);
    assert!(hub.entries().is_empty());

    // Tab switch: view 2 sees no prompt and cannot answer view 1's request.
    let calls: Rc<RefCell<Vec<Decision>>> = Rc::default();
    let mut hub: Hub<Resolve> = Hub::new(Permissions::default(), None);
    let p = ask_hub(&mut hub, 1, "https://tab1.example/", t0, &calls);
    let mut asking = Asking::default();
    assert_eq!(asking.sync(hub.current_prompt_for(1), ask_room(), &theme, &ask_measure), Change::Open);
    assert_eq!(asking.sync(hub.current_prompt_for(2), ask_room(), &theme, &ask_measure), Change::Close);
    assert!(hub.answer_from(2, p.id, Answer { allow: true, remember: true }, t0).is_none());
    assert!(calls.borrow().is_empty());
    assert_eq!(hub.current_prompt_for(1), Some(&p));

    // Navigation (drop_view) denies.
    deny_all(hub.drop_view(1));
    assert_eq!(*calls.borrow(), vec![Decision::Block]);
    assert_eq!(hub.current_prompt_for(1), None);

    // Close / quit (drain) denies everything waiting.
    let calls: Rc<RefCell<Vec<Decision>>> = Rc::default();
    let mut hub: Hub<Resolve> = Hub::new(Permissions::default(), None);
    ask_hub(&mut hub, 1, "https://one.example/", t0, &calls);
    ask_hub(&mut hub, 2, "https://two.example/", t0, &calls);
    deny_all(hub.drain());
    assert_eq!(*calls.borrow(), vec![Decision::Block, Decision::Block]);
    assert!(hub.current_prompt_for(1).is_none());
    assert!(hub.current_prompt_for(2).is_none());
}

/// Captures the live `Kind::Permission` layer at 100% and 200% DPI into `GODRI_CAPTURE_DIR`.
/// Run only on a hidden desktop with `GODRI_LAYER_LIVE=1`.
#[test]
#[ignore]
fn live_capture_permission_card_100_and_200() {
    use windows::core::w;
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::{
        BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GdiFlush,
        SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HGDIOBJ, SRCCOPY,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
    use windows::Win32::UI::WindowsAndMessaging::*;

    assert_eq!(std::env::var("GODRI_LAYER_LIVE").as_deref(), Ok("1"), "run only on a hidden desktop");
    let out_dir = std::path::PathBuf::from(
        std::env::var("GODRI_CAPTURE_DIR").expect("GODRI_CAPTURE_DIR must be set"),
    );
    std::fs::create_dir_all(&out_dir).unwrap();

    let pump = || {
        for _ in 0..8 {
            // SAFETY: plain message pump of this thread.
            unsafe {
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    };

    let capture_png = |hwnd: HWND, path: &std::path::Path| {
        // SAFETY: live window of this thread; DIB memory is valid until DeleteObject.
        unsafe {
            let mut rc = RECT::default();
            GetClientRect(hwnd, &mut rc).unwrap();
            let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
            assert!(w > 0 && h > 0, "empty layer client rect");
            let src_dc = GetDC(Some(hwnd));
            assert!(!src_dc.is_invalid(), "GetDC failed");
            let mem_dc = CreateCompatibleDC(Some(src_dc));
            assert!(!mem_dc.is_invalid(), "CreateCompatibleDC failed");
            let mut bmi = BITMAPINFO::default();
            bmi.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                biSizeImage: (w * h * 4) as u32,
                ..Default::default()
            };
            let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
            let bmp = CreateDIBSection(Some(mem_dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
            assert!(!bits.is_null(), "CreateDIBSection returned null bits");
            let old = SelectObject(mem_dc, HGDIOBJ(bmp.0));
            BitBlt(mem_dc, 0, 0, w, h, Some(src_dc), 0, 0, SRCCOPY).unwrap();
            let _ = GdiFlush();
            let src = std::slice::from_raw_parts(bits as *const u8, (w * h * 4) as usize);
            let mut rgba = Vec::with_capacity(src.len());
            for px in src.chunks_exact(4) {
                rgba.extend_from_slice(&[px[2], px[1], px[0], 255]);
            }
            SelectObject(mem_dc, old);
            let _ = DeleteObject(HGDIOBJ(bmp.0));
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(Some(hwnd), src_dc);
            image::save_buffer_with_format(
                path,
                &rgba,
                w as u32,
                h as u32,
                image::ColorType::Rgba8,
                image::ImageFormat::Png,
            )
            .unwrap();
        }
    };

    let origin = "https://um-site-com-um-nome-de-host-muito-longo-para-caber-na-linha.exemplo.com.br";
    let theme = Theme::koi_dark();

    for (scale, file) in [(1.0_f64, "card-100.png"), (2.0_f64, "card-200.png")] {
        // SAFETY: test-only window on this thread.
        let owner = unsafe {
            let owner = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("ask-capture-test"),
                WS_OVERLAPPEDWINDOW,
                100,
                100,
                (800.0 * scale) as i32,
                (600.0 * scale) as i32,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let _ = ShowWindow(owner, SW_SHOWNORMAL);
            let _ = ShowWindow(owner, SW_RESTORE);
            let _ = SetFocus(Some(owner));
            owner
        };
        pump();

        let mut floating = Floating::new(owner, scale, false, || {});
        let state = ChromeState {
            shell: Shell::V4,
            permission_prompt: Some(ask_prompt(1, origin)),
            ..ChromeState::default()
        };
        let mut fonts = crate::native_ui::canvas::Fonts::create(scale);
        let cache = std::cell::RefCell::default();
        // SAFETY: measuring DC for our own window, released right after sync_ask.
        let dc = unsafe { GetDC(Some(owner)) };
        let canvas = Canvas { dc, fonts: &fonts, scale, cache: &cache };
        let measure = |s: &str| canvas.text_width(canvas.fonts.ui, s);
        floating.sync_ask(&state, &theme, false, Room { client: (800.0, 600.0), scale }, 80.0, &measure);
        // SAFETY: releases the DC taken above.
        unsafe {
            let _ = ReleaseDC(Some(owner), dc);
        }
        pump();

        let h = floating.ask.expect("permission layer open");
        assert_eq!(floating.asking.card.as_ref().unwrap().selected, Target::Block);
        let hwnd = floating.host.layer_hwnd(h).expect("permission layer hwnd");
        capture_png(hwnd, &out_dir.join(file));

        drop(floating);
        fonts.destroy();
        // SAFETY: host dropped before destroying owner.
        unsafe {
            let _ = DestroyWindow(owner);
        }
    }
}

#[test]
fn f6_routes_to_permission_card_only_when_prompt_is_open() {
    use crate::shortcut_keys::KeyPress;

    let f6 = KeyPress { key: "F6", ctrl: false, shift: false, alt: false };
    let theme = Theme::koi_dark();

    let mut with_prompt = ChromeState {
        shell: Shell::V4,
        permission_prompt: Some(ask_prompt(1, "https://a.example")),
        ..ChromeState::default()
    };
    assert_eq!(with_prompt.on_shortcut(&f6), NativeAction::FocusPermission);

    let mut without_prompt = ChromeState {
        shell: Shell::V4,
        ..ChromeState::default()
    };
    let mut floating = Floating::new(HWND::default(), 1.0, false, || {});
    floating.sync_ask(&without_prompt, &theme, false, ask_room(), 80.0, &ask_measure);
    assert!(floating.ask.is_none());
    assert!(floating.asking.card.is_none());

    assert_eq!(without_prompt.on_shortcut(&f6), NativeAction::FocusOmnibox);
    assert!(floating.ask.is_none());
    assert!(floating.asking.card.is_none());
}

#[test]
fn alt_f4_on_the_permission_card_neither_closes_nor_answers() {
    let theme = Theme::koi_dark();
    let mut state = ChromeState {
        shell: Shell::V4,
        permission_prompt: Some(ask_prompt(1, "https://a.example")),
        ..ChromeState::default()
    };
    let mut floating = Floating::new(HWND::default(), 1.0, false, || {});
    floating.sync_ask(&state, &theme, false, ask_room(), 80.0, &ask_measure);
    assert!(floating.asking.card.is_some(), "the card is open before Alt+F4");

    // The whole path: key event into the card, then the action it sends.
    let act = floating.ask_input(&mut state, key(0x73, false, true));
    assert_eq!(act, None, "Alt+F4 sends no WinClose and no answer");
    assert!(state.permission_prompt.is_some(), "the request stays pending");
    assert!(floating.asking.card.is_some(), "the card stays open");
}

/// Real windows. Only on a hidden desktop, with `GODRI_LAYER_LIVE=1`.
#[test]
#[ignore]
fn live_attach_and_sync_layers_classic_and_v4() {
    use windows::core::w;
    use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
    use windows::Win32::UI::WindowsAndMessaging::*;

    assert_eq!(std::env::var("GODRI_LAYER_LIVE").as_deref(), Ok("1"), "run only on a hidden desktop");
    let pump = || {
        for _ in 0..5 {
            // SAFETY: plain message pump of this thread.
            unsafe {
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    };
    // SAFETY: test-only window on this thread.
    let owner = unsafe {
        let owner = CreateWindowExW(
            WINDOW_EX_STYLE(0), w!("STATIC"), w!("attach-sync-test"), WS_OVERLAPPEDWINDOW,
            100, 100, 800, 600, None, None, None, None,
        )
        .unwrap();
        let _ = ShowWindow(owner, SW_SHOWNORMAL);
        let _ = ShowWindow(owner, SW_RESTORE);
        let _ = SetFocus(Some(owner));
        owner
    };
    pump();

    for shell in [Shell::Classic, Shell::V4] {
        let mut chrome = chrome_on(owner, None);
        chrome.state = ChromeState {
            shell,
            open_menu: state_with_menu().open_menu,
            permission_prompt: Some(ask_prompt(1, "https://a.example")),
            ..ChromeState::default()
        };
        chrome.attach_layers(|| {});
        chrome.sync_layers();
        pump();

        let floating = chrome.floating.as_ref().expect("floating attached");
        assert!(floating.ask.is_some(), "{shell:?}: permission card opens");
        assert!(floating.host.handle(Kind::Permission).is_some(), "{shell:?}: permission layer open");
        assert_eq!(floating.menus, shell == Shell::V4, "{shell:?}: menus only on V4");
        if shell == Shell::Classic {
            assert!(floating.host.handle(Kind::Menu).is_none(), "Classic does not open v4 menu layer");
        } else {
            assert!(floating.host.handle(Kind::Menu).is_some(), "V4 opens menu layer");
        }

        chrome.fonts.destroy();
        drop(chrome);
        pump();
    }

    // SAFETY: host dropped before destroying owner.
    unsafe {
        let _ = DestroyWindow(owner);
    }
}

/// Real windows. Only on a hidden desktop, with `GODRI_LAYER_LIVE=1`.
#[test]
#[ignore]
fn live_permission_minimize_and_restore_on_hidden_desktop() {
    use windows::core::w;
    use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
    use windows::Win32::UI::WindowsAndMessaging::*;

    assert_eq!(std::env::var("GODRI_LAYER_LIVE").as_deref(), Ok("1"), "run only on a hidden desktop");
    let pump = || {
        for _ in 0..5 {
            // SAFETY: plain message pump of this thread.
            unsafe {
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    };
    // SAFETY: test-only window on this thread.
    let owner = unsafe {
        let owner = CreateWindowExW(
            WINDOW_EX_STYLE(0), w!("STATIC"), w!("ask-min-restore-test"), WS_OVERLAPPEDWINDOW,
            100, 100, 800, 600, None, None, None, None,
        )
        .unwrap();
        let _ = ShowWindow(owner, SW_SHOWNORMAL);
        let _ = ShowWindow(owner, SW_RESTORE);
        let _ = SetFocus(Some(owner));
        owner
    };
    pump();

    let theme = Theme::koi_dark();
    let mut floating = Floating::new(owner, 1.0, false, || {});
    let state = ChromeState {
        shell: Shell::V4,
        permission_prompt: Some(ask_prompt(1, "https://a.example")),
        ..ChromeState::default()
    };

    floating.sync_ask(&state, &theme, false, ask_room(), 80.0, &ask_measure);
    pump();
    assert!(floating.ask.is_some());
    assert!(floating.host.handle(Kind::Permission).is_some());
    assert_eq!(floating.asking.card.as_ref().unwrap().selected, Target::Block);

    floating.sync_ask(&state, &theme, true, ask_room(), 80.0, &ask_measure);
    pump();
    assert!(floating.ask.is_none(), "minimizing hides the card");
    assert!(floating.host.handle(Kind::Permission).is_none());
    assert!(floating.asking.card.is_none());
    assert!(state.permission_prompt.is_some(), "request stays pending");

    floating.sync_ask(&state, &theme, false, ask_room(), 80.0, &ask_measure);
    pump();
    let h = floating.ask.expect("restoring reopens the card");
    assert!(floating.host.handle(Kind::Permission).is_some());
    assert_eq!(floating.asking.card.as_ref().unwrap().selected, Target::Block);
    assert!(state.permission_prompt.is_some(), "request stays pending until answered");
    let hwnd = floating.host.layer_hwnd(h).expect("permission layer hwnd");
    // SAFETY: plain query on the live layer window.
    assert!(unsafe { IsWindowVisible(hwnd).as_bool() }, "card is visible after restore");

    drop(floating);
    // SAFETY: host dropped before destroying owner.
    unsafe {
        let _ = DestroyWindow(owner);
    }
}

#[test]
fn opening_the_palette_asks_for_a_layer() {
    assert_eq!(palette_step(true, false, false, false), Step::Open);
}

#[test]
fn closing_the_palette_destroys_its_layer() {
    assert_eq!(palette_step(false, false, false, true), Step::Close);
}

#[test]
fn a_closed_palette_with_no_layer_creates_no_window() {
    assert_eq!(palette_step(false, false, false, false), Step::Keep);
}

#[test]
fn leaving_the_tab_or_minimizing_closes_the_palette_layer() {
    assert_eq!(palette_step(true, false, true, true), Step::Close);
    assert_eq!(palette_step(true, true, false, true), Step::Close);
}

#[test]
fn an_open_palette_with_its_layer_keeps_it() {
    assert_eq!(palette_step(true, false, false, true), Step::Keep);
}
