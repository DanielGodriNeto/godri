//! M01d: the K14 layer host on the app (V4 only). `ChromeState::open_menu` stays the
//! source of truth; the layer mirrors it and its input comes back as app actions.

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, SetFocus, VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetSystemMetrics, IsIconic, SM_SWAPBUTTON};
use winit::event::MouseButton;
use winit::keyboard::{Key, NamedKey};

use super::layer::{Button, Event, Handle, Kind, LayerHost, Paint, Place, Rect, Surface};
use super::layout::Shell;
use super::menus::{self, OpenMenu};
use super::theme::Theme;
use super::{ChromeState, HitTarget, NativeAction, NativeChrome};

/// The menu as the layer paints it, at the layer's own origin.
struct MenuContent {
    menu: OpenMenu,
    hot: Option<usize>,
    theme: Theme,
}

impl Paint for MenuContent {
    fn paint<S: Surface>(&self, s: &S, size: (f64, f64), _dirty: Rect) {
        // The window is rectangular: opaque under the card's rounded corners.
        s.fill_rect(Rect::new(0.0, 0.0, size.0, size.1), self.theme.menu_bg);
        menus::draw(s, &self.menu, |i| self.hot == Some(i), &self.theme);
    }
}

/// What the layer is showing.
struct Shown {
    menu: OpenMenu,
    /// The control whose press opened it (`None`: context menu).
    trigger: Option<HitTarget>,
    /// The tab that was active when it opened.
    tab: Option<u32>,
}

#[derive(Debug, PartialEq)]
enum Step {
    Open,
    Keep,
    Close,
}

/// The decisions, without a window.
#[derive(Default)]
struct Link {
    shown: Option<Shown>,
    last_press: Option<HitTarget>,
    /// The click that already closed a menu through the layer's dismissal.
    eaten: Option<HitTarget>,
}

impl Link {
    fn step(&mut self, state: &mut ChromeState, minimized: bool) -> Step {
        let tab = state.snap.active_id;
        let left = self.shown.as_ref().is_some_and(|s| state.open_menu.as_ref() == Some(&s.menu) && s.tab != tab);
        if minimized || left {
            clear(state);
        }
        match (&state.open_menu, &self.shown) {
            (None, None) => Step::Keep,
            (None, Some(_)) => {
                self.shown = None;
                Step::Close
            }
            (Some(menu), Some(shown)) if *menu == shown.menu => Step::Keep,
            (Some(menu), _) => {
                self.shown = Some(Shown { menu: menu.clone(), trigger: self.last_press.take(), tab });
                Step::Open
            }
        }
    }

    fn press(&mut self, state: &mut ChromeState, button: Button, target: &HitTarget) -> bool {
        let left = button == Button::Left;
        // A right press opens a context menu, which has no button to toggle it.
        self.last_press = left.then(|| target.clone());
        if !left {
            return false;
        }
        let eaten = self.eaten.take().as_ref() == Some(target);
        let toggles = state.open_menu.is_some()
            && self.shown.as_ref().is_some_and(|s| s.trigger.as_ref() == Some(target));
        if toggles {
            clear(state);
        }
        eaten || toggles
    }

    fn dismissed(&mut self, state: &mut ChromeState, pressed_on: Option<&HitTarget>) -> Option<NativeAction> {
        let shown = self.shown.take()?;
        // Already closed by the press itself: nothing left to do.
        if state.open_menu.as_ref() != Some(&shown.menu) {
            return None;
        }
        self.eaten = pressed_on.filter(|&t| shown.trigger.as_ref() == Some(t)).cloned();
        clear(state);
        Some(NativeAction::Redraw)
    }
}

fn clear(state: &mut ChromeState) {
    state.open_menu = None;
    state.menu_selected = None;
}

fn local(menu: &OpenMenu) -> OpenMenu {
    OpenMenu { rect: Rect::new(0.0, 0.0, menu.rect.w, menu.rect.h), entries: menu.entries.clone() }
}

