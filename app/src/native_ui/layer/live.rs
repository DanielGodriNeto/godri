//! Real windows, run by `tests::live_windows_on_hidden_desktop`.

use std::rc::Rc;

use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetCapture, GetFocus, ReleaseCapture, SetFocus};
use windows::Win32::Foundation::LRESULT;
use windows::Win32::UI::Shell::DefSubclassProc;
use windows::Win32::UI::WindowsAndMessaging::*;

use super::*;
use super::state::scale_for_dpi;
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

/// An owner window with focus and a host on it.
fn scene() -> (HWND, LayerHost<Probe>) {
    assert_eq!(std::env::var("GODRI_LAYER_LIVE").as_deref(), Ok("1"), "run only on a hidden desktop");
    super::state::TEST_OWNER_DPI.with(|c| c.set(None));
    // SAFETY: test-only window on this thread.
    unsafe {
        let owner = CreateWindowExW(
            WINDOW_EX_STYLE(0), w!("STATIC"), w!("layer-test"), WS_OVERLAPPEDWINDOW,
            100, 100, 800, 600, None, None, None, None,
        )
        .unwrap();
        let _ = ShowWindow(owner, SW_SHOWNORMAL);
        // The first show of a process follows STARTUPINFO, which may say minimized.
        let _ = ShowWindow(owner, SW_RESTORE);
        let _ = SetFocus(Some(owner));
        pump();
        (owner, LayerHost::<Probe>::new(owner, 1.0, || {}))
    }
}

/// Queued like real input, so it carries its own message time.
fn post(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) {
    // SAFETY: live window of this thread.
    unsafe { PostMessageW(Some(hwnd), msg, WPARAM(wparam), LPARAM(lparam)).unwrap() };
}

/// Only that message: no paint and no `TranslateMessage` in between.
fn take(hwnd: HWND, msg: u32) {
    // SAFETY: local out pointer, window of this thread.
    unsafe {
        let mut m = MSG::default();
        while PeekMessageW(&mut m, Some(hwnd), msg, msg, PM_REMOVE).as_bool() {
            DispatchMessageW(&m);
        }
    }
}

fn send(hwnd: HWND, msg: u32, wparam: usize) {
    post(hwnd, msg, wparam, 0);
    take(hwnd, msg);
}

/// Painted and past the permission guard.
fn ready() {
    pump();
    std::thread::sleep(std::time::Duration::from_millis(550));
}

fn end(owner: HWND, host: LayerHost<Probe>) {
    drop(host);
    // SAFETY: test window of this thread.
    unsafe { DestroyWindow(owner).unwrap() };
}

pub fn capture() {
    let (owner, host) = scene();
    for kind in [Kind::Menu, Kind::Toast] {
        let h = host.open(kind, Place::At(20.0, 20.0), (180.0, 120.0), Probe::default()).unwrap();
        pump();
        let hwnd = host.hwnd(h).unwrap();
        send(hwnd, WM_LBUTTONDOWN, 0);
        // SAFETY: plain query.
        assert_eq!(unsafe { GetCapture() }, hwnd);
        assert!(host.close(h), "the consumer acts on Down");
        send(hwnd, WM_LBUTTONUP, 0);
        // SAFETY: plain query.
        assert_eq!(unsafe { GetCapture() }, HWND::default(), "{kind:?}: the owner gets the mouse back");
        send(owner, WM_LBUTTONDOWN, 0);
        send(owner, WM_LBUTTONUP, 0);
    }
    let a = host.open(Kind::Agent, Place::TopRight(8.0), (120.0, 30.0), Probe::default()).unwrap();
    pump();
    send(host.hwnd(a).unwrap(), WM_LBUTTONDOWN, 0);
    // SAFETY: test window of this thread.
    let _ = unsafe { ShowWindow(owner, SW_HIDE) };
    pump();
    // SAFETY: plain query.
    assert_eq!(unsafe { GetCapture() }, HWND::default(), "hidden with the owner");
    end(owner, host);
}

pub fn stack() {
    let (owner, host) = scene();
    let p = host.open(Kind::Popover, Place::At(20.0, 20.0), (200.0, 150.0), Probe::default()).unwrap();
    pump();
    let m = host.open(Kind::Menu, Place::At(60.0, 60.0), (180.0, 120.0), Probe::default()).unwrap();
    pump();
    assert_eq!(host.handle(Kind::Popover), Some(p), "a menu keeps its popover");
    host.take_events();
    // SAFETY: test window of this thread.
    let _ = unsafe { SetFocus(Some(owner)) };
    pump();
    let events = host.take_events();
    assert!(events.contains(&(m, Event::Dismissed(Reason::Outside))), "{events:?}");
    assert!(events.contains(&(p, Event::Dismissed(Reason::Outside))), "{events:?}");
    end(owner, host);
}

