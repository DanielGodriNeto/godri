//! K14: everything that floats over the page (palette, menus, popovers, permission,
//! find bar, tab card, toast, Mesa, agent indicator).
//!
//! The page is a child HWND, so chrome painted on the main window sits behind it. Each
//! floating surface is instead an owned popup of the main window: above it (and its
//! children), never topmost, absent from the taskbar and Alt+Tab, and unreachable by
//! page content. Windows are created on first use and reused; a closed layer keeps no
//! bitmap, and the host owns no timers. Input is queued and `wake` is called, so the
//! owner never runs from inside a window procedure.
//!
//! Decisions (placement, order, focus, damage) are pure functions; Win32 is a shell.

// Only the menu (M01d) and the permission request are wired so far.
#![allow(dead_code)]

mod events;
mod ime;
#[cfg(test)]
mod live;
mod place;
mod state;
#[cfg(test)]
mod tests;
mod window;

use std::cell::RefCell;
use std::ffi::c_void;
use std::rc::Rc;

pub use events::{Button, Event, Handle, Reason};
pub use godri_chrome::{Rect, Surface};
#[allow(unused_imports)] // MAX_PX has no reader yet.
pub use place::{Kind, Place, MAX_PX};
pub use state::Paint;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, RECT};
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
use windows::Win32::UI::Shell::{RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;

use super::canvas::Fonts;
use events::{Generations, ReleaseKey};
use place::dirty_px;
use state::{close, sync, Inner, Open, Shared, Slot};
use window::{owner_proc, wndproc, SUBCLASS_ID};

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(name: *const u16) -> *mut c_void;
}

/// All floating layers of one main window. UI thread only.
///
/// No Win32 call that sends messages is made while `inner` is borrowed.
pub struct LayerHost<P: Paint> {
    shared: Rc<Shared<P>>,
}

impl<P: Paint> LayerHost<P> {
    /// `scale` is the owner's current scale factor; later DPI changes are followed.
    /// `wake` runs after input is queued; it must only signal (e.g. an event loop proxy).
    pub fn new(owner: HWND, scale: f64, wake: impl Fn() + 'static) -> Self {
        let shared = Rc::new(Shared {
            inner: RefCell::new(Inner {
                owner,
                owner_alive: true,
                scale,
                slots: std::array::from_fn(|_| Slot::new()),
                generations: Generations::default(),
                fonts: None,
                cache: RefCell::default(),
                events: Vec::new(),
            }),
            wake: Box::new(wake),
        });
        // SAFETY: the subclass is removed in Drop (or on owner destruction) while
        // `shared` is still alive.
        unsafe {
            let _ = SetWindowSubclass(owner, Some(owner_proc::<P>), SUBCLASS_ID, Rc::as_ptr(&shared) as usize);
        }
        Self { shared }
    }

    /// Opens `kind`, replacing its current content. Returns `None` if no window could
    /// be created. While the owner is hidden or minimized the layer stays hidden.
    pub fn open(&self, kind: Kind, at: Place, size: (f64, f64), content: P) -> Option<Handle> {
        let hwnd = self.window(kind)?;
        // SAFETY: plain query.
        let focus = unsafe { GetFocus() };
        let (handle, old) = {
            let mut inner = self.shared.inner.borrow_mut();
            if inner.fonts.is_none() {
                inner.fonts = Some(Fonts::create(inner.scale));
            }
            let handle = inner.generations.open(kind);
            let slot = &mut inner.slots[kind as usize];
            if focus != hwnd {
                slot.saved_focus = focus;
            }
            // A press on the replaced content must not be released on the new one.
            (slot.pressed, slot.armed) = (None, ReleaseKey::default());
            let old = slot.open.replace(Open::new(at, size, content));
            (handle, old)
        };
        drop(old);
        // SAFETY: live window owned by this host.
        unsafe {
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
        }
        sync(&self.shared);
        // SAFETY: as above.
        unsafe {
            let _ = InvalidateRect(Some(hwnd), None, false);
            if kind.takes_focus_on_open() && IsWindowVisible(hwnd).as_bool() {
                // Never SetForegroundWindow: another program keeps the foreground.
                let _ = SetFocus(Some(hwnd));
            }
        }
        Some(handle)
    }

    /// Follows the owner's scale factor. Called before a layer is positioned, so its
    /// place and fonts use the scale the owner has now.
    pub fn set_scale(&self, scale: f64) {
        let mut inner = self.shared.inner.borrow_mut();
        if (inner.scale - scale).abs() < 0.001 {
            return;
        }
        inner.scale = scale;
        inner.fonts = None;
        inner.cache.borrow_mut().clear();
    }

    /// Changes the content and repaints `dirty` (logical, `None` = nothing to repaint).
    pub fn update(&self, h: Handle, dirty: Option<Rect>, change: impl FnOnce(&mut P)) -> bool {
        let (hwnd, scale) = {
            let mut inner = self.shared.inner.borrow_mut();
            if !inner.generations.is_current(h) {
                return false;
            }
            let scale = inner.scale;
            let slot = &mut inner.slots[h.kind as usize];
            let (Some(hwnd), Some(open)) = (slot.hwnd, slot.open.as_mut()) else { return false };
            change(&mut open.content);
            (hwnd, scale)
        };
        if let Some(r) = dirty {
            let (left, top, right, bottom) = dirty_px(r, scale);
            // SAFETY: live window.
            unsafe {
                let _ = InvalidateRect(Some(hwnd), Some(&RECT { left, top, right, bottom }), false);
            }
        }
        true
    }

