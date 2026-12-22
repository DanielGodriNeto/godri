//! Trackpad gestures (Windows Precision Touchpad): two/three-finger swipes and pinch.
//!
//! The recognizer is pure and works on contact frames (timestamp in milliseconds plus the
//! active contacts), so recorded sequences can be replayed in tests. Normal two-finger
//! scrolling is never captured: vertical or slow/diagonal two-finger pans are ignored, and a
//! two-finger swipe is only a short horizontal flick.

/// One recognized trackpad gesture. `key` is the pattern used in `settings.gestureMap`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackpadGesture {
    TwoLeft,
    TwoRight,
    ThreeLeft,
    ThreeRight,
    ThreeUp,
    ThreeDown,
    PinchIn,
    PinchOut,
}

impl TrackpadGesture {
    pub fn key(self) -> &'static str {
        match self {
            Self::TwoLeft => "2L",
            Self::TwoRight => "2R",
            Self::ThreeLeft => "3L",
            Self::ThreeRight => "3R",
            Self::ThreeUp => "3U",
            Self::ThreeDown => "3D",
            Self::PinchIn => "pinch-in",
            Self::PinchOut => "pinch-out",
        }
    }
}

/// One finger contact in a touchpad frame. Coordinates are linear units (touchpad/pixel space).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contact {
    pub id: u32,
    pub x: f64,
    pub y: f64,
}

/// Smallest centroid travel, in contact units, that counts as a swipe.
const TWO_SWIPE_MIN: f64 = 80.0;
const THREE_SWIPE_MIN: f64 = 80.0;
/// A two-finger swipe must be a short flick; slower motion is ordinary scrolling.
const TWO_SWIPE_MAX_MS: u64 = 450;
const THREE_SWIPE_MAX_MS: u64 = 800;
/// Horizontal dominance required for a two-finger swipe (scrolling is mostly vertical).
const TWO_HORIZONTAL_RATIO: f64 = 1.8;
const THREE_AXIS_RATIO: f64 = 1.2;
/// Pinch: minimum initial separation and relative spread change, and spread change must
/// dominate centroid travel so a parallel swipe is never taken for a pinch.
const PINCH_MIN_SPREAD: f64 = 20.0;
const PINCH_MIN_CHANGE: f64 = 0.28;
const PINCH_DOMINANCE: f64 = 1.5;

struct Session {
    fingers: usize,
    start_ms: u64,
    last_ms: u64,
    start_centroid: (f64, f64),
    last_centroid: (f64, f64),
    start_spread: f64,
    last_spread: f64,
    fired: bool,
}

impl Session {
    fn start(fingers: usize, time_ms: u64, contacts: &[Contact]) -> Self {
        let centroid = centroid(contacts);
        let spread = spread(contacts);
        Self {
            fingers,
            start_ms: time_ms,
            last_ms: time_ms,
            start_centroid: centroid,
            last_centroid: centroid,
            start_spread: spread,
            last_spread: spread,
            fired: false,
        }
    }

    fn update(&mut self, time_ms: u64, contacts: &[Contact]) {
        self.last_ms = time_ms;
        self.last_centroid = centroid(contacts);
        self.last_spread = spread(contacts);
    }

    fn pinch(&self) -> Option<TrackpadGesture> {
        if self.fingers != 2 || self.start_spread < PINCH_MIN_SPREAD {
            return None;
        }
        let delta = self.last_spread - self.start_spread;
        let change = delta.abs() / self.start_spread;
        let move_dist = distance(self.start_centroid, self.last_centroid);
        if change < PINCH_MIN_CHANGE || delta.abs() < PINCH_DOMINANCE * move_dist {
            return None;
        }
        Some(if delta > 0.0 { TrackpadGesture::PinchOut } else { TrackpadGesture::PinchIn })
    }