fn inject_owner_dpi(dpi: u32) {
    super::state::TEST_OWNER_DPI.with(|c| c.set(Some(dpi)));
}

/// Logical (300, 60) of the card must come back as the same point, at any scale.
fn click_card(host: &LayerHost<Probe>, p: Handle, hwnd: HWND, scale: f64) {
    // A permission card ignores presses for its guard time after it shows.
    std::thread::sleep(std::time::Duration::from_millis(600));
    pump();
    host.take_events();
    let (px, py) = ((300.0 * scale).round() as isize, (60.0 * scale).round() as isize);
    // Posted like real input: the guard reads the message time of the queue.
    post(hwnd, WM_LBUTTONDOWN, 0, (py << 16) | px);
    pump();
    let events = host.take_events();
    assert!(
        events.iter().any(|(h, e)| *h == p
            && matches!(e, Event::Down(Button::Left, x, y) if (x - 300.0).abs() < 0.01 && (y - 60.0).abs() < 0.01)),
        "click at logical (300, 60) at scale {scale}: {events:?}"
    );
}

/// The card's size is its logical size times the owner's DPI, for each common DPI.
/// The owner's real DPI is 96 here, so the DPI is injected; production always reads it.
pub fn owner_dpi_sizes_the_card() {
    for (dpi, want) in [(96u32, (420, 118)), (120, (525, 148)), (144, (630, 177)), (192, (840, 236))] {
        let (owner, host) = scene();
        // 420 logical at 200% is 840 px: the owner must be wider than that.
        // SAFETY: test window of this thread.
        unsafe { SetWindowPos(owner, None, 0, 0, 1200, 800, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE).unwrap() };
        pump();
        inject_owner_dpi(dpi);
        let p = host.open(Kind::Permission, Place::TopCenter(8.0), (420.0, 118.0), Probe::default()).unwrap();
        ready();
        let hwnd = host.hwnd(p).unwrap();
        let r = rect(hwnd);
        assert_eq!((r.right - r.left, r.bottom - r.top), want, "card at DPI {dpi}");
        let scale = scale_for_dpi(dpi);
        assert!((host.shared.inner.borrow().scale - scale).abs() < 1e-6, "layer scale at DPI {dpi}");
        assert!(host.shared.inner.borrow().fonts.is_some(), "fonts at DPI {dpi}");
        click_card(&host, p, hwnd, scale);
        end(owner, host);
    }
}

/// A DPI change with the card open resizes it, redraws its fonts and keeps the click area right.
pub fn owner_dpi_change_resizes_open_card() {
    let (owner, host) = scene();
    inject_owner_dpi(96);
    let p = host.open(Kind::Permission, Place::TopCenter(8.0), (420.0, 118.0), Probe::default()).unwrap();
    ready();
    let hwnd = host.hwnd(p).unwrap();
    let r = rect(hwnd);
    assert_eq!((r.right - r.left, r.bottom - r.top), (420, 118), "before the change");
    inject_owner_dpi(144);
    // SAFETY: live owner; out pointer is local.
    unsafe {
        inject_owner_dpi(144);
        SendMessageW(owner, WM_DPICHANGED, Some(WPARAM(144 | (144 << 16))), Some(LPARAM(&rect(owner) as *const RECT as isize)));
    }
    ready();
    let r = rect(hwnd);
    assert_eq!((r.right - r.left, r.bottom - r.top), (630, 177), "after the change to 144");
    assert!((host.shared.inner.borrow().scale - 1.5).abs() < 1e-6);
    click_card(&host, p, hwnd, 1.5);
    end(owner, host);
}

