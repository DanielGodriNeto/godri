//! The K14 layer host on the app: the menus and the permission request
//! (both UIs). `ChromeState` stays the source of truth; the layers mirror it and their
//! input comes back as app actions.

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::{GetDC, ReleaseDC, ScreenToClient};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, SetFocus, VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetSystemMetrics, IsIconic, SM_SWAPBUTTON};
use winit::event::MouseButton;
use winit::keyboard::{Key, NamedKey};

use super::ask::{Asking, Change, Outcome, Room};
use super::canvas::Canvas;
use super::layer::{Button, Event, Handle, Kind, LayerHost, Paint, Place, Rect, Surface};
use super::layout::Shell;
use super::menus::{self, OpenMenu};
use super::palette;
use super::theme::Theme;
use super::{ChromeState, HitTarget, NativeAction, NativeChrome};
use godri_chrome::state::Slot;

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

/// The palette box as its layer paints it, at the layer's own origin.
struct PaletteContent {
    l: palette::L,
    theme: Theme,
}

impl Paint for PaletteContent {
    fn paint<S: Surface>(&self, s: &S, size: (f64, f64), _dirty: Rect) {
        // The window is rectangular: opaque under the box's rounded corners.
        s.fill_rect(Rect::new(0.0, 0.0, size.0, size.1), self.theme.bg2);
        palette::paint(s, &self.l, &self.theme);
    }
}

enum Content {
    Menu(MenuContent),
    Ask(super::ask::Card),
    Palette(PaletteContent),
}

impl Paint for Content {
    fn paint<S: Surface>(&self, s: &S, size: (f64, f64), dirty: Rect) {
        match self {
            Self::Menu(menu) => menu.paint(s, size, dirty),
            Self::Ask(card) => card.paint(s, size, dirty),
            Self::Palette(palette) => palette.paint(s, size, dirty),
        }
    }
}

/// What the menu layer is showing.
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

/// What the palette layer does this turn. Closed with no window: nothing is created.
fn palette_step(open: bool, minimized: bool, left: bool, has_window: bool) -> Step {
    let wanted = open && !minimized && !left;
    match (wanted, has_window) {
        (true, false) => Step::Open,
        (true, true) | (false, false) => Step::Keep,
        (false, true) => Step::Close,
    }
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
    owner: HWND,
    host: LayerHost<Content>,
    handle: Option<Handle>,
    link: Link,
    asking: Asking,
    ask: Option<Handle>,
    /// The palette layer, open only while the palette is.
    palette: Option<Handle>,
    /// The tab the palette opened on.
    palette_tab: Option<u32>,
    /// What the layer shows now, and the window width it was laid out for.
    palette_shown: Option<(palette::L, f64)>,
}

impl Floating {
    pub(super) fn new(owner: HWND, scale: f64, wake: impl Fn() + 'static) -> Self {
        Self {
            owner,
            host: LayerHost::new(owner, scale, wake),
            handle: None,
            link: Link::default(),
            asking: Asking::default(),
            ask: None,
            palette: None,
            palette_tab: None,
            palette_shown: None,
        }
    }