    fn swipe(&self) -> Option<TrackpadGesture> {
        let duration = self.last_ms.saturating_sub(self.start_ms);
        let dx = self.last_centroid.0 - self.start_centroid.0;
        let dy = self.last_centroid.1 - self.start_centroid.1;
        match self.fingers {
            2 => {
                if duration > TWO_SWIPE_MAX_MS
                    || dx.abs() < TWO_SWIPE_MIN
                    || dx.abs() < TWO_HORIZONTAL_RATIO * dy.abs()
                {
                    return None;
                }
                Some(if dx < 0.0 { TrackpadGesture::TwoLeft } else { TrackpadGesture::TwoRight })
            }
            3 => {
                let (ax, ay) = (dx.abs(), dy.abs());
                let (major, minor) = if ax >= ay { (ax, ay) } else { (ay, ax) };
                if duration > THREE_SWIPE_MAX_MS || major < THREE_SWIPE_MIN || major < THREE_AXIS_RATIO * minor {
                    return None;
                }
                Some(if ax >= ay {
                    if dx < 0.0 { TrackpadGesture::ThreeLeft } else { TrackpadGesture::ThreeRight }
                } else if dy < 0.0 {
                    TrackpadGesture::ThreeUp
                } else {
                    TrackpadGesture::ThreeDown
                })
            }
            _ => None,
        }
    }
}

fn centroid(contacts: &[Contact]) -> (f64, f64) {
    let n = contacts.len().max(1) as f64;
    let (sx, sy) = contacts.iter().fold((0.0, 0.0), |(sx, sy), c| (sx + c.x, sy + c.y));
    (sx / n, sy / n)
}

fn distance(a: (f64, f64), b: (f64, f64)) -> f64 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

fn spread(contacts: &[Contact]) -> f64 {
    if contacts.len() < 2 {
        return 0.0;
    }
    let mut sum = 0.0;
    let mut count = 0usize;
    for i in 0..contacts.len() {
        for j in (i + 1)..contacts.len() {
            sum += distance((contacts[i].x, contacts[i].y), (contacts[j].x, contacts[j].y));
            count += 1;
        }
    }
    if count == 0 { 0.0 } else { sum / count as f64 }
}

/// State machine that turns contact frames into at most one gesture per movement.
#[derive(Default)]
pub struct TrackpadRecognizer {
    session: Option<Session>,
    suppress: bool,
}

impl TrackpadRecognizer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Feeds one frame at `time_ms`. Returns a gesture when one is committed.
    pub fn frame(&mut self, time_ms: u64, contacts: &[Contact]) -> Option<TrackpadGesture> {
        let n = contacts.len();
        if n == 0 {
            self.suppress = false;
            let mut session = self.session.take();
            return session.as_mut().and_then(finish);
        }
        if self.suppress {
            return None;
        }
        if n < 2 {
            let mut session = self.session.take();
            if let Some(s) = session.as_mut() {
                self.suppress = true;
            }
            return session.as_mut().and_then(finish);
        }
        if n > 3 {
            self.session = None;
            self.suppress = true;
            return None;
        }
        if self.session.as_ref().is_some_and(|s| n > s.fingers) {
            // A new finger joined a two-finger motion: treat it as a fresh three-finger gesture.
            self.session = Some(Session::start(n, time_ms, contacts));
            return None;
        }
        if let Some(s) = &mut self.session {
            if n < s.fingers {
                let mut session = self.session.take();
                self.suppress = true;
                return session.as_mut().and_then(finish);
            }
            s.update(time_ms, contacts);
            if !s.fired {
                if let Some(g) = s.pinch() {
                    s.fired = true;
                    return Some(g);
                }
            }
            None
        } else {
            self.session = Some(Session::start(n, time_ms, contacts));
            None
        }
    }
}

fn finish(session: &mut Session) -> Option<TrackpadGesture> {
    if session.fired {
        return None;
    }
    session.swipe()
}