    pub fn move_to(&self, h: Handle, at: Place, size: (f64, f64)) -> bool {
        {
            let mut inner = self.shared.inner.borrow_mut();
            if !inner.generations.is_current(h) {
                return false;
            }
            let Some(open) = inner.slots[h.kind as usize].open.as_mut() else { return false };
            (open.place, open.size) = (at, size);
        }
        sync(&self.shared);
        true
    }

    /// Whole-layer opacity, for fades driven by the caller's clock. A tick that arrives
    /// after the layer closed is ignored, and a permission request is never faded: it
    /// must not be answerable while unseen.
    pub fn set_alpha(&self, h: Handle, alpha: u8) -> bool {
        let Some(hwnd) = self.hwnd(h).filter(|_| h.kind != Kind::Permission) else { return false };
        // SAFETY: live layered window.
        unsafe { SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA).is_ok() }
    }

    /// Moves the keyboard into a visible layer (the app's F6 for a permission request).
    pub fn focus(&self, h: Handle) -> bool {
        let Some(hwnd) = self.hwnd(h).filter(|_| h.kind.takes_keyboard()) else { return false };
        // SAFETY: live window owned by this host.
        unsafe {
            let shown = IsWindowVisible(hwnd).as_bool();
            if shown {
                let _ = SetFocus(Some(hwnd));
            }
            shown
        }
    }

    pub fn close(&self, h: Handle) -> bool {
        close(&self.shared, h, Reason::Api)
    }

    pub fn close_all(&self) {
        for kind in Kind::ALL.into_iter().rev() {
            if let Some(h) = self.handle(kind) {
                self.close(h);
            }
        }
    }

    /// The open layer of `kind`, if any.
    pub fn handle(&self, kind: Kind) -> Option<Handle> {
        self.shared.inner.borrow().generations.current(kind)
    }

    pub fn take_events(&self) -> Vec<(Handle, Event)> {
        std::mem::take(&mut self.shared.inner.borrow_mut().events)
    }

    #[cfg(test)]
    pub(super) fn fake_handle(&self, kind: Kind) -> Handle {
        self.shared.inner.borrow_mut().generations.open(kind)
    }

    #[cfg(test)]
    pub(super) fn push_test_event(&self, h: Handle, event: Event) {
        self.shared.inner.borrow_mut().events.push((h, event));
    }

    #[cfg(test)]
    pub(super) fn layer_hwnd(&self, h: Handle) -> Option<HWND> {
        self.hwnd(h)
    }

    fn hwnd(&self, h: Handle) -> Option<HWND> {
        let inner = self.shared.inner.borrow();
        inner.generations.is_current(h).then(|| inner.slots[h.kind as usize].hwnd)?
    }

    fn window(&self, kind: Kind) -> Option<HWND> {
        let (owner, existing) = {
            let inner = self.shared.inner.borrow();
            if !inner.owner_alive {
                return None;
            }
            (inner.owner, inner.slots[kind as usize].hwnd)
        };
        if existing.is_some() {
            return existing;
        }
        let mut ex = WS_EX_TOOLWINDOW | WS_EX_LAYERED;
        if !kind.takes_keyboard() {
            ex |= WS_EX_NOACTIVATE;
        }
        // SAFETY: constant class name; registering again just fails harmlessly. The
        // window procedure ignores messages until GWLP_USERDATA is set.
        unsafe {
            let instance = HINSTANCE(GetModuleHandleW(std::ptr::null()));
            // One class per content type: the procedure is monomorphized.
            let name: Vec<u16> = format!("GodriLayer{:x}\0", wndproc::<P> as *const () as usize)
                .encode_utf16()
                .collect();
            let class = WNDCLASSW {
                lpfnWndProc: Some(wndproc::<P>),
                hInstance: instance,
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: PCWSTR(name.as_ptr()),
                ..Default::default()
            };
            RegisterClassW(&class);
            let hwnd = CreateWindowExW(
                ex,
                PCWSTR(name.as_ptr()),
                PCWSTR::null(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                Some(owner),
                None,
                Some(instance),
                None,
            )
            .ok()?;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, Rc::as_ptr(&self.shared) as isize);
            self.shared.inner.borrow_mut().slots[kind as usize].hwnd = Some(hwnd);
            Some(hwnd)
        }
    }
}

impl<P: Paint> Drop for LayerHost<P> {
    fn drop(&mut self) {
        let (owner, windows) = {
            let inner = self.shared.inner.borrow();
            (inner.owner, inner.slots.iter().filter_map(|s| s.hwnd).collect::<Vec<_>>())
        };
        self.close_all();
        // Dropped from inside the owner procedure, it still runs: nothing left to sync.
        self.shared.inner.borrow_mut().owner_alive = false;
        // SAFETY: detach before destroying, so no message reaches freed state.
        unsafe {
            let _ = RemoveWindowSubclass(owner, Some(owner_proc::<P>), SUBCLASS_ID);
            for hwnd in windows {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                let _ = DestroyWindow(hwnd);
            }
        }
        if let Some(mut fonts) = self.shared.inner.borrow_mut().fonts.take() {
            fonts.destroy();
        }
    }
}
