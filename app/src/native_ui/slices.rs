//! The one list of slices. Geometry, paint, hit test, clicks, keys, text and animation all go
//! through here, so a slice changes only its own file.

use std::time::Instant;

use super::layout::{compute, Layout, LayoutKey};
use super::*;

/// What `ChromeState` keeps for one slice.
#[derive(Default)]
pub struct Part<S, L, A> {
    pub own: S,
    l: L,
    pub anim: A,
}

fn regions(state: &ChromeState, width: f64, height: f64, theme: &Theme) -> Layout {
    compute(LayoutKey {
        width,
        height,
        compact: theme.compact,
        drawer_w: sidebar::panel_width(state),
        ..LayoutKey::default()
    })
}

/// Clicks of the files that predate the contract. Each owner handles its own targets.
pub(super) fn on_classic_click(
    state: &mut ChromeState,
    target: &HitTarget,
    x: f64,
    y: f64,
    w: f64,
) -> Option<NativeAction> {
    menus::on_click(state, target, x, y, w)
        .or_else(|| profiles::on_click(state, target))
        .or_else(|| settings::on_click(state, target))
        .or_else(|| sidebar::on_click(state, target))
        .or_else(|| startpage::on_click(state, target))
        .or_else(|| statusbar::on_click(state, target))
}

#[cfg(test)]
fn check(
    slice: &str,
    items: &[godri_chrome::contract::Item],
    hit_test: impl Fn(f64, f64) -> HitTarget,
    name: impl Fn(HitTarget) -> String,
    out: &mut Vec<String>,
) {
    use godri_chrome::contract::{hit, Role};
    for item in items.iter().filter(|i| i.flags.enabled && i.role != Role::Label) {
        let (x, y) = (item.rect.x + item.rect.w / 2.0, item.rect.y + item.rect.h / 2.0);
        if name(item.target.clone()).trim().is_empty() {
            out.push(format!("{slice}: {:?} has no name", item.target));
        }
        let found = hit_test(x, y);
        if found == HitTarget::None || found != hit(items, x, y) {
            out.push(format!("{slice}: {:?} and hit_test disagree", item.target));
        }
    }
}

