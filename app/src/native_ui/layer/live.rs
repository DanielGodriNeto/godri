//! Real windows, run by `tests::live_windows_on_hidden_desktop`.

use std::rc::Rc;

use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::*;

use super::*;
use std::cell::Cell;
use windows::Win32::System::Threading::GetCurrentProcessId;

#[derive(Clone, Default)]
struct Probe {
    paints: Rc<Cell<u32>>,
    dirty: Rc<Cell<Rect>>,
    size: Rc<Cell<(f64, f64)>>,
}

impl Paint for Probe {
    fn paint<S: Surface>(&self, s: &S, size: (f64, f64), dirty: Rect) {
        self.paints.set(self.paints.get() + 1);
        self.dirty.set(dirty);
        self.size.set(size);
        s.fill_rect(Rect::new(0.0, 0.0, size.0, size.1), 0x0022_1915);
    }
}

fn pump() {
    for _ in 0..5 {
        // SAFETY: plain message pump of this thread.
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

// SAFETY: `data` is the counter passed by `layer_windows`.
unsafe extern "system" fn count_own(hwnd: HWND, data: LPARAM) -> windows::core::BOOL {
    let mut pid = 0;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    let mut name = [0u16; 32];
    let n = GetClassNameW(hwnd, &mut name);
    if pid == GetCurrentProcessId() && String::from_utf16_lossy(&name[..n as usize]).starts_with("GodriLayer") {
        *(data.0 as *mut u32) += 1;
    }
    true.into()
}

fn layer_windows() -> u32 {
    let mut n = 0u32;
    // SAFETY: the callback only uses `n` during the call.
    unsafe {
        let _ = EnumWindows(Some(count_own), LPARAM(&mut n as *mut u32 as isize));
    }
    n
}

fn rect(h: HWND) -> RECT {
    let mut r = RECT::default();
    // SAFETY: out pointer is local.
    unsafe { GetWindowRect(h, &mut r).unwrap() };
    r
}

/// Position of `h` in the z-order: larger is higher.
fn height(mut h: HWND) -> u32 {
    let mut n = 0;
    // SAFETY: walking the sibling list of live windows.
    while let Ok(next) = unsafe { GetWindow(h, GW_HWNDNEXT) } {
        h = next;
        n += 1;
    }
    n
}

pub fn run() {
    assert_eq!(std::env::var("GODRI_LAYER_LIVE").as_deref(), Ok("1"), "run only on a hidden desktop");
    // SAFETY: test-only windows on this thread.
    unsafe {
        let owner = CreateWindowExW(
            WINDOW_EX_STYLE(0), w!("STATIC"), w!("layer-test"), WS_OVERLAPPEDWINDOW,
            100, 100, 800, 600, None, None, None, None,
        )
        .unwrap();
        let _ = ShowWindow(owner, SW_SHOWNORMAL);
        let _ = ShowWindow(owner, SW_RESTORE);
        let _ = SetFocus(Some(owner));
        pump();

        let woken = Rc::new(Cell::new(0));
        let w2 = woken.clone();
        let host = LayerHost::<Probe>::new(owner, 1.0, move || w2.set(w2.get() + 1));
        assert_eq!(layer_windows(), 0, "nothing is created before first use");

        // Passive layer: never focused, tool window, owned, not topmost.
        let toast = Probe::default();
        let t = host.open(Kind::Toast, Place::BottomCenter(16.0), (200.0, 40.0), toast.clone()).unwrap();
        pump();
        let th = host.hwnd(t).unwrap();
        let ex = GetWindowLongPtrW(th, GWL_EXSTYLE) as u32;
        assert_ne!(ex & WS_EX_NOACTIVATE.0, 0);
        assert_ne!(ex & WS_EX_TOOLWINDOW.0, 0);
        assert_eq!(ex & (WS_EX_TOPMOST.0 | WS_EX_APPWINDOW.0), 0);
        assert_eq!(GetWindow(th, GW_OWNER).unwrap(), owner);
        assert!(IsWindowVisible(th).as_bool());
        assert_eq!(GetFocus(), owner, "a toast never takes focus");
        assert_eq!(toast.size.get(), (200.0, 40.0));

        // Idle: no frames. Damage: only the dirty part.
        let painted = toast.paints.get();
        assert!(painted >= 1);
        pump();
        pump();
        assert_eq!(toast.paints.get(), painted, "idle layers paint nothing");
        assert!(host.update(t, Some(Rect::new(10.0, 5.0, 20.0, 10.0)), |_| {}));
        pump();
        assert_eq!(toast.paints.get(), painted + 1);
        assert_eq!(toast.dirty.get(), Rect::new(10.0, 5.0, 20.0, 10.0));

        // Keyboard layer takes focus, input is queued.
        let palette = Probe::default();
        let p = host.open(Kind::Palette, Place::TopCenter(60.0), (400.0, 200.0), palette).unwrap();
        pump();
        let ph = host.hwnd(p).unwrap();
        assert_eq!(GetFocus(), ph);
        assert!(height(th) > height(ph) && height(ph) > height(owner), "toast over palette over owner");
        host.take_events();
        SendMessageW(ph, WM_CHAR, Some(WPARAM(0xE9)), None);
        SendMessageW(ph, WM_LBUTTONDOWN, None, Some(LPARAM((7 << 16) | 9)));
        SendMessageW(ph, WM_LBUTTONUP, None, Some(LPARAM((7 << 16) | 9)));
        let events = host.take_events();
        assert!(events.contains(&(p, Event::Char('é'))));
        assert!(events.contains(&(p, Event::Down(Button::Left, 9.0, 7.0))));
        assert!(woken.get() >= 3);

        // Follows the owner: move, resize, DPI, minimize, hide.
        let before = rect(ph);
        SetWindowPos(owner, None, 150, 130, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE).unwrap();
        pump();
        let after = rect(ph);
        assert_eq!((after.left - before.left, after.top - before.top), (50, 30));
        SetWindowPos(owner, None, 0, 0, 1000, 700, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE).unwrap();
        pump();
        assert_eq!(rect(ph).left - after.left, 100, "stays centred");
        SendMessageW(owner, WM_DPICHANGED, Some(WPARAM(144 | (144 << 16))), Some(LPARAM(&rect(owner) as *const RECT as isize)));
        pump();
        assert_eq!(rect(ph).right - rect(ph).left, 600);
        SendMessageW(owner, WM_DPICHANGED, Some(WPARAM(96 | (96 << 16))), Some(LPARAM(&rect(owner) as *const RECT as isize)));
        pump();
        let _ = ShowWindow(owner, SW_HIDE);
        pump();
        assert!(!IsWindowVisible(ph).as_bool() && !IsWindowVisible(th).as_bool());
        let _ = ShowWindow(owner, SW_SHOWNA);
        pump();
        assert!(IsWindowVisible(th).as_bool());
        let _ = ShowWindow(owner, SW_SHOWMINNOACTIVE);
        pump();
        assert!(!IsWindowVisible(th).as_bool(), "hidden with a minimized owner");
        let _ = ShowWindow(owner, SW_RESTORE);
        pump();
        assert!(IsWindowVisible(th).as_bool());

        // Esc closes, returns focus, releases the bitmap; stale handles do nothing.
        host.close_all();
        pump();
        let _ = SetFocus(Some(owner));
        let p = host.open(Kind::Palette, Place::TopCenter(60.0), (400.0, 200.0), Probe::default()).unwrap();
        pump();
        assert_eq!(host.hwnd(p), Some(ph), "window is reused");
        host.take_events();
        SendMessageW(ph, WM_KEYDOWN, Some(WPARAM(0x1B)), None);
        pump();
        assert_eq!(host.take_events(), vec![(p, Event::Dismissed(Reason::Esc))]);
        assert!(!IsWindowVisible(ph).as_bool());
        assert_eq!(GetFocus(), owner, "focus returns");
        assert!(host.shared.inner.borrow().slots[Kind::Palette as usize].buffer.is_none());
        assert!(!host.set_alpha(p, 10) && !host.update(p, None, |_| {}) && !host.close(p));

        // Outside click (focus moves away) closes a menu but not the find bar.
        let f = host.open(Kind::Find, Place::TopRight(8.0), (240.0, 40.0), Probe::default()).unwrap();
        let m = host.open(Kind::Menu, Place::At(20.0, 20.0), (180.0, 120.0), Probe::default()).unwrap();
        pump();
        host.take_events();
        let _ = SetFocus(Some(owner));
        pump();
        assert_eq!(host.take_events(), vec![(m, Event::Dismissed(Reason::Outside))]);
        assert_eq!(host.handle(Kind::Find), Some(f));
        assert_eq!(GetFocus(), owner);

        // Closing mid-fade, then destroying the owner, leaves nothing to call back.
        assert!(host.set_alpha(f, 120));
        assert!(host.close(f));
        assert!(!host.set_alpha(f, 200));
        host.open(Kind::Agent, Place::TopRight(8.0), (120.0, 30.0), Probe::default()).unwrap();
        pump();
        assert!(layer_windows() >= 3);
        DestroyWindow(owner).unwrap();
        pump();
        assert_eq!(layer_windows(), 0);
        assert_eq!(host.handle(Kind::Agent), None);
        assert!(host.open(Kind::Toast, Place::At(0.0, 0.0), (10.0, 10.0), Probe::default()).is_none());
        drop(host);

        // Dropping the host destroys its windows.
        let owner = CreateWindowExW(
            WINDOW_EX_STYLE(0), w!("STATIC"), w!("layer-test"), WS_OVERLAPPEDWINDOW,
            100, 100, 800, 600, None, None, None, None,
        )
        .unwrap();
        let _ = ShowWindow(owner, SW_SHOWNA);
        let host = LayerHost::<Probe>::new(owner, 1.0, || {});
        host.open(Kind::Popover, Place::Below(Rect::new(10.0, 10.0, 40.0, 20.0)), (200.0, 100.0), Probe::default()).unwrap();
        pump();
        assert_eq!(layer_windows(), 1);
        drop(host);
        pump();
        assert_eq!(layer_windows(), 0);
        DestroyWindow(owner).unwrap();
    }
}
