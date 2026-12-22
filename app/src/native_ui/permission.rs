//! U-PERM site permission banner. Stub: the signatures are frozen, the bodies belong to this slice.

use std::borrow::Cow;
use std::time::Instant;

use godri_chrome::contract::{hit, Item};
use godri_chrome::Surface;

use super::*;

/// State only this slice reads; `ChromeState` holds it.
#[derive(Default)]
pub struct Own;

/// Running animations; empty while idle.
#[derive(Default)]
pub struct Anim;

/// Computed once per change and kept, so paint, clicks and names share it.
#[derive(Default)]
pub struct L {
    items: Vec<Item>,
}

pub fn layout(_rect: Rect, _state: &ChromeState, _theme: &Theme) -> L {
    L::default()
}

pub fn items(l: &L) -> &[Item] {
    &l.items
}

pub fn item_name<'a>(_l: &'a L, _state: &'a ChromeState, _target: HitTarget) -> Cow<'a, str> {
    Cow::Borrowed("")
}

pub fn hit_test(l: &L, x: f64, y: f64) -> HitTarget {
    hit(items(l), x, y)
}

pub fn draw<S: Surface + ?Sized>(_c: &S, _l: &L, _state: &ChromeState, _theme: &Theme) {}

/// `None` leaves the click to whatever lies below.
pub fn on_click(_state: &mut ChromeState, _target: &HitTarget) -> Option<NativeAction> {
    None
}

/// `None` leaves the key to the rest of the window.
pub fn on_key(_state: &mut ChromeState, _press: &KeyPress) -> Option<NativeAction> {
    None
}

/// Typed or composed text; `None` leaves it to the rest of the window.
pub fn on_text(_state: &mut ChromeState, _text: &str) -> Option<NativeAction> {
    None
}

/// Area to repaint while an animation runs; `None` when still.
pub fn tick(_anim: &mut Anim, _now: Instant) -> Option<Rect> {
    None
}
