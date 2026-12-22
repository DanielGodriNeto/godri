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

    fn on_zoom(flags: u32, distance: u64) {
        let d = distance as f64;
        STATE.with(|cell| {
            let Ok(mut guard) = cell.try_borrow_mut() else { return };
            let Some(state) = guard.as_mut() else { return };
            let now_ms = state.started.elapsed().as_millis() as u64;
            if state.last_pointer_ms.is_some_and(|t| now_ms.saturating_sub(t) < 500) {
                return;
            }
            if flags & GF_BEGIN != 0 || state.zoom.is_none() {
                state.zoom = Some((d, false));
                return;
            }
            let Some((start, mut fired)) = state.zoom else { return };
            if !fired && start > 0.0 {
                let ratio = d / start;
                if ratio >= 1.25 {
                    let _ = state.proxy.send_event(crate::UserEvent::Trackpad(TrackpadGesture::PinchOut.key()));
                    fired = true;
                } else if ratio <= 0.8 {
                    let _ = state.proxy.send_event(crate::UserEvent::Trackpad(TrackpadGesture::PinchIn.key()));
                    fired = true;
                }
            }
            state.zoom = if flags & GF_END != 0 { None } else { Some((start, fired)) };
        });
    }

    unsafe extern "system" fn gestures_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if msg == WM_GESTURE {
            let handle = HGESTUREINFO(lparam.0 as *mut std::ffi::c_void);
            let mut info = GESTUREINFO::default();
            info.cbSize = std::mem::size_of::<GESTUREINFO>() as u32;
            if GetGestureInfo(handle, &mut info).is_ok() {
                let _ = CloseGestureInfoHandle(handle);
                if info.dwID == GID_ZOOM.0 {
                    on_zoom(info.dwFlags, info.ullArguments);
                }
                return LRESULT(0);
            }
        }
        let prev = STATE.with(|cell| cell.try_borrow().ok().and_then(|guard| guard.as_ref().map(|s| s.prev_proc)));
        if let Some(Some(proc)) = prev {
            CallWindowProcW(Some(proc), hwnd, msg, wparam, lparam)
        } else {
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
    }
}

#[cfg(windows)]
pub use hook::install;