pub fn permission() {
    let (owner, host) = scene();
    let p = host.open(Kind::Permission, Place::TopCenter(40.0), (320.0, 140.0), Probe::default()).unwrap();
    pump();
    // SAFETY: plain query.
    assert_eq!(unsafe { GetFocus() }, owner, "opening never takes focus");
    assert!(host.focus(p), "F6");
    let hwnd = host.hwnd(p).unwrap();
    // SAFETY: plain query.
    assert_eq!(unsafe { GetFocus() }, hwnd);
    host.open(Kind::Permission, Place::TopCenter(40.0), (320.0, 140.0), Probe::default()).unwrap();
    let p = host.handle(Kind::Permission).unwrap();
    host.take_events();
    let answer = || {
        send(hwnd, WM_KEYDOWN, 0x0D);
        send(hwnd, WM_KEYUP, 0x0D);
        send(hwnd, WM_KEYDOWN, 0x20);
        send(hwnd, WM_KEYUP, 0x20);
        send(hwnd, WM_CHAR, 0x20);
        send(hwnd, WM_LBUTTONDOWN, 0);
        send(hwnd, WM_LBUTTONUP, 0);
    };
    answer();
    assert_eq!(host.take_events(), vec![], "too soon");
    assert!(!host.set_alpha(p, 0), "a request is never invisible");
    ready();
    answer();
    assert_eq!(host.take_events().len(), 5);
    send(hwnd, WM_KEYDOWN, 0x1B);
    assert_eq!(host.take_events(), vec![], "answered on release");
    send(hwnd, WM_KEYUP, 0x1B);
    pump();
    assert_eq!(host.take_events(), vec![(p, Event::Dismissed(Reason::Esc))]);
    // SAFETY: plain query.
    assert_eq!(unsafe { GetFocus() }, owner, "focus returns");
    end(owner, host);
}

pub fn alt_f4() {
    let (owner, host) = scene();
    let p = host.open(Kind::Permission, Place::TopCenter(40.0), (320.0, 140.0), Probe::default()).unwrap();
    pump();
    assert!(host.focus(p));
    let hwnd = host.hwnd(p).unwrap();
    host.take_events();
    // Past the 500 ms guard, so the key reaches the card's own handling.
    ready();
    send(hwnd, WM_SYSKEYDOWN, 0x73);
    pump();
    // SAFETY: plain query on the test owner window.
    assert!(unsafe { IsWindow(Some(owner)).as_bool() }, "Alt+F4 must not close the main window");
    // The card may forward F4 as a key, but must never answer or dismiss.
    let events = host.take_events();
    assert!(
        events.iter().all(|(_, e)| matches!(e, Event::Key { vk: 0x73, .. })),
        "Alt+F4 must not emit an answer or dismiss event: {events:?}"
    );
    assert_eq!(host.handle(Kind::Permission), Some(p), "permission card stays open");
    end(owner, host);
}

pub fn stale_press() {
    let (owner, host) = scene();
    let open = || host.open(Kind::Permission, Place::TopCenter(40.0), (320.0, 140.0), Probe::default()).unwrap();
    let p = open();
    pump();
    let hwnd = host.hwnd(p).unwrap();
    let ups = || host.take_events().iter().filter(|(_, e)| matches!(e, Event::Up(..))).count();

    // Pressed on one request, released on the one that replaced it.
    ready();
    send(hwnd, WM_LBUTTONDOWN, 0);
    open();
    host.take_events();
    ready();
    send(hwnd, WM_LBUTTONUP, 0);
    assert_eq!(ups(), 0, "the press belonged to the replaced request");

    // The capture was taken away: a later stray release is not a click.
    send(hwnd, WM_LBUTTONDOWN, 0);
    // SAFETY: releases the capture of this thread.
    unsafe { ReleaseCapture().unwrap() };
    send(hwnd, WM_LBUTTONUP, 0);
    assert_eq!(ups(), 0, "the press was cancelled");

    // A whole click still works.
    send(hwnd, WM_LBUTTONDOWN, 0);
    send(hwnd, WM_LBUTTONUP, 0);
    assert_eq!(ups(), 1);

    // Space held since before: its repeats also arrive as characters.
    post(hwnd, WM_CHAR, 0x20, 1 << 30);
    take(hwnd, WM_CHAR);
    assert_eq!(host.take_events(), vec![], "held space");
    end(owner, host);
}

/// What could approve a permission request, and whether any of it got through.
fn approves(host: &LayerHost<Probe>, hwnd: HWND) -> usize {
    host.take_events();
    for vk in [0x0D, 0x09, 0x25, 0x26, 0x27, 0x28] {
        send(hwnd, WM_KEYDOWN, vk);
        send(hwnd, WM_KEYUP, vk);
    }
    send(hwnd, WM_LBUTTONDOWN, 0);
    send(hwnd, WM_LBUTTONUP, 0);
    host.take_events().len()
}