    /// Opens, repaints or closes the menu layer to match the state.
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
                let size = (rect.w, rect.h);
                self.handle = self.host.open(Kind::Menu, Place::At(rect.x, rect.y), size, Content::Menu(content));
                // No window: a menu nobody sees must not stay open.
                if self.handle.is_none() {
                    clear(state);
                }
            }
        }
    }

    /// Opens, moves, repaints or closes the palette layer to match the state. The box is a
    /// layer, so the page cannot cover it. `width`: client width of the main window.
    pub(super) fn sync_palette(&mut self, state: &mut ChromeState, theme: &Theme, minimized: bool, width: f64) {
        let tab = state.snap.active_id;
        let left = self.palette.is_some() && self.palette_tab != tab;
        let open = state.parts.palette.own.open;
        match palette_step(open, minimized, left, self.palette.is_some()) {
            Step::Keep if self.palette.is_none() => {}
            Step::Keep => self.repaint_palette(state, theme, width),
            Step::Close => {
                if let Some(h) = self.palette.take() {
                    self.host.close(h);
                }
                self.palette_tab = None;
                self.palette_shown = None;
                // Leaving the tab ends the palette. Minimizing keeps it for the restore.
                if left {
                    palette::shut(state);
                }
            }
            Step::Open => {
                let l = palette::layer_layout(width, state);
                let size = l.size();
                let content = PaletteContent { l: l.clone(), theme: *theme };
                self.palette = self.host.open(Kind::Palette, Place::TopCenter(palette::TOP), size, Content::Palette(content));
                match self.palette {
                    Some(_) => {
                        self.palette_tab = tab;
                        self.palette_shown = Some((l, width));
                    }
                    // No window: closed again, so nothing waits for a layer that never came.
                    None => palette::shut(state),
                }
            }
        }
    }

    /// Moves the palette layer when its box or the window width changed, and repaints it
    /// when the text or the selection changed. A turn with no change does nothing.
    fn repaint_palette(&mut self, state: &ChromeState, theme: &Theme, width: f64) {
        let Some(h) = self.palette else { return };
        let next = palette::layer_layout(width, state);
        let (changed, moved) = match &self.palette_shown {
            Some((shown, shown_width)) => (*shown != next || *shown_width != width, *shown_width != width || shown.size() != next.size()),
            None => (true, true),
        };
        if !changed {
            return;
        }
        let size = next.size();
        if moved {
            self.host.move_to(h, Place::TopCenter(palette::TOP), size);
        }
        let content = PaletteContent { l: next.clone(), theme: *theme };
        self.host.update(h, Some(Rect::new(0.0, 0.0, size.0, size.1)), |c| *c = Content::Palette(content));
        self.palette_shown = Some((next, width));
    }

    /// Whether a permission request on screen needs text measures this turn.
    pub(super) fn measures_ask(state: &ChromeState, minimized: bool) -> bool {
        state.permission_prompt.is_some() && !minimized
    }

    /// The same for the permission request. `top`: where it goes, under the toolbar.
    /// A minimized window hides it, unanswered.
    pub(super) fn sync_ask(
        &mut self,
        state: &ChromeState,
        theme: &Theme,
        minimized: bool,
        room: Room,
        top: f64,
        measure: &dyn Fn(&str) -> f64,
    ) {
        let prompt = state.permission_prompt.as_ref().filter(|_| !minimized);
        match self.asking.sync(prompt, room, theme, measure) {
            Change::Keep => {}
            Change::Close => {
                if let Some(h) = self.ask.take() {
                    self.host.close(h);
                }
            }
            Change::Open => {
                let Some(card) = self.asking.card.clone() else { return };
                let size = card.layout.size;
                self.ask = self.host.open(Kind::Permission, Place::TopCenter(top), size, Content::Ask(card));
                // No window: tried again on the next turn; unanswered, it expires as refused.
                if self.ask.is_none() {
                    self.asking = Asking::default();
                }
            }
            Change::Repaint => self.repaint_ask(),
        }
    }

    fn repaint_ask(&mut self) {
        let (Some(h), Some(card)) = (self.ask, self.asking.card.clone()) else { return };
        let all = Rect::new(0.0, 0.0, card.layout.size.0, card.layout.size.1);
        self.host.update(h, Some(all), |content| *content = Content::Ask(card));
    }

    /// F6: the keyboard goes into the request.
    pub(super) fn focus_ask(&self) -> bool {
        self.ask.is_some_and(|h| self.host.focus(h))
    }

    fn ask_input(&mut self, state: &mut ChromeState, event: Event) -> Option<NativeAction> {
        match self.asking.event(state.permission_prompt.as_ref(), event) {
            Outcome::Nothing => None,
            Outcome::Repaint => {
                self.repaint_ask();
                None
            }
            Outcome::Answer { id, allow, remember } => {
                // Closed by the sync that follows, before the answer is applied.
                state.permission_prompt = None;
                Some(NativeAction::PermissionAnswer { id, allow, remember })
            }
            Outcome::Leave => {
                // SAFETY: our own window, on its thread.
                let _ = unsafe { SetFocus(Some(self.owner)) };
                None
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
            if Some(h) == self.palette {
                match event {
                    Event::Dismissed(_) => {
                        self.palette = None;
                        self.palette_shown = None;
                        self.palette_tab = None;
                        palette::shut(state);
                    }
                    Event::Down(Button::Left, x, y) => {
                        if let Some((shown, _)) = &self.palette_shown {
                            let target = palette::hit_test(shown, x, y);
                            actions.extend(palette::on_click(state, &target));
                        }
                    }
                    // The pointer lights its row; sync repaints the layer only when that changes.
                    Event::Move(x, y) => {
                        if let Some((shown, _)) = &self.palette_shown {
                            state.hovered = palette::hit_test(shown, x, y);
                        }
                    }
                    Event::Leave => {
                        if matches!(state.hovered, HitTarget::Part(Slot::Palette, _)) {
                            state.hovered = HitTarget::None;
                        }
                    }
                    _ => {}
                }
                continue;
            }
            if Some(h) == self.ask {
                // Gone on the layer's side: a later sync opens it again if still asked.
                if let Event::Dismissed(_) = event {
                    self.ask = None;
                }
                actions.extend(self.ask_input(state, event));
                if self.ask.is_none() {
                    self.asking = Asking::default();
                }
                continue;
            }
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
                    self.host.update(h, menus::entry_rect(&menu, row), |content| {
                        if let Content::Menu(content) = content {
                            content.hot = now;
                        }
                    });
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
    /// Both UIs show their menus and ask for permissions on a layer.
    pub fn attach_layers(&mut self, wake: impl Fn() + 'static) {
        self.floating = Some(Floating::new(self.hwnd, self.scale, wake));
    }

    /// Cheap when nothing changed; called once per turn of the event loop.
    pub fn sync_layers(&mut self) {
        if let Some(floating) = &mut self.floating {
            // SAFETY: plain query on the main window.
            let minimized = unsafe { IsIconic(self.hwnd).as_bool() };
            floating.sync(&mut self.state, &self.theme, minimized);
            let (w, h) = (f64::from(self.px_size.0) / self.scale, f64::from(self.px_size.1) / self.scale);
            floating.sync_palette(&mut self.state, &self.theme, minimized, w);
            let room = Room { client: (w, h), scale: self.scale };
            let top = if self.state.permission_prompt.is_some() {
                f64::from(self.state.content_bounds(w, h, &self.theme).y) + 8.0
            } else {
                0.0
            };
            if Floating::measures_ask(&self.state, minimized) {
                // SAFETY: a measuring DC of our own window, released below.
                let dc = unsafe { GetDC(Some(self.hwnd)) };
                let canvas = Canvas { dc, fonts: &self.fonts, scale: self.scale, cache: &self.cache };
                let measure = |s: &str| canvas.text_width(canvas.fonts.ui, s);
                floating.sync_ask(&self.state, &self.theme, minimized, room, top, &measure);
                // SAFETY: the DC taken above.
                unsafe {
                    let _ = ReleaseDC(Some(self.hwnd), dc);
                }
            } else {
                // No request on screen: nothing to measure, so no DC is taken.
                floating.sync_ask(&self.state, &self.theme, minimized, room, top, &|_: &str| 0.0);
            }
        }
    }

    /// F6 while a request is up.
    pub fn focus_permission(&self) {
        if let Some(floating) = &self.floating {
            floating.focus_ask();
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
            self.take_keyboard();
        }
    }

    /// Gives the keyboard to our window, so typing reaches the address bar.
    pub fn take_keyboard(&self) {
        // SAFETY: our own window, on its thread.
        let _ = unsafe { SetFocus(Some(self.hwnd)) };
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
