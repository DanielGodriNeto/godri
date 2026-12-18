//! Menus and dropdowns live in the UI webview, which sits below the page views.
//! While a popup is open the UI view is raised to the top and clipped (window region) to the
//! popup rects, so the popup shows above a visible page and every click outside it reaches the
//! page. A page click cannot reach the UI, so a small poller reports mouse presses and the
//! window closes the popup when the press landed outside its rects.

use crate::engine::Bounds;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::HBRUSH;
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject, INFINITE};
use windows::Win32::UI::Input::{
    GetRawInputData, RegisterRawInputDevices, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER,
    RIDEV_INPUTSINK, RIDEV_REMOVE, RID_INPUT, RIM_TYPEMOUSE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, MsgWaitForMultipleObjectsEx, PeekMessageW,
    RegisterClassW, TranslateMessage, HICON, HWND_MESSAGE, MSG, MWMO_INPUTAVAILABLE, PM_REMOVE,
    QS_ALLINPUT, RI_MOUSE_LEFT_BUTTON_DOWN, RI_MOUSE_RIGHT_BUTTON_DOWN, WINDOW_EX_STYLE,
    WINDOW_STYLE, WM_INPUT, WNDCLASSW, WNDCLASS_STYLES,
};

/// Rect in physical pixels of the window client area: left, top, right, bottom.
pub type PxRect = [i32; 4];

/// Popups open over the page; the poller only reports presses while this is set.
pub static ACTIVE: AtomicBool = AtomicBool::new(false);

/// Logical popup rects to physical pixels, rounded outward so no edge pixel is cut.
pub fn to_physical(rects: &[Bounds], scale: f64) -> Vec<PxRect> {
    rects
        .iter()
        .filter(|r| r.width >= 1.0 && r.height >= 1.0)
        .map(|r| {
            [
                (r.x * scale).floor() as i32,
                (r.y * scale).floor() as i32,
                ((r.x + r.width) * scale).ceil() as i32,
                ((r.y + r.height) * scale).ceil() as i32,
            ]
        })
        .collect()
}

/// What the raised UI layer shows: the whole window minus the page views, plus the popups.
pub struct Cover {
    pub window: (i32, i32),
    pub cutouts: Vec<PxRect>,
    pub popups: Vec<PxRect>,
}

/// Whether the client-area point lies inside any rect.
pub fn contains(rects: &[PxRect], x: i32, y: i32) -> bool {
    rects.iter().any(|r| x >= r[0] && x < r[2] && y >= r[1] && y < r[3])
}

type Hwnd = *mut c_void;
type Hrgn = *mut c_void;

#[repr(C)]
struct Point {
    x: i32,
    y: i32,
}

const HWND_TOP: Hwnd = std::ptr::null_mut();
const HWND_BOTTOM: Hwnd = 1 as Hwnd;
const SWP_FLAGS: u32 = 0x0001 | 0x0002 | 0x0010; // NOSIZE | NOMOVE | NOACTIVATE
const RGN_OR: i32 = 2;
const RGN_DIFF: i32 = 4;

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(name: *const u16) -> *mut c_void;
}