/// The guard counts from the paint of what is on screen, not from `open`.
pub fn guard_from_paint() {
    let (owner, host) = scene();
    let at = Place::TopCenter(40.0);
    let open = || host.open(Kind::Permission, at, (320.0, 140.0), Probe::default()).unwrap();
    let p = open();
    let hwnd = host.hwnd(p).unwrap();

    std::thread::sleep(std::time::Duration::from_millis(550));
    assert_eq!(approves(&host, hwnd), 0, "never painted");
    ready();
    assert_eq!(approves(&host, hwnd), 8);

    open();
    std::thread::sleep(std::time::Duration::from_millis(550));
    assert_eq!(approves(&host, hwnd), 0, "the next request is not on screen yet");

    // Typed while the request was new, handled late by a busy thread.
    pump();
    post(hwnd, WM_KEYDOWN, 0x0D, 0);
    std::thread::sleep(std::time::Duration::from_millis(550));
    host.take_events();
    take(hwnd, WM_KEYDOWN);
    assert_eq!(host.take_events(), vec![], "queued before the guard ended");

    let rearmed = |what: &str| {
        assert_eq!(approves(&host, hwnd), 0, "{what}: not repainted");
        pump();
        assert_eq!(approves(&host, hwnd), 0, "{what}: just repainted");
        ready();
        assert_eq!(approves(&host, hwnd), 8, "{what}: armed again");
    };
    ready();
    // SAFETY: test window of this thread.
    unsafe { SendMessageW(owner, WM_ACTIVATEAPP, Some(WPARAM(1)), Some(LPARAM(0))) };
    rearmed("app activated");
    // SAFETY: as above.
    unsafe { SendMessageW(owner, WM_ACTIVATE, Some(WPARAM(1)), Some(LPARAM(0))) };
    rearmed("window activated");
    // SAFETY: as above.
    unsafe {
        SetWindowPos(owner, None, 150, 130, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE).unwrap();
    }
    rearmed("moved");
    // SAFETY: as above.
    unsafe {
        let _ = ShowWindow(owner, SW_HIDE);
        let _ = ShowWindow(owner, SW_SHOWNA);
    }
    rearmed("shown again");

    // A press held across a rearm is no longer a click.
    send(hwnd, WM_LBUTTONDOWN, 0);
    // SAFETY: as above.
    unsafe { SendMessageW(owner, WM_ACTIVATEAPP, Some(WPARAM(1)), Some(LPARAM(0))) };
    ready();
    host.take_events();
    send(hwnd, WM_LBUTTONUP, 0);
    assert_eq!(host.take_events(), vec![], "press from before the rearm");
    end(owner, host);
}

pub fn activated_from_outside() {
    let (owner, host) = scene();
    // SAFETY: a second test window on this thread.
    let other = unsafe {
        let other = CreateWindowExW(
            WINDOW_EX_STYLE(0), w!("STATIC"), w!("layer-other"), WS_OVERLAPPEDWINDOW,
            200, 200, 300, 200, None, None, None, None,
        )
        .unwrap();
        let _ = ShowWindow(other, SW_SHOWNA);
        other
    };
    let p = host.open(Kind::Permission, Place::TopCenter(40.0), (320.0, 140.0), Probe::default()).unwrap();
    let hwnd = host.hwnd(p).unwrap();
    ready();
    assert_eq!(approves(&host, hwnd), 8);
    // SAFETY: test window of this thread.
    let _ = unsafe { SetFocus(Some(other)) };
    ready();
    assert!(host.focus(p));
    assert_eq!(approves(&host, hwnd), 0, "activated from a window that is not the owner");
    ready();
    assert_eq!(approves(&host, hwnd), 8, "armed again");
    // SAFETY: as above.
    unsafe { SendMessageW(hwnd, WM_ACTIVATE, Some(WPARAM(1)), Some(LPARAM(owner.0 as isize))) };
    assert_eq!(approves(&host, hwnd), 8, "from the owner nothing changes");
    end(owner, host);
    // SAFETY: as above.
    unsafe { DestroyWindow(other).unwrap() };
}

