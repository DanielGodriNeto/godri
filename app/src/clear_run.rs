//! The edge of "clear on close": runs the WebView2 clear and waits for it with a timeout, on
//! the event-loop thread. The wait pumps window messages (WebView2 completes on this thread),
//! so it cannot stall the very call it waits for. Only the app's own WebView2 profile is
//! cleared: `view` belongs to Godri, and the call is profile-wide, not machine-wide.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use webview2_com::Microsoft::Web::WebView2::Win32::{COREWEBVIEW2_BROWSING_DATA_KINDS, ICoreWebView2Profile2, ICoreWebView2_13};
use webview2_com::ClearBrowsingDataCompletedHandler;
use windows::core::Interface;
use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE};
use wry::WebViewExtWindows;

use crate::clear_on_close::{engine_kinds, Plan};

/// Starts the profile-wide clear of `kinds`. `done` gets whether it succeeded. False when the
/// call could not even start.
fn start(view: &wry::WebView, kinds: i32, done: impl FnOnce(bool) + 'static) -> bool {
    // SAFETY: plain interface queries on the view's own WebView2 objects.
    let profile: Option<ICoreWebView2Profile2> = unsafe { view.webview().cast::<ICoreWebView2_13>().ok().and_then(|v| v.Profile().ok()).and_then(|p| p.cast().ok()) };
    let Some(profile) = profile else { return false };
    let handler = ClearBrowsingDataCompletedHandler::create(Box::new(move |result| {
        done(result.is_ok());
        Ok(())
    }));
    // SAFETY: WebView2 keeps its own reference to the handler.
    unsafe { profile.ClearBrowsingData(COREWEBVIEW2_BROWSING_DATA_KINDS(kinds), &handler) }.is_ok()
}

/// Dispatches window messages until `finished` is set or `timeout` passes.
fn pump_until(finished: &Cell<bool>, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    while !finished.get() && Instant::now() < deadline {
        let mut msg = MSG::default();
        // SAFETY: standard message pump on the thread that owns the windows.
        unsafe {
            if PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            } else {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
}

/// Clears the engine data of `plan` and waits at most `timeout`. True only when WebView2 said it
/// finished successfully (a plan with nothing for the engine is trivially finished).
pub fn clear_engine_blocking(view: &wry::WebView, plan: &Plan, timeout: Duration) -> bool {
    let kinds = engine_kinds(plan);
    if kinds == 0 {
        return true;
    }
    let finished = Rc::new(Cell::new(false));
    let succeeded = Rc::new(Cell::new(false));
    let (f, s) = (finished.clone(), succeeded.clone());
    let started = start(view, kinds, move |ok| {
        s.set(ok);
        f.set(true);
    });
    if !started {
        return false;
    }
    pump_until(&finished, timeout);
    succeeded.get()
}
