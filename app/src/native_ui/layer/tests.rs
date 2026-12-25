//! Pure decisions, plus the entry point of the live test.

use std::time::Duration;

use godri_chrome::Rect;

use super::events::{decode_utf16, ignores_alt_f4, input_age, restore_focus, swallow_key, too_soon, Generations, Reason, ReleaseKey};
use super::place::*;
use super::state::{scale_for_dpi, set_scale, Inner, Open, Paint, Slot};
use godri_chrome::Surface;
use std::cell::RefCell;
use windows::Win32::Foundation::HWND;

const AREA: Rect = Rect::new(0.0, 0.0, 1000.0, 600.0);

#[test]
fn placement_below_flips_and_stays_inside() {
    let at = |a: Rect| place(AREA, Place::Below(a), (200.0, 300.0));
    assert_eq!(at(Rect::new(10.0, 40.0, 80.0, 20.0)), Rect::new(10.0, 60.0, 200.0, 300.0));
    assert_eq!(at(Rect::new(10.0, 500.0, 80.0, 20.0)), Rect::new(10.0, 200.0, 200.0, 300.0));
    assert_eq!(at(Rect::new(950.0, 40.0, 40.0, 20.0)).x, 800.0);
}

#[test]
fn placement_presets_and_oversize() {
    assert_eq!(place(AREA, Place::TopCenter(80.0), (400.0, 100.0)), Rect::new(300.0, 80.0, 400.0, 100.0));
    assert_eq!(place(AREA, Place::BottomCenter(16.0), (200.0, 40.0)), Rect::new(400.0, 544.0, 200.0, 40.0));
    assert_eq!(place(AREA, Place::TopRight(8.0), (100.0, 40.0)), Rect::new(892.0, 8.0, 100.0, 40.0));
    assert_eq!(place(AREA, Place::At(-50.0, 900.0), (100.0, 40.0)), Rect::new(0.0, 560.0, 100.0, 40.0));
    assert_eq!(place(AREA, Place::TopCenter(80.0), (5000.0, 5000.0)), AREA);
    let none = place(Rect::default(), Place::At(0.0, 0.0), (10.0, 10.0));
    assert_eq!((none.w, none.h), (0.0, 0.0));
}

#[test]
fn physical_rect_is_offset_rounded_and_capped() {
    assert_eq!(physical(Rect::new(10.0, 20.0, 100.0, 50.0), (500, 300), 1.5), (515, 330, 150, 75));
    let (_, _, w, h) = physical(Rect::new(0.0, 0.0, 9000.0, 9000.0), (0, 0), 1.0);
    assert_eq!((w, h), MAX_PX);
    assert_eq!(dirty_px(Rect::new(10.5, 0.0, 10.0, 3.0), 1.5), (15, 0, 31, 5));
}

#[test]
fn order_and_behaviour_per_kind() {
    use Kind::*;
    let z = [Find, Drawer, Mesa, TabStrip, TabCard, Popover, Suggest, Palette, Menu, Toast, Permission, Agent];
    assert_eq!(Kind::ALL, z);
    assert!(z.windows(2).all(|w| w[0] < w[1]));
    // The address suggestions list never takes the keyboard: the typing stays in the bar.
    for k in [TabStrip, TabCard, Toast, Agent, Suggest] {
        assert!(!k.takes_keyboard() && !k.closes_on_esc() && !k.closes_on_outside(), "{k:?}");
    }
    for k in [Menu, Popover] {
        assert!(k.takes_keyboard() && k.closes_on_esc() && k.closes_on_outside(), "{k:?}");
    }
    // The palette never takes the keyboard: its keys stay on the main window.
    assert!(!Palette.takes_keyboard() && !Palette.takes_focus_on_open() && Palette.closes_on_outside());
    for k in [Find, Mesa, Permission] {
        assert!(k.takes_keyboard() && k.closes_on_esc() && !k.closes_on_outside(), "{k:?}");
    }
}

#[test]
fn outside_click_closes_unless_focus_went_to_a_higher_layer() {
    assert!(dismiss_on_deactivate(Kind::Menu, None));
    assert!(dismiss_on_deactivate(Kind::Popover, Some(Kind::Find)));
    assert!(!dismiss_on_deactivate(Kind::Popover, Some(Kind::Menu)));
    assert!(!dismiss_on_deactivate(Kind::Find, None));
    assert!(!dismiss_on_deactivate(Kind::Menu, Some(Kind::Menu)), "the activated layer stays");
}

#[test]
fn focus_returns_only_when_the_layer_still_had_it() {
    assert!(restore_focus(Reason::Esc, true));
    assert!(restore_focus(Reason::Api, true));
    assert!(!restore_focus(Reason::Api, false));
    assert!(!restore_focus(Reason::Outside, true));
}