/// A key the menu has no use for: it closes and the app's shortcut runs, as before the
/// layer took the keyboard. Menus only: a permission guard must not come through here.
fn pass_through(state: &mut ChromeState, vk: u16, ctrl: bool, shift: bool, alt: bool) -> Option<NativeAction> {
    // Shift, Ctrl, Alt, Caps Lock and Windows: the chord is still being typed.
    if matches!(vk, 0x10..=0x12 | 0x14 | 0x5B | 0x5C | 0xA0..=0xA5) {
        return None;
    }
    let press = crate::shortcut_keys::translate(u32::from(vk), ctrl, shift, alt);
    clear(state);
    // Alt+F4 on a layer would only close the layer.
    if alt && vk == 0x73 {
        return Some(NativeAction::WinClose);
    }
    match press.map(|p| state.on_shortcut(&p)) {
        None | Some(NativeAction::None) => Some(NativeAction::Redraw),
        act => act,
    }
}

/// Whether the layer's actions leave the user typing in the address bar.
fn keyboard_goes_to_bar(acts: &[NativeAction], was: bool, now: bool) -> bool {
    (now && !was)
        || acts.iter().any(|a| matches!(a, NativeAction::FocusOmnibox | NativeAction::NewTab(_)))
}

/// Input of the menu layer, `menu` in layer coordinates.
fn input(state: &mut ChromeState, menu: &OpenMenu, event: Event) -> Option<NativeAction> {
    match event {
        Event::Move(x, y) => {
            if let HitTarget::MenuItem(i) = menus::hit_test(menu, x, y) {
                state.menu_selected = Some(i);
            }
            None
        }
        Event::Up(Button::Left, x, y) => match menus::hit_test(menu, x, y) {
            row @ HitTarget::MenuItem(_) => menus::on_click(state, &row, 0.0, 0.0, 0.0),
            _ => None,
        },
        Event::Key {
            vk,
            ctrl,
            shift,
            alt,
        } => {
            let key = match vk {
                0x0D => NamedKey::Enter,
                0x26 => NamedKey::ArrowUp,
                0x28 => NamedKey::ArrowDown,
                _ => return pass_through(state, vk, ctrl, shift, alt),
            };
            let act = menus::on_key(state, &Key::Named(key))?;
            // Moving the selection repaints only the layer.
            (key == NamedKey::Enter).then_some(act)
        }
        _ => None,
    }
}

pub(super) struct Floating {
    host: LayerHost<MenuContent>,
    handle: Option<Handle>,
    link: Link,
}

impl Floating {
    pub(super) fn new(owner: HWND, scale: f64, wake: impl Fn() + 'static) -> Self {
        Self { host: LayerHost::new(owner, scale, wake), handle: None, link: Link::default() }
    }

    /// Opens, repaints or closes the layer to match the state.
    pub(super) fn sync(&mut self, state: &mut ChromeState, theme: &Theme, minimized: bool) {
        match self.link.step(state, minimized) {
            Step::Keep => {}
            Step::Close => {
                if let Some(h) = self.handle.take() {
                    self.host.close(h);
                }
            }
            Step::Open => {
                let Some(shown) = &self.link.shown else { return };
                let rect = shown.menu.rect;
                let content = MenuContent { menu: local(&shown.menu), hot: state.menu_selected, theme: *theme };
                self.handle = self.host.open(Kind::Menu, Place::At(rect.x, rect.y), (rect.w, rect.h), content);
                // No window: a menu nobody sees must not stay open.
                if self.handle.is_none() {
                    clear(state);
                }
            }
        }
    }

    /// A press on the main window. True when it only closes the menu its button opened.
    pub(super) fn press(&mut self, state: &mut ChromeState, button: Button, target: &HitTarget) -> bool {
        self.link.press(state, button, target)
    }

