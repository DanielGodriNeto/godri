use super::*;
use crate::permissions::Kind as Wanted;

const ROOM: Room = Room { client: (800.0, 600.0), scale: 1.0 };

fn measure(s: &str) -> f64 {
    s.chars().count() as f64 * 7.0
}

fn prompt(id: u64, origin: &str, can_remember: bool) -> Prompt {
    Prompt { id, origin: origin.into(), kind: Wanted::Camera, can_remember, top_origin: None }
}

fn open(p: &Prompt) -> Asking {
    let mut asking = Asking::default();
    assert_eq!(asking.sync(Some(p), ROOM, &Theme::koi_dark(), &measure), Change::Open);
    asking
}

fn key(vk: u16, shift: bool) -> Event {
    Event::Key { vk, ctrl: false, shift, alt: false }
}

fn mid(r: Rect) -> (f64, f64) {
    (r.x + r.w / 2.0, r.y + r.h / 2.0)
}

fn answer(id: u64, allow: bool, remember: bool) -> Outcome {
    Outcome::Answer { id, allow, remember }
}

#[test]
fn hit_test_finds_each_control_and_nothing_else() {
    let p = prompt(1, "https://a.example", true);
    let card = open(&p).card.unwrap();
    let l = &card.layout;
    for (r, t) in [(l.remember, Target::Remember), (l.allow, Target::Allow), (Some(l.block), Target::Block)] {
        let (x, y) = mid(r.expect("offered"));
        assert_eq!(card.hit(x, y), Some(t));
    }
    assert_eq!(card.hit(1.0, 1.0), None);
    let (x, y) = mid(l.lines[0].1);
    assert_eq!(card.hit(x, y), None);
}

#[test]
fn block_is_selected_and_the_keyboard_reaches_everything() {
    let p = prompt(1, "https://a.example", true);
    let mut a = open(&p);
    assert_eq!(a.card.as_ref().unwrap().selected, Target::Block);
    assert_eq!(a.event(Some(&p), key(0x0D, false)), answer(1, false, false));
    let mut a = open(&p);
    // Shift+Tab: Allow. Left again: Remember, toggled by Space. Right: Allow.
    assert_eq!(a.event(Some(&p), key(0x09, true)), Outcome::Repaint);
    assert_eq!(a.event(Some(&p), key(0x25, false)), Outcome::Repaint);
    assert_eq!(a.event(Some(&p), key(0x20, false)), Outcome::Repaint);
    assert!(a.card.as_ref().unwrap().remember);
    assert_eq!(a.event(Some(&p), key(0x27, false)), Outcome::Repaint);
    assert_eq!(a.event(Some(&p), key(0x0D, false)), answer(1, true, true));
    // Tab wraps.
    let mut a = open(&p);
    a.event(Some(&p), key(0x09, false));
    assert_eq!(a.card.as_ref().unwrap().selected, Target::Remember);
    assert_eq!(a.event(Some(&p), key(0x75, false)), Outcome::Leave);
    // Alt+F4 under a request neither closes the browser nor answers it.
    assert_eq!(a.event(Some(&p), Event::Key { vk: 0x73, ctrl: false, shift: false, alt: true }), Outcome::Nothing);
    assert!(a.card.is_some(), "the card stays open after Alt+F4");
    assert_eq!(a.event(Some(&p), key(0x41, false)), Outcome::Nothing);
    assert_eq!(a.event(Some(&p), Event::Char(' ')), Outcome::Nothing);
}

#[test]
fn a_click_needs_down_and_up_on_the_same_control() {
    let p = prompt(1, "https://a.example", true);
    let mut a = open(&p);
    let (allow, block) = {
        let l = &a.card.as_ref().unwrap().layout;
        (mid(l.allow.unwrap()), mid(l.block))
    };
    assert_eq!(a.event(Some(&p), Event::Up(Button::Left, allow.0, allow.1)), Outcome::Nothing);
    a.event(Some(&p), Event::Down(Button::Left, block.0, block.1));
    assert_eq!(a.event(Some(&p), Event::Up(Button::Left, allow.0, allow.1)), Outcome::Nothing);
    a.event(Some(&p), Event::Down(Button::Right, allow.0, allow.1));
    assert_eq!(a.event(Some(&p), Event::Up(Button::Right, allow.0, allow.1)), Outcome::Nothing);
    a.event(Some(&p), Event::Down(Button::Left, allow.0, allow.1));
    assert_eq!(a.event(Some(&p), Event::Up(Button::Left, allow.0, allow.1)), answer(1, true, false));
}

