//! State shared by the host and its window procedures, and what changes it.

use std::cell::RefCell;
use std::time::Instant;

use godri_chrome::{Rect, Surface};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, GetMonitorInfoW, InvalidateRect, MonitorFromWindow, MONITORINFO,
    MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, GetFocus, ReleaseCapture, SetFocus,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use super::super::canvas::{Fonts, GdiBackbuffer, GdiCache};
use super::events::{restore_focus, Button, Event, Generations, Handle, Reason, ReleaseKey};
use super::place::{owner_shows, physical, place, Kind, Place};

/// Content of a layer. Only [`Surface`] is exposed, so the renderer can be replaced.
pub trait Paint {
    /// `size` and `dirty` are logical; drawing is already clipped to `dirty`.
    /// Must cover `dirty` with opaque colour.
    fn paint<S: Surface>(&self, s: &S, size: (f64, f64), dirty: Rect);

    /// Caret in logical px, where the IME composition window should appear.
    fn caret(&self) -> Option<(f64, f64)> {
        None
    }
}

pub(super) struct Open<P> {
    pub(super) place: Place,
    pub(super) size: (f64, f64),
    pub(super) content: P,
    /// Physical size last applied.
    pub(super) px: (i32, i32),
    /// Screen position last applied.
    pub(super) at: (i32, i32),
    /// When what is on screen was painted, with the tick count of that moment.
    /// `None` until then: a permission request cannot be answered.
    pub(super) since: Option<(Instant, u32)>,
}

pub(super) struct Slot<P> {
    pub(super) hwnd: Option<HWND>,
    pub(super) open: Option<Open<P>>,
    pub(super) buffer: Option<GdiBackbuffer>,
    /// Focus owner before this layer took it.
    pub(super) saved_focus: HWND,
    pub(super) tracking: bool,
    /// The button whose press reached the content and whose release has not.
    pub(super) pressed: Option<Button>,
    /// The answering key whose press reached the content and whose release has not.
    pub(super) armed: ReleaseKey,
    pub(super) high_surrogate: Option<u16>,
}

impl<P> Open<P> {
    pub(super) fn new(place: Place, size: (f64, f64), content: P) -> Self {
        Self { place, size, content, px: (0, 0), at: (0, 0), since: None }
    }
}

impl<P> Slot<P> {
    pub(super) fn new() -> Self {
        Self {
            hwnd: None,
            open: None,
            buffer: None,
            saved_focus: HWND::default(),
            tracking: false,
            pressed: None,
            armed: ReleaseKey::default(),
            high_surrogate: None,
        }
    }

    /// Starts over: the guard waits for a new paint and a held press is void.
    pub(super) fn disarm(&mut self) {
        (self.pressed, self.armed) = (None, ReleaseKey::default());
        if let Some(open) = self.open.as_mut() {
            open.since = None;
        }
    }

    /// The next `sync` repaints even if the physical size stays the same.
    pub(super) fn forget_size(&mut self) {
        if let Some(open) = self.open.as_mut() {
            open.px = (0, 0);
        }
    }
}

pub(super) struct Inner<P> {
    pub(super) owner: HWND,
    pub(super) owner_alive: bool,
    pub(super) scale: f64,
    pub(super) slots: [Slot<P>; Kind::ALL.len()],
    pub(super) generations: Generations,
    pub(super) fonts: Option<Fonts>,
    pub(super) cache: RefCell<GdiCache>,
    pub(super) events: Vec<(Handle, Event)>,
}

pub(super) struct Shared<P> {
    pub(super) inner: RefCell<Inner<P>>,
    pub(super) wake: Box<dyn Fn()>,
}

pub(super) fn close<P: Paint>(shared: &Shared<P>, h: Handle, reason: Reason) -> bool {
    // SAFETY: plain query.
    let focus = unsafe { GetFocus() };
    let (hwnd, saved, owner, had_focus, content, buffer) = {
        let mut inner = shared.inner.borrow_mut();
        if !inner.generations.close(h) {
            return false;
        }
        let owner = inner.owner;
        let slot = &mut inner.slots[h.kind as usize];
        let Some(hwnd) = slot.hwnd else { return false };
        (slot.tracking, slot.pressed, slot.armed, slot.high_surrogate) = (false, None, ReleaseKey::default(), None);
        (hwnd, slot.saved_focus, owner, focus == hwnd, slot.open.take(), slot.buffer.take())
    };
    drop((content, buffer));
    // SAFETY: windows are checked before use. Focus moves before the hide, so the
    // system does not pick another window to activate.
    unsafe {
        if restore_focus(reason, had_focus) {
            let back = if IsWindow(Some(saved)).as_bool() && IsWindowVisible(saved).as_bool() {
                saved
            } else {
                owner
            };
            let _ = SetFocus(Some(back));
        }
        hide(hwnd);
    }
    let inner = shared.inner.borrow_mut();
    if inner.slots.iter().all(|s| s.open.is_none()) {
        inner.cache.borrow_mut().clear();
    }
    true
}

/// Hiding does not release the mouse: a hidden layer would keep eating the clicks.
///
/// # Safety
/// `hwnd` is a window of this thread.
unsafe fn hide(hwnd: HWND) {
    if GetCapture() == hwnd {
        let _ = ReleaseCapture();
    }
    let _ = ShowWindow(hwnd, SW_HIDE);
}

pub(super) fn dismiss<P: Paint>(shared: &Shared<P>, h: Handle, reason: Reason) {
    if close(shared, h, reason) {
        emit(shared, h, Event::Dismissed(reason));
    }
}

