//! Window procedures: the owner subclass, painting and input.

use std::ffi::c_void;
use std::rc::Rc;
use std::time::{Duration, Instant};

use godri_chrome::Rect;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, EndPaint, IntersectClipRect, RestoreDC, SaveDC, SetBkMode, PAINTSTRUCT,
    SRCCOPY, TRANSPARENT,
};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;

use super::super::canvas::{Canvas, Fonts, GdiBackbuffer};
use super::events::{answers_on_release, decode_utf16, ignores_alt_f4, input_age, swallow_key, too_soon, Button, Event, Handle, Reason};
use super::ime::place_ime;
use super::place::{dismiss_on_deactivate, Kind};
use super::state::{dismiss, emit, rearm_permission, sync, Paint, Shared, Slot};

pub(super) const SUBCLASS_ID: usize = 0x004B_3134;
const WM_APP_OUTSIDE: u32 = WM_APP + 0x14;
const WM_APP_RESTACK: u32 = WM_APP + 0x15;
const WM_MOUSELEAVE: u32 = 0x02A3;

/// A permission request the user returns to from elsewhere waits out its guard again.
/// Activation coming from the owner or another layer changes nothing.
fn rearm_if_from_outside<P>(shared: &Shared<P>, from: HWND) {
    let ours = {
        let inner = shared.inner.borrow();
        from == inner.owner || inner.slots.iter().any(|s| s.hwnd == Some(from))
    };
    if !ours {
        rearm_permission(shared);
    }
}

pub(super) unsafe extern "system" fn owner_proc<P: Paint>(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    data: usize,
) -> LRESULT {
    // SAFETY: `data` is the live `Shared`: the subclass is removed before it is freed.
    // The extra count keeps it so if the app drops the host inside `DefSubclassProc`.
    Rc::increment_strong_count(data as *const Shared<P>);
    let shared = Rc::from_raw(data as *const Shared<P>);
    let shared = &*shared;
    let result = DefSubclassProc(hwnd, msg, wparam, lparam);
    match msg {
        WM_WINDOWPOSCHANGED | WM_SHOWWINDOW => sync(shared),
        // Back from another program, through any of our windows.
        WM_ACTIVATEAPP if wparam.0 != 0 => rearm_permission(shared),
        // Back from a dialog of this app. Focus returning from a layer does not count.
        WM_ACTIVATE if wparam.0 & 0xFFFF != WA_INACTIVE as usize => {
            rearm_if_from_outside(shared, HWND(lparam.0 as *mut c_void));
        }
        WM_DPICHANGED if shared.inner.borrow().owner_alive => {
            let old = {
                let mut inner = shared.inner.borrow_mut();
                inner.scale = (wparam.0 & 0xFFFF) as f64 / 96.0;
                inner.cache.borrow_mut().clear();
                inner.slots.iter_mut().for_each(Slot::forget_size);
                let scale = inner.scale;
                inner.fonts.replace(Fonts::create(scale))
            };
            if let Some(mut fonts) = old {
                fonts.destroy();
            }
            sync(shared);
        }
        WM_NCDESTROY => {
            shared.inner.borrow_mut().owner_alive = false;
            let _ = RemoveWindowSubclass(hwnd, Some(owner_proc::<P>), SUBCLASS_ID);
        }
        _ => {}
    }
    result
}

fn paint<P: Paint>(shared: &Shared<P>, kind: Kind, hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    // SAFETY: called from WM_PAINT; no borrow is held by the caller.
    unsafe {
        let screen = BeginPaint(hwnd, &mut ps);
        if let Ok(mut guard) = shared.inner.try_borrow_mut() {
            let inner = &mut *guard;
            let slot = &mut inner.slots[kind as usize];
            if let (Some(open), Some(fonts)) = (slot.open.as_ref(), inner.fonts.as_ref()) {
                let (w, h) = open.px;
                let grown = !slot.buffer.as_ref().is_some_and(|b| b.size.0 >= w && b.size.1 >= h);
                let mut r = ps.rcPaint;
                if grown {
                    r = RECT { left: 0, top: 0, right: w, bottom: h };
                }
                if let Some(dc) = GdiBackbuffer::ensure(&mut slot.buffer, screen, w, h) {
                    let scale = inner.scale;
                    let logical = |v: i32| v as f64 / scale;
                    let _ = SetBkMode(dc, TRANSPARENT);
                    let saved = SaveDC(dc);
                    let _ = IntersectClipRect(dc, r.left, r.top, r.right, r.bottom);
                    let canvas = Canvas { dc, fonts, scale, cache: &inner.cache };
                    open.content.paint(
                        &canvas,
                        (logical(w), logical(h)),
                        Rect::new(logical(r.left), logical(r.top), logical(r.right - r.left), logical(r.bottom - r.top)),
                    );
                    let _ = RestoreDC(dc, saved);
                    let p = ps.rcPaint;
                    let shown = BitBlt(screen, p.left, p.top, p.right - p.left, p.bottom - p.top, Some(dc), p.left, p.top, SRCCOPY).is_ok();
                    // Only a paint of the whole layer shows the current request.
                    let whole = p.left <= 0 && p.top <= 0 && p.right >= w && p.bottom >= h;
                    if shown && whole {
                        if let Some(open) = slot.open.as_mut() {
                            open.since.get_or_insert_with(|| (Instant::now(), GetTickCount()));
                        }
                    }
                }
            }
        }
        let _ = EndPaint(hwnd, &ps);
    }
}

