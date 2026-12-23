//! U-PRIV private tab badge in the title bar. Shown whenever the active tab is private: a lock
//! and the word "Privada", so the state reads without colour. It is not clickable.

use std::borrow::Cow;
use std::time::Instant;

use godri_chrome::contract::{hit, Item, ItemFlags, Role};
use godri_chrome::tabbar::{private_badge_rect, PRIVATE_BADGE_H, PRIVATE_BADGE_LOCK_W};
use godri_chrome::{Align, Font, Icon, Surface};

use super::*;

/// Padlock size, in window pixels.
const ICON: f64 = 12.0;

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

pub fn layout(rect: Rect, state: &ChromeState, _theme: &Theme) -> L {
    if !state.snap.active_private || rect.h < PRIVATE_BADGE_H {
        return L::default();
    }
    // Label role: painted, named for screen readers, never a click target.
    let items = vec![Item {
        target: HitTarget::Part(Slot::Private, 0),
        rect: private_badge_rect(rect),
        role: Role::Label,
        flags: ItemFlags { enabled: true, selected: false, checked: false, focusable: false },
    }];
    L { items }
}

pub fn items(l: &L) -> &[Item] {
    &l.items
}

pub fn item_name<'a>(_l: &'a L, _state: &'a ChromeState, target: HitTarget) -> Cow<'a, str> {
    match target {
        HitTarget::Part(Slot::Private, 0) => Cow::Borrowed("Aba privada"),
        _ => Cow::Borrowed(""),
    }
}

pub fn hit_test(l: &L, x: f64, y: f64) -> HitTarget {
    hit(items(l), x, y)
}

/// The badge is a label, not a control: clicks and keys go to the rest of the window.
pub fn on_click(_state: &mut ChromeState, _target: &HitTarget) -> Option<NativeAction> {
    None
}

pub fn on_key(_state: &mut ChromeState, _press: &KeyPress) -> Option<NativeAction> {
    None
}

pub fn on_text(_state: &mut ChromeState, _text: &str) -> Option<NativeAction> {
    None
}

pub fn draw<S: Surface + ?Sized>(c: &S, l: &L, _state: &ChromeState, theme: &Theme) {
    let Some(item) = l.items.first() else { return };
    let badge = item.rect;
    c.round_rect(badge, badge.h * 0.5, theme.bg3, Some(theme.line));
    if badge.w <= PRIVATE_BADGE_LOCK_W {
        // Too narrow for the word: the padlock alone, centred.
        let icon = Rect::new(badge.x + (badge.w - ICON) * 0.5, badge.y + (badge.h - ICON) * 0.5, ICON, ICON);
        c.draw_icon(Icon::Lock, icon, theme.text2);
        return;
    }
    let icon = Rect::new(badge.x + 8.0, badge.y + (badge.h - ICON) * 0.5, ICON, ICON);
    c.draw_icon(Icon::Lock, icon, theme.text2);
    let label = Rect::new(icon.right() + 4.0, badge.y, badge.right() - icon.right() - 8.0, badge.h);
    c.text(Font::Small, "Privada", label, theme.text, Align::Left);
}

pub fn tick(_anim: &mut Anim, _now: Instant) -> Option<Rect> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn badge_stays_inside_the_title_bar() {
        let bar = Rect::new(0.0, 0.0, 800.0, 36.0);
        let b = private_badge_rect(bar);
        assert!(b.x >= bar.x && b.y >= bar.y);
        assert!(b.y + b.h <= bar.y + bar.h);
        assert_eq!(b.h, PRIVATE_BADGE_H);
    }
}