#[link(name = "user32")]
extern "system" {
    fn SetWindowPos(h: Hwnd, after: Hwnd, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
    fn SetWindowRgn(h: Hwnd, rgn: Hrgn, redraw: i32) -> i32;
    fn GetCursorPos(p: *mut Point) -> i32;
}

static CHANGE_EVENT: AtomicIsize = AtomicIsize::new(0);
static PRESSED: AtomicBool = AtomicBool::new(false);

#[link(name = "gdi32")]
extern "system" {
    fn CreateRectRgn(l: i32, t: i32, r: i32, b: i32) -> Hrgn;
    fn CombineRgn(dst: Hrgn, a: Hrgn, b: Hrgn, mode: i32) -> i32;
    fn DeleteObject(o: *mut c_void) -> i32;
}

/// Puts the UI view above the pages; it shows the chrome (outside the page views) and the popups.
pub fn raise_clipped(hwnd: isize, cover: &Cover) {
    let hwnd = hwnd as Hwnd;
    // SAFETY: hwnd is the live UI view; the region is freshly created and handed to the window,
    // which owns it after SetWindowRgn succeeds.
    unsafe {
        let union = CreateRectRgn(0, 0, cover.window.0, cover.window.1);
        for r in &cover.cutouts {
            combine(union, r, RGN_DIFF);
        }
        for r in &cover.popups {
            combine(union, r, RGN_OR);
        }
        if SetWindowRgn(hwnd, union, 1) == 0 {
            DeleteObject(union);
        }
        SetWindowPos(hwnd, HWND_TOP, 0, 0, 0, 0, SWP_FLAGS);
    }
}

/// SAFETY: `into` must be a live region.
unsafe fn combine(into: Hrgn, r: &PxRect, mode: i32) {
    let one = CreateRectRgn(r[0], r[1], r[2], r[3]);
    CombineRgn(into, into, one, mode);
    DeleteObject(one);
}

/// Puts the UI view back below the pages, unclipped.
pub fn lower_full(hwnd: isize) {
    let hwnd = hwnd as Hwnd;
    // SAFETY: hwnd is the live UI view; a null region removes the clip.
    unsafe {
        SetWindowRgn(hwnd, std::ptr::null_mut(), 1);
        SetWindowPos(hwnd, HWND_BOTTOM, 0, 0, 0, 0, SWP_FLAGS);
    }
}

/// Cursor position in screen pixels.
pub fn cursor() -> Option<(i32, i32)> {
    let mut p = Point { x: 0, y: 0 };
    // SAFETY: p is a valid out pointer.
    (unsafe { GetCursorPos(&mut p) } != 0).then_some((p.x, p.y))
}

/// Updates whether popups are open; the input thread only listens while true, so it sleeps
/// (zero wakeups) when no popup is shown.
pub fn set_active(on: bool) {
    if ACTIVE.swap(on, Ordering::AcqRel) == on {
        return;
    }
    let h = CHANGE_EVENT.load(Ordering::Acquire);
    if h != 0 {
        // SAFETY: the event handle is live for the whole process.
        unsafe {
            let _ = SetEvent(HANDLE(h as *mut c_void));
        }
    }
}

fn is_press(flags: u16) -> bool {
    let hits = (RI_MOUSE_LEFT_BUTTON_DOWN | RI_MOUSE_RIGHT_BUTTON_DOWN) as u16;
    flags & hits != 0
}

unsafe extern "system" fn raw_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_INPUT {
        let mut raw = RAWINPUT::default();
        let mut size = std::mem::size_of::<RAWINPUT>() as u32;
        let got = GetRawInputData(
            HRAWINPUT(lparam.0 as *mut c_void),
            RID_INPUT,
            Some(&mut raw as *mut RAWINPUT as *mut c_void),
            &mut size,
            std::mem::size_of::<RAWINPUTHEADER>() as u32,
        );
        if got != u32::MAX && raw.header.dwType == RIM_TYPEMOUSE.0 {
            let mouse = raw.data.mouse;
            let flags = mouse.Anonymous.Anonymous.usButtonFlags;
            if is_press(flags) {
                PRESSED.store(true, Ordering::Release);
            }
        }
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

fn make_input_window() -> Option<HWND> {
    let class: Vec<u16> = "GodriPopupInput\0".encode_utf16().collect();
    // SAFETY: plain Win32 window registration with pointers valid for the call.
    unsafe {
        let instance = windows::Win32::Foundation::HINSTANCE(GetModuleHandleW(std::ptr::null()));
        let wc = WNDCLASSW {
            style: WNDCLASS_STYLES(0),
            lpfnWndProc: Some(raw_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance,
            hIcon: HICON::default(),
            hCursor: windows::Win32::UI::WindowsAndMessaging::HCURSOR::default(),
            hbrBackground: HBRUSH::default(),
            lpszMenuName: PCWSTR::null(),
            lpszClassName: PCWSTR(class.as_ptr()),
        };
        let _ = RegisterClassW(&wc);
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(class.as_ptr()),
            PCWSTR::null(),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(instance),
            None,
        )
        .ok()
    }
}

fn set_mouse_listening(hwnd: HWND, on: bool) {
    let dev = if on {
        RAWINPUTDEVICE { usUsagePage: 1, usUsage: 2, dwFlags: RIDEV_INPUTSINK, hwndTarget: hwnd }
    } else {
        RAWINPUTDEVICE { usUsagePage: 1, usUsage: 2, dwFlags: RIDEV_REMOVE, hwndTarget: HWND::default() }
    };
    // SAFETY: the device descriptor is valid for the call.
    unsafe {
        let _ = RegisterRawInputDevices(&[dev], std::mem::size_of::<RAWINPUTDEVICE>() as u32);
    }
}

/// Reports each new left/right press while popups are open. Uses raw mouse input on a
/// message-only window: no polling loop at all, and no wakeups while popups are closed.
pub fn spawn_press_poller(on_press: impl Fn() + Send + 'static) {
    // SAFETY: plain auto-reset event; the handle stays alive in the worker thread.
    let Ok(event) = (unsafe { CreateEventW(None, false, false, None) }) else { return };
    let raw = event.0 as isize;
    CHANGE_EVENT.store(raw, Ordering::Release);
    if ACTIVE.load(Ordering::Acquire) {
        // SAFETY: handle is valid.
        unsafe {
            let _ = SetEvent(event);
        }
    }
    std::thread::spawn(move || {
        // SAFETY: reconstruct the handle created above; it is live for this thread's life.
        let event = HANDLE(raw as *mut c_void);
        let Some(hwnd) = make_input_window() else { return };
        let mut listening = false;
        loop {
            if !ACTIVE.load(Ordering::Acquire) {
                if listening {
                    set_mouse_listening(hwnd, false);
                    listening = false;
                }
                // SAFETY: blocking wait on our own live event.
                let _ = unsafe { WaitForSingleObject(event, INFINITE) };
                continue;
            }
            if !listening {
                set_mouse_listening(hwnd, true);
                listening = true;
            }
            // SAFETY: waiting on the change event and this thread's messages.
            let r = unsafe { MsgWaitForMultipleObjectsEx(Some(&[event]), INFINITE, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
            if r == windows::Win32::Foundation::WAIT_OBJECT_0 {
                continue;
            }
            // SAFETY: plain message pump for the message-only window.
            unsafe {
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    let _ = DispatchMessageW(&msg);
                }
            }
            if PRESSED.swap(false, Ordering::AcqRel) {
                on_press();
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(x: f64, y: f64, width: f64, height: f64) -> Bounds {
        Bounds { x, y, width, height }
    }

    #[test]
    fn physical_rects_scale_and_round_outward() {
        assert_eq!(to_physical(&[b(10.5, 20.0, 100.0, 50.25)], 1.5), vec![[15, 30, 166, 106]]);
    }

    #[test]
    fn empty_rects_are_dropped() {
        assert!(to_physical(&[b(0.0, 0.0, 0.0, 10.0)], 1.0).is_empty());
    }

    #[test]
    fn only_left_and_right_button_down_flags_are_presses() {
        assert!(is_press(RI_MOUSE_LEFT_BUTTON_DOWN as u16));
        assert!(is_press(RI_MOUSE_RIGHT_BUTTON_DOWN as u16));
        assert!(!is_press(0));
        assert!(!is_press(0x0002)); // left button up
    }

    #[test]
    fn contains_is_half_open() {
        let r = [[10, 10, 20, 20]];
        assert!(contains(&r, 10, 10));
        assert!(contains(&r, 19, 19));
        assert!(!contains(&r, 20, 15));
        assert!(!contains(&r, 5, 15));
        assert!(!contains(&[], 1, 1));
    }
}