/// Listed bottom to top: later slices paint over, and take clicks and keys before, earlier ones.
/// A region starting with `window` is an overlay.
macro_rules! slices {
    ($(($name:ident, $r:ident, $w:ident => $region:expr)),+ $(,)?) => {
        #[derive(Default)]
        pub struct Parts {
            $(pub $name: Part<$name::Own, $name::L, $name::Anim>,)+
            /// Size and density of the stored layouts; `None` after a state change.
            key: Option<(f64, f64, bool)>,
        }

        impl Parts {
            pub fn mark_stale(&mut self) {
                self.key = None;
            }

            /// Topmost slice item under the point, from the layouts on screen.
            pub fn hit(&self, x: f64, y: f64) -> HitTarget {
                let mut top = HitTarget::None;
                $(
                    let hit = $name::hit_test(&self.$name.l, x, y);
                    if hit != HitTarget::None {
                        top = hit;
                    }
                )+
                top
            }

            pub fn rect_of(&self, target: &HitTarget) -> Option<Rect> {
                None
                    $(.or_else(|| $name::items(&self.$name.l).iter().find(|i| i.target == *target).map(|i| i.rect)))+
            }

            pub fn tick(&mut self, now: Instant, mut damage: impl FnMut(Rect)) {
                $(
                    if let Some(r) = $name::tick(&mut self.$name.anim, now) {
                        damage(r);
                    }
                )+
            }
        }

        /// Computes every slice layout once per state, size or density change.
        pub fn relayout(state: &mut ChromeState, width: f64, height: f64, theme: &Theme) {
            let key = Some((width, height, theme.compact));
            if state.parts.key == key {
                return;
            }
            let at = regions(state, width, height, theme);
            let window = Rect::new(0.0, 0.0, width, height);
            $(
                let l = {
                    let ($r, $w) = (&at, window);
                    $name::layout($region, state, theme)
                };
                state.parts.$name.l = l;
            )+
            state.parts.key = key;
        }

        pub fn draw<S: godri_chrome::Surface + ?Sized>(c: &S, state: &ChromeState, theme: &Theme) {
            $($name::draw(c, &state.parts.$name.l, state, theme);)+
        }

        pub fn item_name<'a>(state: &'a ChromeState, target: &HitTarget) -> std::borrow::Cow<'a, str> {
            $(
                let name = $name::item_name(&state.parts.$name.l, state, target.clone());
                if !name.is_empty() {
                    return name;
                }
            )+
            Default::default()
        }

        /// Every slice against the contract: what is clickable has a name, `hit_test` agrees
        /// with `items`, and nothing ticks while idle.
        #[cfg(test)]
        fn contract_violations(state: &mut ChromeState, width: f64, height: f64) -> Vec<String> {
            let theme = Theme::koi_dark();
            relayout(state, width, height, &theme);
            let mut out = Vec::new();
            $({
                let l = &state.parts.$name.l;
                check(stringify!($name), $name::items(l), |x, y| $name::hit_test(l, x, y), |t| {
                    $name::item_name(l, state, t).into_owned()
                }, &mut out);
                if $name::tick(&mut Default::default(), Instant::now()).is_some() {
                    out.push(format!("{}: ticks while idle", stringify!($name)));
                }
            })+
            out
        }

        pub fn on_click(state: &mut ChromeState, target: &HitTarget) -> Option<NativeAction> {
            let order = [$($name::on_click as fn(&mut ChromeState, &HitTarget) -> Option<NativeAction>),+];
            order.iter().rev().find_map(|f| f(state, target))
        }

        pub fn on_key(state: &mut ChromeState, press: &KeyPress) -> Option<NativeAction> {
            let order = [$($name::on_key as fn(&mut ChromeState, &KeyPress) -> Option<NativeAction>),+];
            order.iter().rev().find_map(|f| f(state, press))
        }

        pub fn on_text(state: &mut ChromeState, text: &str) -> Option<NativeAction> {
            let order = [$($name::on_text as fn(&mut ChromeState, &str) -> Option<NativeAction>),+];
            order.iter().rev().find_map(|f| f(state, text))
        }
    };
}

slices!(
    (firstrun, r, _w => r.content),
    (reader, r, _w => r.content),
    (errorpage, r, _w => r.content),
    (drawer, r, _w => r.drawer),
    (notes, r, _w => r.drawer),
    (feeds, r, _w => r.drawer),
    (private, r, _w => r.titlebar),
    (findbar, r, _w => r.banner),
    (permission, r, _w => r.banner),
    (agent_mesa, r, _w => r.mesa),
    (agent_bar, r, _w => r.foot),
    (sitepanel, _r, w => w),
    (palette, _r, w => w),
    (notice, _r, w => w),
);

#[cfg(test)]
mod tests {
    use super::*;
    use godri_chrome::contract::{Item, ItemFlags, Role};

    #[test]
    fn every_slice_keeps_the_contract() {
        for (w, h) in [(1200.0, 800.0), (400.0, 300.0)] {
            assert_eq!(contract_violations(&mut ChromeState::default(), w, h), Vec::<String>::new());
        }
    }

    #[test]
    fn the_check_catches_a_nameless_item_that_hit_test_misses() {
        let item = Item {
            target: HitTarget::Back,
            rect: Rect::new(0.0, 0.0, 10.0, 10.0),
            role: Role::Button,
            flags: ItemFlags { enabled: true, ..ItemFlags::default() },
        };
        let mut out = Vec::new();
        check("x", &[item], |_, _| HitTarget::None, |_| String::new(), &mut out);
        assert_eq!(out.len(), 2);
    }
}