#[cfg(not(windows))]
pub fn install(_window: &winit::window::Window, _proxy: winit::event_loop::EventLoopProxy<crate::UserEvent>) {}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(id: u32, x: f64, y: f64) -> Contact {
        Contact { id, x, y }
    }

    fn drive(frames: Vec<(u64, Vec<Contact>)>) -> Vec<TrackpadGesture> {
        let mut rec = TrackpadRecognizer::new();
        let mut out = Vec::new();
        for (t, contacts) in frames {
            if let Some(g) = rec.frame(t, &contacts) {
                out.push(g);
            }
        }
        out
    }

    /// Recorded-style two-finger horizontal flick (two parallel contacts, short duration).
    fn two_finger_swipe(dx: f64) -> Vec<(u64, Vec<Contact>)> {
        let xs = [0.0, 35.0, 75.0, 115.0, 140.0];
        xs.iter()
            .enumerate()
            .map(|(i, step)| {
                let x = 300.0 + step * dx.signum();
                (i as u64 * 20, vec![c(1, x, 200.0), c(2, x + 40.0, 200.0)])
            })
            .chain(std::iter::once((100, Vec::new())))
            .collect()
    }

    #[test]
    fn two_finger_horizontal_flick_left_and_right() {
        assert_eq!(drive(two_finger_swipe(1.0)), vec![TrackpadGesture::TwoRight]);
        assert_eq!(drive(two_finger_swipe(-1.0)), vec![TrackpadGesture::TwoLeft]);
    }

    #[test]
    fn three_finger_swipes_in_four_directions() {
        let swipe = |dx: f64, dy: f64| {
            let base = [(300.0, 200.0), (340.0, 200.0), (380.0, 200.0)];
            (0..=3)
                .map(|i| {
                    let f = i as f64 / 3.0;
                    let contacts = base
                        .iter()
                        .enumerate()
                        .map(|(k, (x, y))| c(k as u32 + 1, x + dx * f, y + dy * f))
                        .collect();
                    (i as u64 * 25, contacts)
                })
                .chain(std::iter::once((90, vec![
                    c(1, 300.0 + dx, 200.0 + dy),
                    c(2, 340.0 + dx, 200.0 + dy),
                ])))
                .chain(std::iter::once((110, Vec::new())))
                .collect::<Vec<_>>()
        };
        assert_eq!(drive(swipe(-120.0, 0.0)), vec![TrackpadGesture::ThreeLeft]);
        assert_eq!(drive(swipe(120.0, 0.0)), vec![TrackpadGesture::ThreeRight]);
        assert_eq!(drive(swipe(0.0, -120.0)), vec![TrackpadGesture::ThreeUp]);
        assert_eq!(drive(swipe(0.0, 120.0)), vec![TrackpadGesture::ThreeDown]);
    }

    #[test]
    fn pinch_out_and_in_zoom_once_per_pinch() {
        let pinch = |spread: [f64; 4]| {
            spread
                .iter()
                .enumerate()
                .map(|(i, &s)| (i as u64 * 30, vec![c(1, 340.0 - s / 2.0, 200.0), c(2, 340.0 + s / 2.0, 200.0)]))
                .chain(std::iter::once((120, Vec::new())))
                .collect::<Vec<_>>()
        };
        assert_eq!(drive(pinch([40.0, 70.0, 100.0, 100.0])), vec![TrackpadGesture::PinchOut]);
        assert_eq!(drive(pinch([120.0, 80.0, 50.0, 50.0])), vec![TrackpadGesture::PinchIn]);
    }

    #[test]
    fn ordinary_two_finger_vertical_scroll_never_triggers() {
        // Recorded-style vertical scroll with small horizontal and spread jitter.
        let frames = vec![
            (0, vec![c(1, 300.0, 200.0), c(2, 340.0, 200.0)]),
            (16, vec![c(1, 301.0, 208.0), c(2, 339.0, 206.0)]),
            (32, vec![c(1, 302.0, 224.0), c(2, 338.0, 222.0)]),
            (48, vec![c(1, 300.0, 244.0), c(2, 341.0, 247.0)]),
            (64, vec![c(1, 299.0, 268.0), c(2, 340.0, 271.0)]),
            (80, vec![c(1, 301.0, 296.0), c(2, 338.0, 299.0)]),
            (96, vec![c(1, 302.0, 322.0), c(2, 339.0, 326.0)]),
            (112, vec![c(1, 301.0, 350.0), c(2, 337.0, 354.0)]),
            (128, vec![c(1, 302.0, 380.0), c(2, 338.0, 384.0)]),
            (144, vec![c(1, 301.0, 410.0), c(2, 339.0, 413.0)]),
            (160, vec![c(1, 302.0, 436.0), c(2, 338.0, 439.0)]),
            (176, Vec::new()),
        ];
        assert_eq!(drive(frames), Vec::<TrackpadGesture>::new());
    }

    #[test]
    fn slow_diagonal_or_horizontal_scroll_never_triggers() {
        // Slow horizontal two-finger pan (normal horizontal scrolling, not a flick).
        let slow: Vec<_> = (0..=10)
            .map(|i| {
                let x = 300.0 + i as f64 * 14.0;
                (i as u64 * 80, vec![c(1, x, 200.0), c(2, x + 40.0, 200.0)])
            })
            .chain(std::iter::once((880, Vec::new())))
            .collect();
        assert_eq!(drive(slow), Vec::<TrackpadGesture>::new());
        // Fast diagonal scroll: vertical motion dominates, stays a scroll.
        let diagonal: Vec<_> = (0..=4)
            .map(|i| {
                let f = i as f64;
                (
                    i as u64 * 20,
                    vec![c(1, 300.0 + f * 16.0, 200.0 + f * 40.0), c(2, 340.0 + f * 16.0, 200.0 + f * 40.0)],
                )
            })
            .chain(std::iter::once((100, Vec::new())))
            .collect();
        assert_eq!(drive(diagonal), Vec::<TrackpadGesture>::new());
    }

    #[test]
    fn a_third_finger_cancels_a_pending_two_finger_swipe() {
        let frames = vec![
            (0, vec![c(1, 300.0, 200.0), c(2, 340.0, 200.0)]),
            (20, vec![c(1, 360.0, 200.0), c(2, 400.0, 200.0)]),
            (40, vec![c(1, 360.0, 200.0), c(2, 400.0, 200.0), c(3, 440.0, 200.0)]),
            (60, vec![c(1, 480.0, 200.0), c(2, 520.0, 200.0), c(3, 560.0, 200.0)]),
            (80, vec![c(1, 600.0, 200.0), c(2, 640.0, 200.0), c(3, 680.0, 200.0)]),
            (100, Vec::new()),
        ];
        assert_eq!(drive(frames), vec![TrackpadGesture::ThreeRight]);
    }

    #[test]
    fn lifting_fingers_one_by_one_does_not_fire_a_two_finger_swipe() {
        let frames = vec![
            (0, vec![c(1, 400.0, 200.0), c(2, 440.0, 200.0), c(3, 480.0, 200.0)]),
            (25, vec![c(1, 360.0, 200.0), c(2, 400.0, 200.0), c(3, 440.0, 200.0)]),
            (50, vec![c(1, 310.0, 200.0), c(2, 350.0, 200.0), c(3, 390.0, 200.0)]),
            (75, vec![c(1, 270.0, 200.0), c(2, 310.0, 200.0), c(3, 350.0, 200.0)]),
            (95, vec![c(1, 240.0, 200.0), c(2, 280.0, 200.0)]),
            (115, vec![c(1, 210.0, 200.0), c(2, 250.0, 200.0)]),
            (135, Vec::new()),
        ];
        assert_eq!(drive(frames), vec![TrackpadGesture::ThreeLeft]);
    }

    #[test]
    fn gestures_restart_after_all_fingers_lift() {
        let mut frames = two_finger_swipe(1.0);
        frames.extend(two_finger_swipe(-1.0).into_iter().map(|(t, cs)| (t + 500, cs)));
        assert_eq!(drive(frames), vec![TrackpadGesture::TwoRight, TrackpadGesture::TwoLeft]);
    }

    #[test]
    fn key_names_match_the_gesture_map() {
        for g in [
            TrackpadGesture::TwoLeft,
            TrackpadGesture::TwoRight,
            TrackpadGesture::ThreeLeft,
            TrackpadGesture::ThreeRight,
            TrackpadGesture::ThreeUp,
            TrackpadGesture::ThreeDown,
            TrackpadGesture::PinchIn,
            TrackpadGesture::PinchOut,
        ] {
            assert!(!g.key().is_empty());
        }
        assert_eq!(TrackpadGesture::TwoLeft.key(), "2L");
        assert_eq!(TrackpadGesture::PinchOut.key(), "pinch-out");
    }
}