pub(super) unsafe extern "system" fn wndproc<P: Paint>(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let data = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Shared<P>;
    let default = || DefWindowProcW(hwnd, msg, wparam, lparam);
    if data.is_null() {
        return default();
    }
    // SAFETY: the pointer is cleared before `Shared` is freed. The extra count keeps it
    // if the app drops the host while this message is being handled.
    Rc::increment_strong_count(data);
    let shared = Rc::from_raw(data);
    let shared = &*shared;
    let found = shared.inner.try_borrow().ok().and_then(|inner| {
        let kind = Kind::ALL.into_iter().find(|&k| inner.slots[k as usize].hwnd == Some(hwnd))?;
        Some((kind, inner.generations.current(kind), inner.scale))
    });
    let Some((kind, handle, scale)) = found else { return default() };
    match msg {
        WM_NCDESTROY => {
            let mut inner = shared.inner.borrow_mut();
            let slot = &mut inner.slots[kind as usize];
            (slot.hwnd, slot.open, slot.buffer) = (None, None, None);
            if let Some(h) = handle {
                inner.generations.close(h);
            }
            return default();
        }
        WM_ERASEBKGND => return LRESULT(1),
        // The close command of a request (Alt+F4 or the system menu) closes nothing.
        WM_SYSCOMMAND if kind == Kind::Permission && wparam.0 & 0xFFF0 == 0xF060 => return LRESULT(0),
        WM_PAINT => {
            paint(shared, kind, hwnd);
            return LRESULT(0);
        }
        WM_MOUSEACTIVATE if !kind.takes_keyboard() => return LRESULT(MA_NOACTIVATE as isize),
        _ => {}
    }
    let Some(h) = handle else {
        // Closed: Alt+F4 must not destroy a reused window.
        return if msg == WM_CLOSE { LRESULT(0) } else { default() };
    };
    let low = (lparam.0 & 0xFFFF) as i16 as f64 / scale;
    let high = ((lparam.0 >> 16) & 0xFFFF) as i16 as f64 / scale;
    match msg {
        WM_CLOSE => dismiss(shared, h, Reason::Esc),
        WM_ACTIVATE if wparam.0 & 0xFFFF == WA_INACTIVE as usize => {
            let other = HWND(lparam.0 as *mut c_void);
            // Every open layer: one under the focused one gets no message of its own.
            let left = shared.inner.try_borrow().ok().map(|inner| {
                let activated = Kind::ALL.into_iter().find(|&k| inner.slots[k as usize].hwnd == Some(other));
                Kind::ALL
                    .into_iter()
                    .filter(|&k| dismiss_on_deactivate(k, activated))
                    .filter_map(|k| Some((inner.slots[k as usize].hwnd?, inner.generations.current(k)?.id)))
                    .collect::<Vec<_>>()
            });
            for (layer, id) in left.into_iter().flatten() {
                // Hiding during an activation change is unsafe; the id rejects stale posts.
                let _ = PostMessageW(Some(layer), WM_APP_OUTSIDE, WPARAM(id as usize), LPARAM(0));
            }
        }
        // Activation raises a window over higher layers; put the order back afterwards.
        WM_ACTIVATE => {
            rearm_if_from_outside(shared, HWND(lparam.0 as *mut c_void));
            let _ = PostMessageW(Some(hwnd), WM_APP_RESTACK, WPARAM(0), LPARAM(0));
            return default();
        }
        WM_APP_RESTACK => sync(shared),
        WM_APP_OUTSIDE => dismiss(shared, Handle { kind, id: wparam.0 as u32 }, Reason::Outside),
        WM_SETFOCUS => {
            // Focus entered later than `open`: remember where it came from now.
            // Activation sets focus a second time, "from" the window itself.
            let from = HWND(wparam.0 as *mut c_void);
            if !kind.takes_focus_on_open() && !from.is_invalid() && from != hwnd {
                shared.inner.borrow_mut().slots[kind as usize].saved_focus = from;
            }
            let caret = shared.inner.borrow().slots[kind as usize].open.as_ref().and_then(|o| o.content.caret());
            if let Some((x, y)) = caret {
                place_ime(hwnd, (x * scale).round() as i32, (y * scale).round() as i32);
            }
        }
        WM_IME_STARTCOMPOSITION => {
            let caret = shared.inner.borrow().slots[kind as usize].open.as_ref().and_then(|o| o.content.caret());
            if let Some((x, y)) = caret {
                place_ime(hwnd, (x * scale).round() as i32, (y * scale).round() as i32);
            }
            return default();
        }
        WM_MOUSEMOVE => {
            let track = !std::mem::replace(&mut shared.inner.borrow_mut().slots[kind as usize].tracking, true);
            if track {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut tme);
            }
            emit(shared, h, Event::Move(low, high));
        }
        WM_MOUSELEAVE => {
            shared.inner.borrow_mut().slots[kind as usize].tracking = false;
            emit(shared, h, Event::Leave);
        }
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
            let button = button(msg);
            // A permission is answered by one button from press to release.
            let second = kind == Kind::Permission
                && shared.inner.borrow().slots[kind as usize].pressed.is_some_and(|b| b != button);
            if !second && !too_soon(kind, age(shared, kind)) {
                // Capture first: taking it may report the previous one as lost.
                SetCapture(hwnd);
                shared.inner.borrow_mut().slots[kind as usize].pressed = Some(button);
                emit(shared, h, Event::Down(button, low, high));
            }
        }
        WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP => {
            let button = button(msg);
            let same = shared.inner.borrow().slots[kind as usize].pressed == Some(button);
            // An ignored press must not answer a permission through its release.
            if same || kind != Kind::Permission {
                // Cleared first: releasing reports the capture as lost.
                shared.inner.borrow_mut().slots[kind as usize].pressed = None;
                let _ = ReleaseCapture();
                emit(shared, h, Event::Up(button, low, high));
            }
        }
        // Alt+Tab, a dialog: the release, if any, is no longer a click.
        WM_CAPTURECHANGED => shared.inner.borrow_mut().slots[kind as usize].pressed = None,
        WM_MOUSEWHEEL => {
            let notches = ((wparam.0 >> 16) & 0xFFFF) as i16 as f64 / 120.0;
            emit(shared, h, Event::Wheel(notches));
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let vk = wparam.0 as u16;
            let repeat = lparam.0 & (1 << 30) != 0;
            if answers_on_release(kind, vk) {
                let age = age(shared, kind);
                shared.inner.borrow_mut().slots[kind as usize].armed.down(kind, vk, repeat, age);
            // While composing, Esc arrives as VK_PROCESSKEY and only cancels the IME.
            } else if vk == 0x1B && kind.closes_on_esc() {
                dismiss(shared, h, Reason::Esc);
            } else if !swallow_key(kind, vk, repeat, age(shared, kind)) {
                key(shared, h, vk);
            }
            // Alt+F4 and the system menu keep working, except for a request.
            if msg == WM_SYSKEYDOWN && !ignores_alt_f4(kind, vk) {
                return default();
            }
        }
        WM_KEYUP | WM_SYSKEYUP => {
            let vk = wparam.0 as u16;
            let answers = shared.inner.borrow_mut().slots[kind as usize].armed.up(vk);
            if answers {
                if vk == 0x1B {
                    dismiss(shared, h, Reason::Esc);
                } else {
                    key(shared, h, vk);
                }
            }
            if msg == WM_SYSKEYUP && !ignores_alt_f4(kind, vk) {
                return default();
            }
        }
        // A key released elsewhere answers nothing.
        WM_KILLFOCUS => shared.inner.borrow_mut().slots[kind as usize].armed.lost_focus(),
        WM_CHAR => {
            let c = decode_utf16(&mut shared.inner.borrow_mut().slots[kind as usize].high_surrogate, wparam.0 as u16);
            let repeat = lparam.0 & (1 << 30) != 0;
            // Only Space matters among characters once the guard is over.
            let vk = if c == Some(' ') { 0x20 } else { 0 };
            let swallowed = swallow_key(kind, vk, repeat, age(shared, kind));
            if let Some(c) = c.filter(|c| !c.is_control() && !swallowed) {
                emit(shared, h, Event::Char(c));
            }
        }
        _ => return default(),
    }
    LRESULT(0)
}

fn key<P>(shared: &Shared<P>, h: Handle, vk: u16) {
    // SAFETY: plain query of this thread's keyboard state.
    let down = |key: i32| unsafe { GetKeyState(key) } < 0;
    emit(shared, h, Event::Key { vk, ctrl: down(0x11), shift: down(0x10), alt: down(0x12) });
}

/// Time from the paint of the layer of `kind` to the input being handled; zero while
/// it is not painted.
fn age<P>(shared: &Shared<P>, kind: Kind) -> Duration {
    let inner = shared.inner.borrow();
    let since = inner.slots[kind as usize].open.as_ref().and_then(|o| o.since);
    // SAFETY: plain query of this thread's queue.
    let made = unsafe { GetMessageTime() } as u32;
    since.map_or(Duration::ZERO, |(at, tick)| input_age(at.elapsed(), tick, made))
}

fn button(msg: u32) -> Button {
    match msg {
        WM_LBUTTONDOWN | WM_LBUTTONUP => Button::Left,
        WM_RBUTTONDOWN | WM_RBUTTONUP => Button::Right,
        _ => Button::Middle,
    }
}
