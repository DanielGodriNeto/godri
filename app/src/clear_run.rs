//! The edge of "clear on close": runs the WebView2 clear and waits for it with a timeout, on
//! the event-loop thread. The wait pumps window messages (WebView2 completes on this thread),
//! so it cannot stall the very call it waits for. Only the app's own WebView2 profile is
//! cleared: `view` belongs to Godri, and the call is profile-wide, not machine-wide.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use webview2_com::Microsoft::Web::WebView2::Win32::{COREWEBVIEW2_BROWSING_DATA_KINDS, ICoreWebView2Profile2, ICoreWebView2_13};
use webview2_com::{take_pwstr, ClearBrowsingDataCompletedHandler};
use windows::core::{Interface, PWSTR};
use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE};
use wry::WebViewExtWindows;

use crate::clear_on_close::{
    clear_extension_storage_in, engine_kinds, parse_ui_snapshot, ui_storage_restore_script, ui_storage_snapshot_script, Plan,
};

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
fn pump_until(finished: impl Fn() -> bool, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    while !finished() && Instant::now() < deadline {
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

/// The profile folder of the app's own WebView2 view (for example `...\EBWebView\Default`).
fn profile_path(view: &wry::WebView) -> Option<PathBuf> {
    // SAFETY: plain interface queries on the view's own WebView2 objects.
    let profile = unsafe { view.webview().cast::<ICoreWebView2_13>().ok()?.Profile().ok()? };
    let mut raw = PWSTR::null();
    // SAFETY: writable out-pointer, freed with `take_pwstr` below.
    unsafe { profile.ProfilePath(&mut raw) }.ok()?;
    Some(PathBuf::from(take_pwstr(raw)))
}

/// The app's WebView2 user data folder: `WEBVIEW2_USER_DATA_FOLDER` or the default next to the
/// exe (`<exe>.WebView2`). Used to check that the clear targets our profile, never another one.
fn user_data_root() -> Option<PathBuf> {
    if let Some(folder) = std::env::var_os("WEBVIEW2_USER_DATA_FOLDER") {
        return Some(PathBuf::from(folder));
    }
    let exe = std::env::current_exe().ok()?;
    let name = exe.file_name()?.to_str()?;
    Some(exe.parent()?.join(format!("{name}.WebView2")))
}

/// Reads the UI's own `localStorage` (origin `tandem.localhost`) before the profile-wide clear.
/// `None` when the UI does not answer in time.
fn snapshot_ui_storage(view: &wry::WebView, timeout: Duration) -> Option<Vec<(String, String)>> {
    let done = Arc::new(AtomicBool::new(false));
    let answer = Arc::new(Mutex::new(None::<String>));
    let (d, a) = (done.clone(), answer.clone());
    if view
        .evaluate_script_with_callback(ui_storage_snapshot_script(), move |value| {
            if let Ok(mut slot) = a.lock() {
                *slot = Some(value);
            }
            d.store(true, Ordering::SeqCst);
        })
        .is_err()
    {
        return None;
    }
    pump_until(|| done.load(Ordering::SeqCst), timeout);
    let value = answer.lock().ok()?.clone()?;
    parse_ui_snapshot(&value)
}

/// Puts the saved UI `localStorage` entries back after the clear and pumps briefly so the script
/// runs before the app exits.
fn restore_ui_storage(view: &wry::WebView, entries: &[(String, String)]) {
    let done = Arc::new(AtomicBool::new(false));
    let d = done.clone();
    let script = format!("{};true", ui_storage_restore_script(entries));
    if view.evaluate_script_with_callback(&script, move |_| d.store(true, Ordering::SeqCst)).is_ok() {
        pump_until(|| done.load(Ordering::SeqCst), Duration::from_millis(300));
    }
}

/// Clears the engine data of `plan` and waits at most `timeout`. True only when WebView2 said it
/// finished successfully and, when planned, extension storage was removed. The UI origin
/// (`tandem.localhost`) is kept: its `localStorage` is snapshotted before a site-data clear and
/// restored after it. A plan with nothing to clear is trivially finished.
pub fn clear_engine_blocking(view: &wry::WebView, plan: &Plan, timeout: Duration) -> bool {
    let started_at = Instant::now();
    let kinds = engine_kinds(plan);
    if kinds != 0 {
        let saved = if plan.site_data {
            snapshot_ui_storage(view, timeout.min(Duration::from_millis(500)))
        } else {
            None
        };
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
        let remaining = timeout.saturating_sub(started_at.elapsed());
        pump_until(|| finished.get(), remaining);
        if !succeeded.get() {
            return false;
        }
        if let Some(entries) = saved {
            restore_ui_storage(view, &entries);
        }
    }
    if plan.extensions {
        let Some(profile) = profile_path(view) else { return false };
        let Some(root) = user_data_root() else { return false };
        if !clear_extension_storage_in(&profile, &root) {
            return false;
        }
    }
    true
}