#[test]
fn stale_handles_are_rejected() {
    let mut g = Generations::default();
    let a = g.open(Kind::Palette);
    assert!(g.is_current(a));
    let b = g.open(Kind::Palette);
    assert!(!g.is_current(a) && g.is_current(b));
    assert!(g.close(b));
    assert!(!g.close(b) && !g.is_current(b));
    assert_eq!(g.current(Kind::Palette), None);
    let c = g.open(Kind::Palette);
    assert!(c != a && c != b);
    assert_eq!(g.current(Kind::Palette), Some(c));
}

#[test]
fn hidden_with_the_owner() {
    assert!(owner_shows(true, false));
    assert!(!owner_shows(true, true));
    assert!(!owner_shows(false, false));
}

/// A 630x177 layout is that many px times the DPI scale, for every common DPI.
#[test]
fn card_px_is_layout_times_dpi_scale() {
    for (dpi, scale) in [(96u32, 1.0_f64), (120, 1.25), (144, 1.5), (192, 2.0)] {
        assert_eq!(scale_for_dpi(dpi), scale);
        let r = place(Rect::new(0.0, 0.0, 1400.0, 880.0), Place::TopCenter(8.0), (630.0, 177.0));
        let (_, _, w, h) = physical(r, (0, 0), scale_for_dpi(dpi));
        assert_eq!((w, h), ((630.0 * scale).round() as i32, (177.0 * scale).round() as i32), "DPI {dpi}");
    }
}

#[test]
#[ignore]
fn live_owner_dpi_sizes_the_card() {
    super::live::owner_dpi_sizes_the_card();
}

#[test]
#[ignore]
fn live_owner_dpi_change_resizes_open_card() {
    super::live::owner_dpi_change_resizes_open_card();
}

#[derive(Default)]
struct Blank;

impl Paint for Blank {
    fn paint<S: Surface>(&self, _: &S, _: (f64, f64), _: Rect) {}
}

#[test]
fn set_scale_swaps_fonts_only_when_the_scale_changes() {
    let mut inner: Inner<Blank> = Inner {
        owner: HWND(std::ptr::null_mut()),
        owner_alive: true,
        scale: 1.0,
        slots: std::array::from_fn(|_| Slot::new()),
        generations: Generations::default(),
        fonts: None,
        cache: RefCell::default(),
        events: Vec::new(),
    };
    // First call creates the fonts: nothing to hand back.
    assert!(set_scale(&mut inner, 1.0).is_none());
    assert!(inner.fonts.is_some());
    // Same scale with fonts present: nothing changes.
    assert!(set_scale(&mut inner, 1.0).is_none());
    // New scale: the old fonts come back for the caller to destroy.
    let mut old = set_scale(&mut inner, 1.5).expect("old fonts");
    old.destroy();
    assert!((inner.scale - 1.5).abs() < 1e-9);
    assert!(inner.fonts.is_some());
    let mut current = inner.fonts.take().expect("new fonts");
    current.destroy();
}

#[test]
fn utf16_units_become_chars() {
    let mut high = None;
    assert_eq!(decode_utf16(&mut high, 'é' as u16), Some('é'));
    assert_eq!(decode_utf16(&mut high, 0xD83D), None);
    assert_eq!(decode_utf16(&mut high, 0xDE00), Some('😀'));
    assert_eq!(decode_utf16(&mut high, 0xDE00), None);
}

#[test]
fn new_scale_repaints_even_at_the_same_size() {
    let mut slot: Slot<()> = Slot::new();
    slot.open = Some(Open::new(Place::At(0.0, 0.0), (10.0, 10.0), ()));
    slot.open.as_mut().unwrap().px = (800, 600);
    slot.forget_size();
    assert_eq!(slot.open.unwrap().px, (0, 0));
}

#[test]
fn permission_cannot_be_answered_by_accident() {
    let (soon, later) = (Duration::from_millis(499), Duration::from_millis(500));
    assert!(!Kind::Permission.takes_focus_on_open());
    assert!(Kind::Menu.takes_focus_on_open() && !Kind::Palette.takes_focus_on_open() && !Kind::Toast.takes_focus_on_open());
    assert!(too_soon(Kind::Permission, soon) && !too_soon(Kind::Permission, later));
    assert!(!too_soon(Kind::Menu, soon));
    for vk in [0x0D, 0x20] {
        assert!(swallow_key(Kind::Permission, vk, false, soon));
        assert!(swallow_key(Kind::Permission, vk, true, later), "held key");
        assert!(!swallow_key(Kind::Permission, vk, false, later));
        assert!(!swallow_key(Kind::Menu, vk, true, soon));
    }
    assert!(!swallow_key(Kind::Permission, 0x1B, false, soon), "Esc always blocks");
    for vk in [0x00, 0x08, 0x31, 0x41, 0x59, 0x70] {
        assert!(swallow_key(Kind::Permission, vk, false, soon), "nothing but Esc during the guard");
        assert!(!swallow_key(Kind::Permission, vk, false, later));
        assert!(!swallow_key(Kind::Menu, vk, false, soon));
    }
    for vk in [0x09, 0x25, 0x26, 0x27, 0x28] {
        assert!(swallow_key(Kind::Permission, vk, false, soon), "the selection stays on Block");
        assert!(!swallow_key(Kind::Permission, vk, true, later));
        assert!(!swallow_key(Kind::Menu, vk, false, soon));
    }
}

