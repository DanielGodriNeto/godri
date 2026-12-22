//! Input events, layer handles and keyboard decoding. Pure: no Win32.

use std::time::Duration;

use super::place::Kind;
#[cfg(doc)]
use super::LayerHost;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    Esc,
    /// Focus left the layer (click outside, Alt+Tab).
    Outside,
    Api,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
}

/// Input of one layer. Coordinates are logical px from the layer's top-left corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    Move(f64, f64),
    Leave,
    Down(Button, f64, f64),
    Up(Button, f64, f64),
    Wheel(f64),
    Key { vk: u16, ctrl: bool, shift: bool, alt: bool },
    /// Typed or IME-committed text, one scalar at a time.
    Char(char),
    /// The layer closed itself. Never sent for [`LayerHost::close`].
    Dismissed(Reason),
}

/// A specific opening of a layer. Calls with a closed or replaced handle do nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Handle {
    pub(super) kind: Kind,
    pub(super) id: u32,
}

impl Handle {
    pub fn kind(self) -> Kind {
        self.kind
    }
}

#[derive(Default)]
pub(super) struct Generations {
    last: u32,
    open: [Option<u32>; Kind::ALL.len()],
}

impl Generations {
    pub(super) fn open(&mut self, kind: Kind) -> Handle {
        self.last = self.last.wrapping_add(1);
        self.open[kind as usize] = Some(self.last);
        Handle { kind, id: self.last }
    }

    pub(super) fn close(&mut self, h: Handle) -> bool {
        let current = self.is_current(h);
        if current {
            self.open[h.kind as usize] = None;
        }
        current
    }

    pub(super) fn is_current(&self, h: Handle) -> bool {
        self.open[h.kind as usize] == Some(h.id)
    }

    pub(super) fn current(&self, kind: Kind) -> Option<Handle> {
        self.open[kind as usize].map(|id| Handle { kind, id })
    }
}

/// How long a permission request ignores what could answer it by accident.
const GUARD: Duration = Duration::from_millis(500);

/// Age of an input: how long after the paint it was made, never more than the layer
/// has been `shown`. Ticks are the 32-bit millisecond counter, which wraps.
pub(super) fn input_age(shown: Duration, painted: u32, made: u32) -> Duration {
    // Beyond this the signed difference would turn negative.
    if shown > Duration::from_secs(86_400) {
        return shown;
    }
    let queued = made.wrapping_sub(painted) as i32;
    shown.min(Duration::from_millis(queued.max(0) as u64))
}

/// `age` is the time the layer has been on screen.
pub(super) fn too_soon(kind: Kind, age: Duration) -> bool {
    kind == Kind::Permission && age < GUARD
}

/// Keys a permission request ignores: all but Esc while too early, and Enter and Space
/// held from before.
pub(super) fn swallow_key(kind: Kind, vk: u16, repeat: bool, age: Duration) -> bool {
    vk != 0x1B && (too_soon(kind, age) || (repeat && kind == Kind::Permission && matches!(vk, 0x0D | 0x20)))
}

/// Keys that answer a permission request: acted on when released, so that no key is
/// still held when the request closes and the focus moves.
// protecao: tecla que fecha o pedido
pub(super) fn answers_on_release(kind: Kind, vk: u16) -> bool {
    kind == Kind::Permission && matches!(vk, 0x0D | 0x20 | 0x1B)
}

/// The answering key a layer holds: armed by its press, answers on its release.
/// Pure: the window feeds it the key messages.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct ReleaseKey {
    armed: Option<u16>,
}

impl ReleaseKey {
    /// A key went down. Arms it only for an answering key that the guard lets through;
    /// a held key repeats and arms nothing new.
    pub(super) fn down(&mut self, kind: Kind, vk: u16, repeat: bool, age: Duration) {
        if answers_on_release(kind, vk) && !repeat && !swallow_key(kind, vk, repeat, age) {
            self.armed = Some(vk);
        }
    }

    /// A key came up. True when it answers: its own press armed it.
    pub(super) fn up(&mut self, vk: u16) -> bool {
        self.armed.take_if(|&mut a| a == vk).is_some()
    }

    /// Focus left: a release elsewhere answers nothing.
    pub(super) fn lost_focus(&mut self) {
        self.armed = None;
    }
}

/// Alt+F4 while a request is up: the request ignores it, so the system does not close
/// the browser under it.
pub(super) fn ignores_alt_f4(kind: Kind, vk: u16) -> bool {
    kind == Kind::Permission && vk == 0x73
}

pub(super) fn restore_focus(reason: Reason, had_focus: bool) -> bool {
    had_focus && reason != Reason::Outside
}

pub(super) fn decode_utf16(high: &mut Option<u16>, unit: u16) -> Option<char> {
    if (0xD800..0xDC00).contains(&unit) {
        *high = Some(unit);
        return None;
    }
    let high = high.take();
    if (0xDC00..0xE000).contains(&unit) {
        // A low surrogate is only text together with the high one before it.
        return char::decode_utf16([high?, unit]).next()?.ok();
    }
    char::from_u32(unit.into())
}