#[test]
fn esc_blocks_and_remembers_nothing() {
    let p = prompt(4, "https://a.example", true);
    let mut a = open(&p);
    a.card.as_mut().unwrap().remember = true;
    a.card.as_mut().unwrap().selected = Target::Allow;
    assert_eq!(a.event(Some(&p), Event::Dismissed(Reason::Esc)), answer(4, false, false));
}

#[test]
fn leaving_the_tab_hides_without_answering_and_returns_fresh() {
    let p = prompt(2, "https://a.example", true);
    let mut a = open(&p);
    a.event(Some(&p), key(0x09, true));
    let theme = Theme::koi_dark();
    assert_eq!(a.sync(Some(&p), ROOM, &theme, &measure), Change::Keep);
    assert_eq!(a.sync(None, ROOM, &theme, &measure), Change::Close);
    assert_eq!(a.event(None, key(0x0D, false)), Outcome::Nothing);
    assert_eq!(a.sync(None, ROOM, &theme, &measure), Change::Keep);
    assert_eq!(a.sync(Some(&p), ROOM, &theme, &measure), Change::Open);
    assert_eq!(a.card.as_ref().unwrap().selected, Target::Block);
}

#[test]
fn the_next_in_the_queue_is_a_new_open_and_old_ids_answer_nothing() {
    let (first, second) = (prompt(1, "https://a.example", true), prompt(2, "https://b.example", true));
    let mut a = open(&first);
    a.card.as_mut().unwrap().selected = Target::Allow;
    // Input made for the request on screen, after the model moved on.
    assert_eq!(a.event(Some(&second), key(0x0D, false)), Outcome::Nothing);
    assert_eq!(a.event(Some(&second), Event::Dismissed(Reason::Esc)), Outcome::Nothing);
    assert_eq!(a.sync(Some(&second), ROOM, &Theme::koi_dark(), &measure), Change::Open);
    let card = a.card.as_ref().unwrap();
    assert_eq!((card.id, card.selected, card.remember), (2, Target::Block, false));
}

#[test]
fn a_private_tab_offers_and_records_no_memory() {
    let p = prompt(1, "https://a.example", false);
    let mut a = open(&p);
    let card = a.card.as_mut().unwrap();
    assert_eq!(card.layout.remember, None);
    card.remember = true;
    card.selected = Target::Allow;
    assert_eq!(a.event(Some(&p), key(0x0D, false)), answer(1, true, false));
}

#[test]
fn a_long_host_is_shown_whole() {
    let host = format!("https://{}.{}.example:8443", "a".repeat(63), "xn--".repeat(30));
    let mut p = prompt(1, &host, true);
    p.top_origin = Some("https://parent.example".into());
    for width in [900.0, 320.0, 220.0] {
        let l = layout(&p.message(), true, (width, 900.0), &measure);
        let shown: String = l.lines.iter().map(|(t, _)| t.as_str()).collect();
        assert_eq!(shown.replace(' ', ""), p.message().replace(' ', ""), "{width}");
        assert!(!shown.contains('\u{2026}'));
        assert!(l.size.0 <= width && l.size.0 <= 420.0);
        for (text, r) in &l.lines {
            assert!(measure(text.trim_end()) <= r.w && r.x + r.w <= l.size.0, "{width}: {text}");
            assert!(r.y + r.h <= l.block.y);
        }
        assert!(l.block.y + l.block.h <= l.size.1);
        let allow = l.allow.unwrap();
        assert!(allow.x >= 0.0 && allow.x + allow.w <= l.block.x);
    }
}

#[test]
fn nothing_can_be_allowed_while_the_text_does_not_fit() {
    let p = prompt(1, &format!("https://{}.example", "a".repeat(200)), true);
    let l = layout(&p.message(), true, (240.0, 120.0), &measure);
    assert_eq!((l.allow, l.remember), (None, None));
    assert!(l.block.y + l.block.h <= 120.0, "Block stays reachable");
    let mut a = open(&p);
    a.card.as_mut().unwrap().selected = Target::Allow;
    a.card.as_ref().unwrap().cut.set(true);
    assert_eq!(a.event(Some(&p), key(0x0D, false)), Outcome::Nothing);
}