#[test]
fn a_request_is_answered_on_release() {
    for vk in [0x0D, 0x20, 0x1B] {
        assert!(super::events::answers_on_release(Kind::Permission, vk));
        assert!(!super::events::answers_on_release(Kind::Menu, vk));
    }
    assert!(!super::events::answers_on_release(Kind::Permission, 0x09));
}

/// The whole answer sequence of a request key: arm on press, answer on release.
#[test]
fn an_answer_key_answers_only_when_its_own_press_and_release_pair_up() {
    let late = Duration::from_millis(1_000);
    let soon = Duration::from_millis(100);
    let mut key = ReleaseKey::default();
    key.down(Kind::Permission, 0x0D, false, late);
    assert!(key.up(0x0D), "press then release answers");
    assert!(!key.up(0x0D), "one release answers once");

    key.down(Kind::Permission, 0x20, false, late);
    key.down(Kind::Permission, 0x20, true, late);
    assert!(key.up(0x20), "a repeat keeps the press armed");

    key.down(Kind::Permission, 0x0D, true, late);
    assert!(!key.up(0x0D), "a repeat without a press arms nothing");

    assert!(!key.up(0x0D), "release without a press answers nothing");

    key.down(Kind::Permission, 0x0D, false, late);
    assert!(!key.up(0x20), "another key does not answer");
    assert!(key.up(0x0D), "the armed key still answers after another key's release");

    key.down(Kind::Permission, 0x0D, false, soon);
    assert!(!key.up(0x0D), "a press inside the guard arms nothing");
    key.down(Kind::Permission, 0x1B, false, soon);
    assert!(key.up(0x1B), "Esc answers even inside the guard");
}

#[test]
fn a_press_on_a_menu_or_a_focus_loss_never_answers() {
    let late = Duration::from_millis(1_000);
    let mut key = ReleaseKey::default();
    key.down(Kind::Menu, 0x0D, false, late);
    assert!(!key.up(0x0D), "menus do not arm");

    key.down(Kind::Permission, 0x0D, false, late);
    key.lost_focus();
    assert!(!key.up(0x0D), "a release after the focus left answers nothing");
}

#[test]
fn alt_f4_is_ignored_only_while_a_request_is_up() {
    assert!(ignores_alt_f4(Kind::Permission, 0x73), "Alt+F4 does not close the browser under a request");
    assert!(!ignores_alt_f4(Kind::Menu, 0x73), "menus keep the system close");
    assert!(!ignores_alt_f4(Kind::Permission, 0x72), "other keys pass");
}

/// Real windows. Never run on the user's desktop: use `stealth-run.ps1 -Desktop`
/// with `GODRI_LAYER_LIVE=1` and `--ignored`.
#[test]
#[ignore]
fn live_windows_on_hidden_desktop() {
    super::live::run();
}

#[test]
#[ignore]
fn live_closing_releases_the_mouse() {
    super::live::capture();
}

#[test]
#[ignore]
fn live_outside_click_closes_the_whole_stack() {
    super::live::stack();
}

#[test]
#[ignore]
fn live_permission_waits_for_the_user() {
    super::live::permission();
}

#[test]
#[ignore]
fn live_permission_ignores_alt_f4() {
    super::live::alt_f4();
}

#[test]
#[ignore]
fn live_release_needs_its_own_press() {
    super::live::stale_press();
}

#[test]
#[ignore]
fn live_host_dropped_inside_the_owner_procedure() {
    super::live::dropped_inside_owner_procedure();
}

#[test]
#[ignore]
fn live_permission_guard_counts_from_the_paint() {
    super::live::guard_from_paint();
}

#[test]
#[ignore]
fn live_permission_rearms_when_activated_from_outside() {
    super::live::activated_from_outside();
}

#[test]
#[ignore]
fn live_permission_click_needs_one_button() {
    super::live::same_button();
}

#[test]
#[ignore]
fn live_host_dropped_inside_the_layer_procedure() {
    super::live::dropped_inside_layer_procedure();
}

#[test]
fn input_is_as_old_as_the_paint_when_it_was_made() {
    let ms = Duration::from_millis;
    assert_eq!(input_age(ms(900), 1_000, 1_100), ms(100), "queued early, handled late");
    assert_eq!(input_age(ms(900), 1_000, 990), ms(0), "made before the paint");
    assert_eq!(input_age(ms(300), 1_000, 1_900), ms(300));
    assert_eq!(input_age(ms(900), u32::MAX - 99, 500), ms(600), "the tick counter wrapped");
    let days = Duration::from_secs(30 * 86_400);
    assert_eq!(input_age(days, 0, 1 << 31), days, "open for longer than the counter can compare");
}