pub(super) fn emit<P>(shared: &Shared<P>, h: Handle, event: Event) {
    shared.inner.borrow_mut().events.push((h, event));
    (shared.wake)();
}

/// The user just came back: the permission request waits and is painted again.
pub(super) fn rearm_permission<P>(shared: &Shared<P>) {
    let hwnd = {
        let mut inner = shared.inner.borrow_mut();
        let slot = &mut inner.slots[Kind::Permission as usize];
        slot.disarm();
        slot.open.as_ref().and(slot.hwnd)
    };
    if let Some(hwnd) = hwnd {
        // SAFETY: live window of this thread.
        unsafe {
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
    }
}

/// DPI of the owner window: the one scale source for every layer.
/// Tests may inject a value, because the test desktop is always 96.
pub(super) fn owner_dpi(owner: HWND) -> u32 {
    #[cfg(test)]
    {
        if let Some(dpi) = TEST_OWNER_DPI.with(|c| c.get()) {
            return dpi;
        }
    }
    // SAFETY: plain query on a live owner.
    unsafe { GetDpiForWindow(owner) }
}

#[cfg(test)]
thread_local! {
    pub(super) static TEST_OWNER_DPI: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
}

/// Scale of a DPI value: 96 is 100%.
pub(super) fn scale_for_dpi(dpi: u32) -> f64 {
    f64::from(dpi) / 96.0
}

/// Takes `scale` as the one scale for size, position, font and click area.
/// Cached sizes and fonts are dropped so the next sync redraws at the new scale.
pub(super) fn set_scale<P: Paint>(inner: &mut Inner<P>, scale: f64) -> Option<Fonts> {
    if (inner.scale - scale).abs() < 1e-6 && inner.fonts.is_some() {
        return None;
    }
    inner.scale = scale;
    inner.cache.borrow_mut().clear();
    inner.slots.iter_mut().for_each(Slot::forget_size);
    inner.fonts.replace(Fonts::create(scale))
}

/// Places, shows or hides and stacks every open layer to match the owner.
pub(super) fn sync<P: Paint>(shared: &Shared<P>) {
    let owner = {
        let inner = shared.inner.borrow();
        if !inner.owner_alive {
            return;
        }
        inner.owner
    };
    // The owner's own DPI, read on every sync: a stale copy sized the card at 100%
    // on a 150% window. A zero DPI means the owner is not ready; keep the last scale.
    let dpi = owner_dpi(owner);
    let (old, scale) = {
        let mut inner = shared.inner.borrow_mut();
        let old = (dpi != 0).then(|| set_scale(&mut inner, scale_for_dpi(dpi))).flatten();
        (old, inner.scale)
    };
    if let Some(mut old) = old {
        old.destroy();
    }
    // SAFETY: live owner; out pointers are local.
    let (shows, origin, area) = unsafe {
        let shows = owner_shows(IsWindowVisible(owner).as_bool(), IsIconic(owner).as_bool());
        let mut client = RECT::default();
        let _ = GetClientRect(owner, &mut client);
        let mut origin = POINT::default();
        let _ = ClientToScreen(owner, &mut origin);
        let mut area = client;
        let mut monitor = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST), &mut monitor).as_bool() {
            let work = monitor.rcWork;
            area.left = area.left.max(work.left - origin.x);
            area.top = area.top.max(work.top - origin.y);
            area.right = area.right.min(work.right - origin.x);
            area.bottom = area.bottom.min(work.bottom - origin.y);
        }
        let logical = |v: i32| v as f64 / scale;
        let area = Rect::new(
            logical(area.left),
            logical(area.top),
            logical(area.right - area.left).max(0.0),
            logical(area.bottom - area.top).max(0.0),
        );
        (shows, (origin.x, origin.y), area)
    };
    let mut below = owner;
    for kind in Kind::ALL {
        let (hwnd, target) = {
            let mut inner = shared.inner.borrow_mut();
            let slot = &mut inner.slots[kind as usize];
            let (Some(hwnd), Some(open)) = (slot.hwnd, slot.open.as_mut()) else { continue };
            let target = physical(place(area, open.place, open.size), origin, scale);
            let resized = open.px != (target.2, target.3);
            let moved = resized || open.at != (target.0, target.1);
            (open.px, open.at) = ((target.2, target.3), (target.0, target.1));
            // A request that jumps under the pointer must not take the click.
            let rearm = moved && kind == Kind::Permission;
            if rearm {
                slot.disarm();
            }
            (hwnd, (target, resized || rearm))
        };
        let ((x, y, w, h), redraw) = target;
        // SAFETY: live windows; SWP_NOACTIVATE never moves focus.
        unsafe {
            if !shows || w <= 0 || h <= 0 {
                hide(hwnd);
                continue;
            }
            // Directly above the previous one, so layers never rise over other programs.
            let mut next = GetWindow(below, GW_HWNDPREV).ok();
            if next == Some(hwnd) {
                next = GetWindow(hwnd, GW_HWNDPREV).ok();
            }
            let after = next
                .filter(|&a| GetWindowLongPtrW(a, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 == 0)
                .unwrap_or(HWND_TOP);
            let _ = SetWindowPos(hwnd, Some(after), x, y, w, h, SWP_NOACTIVATE | SWP_NOOWNERZORDER);
            if !IsWindowVisible(hwnd).as_bool() {
                shared.inner.borrow_mut().slots[kind as usize].disarm();
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            if redraw {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        }
        below = hwnd;
    }
}