pub fn same_button() {
    let (owner, host) = scene();
    let p = host.open(Kind::Permission, Place::TopCenter(40.0), (320.0, 140.0), Probe::default()).unwrap();
    let hwnd = host.hwnd(p).unwrap();
    ready();
    let taken = || host.take_events().into_iter().map(|(_, e)| e).collect::<Vec<_>>();
    send(hwnd, WM_LBUTTONDOWN, 0);
    taken();
    send(hwnd, WM_RBUTTONDOWN, 0);
    send(hwnd, WM_RBUTTONUP, 0);
    send(hwnd, WM_MBUTTONUP, 0);
    assert_eq!(taken(), vec![], "other buttons while the left one is held");
    send(hwnd, WM_LBUTTONUP, 0);
    assert_eq!(taken(), vec![Event::Up(Button::Left, 0.0, 0.0)]);
    end(owner, host);
}

/// The consumer may drop the host from `wake`, inside a layer's procedure.
pub fn dropped_inside_layer_procedure() {
    let (owner, first) = scene();
    drop(first);
    let slot: Rc<RefCell<Option<LayerHost<Probe>>>> = Rc::default();
    let shared: Rc<RefCell<std::rc::Weak<state::Shared<Probe>>>> = Rc::default();
    let alive = Rc::new(Cell::new(usize::MAX));
    let (s, w, a) = (slot.clone(), shared.clone(), alive.clone());
    let host = LayerHost::<Probe>::new(owner, 1.0, move || {
        // Locals first: without the fix the closure itself is freed by the drop.
        let (w, a) = (w.clone(), a.clone());
        let host = s.borrow_mut().take();
        if host.is_some() {
            drop(host);
            a.set(w.borrow().strong_count());
        }
    });
    let t = host.open(Kind::Toast, Place::At(0.0, 0.0), (10.0, 10.0), Probe::default()).unwrap();
    let hwnd = host.hwnd(t).unwrap();
    *shared.borrow_mut() = Rc::downgrade(&host.shared);
    *slot.borrow_mut() = Some(host);
    send(hwnd, WM_LBUTTONDOWN, 0);
    assert_eq!(alive.get(), 1, "the layer procedure keeps its state alive");
    assert_eq!(shared.borrow().strong_count(), 0, "and lets go afterwards");
    assert_eq!(layer_windows(), 0);
    // SAFETY: test window of this thread.
    unsafe { DestroyWindow(owner).unwrap() };
}

struct Dropper {
    host: RefCell<Option<LayerHost<Probe>>>,
    shared: RefCell<std::rc::Weak<state::Shared<Probe>>>,
    alive: Cell<usize>,
}

const WM_DROP: u32 = WM_APP + 1;

// SAFETY: `data` is the `Dropper` that outlives the owner window.
unsafe extern "system" fn drop_host(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    data: usize,
) -> LRESULT {
    if msg == WM_DROP {
        let dropper = &*(data as *const Dropper);
        let host = dropper.host.borrow_mut().take();
        drop(host);
        dropper.alive.set(dropper.shared.borrow().strong_count());
    }
    DefSubclassProc(hwnd, msg, wparam, lparam)
}

/// The app may drop the host while the owner is handling a message.
pub fn dropped_inside_owner_procedure() {
    let (owner, first) = scene();
    drop(first);
    let dropper = Dropper { host: RefCell::new(None), shared: Default::default(), alive: Cell::new(0) };
    // SAFETY: removed with the window, which `dropper` outlives. Installed before the
    // host, so the host's subclass calls it from inside `DefSubclassProc`.
    unsafe {
        let _ = SetWindowSubclass(owner, Some(drop_host), 1, &dropper as *const Dropper as usize);
    }
    let host = LayerHost::<Probe>::new(owner, 1.0, || {});
    host.open(Kind::Toast, Place::At(0.0, 0.0), (10.0, 10.0), Probe::default()).unwrap();
    *dropper.shared.borrow_mut() = Rc::downgrade(&host.shared);
    *dropper.host.borrow_mut() = Some(host);
    send(owner, WM_DROP, 0);
    assert_eq!(dropper.alive.get(), 1, "the owner procedure keeps its state alive");
    assert_eq!(dropper.shared.borrow().strong_count(), 0, "and lets go afterwards");
    assert_eq!(layer_windows(), 0);
    // SAFETY: test window of this thread.
    unsafe { DestroyWindow(owner).unwrap() };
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
        inject_owner_dpi(144);
        SendMessageW(owner, WM_DPICHANGED, Some(WPARAM(144 | (144 << 16))), Some(LPARAM(&rect(owner) as *const RECT as isize)));
        pump();
        assert_eq!(rect(ph).right - rect(ph).left, 600);
        inject_owner_dpi(96);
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