#[cfg(windows)]
mod hook {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::time::Instant;
    use winit::event_loop::EventLoopProxy;
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use winit::window::Window;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::Input::Pointer::{
        GetPointerFrameInfo, POINTER_FLAG_DOWN, POINTER_FLAG_INCONTACT, POINTER_FLAG_UP, POINTER_INFO,
    };
    use windows::Win32::UI::Input::Touch::{CloseGestureInfoHandle, GetGestureInfo, GESTUREINFO, HGESTUREINFO, GID_ZOOM};
    use windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, CallWindowProcW, DefWindowProcW, SetWindowLongPtrW, SetWindowsHookExW, CWPSTRUCT, GF_BEGIN, GF_END,
        GWLP_WNDPROC, HC_ACTION, HHOOK, PT_TOUCHPAD, WH_CALLWNDPROC, WM_GESTURE, WM_POINTERDOWN, WM_POINTERUPDATE,
        WM_POINTERUP, WNDPROC,
    };

    struct HookState {
        proxy: EventLoopProxy<crate::UserEvent>,
        recognizer: TrackpadRecognizer,
        contacts: HashMap<u32, (f64, f64)>,
        started: Instant,
        last_pointer_ms: Option<u64>,
        zoom: Option<(f64, bool)>,
        prev_proc: WNDPROC,
        _hook: Option<HHOOK>,
    }

    thread_local! {
        static STATE: RefCell<Option<HookState>> = const { RefCell::new(None) };
    }

    /// Installs the Windows trackpad observer on the UI thread: a read-only WH_CALLWNDPROC hook
    /// sees WM_POINTER frames on the main window and its child views without consuming scroll,
    /// and a main-window subclass handles WM_GESTURE GID_ZOOM for drivers that use it.
    pub fn install(window: &Window, proxy: EventLoopProxy<crate::UserEvent>) {
        let Ok(handle) = window.window_handle() else { return };
        let RawWindowHandle::Win32(h) = handle.as_raw() else { return };
        let hwnd = HWND(h.hwnd.get() as *mut std::ffi::c_void);
        let hook = unsafe { SetWindowsHookExW(WH_CALLWNDPROC, Some(hook_proc), None, GetCurrentThreadId()) }.ok();
        let prev = unsafe { SetWindowLongPtrW(hwnd, GWLP_WNDPROC, gestures_proc as usize as isize) };
        let prev_proc: WNDPROC = if prev == 0 {
            None
        } else {
            // SAFETY: previous WNDPROC value returned by SetWindowLongPtrW, same representation.
            unsafe { std::mem::transmute::<isize, WNDPROC>(prev) }
        };
        STATE.with(|cell| {
            *cell.borrow_mut() = Some(HookState {
                proxy,
                recognizer: TrackpadRecognizer::new(),
                contacts: HashMap::new(),
                started: Instant::now(),
                last_pointer_ms: None,
                zoom: None,
                prev_proc,
                _hook: hook,
            });
        });
    }

    unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code == HC_ACTION as i32 {
            let cwp = &*(lparam.0 as *const CWPSTRUCT);
            if matches!(cwp.message, WM_POINTERDOWN | WM_POINTERUPDATE | WM_POINTERUP) {
                on_pointer_message(cwp.wParam);
            }
        }
        CallNextHookEx(None, code, wparam, lparam)
    }

    fn on_pointer_message(wparam: WPARAM) {
        let pointer_id = (wparam.0 & 0xFFFF) as u32;
        if pointer_id == 0 {
            return;
        }
        let mut count = 0u32;
        // SAFETY: pointer id from WM_POINTER; first call asks for the frame pointer count.
        let _ = unsafe { GetPointerFrameInfo(pointer_id, &mut count, None) };
        if count == 0 || count > 64 {
            return;
        }
        let mut infos = vec![POINTER_INFO::default(); count as usize];
        // SAFETY: `infos` has `count` entries and GetPointerFrameInfo fills at most that many.
        if unsafe { GetPointerFrameInfo(pointer_id, &mut count, Some(infos.as_mut_ptr())) }.is_err() {
            return;
        }
        infos.truncate(count as usize);
        if !infos.iter().any(|info| info.pointerType == PT_TOUCHPAD) {
            return;
        }
        STATE.with(|cell| {
            let Ok(mut guard) = cell.try_borrow_mut() else { return };
            let Some(state) = guard.as_mut() else { return };
            for info in &infos {
                if info.pointerType != PT_TOUCHPAD {
                    continue;
                }
                if info.pointerFlags.contains(POINTER_FLAG_UP) {
                    state.contacts.remove(&info.pointerId);
                } else if info.pointerFlags.contains(POINTER_FLAG_DOWN)
                    || info.pointerFlags.contains(POINTER_FLAG_INCONTACT)
                {
                    state.contacts.insert(
                        info.pointerId,
                        (info.ptPixelLocation.x as f64, info.ptPixelLocation.y as f64),
                    );
                }
            }
            let now_ms = state.started.elapsed().as_millis() as u64;
            state.last_pointer_ms = Some(now_ms);
            let mut contacts: Vec<Contact> = state
                .contacts
                .iter()
                .map(|(&id, &(x, y))| Contact { id, x, y })
                .collect();
            contacts.sort_by_key(|c| c.id);
            if let Some(gesture) = state.recognizer.frame(now_ms, &contacts) {
                let _ = state.proxy.send_event(crate::UserEvent::Trackpad(gesture.key()));
            }
        });
    }