    /// Queued layer input as app actions. `pressed_on`: what the left button is
    /// holding down on the main window right now, if anything.
    pub(super) fn drain(&mut self, state: &mut ChromeState, pressed_on: Option<&HitTarget>) -> Vec<NativeAction> {
        let mut actions = Vec::new();
        for (h, event) in self.host.take_events() {
            if Some(h) != self.handle {
                continue;
            }
            if let Event::Dismissed(_) = event {
                self.handle = None;
                actions.extend(self.link.dismissed(state, pressed_on));
                continue;
            }
            let Some(shown) = &self.link.shown else { continue };
            if state.open_menu.as_ref() != Some(&shown.menu) {
                continue;
            }
            let menu = local(&shown.menu);
            let before = state.menu_selected;
            actions.extend(input(state, &menu, event));
            let now = state.menu_selected;
            if state.open_menu.is_some() && now != before {
                for row in [before, now].into_iter().flatten() {
                    self.host.update(h, menus::entry_rect(&menu, row), |content| content.hot = now);
                }
            }
        }
        actions
    }
}

fn button(button: MouseButton) -> Button {
    match button {
        MouseButton::Left => Button::Left,
        MouseButton::Right => Button::Right,
        _ => Button::Middle,
    }
}

impl NativeChrome {
    /// V4 only: Classic keeps painting its menus on the main window.
    pub fn attach_layers(&mut self, wake: impl Fn() + 'static) {
        if self.state.shell == Shell::V4 {
            self.floating = Some(Floating::new(self.hwnd, self.scale, wake));
        }
    }

    /// Cheap when nothing changed; called once per turn of the event loop.
    pub fn sync_layers(&mut self) {
        if let Some(floating) = &mut self.floating {
            // SAFETY: plain query on the main window.
            let minimized = unsafe { IsIconic(self.hwnd).as_bool() };
            floating.sync(&mut self.state, &self.theme, minimized);
        }
    }

    /// The app actions behind the queued layer input.
    pub fn layer_events(&mut self) -> Vec<NativeAction> {
        let pressed_on = self.pressed_on();
        let Some(floating) = &mut self.floating else { return Vec::new() };
        let actions = floating.drain(&mut self.state, pressed_on.as_ref());
        // Closes now: the layer gives the focus back to the page, which must happen before
        // the actions move it.
        self.sync_layers();
        if !actions.is_empty() {
            self.invalidate_full();
        }
        actions
    }

    /// After layer input that leaves the user typing in the address bar, the keyboard has
    /// to leave the page. `was`: the bar had the text focus before.
    pub fn focus_bar(&self, acts: &[NativeAction], was: bool) {
        if keyboard_goes_to_bar(acts, was, self.state.omnibox.focused) {
            // SAFETY: our own window, on its thread.
            let _ = unsafe { SetFocus(Some(self.hwnd)) };
        }
    }

    /// True when the press is used up closing the menu its button opened.
    pub(super) fn layer_press(&mut self, pressed: MouseButton) -> bool {
        if self.floating.is_none() {
            return false;
        }
        let (w, h) = self.logical_size();
        let target = self.state.hit_test(w, h, &self.theme, self.cursor_xy.0, self.cursor_xy.1);
        self.floating.as_mut().is_some_and(|f| f.press(&mut self.state, button(pressed), &target))
    }

    /// What the primary button is holding down on the main window.
    fn pressed_on(&self) -> Option<HitTarget> {
        let mut at = POINT::default();
        // SAFETY: plain queries; out pointers are local.
        unsafe {
            let primary = if GetSystemMetrics(SM_SWAPBUTTON) != 0 { VK_RBUTTON } else { VK_LBUTTON };
            if GetAsyncKeyState(primary.0.into()) >= 0 || GetCursorPos(&mut at).is_err() {
                return None;
            }
            if !ScreenToClient(self.hwnd, &mut at).as_bool() {
                return None;
            }
        }
        let (w, h) = self.logical_size();
        let (x, y) = (f64::from(at.x) / self.scale, f64::from(at.y) / self.scale);
        Some(self.state.hit_test(w, h, &self.theme, x, y))
    }
}

#[cfg(test)]
#[path = "floating_tests.rs"]
mod tests;
