//! WebView2 features wry does not wrap: page capture, tab audio and key events. Every
//! function takes the wry view and goes through its raw WebView2 objects.

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2, ICoreWebView2_11, ICoreWebView2_12, ICoreWebView2_16, ICoreWebView2_22, ICoreWebView2Environment6, COREWEBVIEW2_PRINT_ORIENTATION_LANDSCAPE, COREWEBVIEW2_PRINT_ORIENTATION_PORTRAIT, ICoreWebView2_2, ICoreWebView2_3, ICoreWebView2_7, ICoreWebView2_8, ICoreWebView2Deferral, ICoreWebView2PrintSettings, COREWEBVIEW2_PRINT_DIALOG_KIND_BROWSER, ICoreWebView2ContextMenuItem, ICoreWebView2ContextMenuRequestedEventArgs, ICoreWebView2ContextMenuTarget, ICoreWebView2WebResourceRequestedEventArgs,
    ICoreWebView2Environment9, ICoreWebView2WebResourceResponse, COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_COMMAND, COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SEPARATOR, COREWEBVIEW2_WEB_RESOURCE_CONTEXT, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT,
    COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA,
    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST, ICoreWebView2Settings2, ICoreWebView2Settings4, COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_JPEG, COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
    COREWEBVIEW2_KEY_EVENT_KIND, COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN, COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN,
};
use webview2_com::{take_pwstr, AddScriptToExecuteOnDocumentCreatedCompletedHandler, DOMContentLoadedEventHandler, ExecuteScriptCompletedHandler, NavigationCompletedEventHandler, PrintToPdfCompletedHandler, ContextMenuRequestedEventHandler, CustomItemSelectedEventHandler, NavigationStartingEventHandler, WebResourceRequestedEventHandler, AcceleratorKeyPressedEventHandler, CallDevToolsProtocolMethodCompletedHandler, CapturePreviewCompletedHandler, FocusChangedEventHandler, IsDocumentPlayingAudioChangedEventHandler, TrySuspendCompletedHandler, StatusBarTextChangedEventHandler, WebMessageReceivedEventHandler, PermissionRequestedEventHandler};
use windows::core::{w, Interface, BOOL, HSTRING, PWSTR};
use windows::Win32::System::Com::{IStream, STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VIRTUAL_KEY, VK_CONTROL, VK_MENU, VK_SHIFT};
use windows::Win32::UI::Shell::SHCreateMemStream;
use wry::WebViewExtWindows;

use crate::blocker::Load;
use crate::page_menu::{self, Action, Goal, Placement, Slot, Target};

/// Largest capture accepted, in bytes.
const MAX_CAPTURE: u64 = 16 * 1024 * 1024;

/// Takes a picture of the visible page. `done` gets the image bytes, or `None`
/// when the capture failed. Runs on the event-loop thread. False when the
/// capture could not even start.
pub fn capture(view: &wry::WebView, png: bool, done: Box<dyn FnOnce(Option<Vec<u8>>)>) -> bool {
    // SAFETY: SHCreateMemStream(None) makes an empty, growable in-memory stream.
    let Some(stream) = (unsafe { SHCreateMemStream(None) }) else { return false };
    let format = if png { COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG } else { COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_JPEG };
    let reader = stream.clone();
    let handler = CapturePreviewCompletedHandler::create(Box::new(move |result| {
        done(result.ok().and_then(|()| read_all(&reader)));
        Ok(())
    }));
    // SAFETY: the stream and handler outlive the call; WebView2 holds its own references.
    unsafe { view.webview().CapturePreview(format, &stream, &handler) }.is_ok()
}

/// Tallest full-page capture, in CSS pixels; longer pages are cut here.
const MAX_FULL_HEIGHT: f64 = 16_000.0;
/// Widest full-page capture, in CSS pixels.
const MAX_FULL_WIDTH: f64 = 8_000.0;

/// Most pixels a full-page picture may have (about 128 MB of raw RGBA).
const MAX_FULL_PIXELS: f64 = 32_000_000.0;
/// Room above the base64 size of a capture for the JSON around it.
const REPLY_SLACK: usize = 4096;

/// What to capture for the whole page: CSS size and the clip scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FullPage {
    pub width: f64,
    pub height: f64,
    pub scale: f64,
}

/// The size of the whole page from a `Page.getLayoutMetrics` reply, capped.
/// The scale drops below 1 when the picture, at the screen's pixel ratio,
/// would have more than `MAX_FULL_PIXELS`.
pub fn full_page_size(metrics_json: &str) -> Option<FullPage> {
    let value: serde_json::Value = serde_json::from_str(metrics_json).ok()?;
    let size = value.get("cssContentSize")?;
    let (w, h) = (size.get("width")?.as_f64()?, size.get("height")?.as_f64()?);
    if !(w >= 1.0 && h >= 1.0) {
        return None;
    }
    let (width, height) = (w.min(MAX_FULL_WIDTH).ceil(), h.min(MAX_FULL_HEIGHT).ceil());
    let ratio = value
        .get("contentSize")
        .and_then(|d| d.get("width"))
        .and_then(serde_json::Value::as_f64)
        .map_or(1.0, |device| (device / w).clamp(1.0, 4.0));
    let pixels = width * height * ratio * ratio;
    let scale = if pixels > MAX_FULL_PIXELS { (MAX_FULL_PIXELS / pixels).sqrt() } else { 1.0 };
    Some(FullPage { width, height, scale })
}

/// The `Page.captureScreenshot` parameters for a whole page.
pub fn full_page_params(page: FullPage) -> String {
    serde_json::json!({
        "format": "png",
        "captureBeyondViewport": true,
        "fromSurface": true,
        "clip": { "x": 0, "y": 0, "width": page.width, "height": page.height, "scale": page.scale }
    })
    .to_string()
}

/// Longest reply worth parsing: the base64 of `MAX_CAPTURE` bytes plus the JSON around it.
fn max_reply_len() -> usize {
    (MAX_CAPTURE as usize) / 3 * 4 + REPLY_SLACK
}

/// The PNG bytes inside a `Page.captureScreenshot` reply.
pub fn screenshot_bytes(reply_json: &str) -> Option<Vec<u8>> {
    if reply_json.len() > max_reply_len() {
        return None;
    }
    let value: serde_json::Value = serde_json::from_str(reply_json).ok()?;
    let bytes = crate::capture::decode_base64(value.get("data")?.as_str()?)?;
    (bytes.len() as u64 <= MAX_CAPTURE && crate::capture::is_png(&bytes)).then_some(bytes)
}

/// Takes a picture of the whole page, below the fold too, through the DevTools
/// protocol. Same contract as [`capture`].
pub fn capture_full(view: &wry::WebView, done: Box<dyn FnOnce(Option<Vec<u8>>)>) -> bool {
    let core = view.webview();
    let shot_core = core.clone();
    let metrics = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |result, json| {
        let Some(page) = result.ok().and_then(|()| full_page_size(&json)) else {
            done(None);
            return Ok(());
        };
        let finish = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |result, json| {
            done(result.ok().and_then(|()| screenshot_bytes(&json)));
            Ok(())
        }));
        let params = HSTRING::from(full_page_params(page));
        // SAFETY: strings and handler outlive the call; WebView2 keeps its own references.
        let _ = unsafe { shot_core.CallDevToolsProtocolMethod(w!("Page.captureScreenshot"), &params, &finish) };
        Ok(())
    }));
    // SAFETY: as above.
    unsafe { core.CallDevToolsProtocolMethod(w!("Page.getLayoutMetrics"), w!("{}"), &metrics) }.is_ok()
}

/// Everything in `stream`, from the start; `None` when empty or too large.
fn read_all(stream: &IStream) -> Option<Vec<u8>> {
    // SAFETY: plain COM calls on a stream we own; `buffer` is as long as the size we pass.
    unsafe {
        let mut stat = STATSTG::default();
        stream.Stat(&mut stat, STATFLAG_NONAME).ok()?;
        if stat.cbSize == 0 || stat.cbSize > MAX_CAPTURE {
            return None;
        }
        stream.Seek(0, STREAM_SEEK_SET, None).ok()?;
        let mut buffer = vec![0u8; stat.cbSize as usize];
        let mut read = 0u32;
        let size = u32::try_from(buffer.len()).ok()?;
        stream.Read(buffer.as_mut_ptr() as *mut c_void, size, Some(&mut read)).ok().ok()?;
        buffer.truncate(read as usize);
        Some(buffer)
    }
}

fn audio_view(view: &wry::WebView) -> Option<ICoreWebView2_8> {
    view.webview().cast::<ICoreWebView2_8>().ok()
}

/// Whether the page has an entry to go back to and one to go forward to. Both true when
/// WebView2 does not answer, so the buttons never lock a working page.
pub fn history_flags(view: &wry::WebView) -> (bool, bool) {
    let core = view.webview();
    let (mut back, mut forward) = (BOOL(0), BOOL(0));
    // SAFETY: both flags are valid out pointers for the calls.
    let asked = unsafe { core.CanGoBack(&mut back).and(core.CanGoForward(&mut forward)) };
    if asked.is_err() { (true, true) } else { (back.as_bool(), forward.as_bool()) }
}

/// Asks WebView2 to freeze a hidden page. It may refuse (for example during a download).
pub fn try_suspend(view: &wry::WebView) {
    let Ok(core) = view.webview().cast::<ICoreWebView2_3>() else { return };
    let handler = TrySuspendCompletedHandler::create(Box::new(|_, _| Ok(())));
    // SAFETY: the view is live; WebView2 keeps its own reference to the handler.
    let _ = unsafe { core.TrySuspend(&handler) };
}

/// The memory target for a view: Low while it is out of sight, Normal while it is shown.
pub fn memory_level(visible: bool) -> wry::MemoryUsageLevel {
    if visible { wry::MemoryUsageLevel::Normal } else { wry::MemoryUsageLevel::Low }
}

/// Tells WebView2 to trim the working set of a view that is out of sight (and to stop trimming
/// when it comes back). Unlike `try_suspend` the page keeps running; it may refuse on old runtimes.
pub fn apply_memory_level(view: &wry::WebView, visible: bool) {
    let _ = view.set_memory_usage_level(memory_level(visible));
}

/// Wakes a suspended page; showing the view does this on its own.
pub fn resume(view: &wry::WebView) {
    if let Ok(core) = view.webview().cast::<ICoreWebView2_3>() {
        // SAFETY: plain call on a live view.
        let _ = unsafe { core.Resume() };
    }
}

/// True while the page is producing sound (even when muted).
pub fn playing_audio(view: &wry::WebView) -> bool {
    let Some(core) = audio_view(view) else { return false };
    let mut flag = BOOL(0);
    // SAFETY: `flag` is a valid out pointer for the call.
    unsafe { core.IsDocumentPlayingAudio(&mut flag) }.is_ok() && flag.as_bool()
}

/// True while the page is muted.
pub fn is_muted(view: &wry::WebView) -> bool {
    let Some(core) = audio_view(view) else { return false };
    let mut flag = BOOL(0);
    // SAFETY: `flag` is a valid out pointer for the call.
    unsafe { core.IsMuted(&mut flag) }.is_ok() && flag.as_bool()
}

/// Mutes or unmutes the page's sound.
pub fn set_muted(view: &wry::WebView, muted: bool) {
    if let Some(core) = audio_view(view) {
        // SAFETY: plain property set on a live view.
        let _ = unsafe { core.SetIsMuted(muted) };
    }
}

/// Calls `changed` with the status text (the link under the mouse; empty when none) every time
/// it changes.
pub fn on_status_text(view: &wry::WebView, changed: impl Fn(String) + 'static) {
    let Ok(core) = view.webview().cast::<ICoreWebView2_12>() else { return };
    let handler = StatusBarTextChangedEventHandler::create(Box::new(move |sender, _| {
        let Some(core) = sender.and_then(|s| s.cast::<ICoreWebView2_12>().ok()) else { return Ok(()) };
        let mut raw = PWSTR::null();
        // SAFETY: `raw` is a valid out pointer; take_pwstr frees the string WebView2 allocated.
        let text = unsafe { core.StatusBarText(&mut raw) }.ok().map(|()| take_pwstr(raw)).unwrap_or_default();
        changed(text);
        Ok(())
    }));
    let mut token = 0i64;
    // SAFETY: the handler is reference counted by WebView2 for the life of the view.
    let _ = unsafe { core.add_StatusBarTextChanged(&handler, &mut token) };
}

/// Calls `changed` whenever the page starts or stops making sound.
pub fn on_audio_change(view: &wry::WebView, changed: impl Fn() + 'static) {
    let Some(core) = audio_view(view) else { return };
    let handler = IsDocumentPlayingAudioChangedEventHandler::create(Box::new(move |_, _| {
        changed();
        Ok(())
    }));
    let mut token = 0i64;
    // SAFETY: the handler is reference counted by WebView2 for the life of the view.
    let _ = unsafe { core.add_IsDocumentPlayingAudioChanged(&handler, &mut token) };
}

/// Calls `pressed` with the key code and modifiers for every key-down the
/// page is about to receive; `pressed` returns true to keep the page from
/// seeing it. Runs on the event-loop thread.
pub fn on_key_down(view: &wry::WebView, pressed: impl Fn(u32, bool, bool, bool) -> bool + 'static) {
    let handler = AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else { return Ok(()) };
        let mut kind = COREWEBVIEW2_KEY_EVENT_KIND(0);
        let mut vk = 0u32;
        // SAFETY: plain out-parameter reads on the event args WebView2 passed in.
        unsafe {
            args.KeyEventKind(&mut kind)?;
            args.VirtualKey(&mut vk)?;
        }
        let down = kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN || kind == COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN;
        if down && pressed(vk, held(VK_CONTROL), held(VK_SHIFT), held(VK_MENU)) {
            // SAFETY: the event args are valid for the duration of the callback.
            unsafe { args.SetHandled(true)? };
        }
        Ok(())
    }));
    let mut token = 0i64;
    // SAFETY: the handler is reference counted by WebView2 for the life of the view.
    let _ = unsafe { view.controller().add_AcceleratorKeyPressed(&handler, &mut token) };
}

/// Calls `got` whenever the view takes the keyboard focus (a click inside the
/// page does it). Runs on the event-loop thread.
pub fn on_got_focus(view: &wry::WebView, got: impl Fn() + 'static) {
    let handler = FocusChangedEventHandler::create(Box::new(move |_, _| {
        got();
        Ok(())
    }));
    let mut token = 0i64;
    // SAFETY: the handler is reference counted by WebView2 for the life of the view.
    let _ = unsafe { view.controller().add_GotFocus(&handler, &mut token) };
}

/// What a desktop Chrome user agent says about the platform, and what a phone says.
const DESKTOP_PLATFORM: &str = "(Windows NT 10.0; Win64; x64)";
const PHONE_PLATFORM: &str = "(Linux; Android 14; Pixel 8)";

/// The phone version of a desktop user agent: Android platform, "Mobile" before Safari.
/// `None` when the text is not a Chrome user agent of the expected shape.
pub fn phone_user_agent(desktop: &str) -> Option<String> {
    if !desktop.contains(DESKTOP_PLATFORM) || !desktop.contains(" Safari/") {
        return None;
    }
    Some(desktop.replacen(DESKTOP_PLATFORM, PHONE_PLATFORM, 1).replacen(" Safari/", " Mobile Safari/", 1))
}

/// The desktop version of a user agent made by `phone_user_agent`.
pub fn desktop_user_agent(phone: &str) -> Option<String> {
    if !phone.contains(PHONE_PLATFORM) {
        return None;
    }
    Some(phone.replacen(PHONE_PLATFORM, DESKTOP_PLATFORM, 1).replacen(" Mobile Safari/", " Safari/", 1))
}

/// Makes the page see a phone (or the desktop again). The page must reload to
/// notice. False when the view cannot change its user agent.
pub fn set_mobile(view: &wry::WebView, mobile: bool) -> bool {
    let Ok(settings) = unsafe { view.webview().Settings() }.and_then(|s| s.cast::<ICoreWebView2Settings2>()) else { return false };
    let mut raw = PWSTR::null();
    // SAFETY: `raw` is a valid out pointer; take_pwstr frees the string WebView2 allocated.
    let current = unsafe { settings.UserAgent(&mut raw) }.ok().map(|()| take_pwstr(raw));
    let Some(current) = current else { return false };
    let wanted = if mobile { phone_user_agent(&current) } else { desktop_user_agent(&current) };
    let Some(wanted) = wanted else { return !mobile };
    // SAFETY: plain property set on a live view.
    unsafe { settings.SetUserAgent(&HSTRING::from(wanted)) }.is_ok()
}

/// Maps WebView2's resource context to ours.
pub fn context_of(raw: COREWEBVIEW2_WEB_RESOURCE_CONTEXT) -> Load {
    use crate::blocker::Kind;
    let kind = match raw {
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT => return Load::Document,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT => Kind::Script,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET => Kind::Style,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE => Kind::Image,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA => Kind::Media,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT => Kind::Font,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST | COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH => Kind::Xhr,
        _ => Kind::Other,
    };
    Load::Resource(kind)
}

/// Adds and removes the WebView2 request filter as blocking turns on and off. Only a view with
/// the filter attached sees `WebResourceRequested` events (and WebView2's Service Worker static
/// routing bug is avoided while the filter is off).
pub struct RequestFilter {
    core: ICoreWebView2,
    attached: std::cell::Cell<bool>,
    is_active: std::rc::Rc<dyn Fn() -> bool>,
}

impl RequestFilter {
    /// Re-evaluates whether the filter must be attached. Uses the source-kind API when the
    /// runtime has `ICoreWebView2_22` (covers OOPIFs, shared and service workers), else the
    /// original filter call.
    pub fn sync(&self) {
        let wanted = (self.is_active)();
        if wanted == self.attached.get() {
            return;
        }
        let changed = if wanted {
            if let Ok(core22) = self.core.cast::<ICoreWebView2_22>() {
                // SAFETY: the filter targets a live view on the event-loop thread.
                unsafe { core22.AddWebResourceRequestedFilterWithRequestSourceKinds(w!("*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL, COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL) }.is_ok()
            } else {
                // SAFETY: as above; older runtimes only have the original filter call.
                unsafe { self.core.AddWebResourceRequestedFilter(w!("*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL) }.is_ok()
            }
        } else if let Ok(core22) = self.core.cast::<ICoreWebView2_22>() {
            // SAFETY: as above.
            unsafe { core22.RemoveWebResourceRequestedFilterWithRequestSourceKinds(w!("*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL, COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL) }.is_ok()
        } else {
            // SAFETY: as above.
            unsafe { self.core.RemoveWebResourceRequestedFilter(w!("*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL) }.is_ok()
        };
        if changed {
            self.attached.set(wanted);
        }
    }
}

/// Reuses one value per view so repeated decisions (for example every blocked request) do not
/// repeat the COM factory call. Errors are never cached.
fn cached<T: Clone, E>(slot: &std::cell::RefCell<Option<T>>, make: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
    let existing = slot.borrow().as_ref().cloned();
    if let Some(value) = existing {
        return Ok(value);
    }
    let value = make()?;
    *slot.borrow_mut() = Some(value.clone());
    Ok(value)
}

/// Asks `decide(uri, context)` about every request the page makes while `is_active()` is true;
/// the filter is attached only then, and removed again when it turns false. When `decide` says
/// true the request is answered with an empty 403 and never reaches the network. Runs on the
/// event-loop thread. `None` when the view cannot filter requests.
pub fn on_requests(
    view: &wry::WebView,
    is_active: impl Fn() -> bool + 'static,
    decide: impl Fn(&str, Load) -> bool + 'static,
) -> Option<std::rc::Rc<RequestFilter>> {
    let core = view.webview();
    let Ok(environment) = core.cast::<ICoreWebView2_2>().and_then(|c| unsafe { c.Environment() }) else { return None };
    let active: std::rc::Rc<dyn Fn() -> bool> = std::rc::Rc::new(is_active);
    let handler_active = active.clone();
    let blocked: std::rc::Rc<std::cell::RefCell<Option<ICoreWebView2WebResourceResponse>>> =
        std::rc::Rc::new(std::cell::RefCell::new(None));
    let handler_blocked = blocked.clone();
    let handler = WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
        if !handler_active() {
            return Ok(());
        }
        let Some(args) = args else { return Ok(()) };
        let mut raw = COREWEBVIEW2_WEB_RESOURCE_CONTEXT(0);
        let mut uri = PWSTR::null();
        // SAFETY: out-parameter reads on the event args WebView2 passed in; take_pwstr frees the string.
        let uri = unsafe {
            args.ResourceContext(&mut raw)?;
            args.Request()?.Uri(&mut uri)?;
            take_pwstr(uri)
        };
        if decide(&uri, context_of(raw)) {
            // SAFETY: the response is built from constants and handed to WebView2.
            let response = cached(&handler_blocked, || unsafe { environment.CreateWebResourceResponse(None, 403, w!("Blocked"), w!("")) })?;
            unsafe { args.SetResponse(&response)? };
        }
        Ok(())
    }));
    let mut token = 0i64;
    // SAFETY: the handler is reference counted by WebView2 for the life of the view.
    if unsafe { core.add_WebResourceRequested(&handler, &mut token) }.is_err() {
        return None;
    }
    let filter = std::rc::Rc::new(RequestFilter { core: core.clone(), attached: std::cell::Cell::new(false), is_active: active });
    filter.sync();
    Some(filter)
}

/// What the agent-tab egress filter should do with one request.
pub enum RequestAction {
    Pass,
    Block,
    Ask(crate::agent::guard::SideEffect),
}

/// One held agent-tab request: answered No (403) or left to continue when the box closes.
struct PendingEgress {
    args: ICoreWebView2WebResourceRequestedEventArgs,
    deferral: ICoreWebView2Deferral,
    response: ICoreWebView2WebResourceResponse,
}

thread_local! {
    /// Requests waiting for the human's answer. Only the UI thread touches it: the event handler
    /// stores the deferral and `resolve_egress` finishes it when the answer arrives.
    static PENDING_EGRESS: std::cell::RefCell<HashMap<u64, PendingEgress>> = std::cell::RefCell::new(HashMap::new());
}

static NEXT_EGRESS: AtomicU64 = AtomicU64::new(1);

/// Finishes one deferred agent-tab request on the UI thread: a No answers with an empty 403; a
/// Yes completes the deferral without a response so the request continues. Unknown ids are ignored.
pub fn resolve_egress(id: u64, allowed: bool) {
    let pending = PENDING_EGRESS.with(|map| map.borrow_mut().remove(&id));
    let Some(pending) = pending else { return };
    // SAFETY: args, deferral and response are live COM objects kept until this UI-thread call.
    unsafe {
        if !allowed {
            let _ = pending.args.SetResponse(&pending.response);
        }
        let _ = pending.deferral.Complete();
    }
}

/// Guards every request of an agent tab: `decide(uri, method, page_uri)` classifies it and
/// `ask(effect, method, host)` asks the human off the UI thread. Pass runs, Block answers 403,
/// and Ask holds the request with a WebView2 deferral until the answer comes back through
/// `UserEvent::EgressResolved`; a deferred request that is never resolved stays denied. The
/// filter stays attached while `is_active()` is true. None when the view cannot filter requests.
pub fn on_agent_requests(
    view: &wry::WebView,
    proxy: winit::event_loop::EventLoopProxy<crate::UserEvent>,
    is_active: impl Fn() -> bool + 'static,
    decide: impl Fn(&str, &str, &str) -> RequestAction + 'static,
    ask: impl Fn(crate::agent::guard::SideEffect, &str, &str) -> bool + Send + Sync + 'static,
) -> Option<std::rc::Rc<RequestFilter>> {
    let core = view.webview();
    let Ok(environment) = core.cast::<ICoreWebView2_2>().and_then(|c| unsafe { c.Environment() }) else { return None };
    let active: std::rc::Rc<dyn Fn() -> bool> = std::rc::Rc::new(is_active);
    let handler_active = active.clone();
    let page_core = core.clone();
    let ask: Arc<dyn Fn(crate::agent::guard::SideEffect, &str, &str) -> bool + Send + Sync> = Arc::new(ask);
    let response_slot: std::rc::Rc<std::cell::RefCell<Option<ICoreWebView2WebResourceResponse>>> =
        std::rc::Rc::new(std::cell::RefCell::new(None));
    let handler_response = response_slot.clone();
    let handler = WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
        if !handler_active() {
            return Ok(());
        }
        let Some(args) = args else { return Ok(()) };
        // SAFETY: out-parameter reads on the event args WebView2 passed in; take_pwstr frees both strings.
        let (uri, method) = unsafe {
            let request = args.Request()?;
            let mut uri = PWSTR::null();
            let mut method = PWSTR::null();
            request.Uri(&mut uri)?;
            request.Method(&mut method)?;
            (take_pwstr(uri), take_pwstr(method))
        };
        let page_uri = current_uri(&page_core).unwrap_or_default();
        match decide(&uri, &method, &page_uri) {
            RequestAction::Pass => {}
            RequestAction::Block => {
                // SAFETY: the response is built from constants and handed to WebView2.
                let response = cached(&handler_response, || unsafe { environment.CreateWebResourceResponse(None, 403, w!("Blocked"), w!("")) })?;
                unsafe { args.SetResponse(&response)? };
            }
            RequestAction::Ask(effect) => {
                // SAFETY: the response is built from constants and handed to WebView2 when denied.
                let response = cached(&handler_response, || unsafe { environment.CreateWebResourceResponse(None, 403, w!("Blocked"), w!("")) })?;
                // SAFETY: args belongs to this event; the response is only set if the answer is No.
                let Ok(deferral) = (unsafe { args.GetDeferral() }) else {
                    return Ok(());
                };
                let id = NEXT_EGRESS.fetch_add(1, Ordering::Relaxed);
                PENDING_EGRESS.with(|map| map.borrow_mut().insert(id, PendingEgress { args: args.clone(), deferral, response }));
                let (ask, proxy) = (ask.clone(), proxy.clone());
                let host = crate::agent::log::host_of(&uri);
                let spawned = std::thread::Builder::new().name("godri-egress".into()).spawn(move || {
                    let yes = ask(effect, &method, &host);
                    let _ = proxy.send_event(crate::UserEvent::EgressResolved(id, yes));
                });
                if spawned.is_err() {
                    resolve_egress(id, false);
                }
            }
        }
        Ok(())
    }));
    let mut token = 0i64;
    // SAFETY: the handler is reference counted by WebView2 for the life of the view.
    if unsafe { core.add_WebResourceRequested(&handler, &mut token) }.is_err() {
        return None;
    }
    let filter = std::rc::Rc::new(RequestFilter { core: core.clone(), attached: std::cell::Cell::new(false), is_active: active });
    filter.sync();
    Some(filter)
}

/// Lets the view's pages run scripts or not. WebView2 applies it to the next navigation, so
/// it is set when a navigation starts (see `on_navigation_start`). Runs on the event-loop thread.
/// Closes the view for good (`ICoreWebView2Controller::Close`): its renderer ends and the page can
/// no longer write anything. True when WebView2 accepted the call.
pub fn close_view(view: &wry::WebView) -> bool {
    // SAFETY: a plain call on the view's own controller; the view is dropped right after.
    unsafe { view.controller().Close() }.is_ok()
}

pub fn set_scripts_enabled(view: &wry::WebView, enabled: bool) {
    // SAFETY: plain calls on the view's own settings object.
    let _ = unsafe { view.webview().Settings().and_then(|settings| settings.SetIsScriptEnabled(enabled)) };
}

/// Turns the engine's own password saving and form autofill on or off for this view. The
/// passwords stay in the WebView2 profile, encrypted by Chromium; Godri never sees them.
pub fn set_password_autofill(view: &wry::WebView, on: bool) {
    // SAFETY: plain calls on the view's own settings object.
    let Ok(settings) = (unsafe { view.webview().Settings() }).and_then(|s| s.cast::<ICoreWebView2Settings4>()) else { return };
    unsafe {
        let _ = settings.SetIsPasswordAutosaveEnabled(on);
        let _ = settings.SetIsGeneralAutofillEnabled(on);
    }
}

/// Calls `started` with the address of every main-frame navigation (redirects included).
pub fn on_navigation_start(view: &wry::WebView, started: impl Fn(&str) + 'static) {
    let handler = NavigationStartingEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else { return Ok(()) };
        let mut uri = PWSTR::null();
        // SAFETY: out-parameter read on the event args; take_pwstr frees the string.
        started(&unsafe {
            args.Uri(&mut uri)?;
            take_pwstr(uri)
        });
        Ok(())
    }));
    let mut token = 0i64;
    // SAFETY: the handler is reference counted by WebView2 for the life of the view.
    let _ = unsafe { view.webview().add_NavigationStarting(&handler, &mut token) };
}

/// What the page-side observer posts when the page changed.
const DIRTY_MESSAGE: &str = "godri.cosmetic.dirty";

/// Watches the page for added nodes and class or id changes and posts `DIRTY_MESSAGE`, at most
/// once every `GAP_MS` and at most `MAX_POSTS` times per document (a page that never settles
/// is left alone). Installed once per document.
const OBSERVE_SCRIPT: &str = r"(function(){try{var k=Symbol.for('godri.cosmetic.watch');var d=document;if(d[k]||!window.chrome||!window.chrome.webview)return;d[k]=1;var t=0,n=0,last=0;var fire=function(){t=0;if(n>=40){o.disconnect();return}n++;last=Date.now();window.chrome.webview.postMessage('godri.cosmetic.dirty')};var o=new MutationObserver(function(){if(t)return;var wait=Math.max(0,1500-(Date.now()-last));t=setTimeout(fire,wait)});o.observe(d.documentElement,{childList:true,subtree:true,attributes:true,attributeFilter:['class','id']})}catch(e){}})()";

/// Lets a pass through only when `gap` has passed since the last one let through. The page
/// throttles itself too; this stops a page that posts the message by hand.
struct Throttle {
    gap: std::time::Duration,
    last: Option<std::time::Instant>,
}

impl Throttle {
    fn new(gap: std::time::Duration) -> Self {
        Self { gap, last: None }
    }

    fn allow(&mut self, now: std::time::Instant) -> bool {
        if self.last.is_some_and(|t| now.duration_since(t) < self.gap) {
            return false;
        }
        self.last = Some(now);
        true
    }
}

fn current_uri(core: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2) -> Option<String> {
    let mut uri = PWSTR::null();
    // SAFETY: out-parameter read; take_pwstr frees the string.
    unsafe { core.Source(&mut uri) }.ok()?;
    Some(take_pwstr(uri))
}

/// The one script a view has registered to run when each document is created, and which
/// navigation it was registered for. WebView2 answers the registration later, so an answer
/// can arrive after the next navigation has begun; `finish` tells the caller to drop it then.
#[derive(Default)]
struct ScriptSlot {
    navigation: u64,
    id: Option<String>,
}

impl ScriptSlot {
    /// A new navigation starts: the id to unregister, if a script is registered, and the
    /// number that goes with the new registration.
    fn begin(&mut self) -> (u64, Option<String>) {
        self.navigation += 1;
        (self.navigation, self.id.take())
    }

    /// WebView2 gave `id` for registration number `navigation`. Returns the id to unregister
    /// when it is already out of date, otherwise keeps it.
    fn finish(&mut self, navigation: u64, id: String) -> Option<String> {
        if navigation != self.navigation {
            return Some(id);
        }
        self.id = Some(id);
        None
    }
}

fn remove_script(core: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2, id: &str) {
    // SAFETY: the id string lives for the call.
    let _ = unsafe { core.RemoveScriptToExecuteOnDocumentCreated(&HSTRING::from(id)) };
}

/// Runs the script `script_for(address)` returns before the scripts of each page the view
/// opens (main frame navigations, redirects included; the script is registered when the
/// navigation starts, which WebView2 has time to finish before the page's document exists,
/// but does not promise). Runs on the event-loop thread.
pub fn on_page_script(
    view: &wry::WebView,
    is_active: impl Fn() -> bool + 'static,
    script_for: impl Fn(&str) -> Option<String> + 'static,
) {
    let core = view.webview();
    let slot = std::rc::Rc::new(std::cell::RefCell::new(ScriptSlot::default()));
    on_navigation_start(view, move |uri| {
        let (navigation, old) = slot.borrow_mut().begin();
        if let Some(old) = old {
            remove_script(&core, &old);
        }
        if !is_active() {
            return;
        }
        let Some(script) = script_for(uri) else { return };
        let (page, slot) = (core.clone(), slot.clone());
        let done = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(move |result, id| {
            if result.is_ok() {
                if let Some(stale) = slot.borrow_mut().finish(navigation, id) {
                    remove_script(&page, &stale);
                }
            }
            Ok(())
        }));
        // SAFETY: the script and handler outlive the call; WebView2 keeps its own references.
        let _ = unsafe { core.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(script), &done) };
    });
}

type CssFor = std::rc::Rc<dyn Fn(&str, Option<(&[String], &[String])>) -> Option<String>>;

/// Runs `script` in the page, ignoring its answer.
fn run_script(core: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2, script: &str) {
    let done = ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(())));
    // SAFETY: the script and handler outlive the call; WebView2 keeps its own references.
    let _ = unsafe { core.ExecuteScript(&HSTRING::from(script), &done) };
}

/// One hiding pass for the page now showing: the site's own rules (when `site` is set), then
/// the generic rules for the classes and ids the page uses. A pass whose page has been left
/// meanwhile is dropped.
fn hide_elements(core: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2, css_for: &CssFor, site: bool) {
    let Some(uri) = current_uri(core) else { return };
    if site {
        if let Some(css) = css_for(&uri, None) {
            run_script(core, &crate::cosmetic::inject_script(0, &css));
        }
    }
    if site {
        run_script(core, OBSERVE_SCRIPT);
    }
    let (page, css_for) = (core.clone(), css_for.clone());
    let collected = ExecuteScriptCompletedHandler::create(Box::new(move |result, answer| {
        let same_page = current_uri(&page).is_some_and(|now| now == uri);
        let Some((classes, ids)) = result.ok().filter(|()| same_page).and_then(|()| crate::cosmetic::parse_collected(&answer)) else { return Ok(()) };
        if let Some(css) = css_for(&uri, Some((&classes, &ids))) {
            run_script(&page, &crate::cosmetic::inject_script(1, &css));
        }
        Ok(())
    }));
    // SAFETY: as in `run_script`.
    let _ = unsafe { core.ExecuteScript(&HSTRING::from(crate::cosmetic::COLLECT_SCRIPT), &collected) };
}

/// Hides page elements: `css_for(address, found)` gives the style sheet text for the page (see
/// `Blocker::cosmetic_css`). Runs when the document is parsed (the site's rules and the
/// generic rules for what is there) and again when the page has finished loading (generic
/// rules for what scripts added since). An observer in the page asks for another generic pass
/// when nodes or class and id attributes change, at most every 1.5 seconds and 40 times per
/// document. Runs on the event-loop thread.
pub fn on_cosmetics(
    view: &wry::WebView,
    is_active: impl Fn() -> bool + 'static,
    css_for: impl Fn(&str, Option<(&[String], &[String])>) -> Option<String> + 'static,
) {
    let core = view.webview();
    let css_for: CssFor = std::rc::Rc::new(css_for);
    let is_active: std::rc::Rc<dyn Fn() -> bool> = std::rc::Rc::new(is_active);
    if let Ok(core2) = core.cast::<ICoreWebView2_2>() {
        let (page, rules, active) = (core.clone(), css_for.clone(), is_active.clone());
        let parsed = DOMContentLoadedEventHandler::create(Box::new(move |_, _| {
            if active() {
                hide_elements(&page, &rules, true);
            }
            Ok(())
        }));
        let mut token = 0i64;
        // SAFETY: the handler is reference counted by WebView2 for the life of the view.
        let _ = unsafe { core2.add_DOMContentLoaded(&parsed, &mut token) };
    }
    let (page, rules, active) = (core.clone(), css_for.clone(), is_active.clone());
    let throttle = std::cell::RefCell::new(Throttle::new(std::time::Duration::from_secs(1)));
    let changed = WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
        if !active() {
            return Ok(());
        }
        let Some(args) = args else { return Ok(()) };
        let mut text = PWSTR::null();
        // SAFETY: out-parameter read on the event args; take_pwstr frees the string. The call fails
        // for messages that are not plain strings.
        let message = unsafe { args.TryGetWebMessageAsString(&mut text) }.ok().map(|()| take_pwstr(text));
        if message.as_deref() == Some(DIRTY_MESSAGE) && throttle.borrow_mut().allow(std::time::Instant::now()) {
            hide_elements(&page, &rules, false);
        }
        Ok(())
    }));
    let mut changed_token = 0i64;
    // SAFETY: the handler is reference counted by WebView2 for the life of the view.
    let _ = unsafe { core.add_WebMessageReceived(&changed, &mut changed_token) };
    let (page, rules) = (core.clone(), css_for);
    let loaded = NavigationCompletedEventHandler::create(Box::new(move |_, _| {
        if is_active() {
            hide_elements(&page, &rules, false);
        }
        Ok(())
    }));
    let mut token = 0i64;
    // SAFETY: as above.
    let _ = unsafe { core.add_NavigationCompleted(&loaded, &mut token) };
}

fn read_text(read: impl FnOnce(*mut PWSTR) -> windows::core::Result<()>) -> Option<String> {
    let mut raw = PWSTR::null();
    read(&mut raw).ok()?;
    Some(take_pwstr(raw))
}

fn read_flag(read: impl FnOnce(*mut BOOL) -> windows::core::Result<()>) -> bool {
    let mut flag = BOOL(0);
    read(&mut flag).is_ok() && flag.as_bool()
}

/// What was right-clicked.
fn menu_target(target: &ICoreWebView2ContextMenuTarget) -> Target {
    // SAFETY: out-parameter reads on a target object WebView2 handed to this callback.
    unsafe {
        Target {
            link: read_flag(|f| target.HasLinkUri(f)).then(|| read_text(|p| target.LinkUri(p))).flatten(),
            selection: read_flag(|f| target.HasSelection(f)).then(|| read_text(|p| target.SelectionText(p))).flatten(),
            editable: read_flag(|f| target.IsEditable(f)),
        }
    }
}

/// The native entries of the menu as `(name, is_separator)`, with the objects themselves.
fn native_items(args: &ICoreWebView2ContextMenuRequestedEventArgs) -> windows::core::Result<Vec<(String, bool, ICoreWebView2ContextMenuItem)>> {
    // SAFETY: reads on the collection and items of the event args; take_pwstr frees each name.
    unsafe {
        let items = args.MenuItems()?;
        let mut count = 0u32;
        items.Count(&mut count)?;
        (0..count)
            .map(|i| {
                let item = items.GetValueAtIndex(i)?;
                let mut kind = COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_COMMAND;
                item.Kind(&mut kind)?;
                let name = read_text(|p| item.Name(p)).unwrap_or_default();
                Ok((name, kind == COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SEPARATOR, item))
            })
            .collect()
    }
}

/// Opens DevTools for the page; the setting is off in release builds, so it is turned on first.
/// It goes off again when the page navigates (`disable_devtools_on_navigation`), so F12 and the
/// menu stay closed for the next page. WebView2 has no call to close the DevTools window itself;
/// it closes with its tab.
fn inspect(core: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2) {
    // SAFETY: plain calls on the page's own WebView2 objects.
    unsafe {
        if let Ok(settings) = core.Settings() {
            let _ = settings.SetAreDevToolsEnabled(true);
        }
        let _ = core.OpenDevToolsWindow();
    }
    disable_devtools_on_navigation(core);
}

/// On the next main-frame navigation: turns DevTools off again and removes itself. Each call
/// adds its own handler; all of them are harmless to run together.
fn disable_devtools_on_navigation(core: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2) {
    let token = std::rc::Rc::new(std::cell::Cell::new(None::<i64>));
    let (page, slot) = (core.clone(), token.clone());
    let handler = NavigationStartingEventHandler::create(Box::new(move |_, _| {
        // SAFETY: plain calls on the page's own WebView2 objects, on the event-loop thread.
        unsafe {
            if let Ok(settings) = page.Settings() {
                let _ = settings.SetAreDevToolsEnabled(false);
            }
            if let Some(t) = slot.take() {
                let _ = page.remove_NavigationStarting(t);
            }
        }
        Ok(())
    }));
    let mut registered = 0i64;
    // SAFETY: the handler is reference counted by WebView2; it removes itself after one call.
    if unsafe { core.add_NavigationStarting(&handler, &mut registered) }.is_ok() {
        token.set(Some(registered));
    }
}

/// Replaces the page's right-click menu: Godri's entries first, then the native ones it keeps
/// (`page_menu`). `open` gets the pages the user asks to open and `note` the excerpts to save as
/// notes. Copy and Inspect run here.
/// Runs on the event-loop thread. False when the view cannot customise its menu.
pub fn on_context_menu(view: &wry::WebView, open: impl Fn(Placement, Goal) + 'static, note: impl Fn(String) + 'static, built: impl Fn(String) + 'static) -> bool {
    let core = view.webview();
    let Ok(menu_core) = core.cast::<ICoreWebView2_11>() else { return false };
    let Ok(environment) = core.cast::<ICoreWebView2_2>().and_then(|c| unsafe { c.Environment() }).and_then(|e| e.cast::<ICoreWebView2Environment9>()) else { return false };
    let open = std::rc::Rc::new(open);
    let note = std::rc::Rc::new(note);
    let built = std::rc::Rc::new(built);
    let page = core.clone();
    let handler = ContextMenuRequestedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else { return Ok(()) };
        // SAFETY: the target belongs to the event args WebView2 passed in.
        let target = menu_target(&unsafe { args.ContextMenuTarget()? });
        let native = native_items(&args)?;
        let customs = page_menu::customs(&target);
        let names: Vec<(String, bool)> = native.iter().map(|(name, sep, _)| (name.clone(), *sep)).collect();
        let slots = page_menu::layout(&names, customs.len());
        // SAFETY: the collection is the live menu of this event; items are created by the environment.
        unsafe {
            let items = args.MenuItems()?;
            for _ in 0..native.len() {
                items.RemoveValueAtIndex(0)?;
            }
            let custom_items: Vec<ICoreWebView2ContextMenuItem> = customs
                .iter()
                .map(|custom| environment.CreateContextMenuItem(&HSTRING::from(custom.label.as_str()), None::<&IStream>, COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_COMMAND))
                .collect::<windows::core::Result<_>>()?;
            for (item, custom) in custom_items.iter().zip(&customs) {
                let (action, open, note, page) = (custom.action.clone(), open.clone(), note.clone(), page.clone());
                let selected = CustomItemSelectedEventHandler::create(Box::new(move |_, _| {
                    match &action {
                        Action::Open(placement, goal) => open(*placement, goal.clone()),
                        Action::Copy(text) => {
                            crate::clipboard::set_text(text);
                        }
                        Action::Note(text) => note(text.clone()),
                        Action::Inspect => inspect(&page),
                    }
                    Ok(())
                }));
                let mut token = 0i64;
                item.add_CustomItemSelected(&selected, &mut token)?;
            }
            let separator = || environment.CreateContextMenuItem(w!(""), None::<&IStream>, COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SEPARATOR);
            for (position, slot) in slots.iter().enumerate() {
                let position = position as u32;
                match *slot {
                    Slot::Custom(i) => items.InsertValueAtIndex(position, &custom_items[i])?,
                    Slot::Native(i) => items.InsertValueAtIndex(position, &native[i].2)?,
                    Slot::Separator => items.InsertValueAtIndex(position, &separator()?)?,
                }
            }
        }
        built(page_menu::probe_json(&target, &customs, &names, &slots));
        Ok(())
    }));
    let mut token = 0i64;
    // SAFETY: the handler is reference counted by WebView2 for the life of the view.
    unsafe { menu_core.add_ContextMenuRequested(&handler, &mut token) }.is_ok()
}

/// Opens WebView2's print preview dialog for the page. False when it could not open.
pub fn print_ui(view: &wry::WebView) -> bool {
    let Ok(core) = view.webview().cast::<ICoreWebView2_16>() else { return false };
    // SAFETY: a plain call on the page's own WebView2 object.
    unsafe { core.ShowPrintUI(COREWEBVIEW2_PRINT_DIALOG_KIND_BROWSER) }.is_ok()
}

/// Print settings for `options`; `None` when WebView2 cannot make them (the defaults apply then).
fn print_settings(core: &ICoreWebView2_7, options: crate::print::PdfOptions) -> Option<ICoreWebView2PrintSettings> {
    // SAFETY: plain calls on WebView2 objects owned by this view.
    unsafe {
        let environment = core.cast::<ICoreWebView2_2>().ok()?.Environment().ok()?.cast::<ICoreWebView2Environment6>().ok()?;
        let settings = environment.CreatePrintSettings().ok()?;
        let orientation = if options.landscape { COREWEBVIEW2_PRINT_ORIENTATION_LANDSCAPE } else { COREWEBVIEW2_PRINT_ORIENTATION_PORTRAIT };
        let margin = options.margins.inches();
        settings.SetOrientation(orientation).ok()?;
        settings.SetMarginTop(margin).ok()?;
        settings.SetMarginBottom(margin).ok()?;
        settings.SetMarginLeft(margin).ok()?;
        settings.SetMarginRight(margin).ok()?;
        settings.SetShouldPrintBackgrounds(options.backgrounds).ok()?;
        let (width, height) = options.paper.inches();
        settings.SetPageWidth(width).ok()?;
        settings.SetPageHeight(height).ok()?;
        settings.SetShouldPrintHeaderAndFooter(options.header_footer).ok()?;
        Some(settings)
    }
}

/// Prints the page to the PDF file `path` laid out as `options` says. `done` gets
/// whether the file was written. Runs on the event-loop thread. False when it could not start.
pub fn print_to_pdf(view: &wry::WebView, path: &std::path::Path, options: crate::print::PdfOptions, done: Box<dyn FnOnce(bool)>) -> bool {
    let Ok(core) = view.webview().cast::<ICoreWebView2_7>() else { return false };
    let settings = print_settings(&core, options);
    let handler = PrintToPdfCompletedHandler::create(Box::new(move |result, ok| {
        done(result.is_ok() && ok);
        Ok(())
    }));
    // SAFETY: the path string and handler outlive the call; WebView2 holds its own references.
    unsafe { core.PrintToPdf(&HSTRING::from(path.as_os_str()), settings.as_ref(), &handler) }.is_ok()
}

/// True while the virtual key `vk` is held down.
fn held(vk: VIRTUAL_KEY) -> bool {
    // SAFETY: GetKeyState has no preconditions.
    unsafe { GetKeyState(i32::from(vk.0)) < 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cached_value_is_reused_and_errors_are_not_cached() {
        let slot = std::cell::RefCell::new(None);
        let mut calls = 0;
        assert_eq!(cached(&slot, || { calls += 1; Ok::<u32, ()>(7) }), Ok(7));
        assert_eq!(cached(&slot, || { calls += 1; Ok::<u32, ()>(9) }), Ok(7));
        assert_eq!(calls, 1);
        let errors = std::cell::RefCell::new(None);
        assert_eq!(cached(&errors, || { calls += 1; Err::<u32, ()>(()) }), Err(()));
        assert_eq!(cached(&errors, || { calls += 1; Ok::<u32, ()>(3) }), Ok(3));
        assert_eq!(calls, 3);
    }

    #[test]
    fn only_views_out_of_sight_get_the_low_memory_target() {
        assert_eq!(memory_level(true), wry::MemoryUsageLevel::Normal);
        assert_eq!(memory_level(false), wry::MemoryUsageLevel::Low);
    }

    #[test]
    fn contexts_map_to_rule_kinds() {
        use crate::blocker::Kind;
        assert_eq!(context_of(COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT), Load::Document);
        assert_eq!(context_of(COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT), Load::Resource(Kind::Script));
        assert_eq!(context_of(COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH), Load::Resource(Kind::Xhr));
        assert_eq!(context_of(COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST), Load::Resource(Kind::Xhr));
        assert_eq!(context_of(COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE), Load::Resource(Kind::Image));
        assert_eq!(context_of(COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL), Load::Resource(Kind::Other));
    }

    #[test]
    fn page_size_comes_from_css_content_size_and_is_capped() {
        let page = |w, h, scale| Some(FullPage { width: w, height: h, scale });
        assert_eq!(full_page_size(r#"{"cssContentSize":{"width":1280.4,"height":3000}}"#), page(1281.0, 3000.0, 1.0));
        assert_eq!(full_page_size(r#"{"cssContentSize":{"width":100,"height":90000}}"#), page(100.0, 16_000.0, 1.0));
        assert_eq!(full_page_size(r#"{"cssContentSize":{"width":99999,"height":10}}"#), page(8_000.0, 10.0, 1.0));
    }

    #[test]
    fn a_huge_picture_is_scaled_down_to_the_pixel_cap() {
        // 4000 x 16000 CSS px at a ratio of 2 is 256M px: scale must bring it to 32M.
        let page = full_page_size(r#"{"cssContentSize":{"width":4000,"height":16000},"contentSize":{"width":8000,"height":32000}}"#).unwrap();
        assert!(page.scale < 1.0);
        let pixels = page.width * page.height * 4.0 * page.scale * page.scale;
        assert!(pixels <= MAX_FULL_PIXELS * 1.001, "{pixels}");
        let small = full_page_size(r#"{"cssContentSize":{"width":1000,"height":2000},"contentSize":{"width":1250,"height":2500}}"#).unwrap();
        assert_eq!(small.scale, 1.0);
    }

    #[test]
    fn an_oversized_reply_is_refused_before_parsing() {
        let big = format!(r#"{{"data":"{}"}}"#, "A".repeat(max_reply_len()));
        assert_eq!(screenshot_bytes(&big), None);
    }

    #[test]
    fn page_size_rejects_bad_replies() {
        assert_eq!(full_page_size("not json"), None);
        assert_eq!(full_page_size("{}"), None);
        assert_eq!(full_page_size(r#"{"cssContentSize":{"width":0,"height":10}}"#), None);
    }

    #[test]
    fn params_ask_for_the_whole_page() {
        let params: serde_json::Value = serde_json::from_str(&full_page_params(FullPage { width: 800.0, height: 5000.0, scale: 0.5 })).unwrap();
        assert_eq!(params["captureBeyondViewport"], true);
        assert_eq!(params["clip"]["height"], 5000.0);
        assert_eq!(params["clip"]["scale"], 0.5);
    }

    #[test]
    fn screenshot_reply_must_hold_a_png() {
        // "iVBORw0KGgoA" is the PNG signature plus one byte.
        assert_eq!(screenshot_bytes(r#"{"data":"iVBORw0KGgoA"}"#), Some(vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0]));
        assert_eq!(screenshot_bytes(r#"{"data":"AAAA"}"#), None);
        assert_eq!(screenshot_bytes("{}"), None);
    }

    #[test]
    fn a_late_registration_answer_is_dropped_once_a_newer_navigation_began() {
        let mut slot = ScriptSlot::default();
        let (first, old) = slot.begin();
        assert_eq!(old, None);
        let (second, _) = slot.begin();
        assert_eq!(slot.finish(first, "a".into()), Some("a".to_string()), "the first answer is late");
        assert_eq!(slot.finish(second, "b".into()), None);
        let (third, old) = slot.begin();
        assert_eq!(old.as_deref(), Some("b"), "the next navigation unregisters the kept script");
        assert_eq!(slot.finish(third, "c".into()), None);
    }

    #[test]
    fn throttle_lets_one_pass_per_gap() {
        let start = std::time::Instant::now();
        let mut t = Throttle::new(std::time::Duration::from_secs(1));
        assert!(t.allow(start));
        assert!(!t.allow(start + std::time::Duration::from_millis(999)));
        assert!(t.allow(start + std::time::Duration::from_secs(1)));
        assert!(!t.allow(start + std::time::Duration::from_millis(1500)));
    }

    #[test]
    fn observer_posts_the_agreed_message_and_is_capped() {
        assert!(OBSERVE_SCRIPT.contains(&format!("postMessage('{DIRTY_MESSAGE}')")));
        assert!(OBSERVE_SCRIPT.contains("n>=40") && OBSERVE_SCRIPT.contains("1500"));
        assert!(OBSERVE_SCRIPT.contains("Symbol.for('godri.cosmetic.watch')"), "installed once per document");
    }

    const DESKTOP: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/150.0.0.0 Safari/537.36 Edg/150.0.0.0";

    #[test]
    fn the_phone_user_agent_swaps_platform_and_adds_mobile() {
        let phone = phone_user_agent(DESKTOP).unwrap();
        assert!(phone.contains("(Linux; Android 14; Pixel 8)"));
        assert!(phone.contains("Chrome/150.0.0.0 Mobile Safari/537.36"));
        assert!(!phone.contains("Windows"));
    }

    #[test]
    fn the_desktop_user_agent_comes_back_exactly() {
        assert_eq!(desktop_user_agent(&phone_user_agent(DESKTOP).unwrap()).as_deref(), Some(DESKTOP));
    }

    #[test]
    fn odd_user_agents_are_left_alone() {
        assert_eq!(phone_user_agent("curl/8"), None);
        assert_eq!(desktop_user_agent(DESKTOP), None);
    }

    #[test]
    fn resolving_an_unknown_egress_request_is_a_no_op() {
        resolve_egress(u64::MAX, false);
        resolve_egress(u64::MAX, true);
    }
}

/// Maps a WebView2 permission kind to one Godri asks about; `None` leaves WebView2's default.
fn permission_kind(kind: webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_PERMISSION_KIND) -> Option<crate::permissions::Kind> {
    use crate::permissions::Kind;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_PERMISSION_KIND_CAMERA, COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ, COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION,
        COREWEBVIEW2_PERMISSION_KIND_MICROPHONE, COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS,
    };
    match kind {
        COREWEBVIEW2_PERMISSION_KIND_CAMERA => Some(Kind::Camera),
        COREWEBVIEW2_PERMISSION_KIND_MICROPHONE => Some(Kind::Microphone),
        COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION => Some(Kind::Geolocation),
        COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS => Some(Kind::Notifications),
        COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ => Some(Kind::Clipboard),
        _ => None,
    }
}

/// Routes the page's permission requests (camera, microphone, location, notifications,
/// clipboard) to `ask(uri, kind, resolve)`. The request is denied first and held with a
/// deferral; `resolve` finishes it later. A request that `ask` never resolves stays denied.
pub fn on_permission(view: &wry::WebView, ask: impl Fn(&str, crate::permissions::Kind, crate::permissions::Resolve) + 'static) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2PermissionRequestedEventArgs3, COREWEBVIEW2_PERMISSION_KIND, COREWEBVIEW2_PERMISSION_STATE_ALLOW, COREWEBVIEW2_PERMISSION_STATE_DENY};
    let core = view.webview();
    let handler = PermissionRequestedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else { return Ok(()) };
        let mut raw = PWSTR::null();
        let mut kind = COREWEBVIEW2_PERMISSION_KIND::default();
        // SAFETY: both out pointers are valid; take_pwstr frees the string WebView2 allocated.
        let (uri, kind) = unsafe {
            if args.Uri(&mut raw).is_err() || args.PermissionKind(&mut kind).is_err() {
                return Ok(());
            }
            (take_pwstr(raw), kind)
        };
        let Some(kind) = permission_kind(kind) else { return Ok(()) };
        // Godri's hub is the only memory: WebView2 must not cache any answer in the profile, or a
        // one-time yes, a revoke or an agent tab's request would be decided without asking us.
        // If that cannot be turned off, the request stays denied.
        // SAFETY: the args belong to this event.
        let unsaved = args.cast::<ICoreWebView2PermissionRequestedEventArgs3>().is_ok_and(|a| unsafe { a.SetSavesInProfile(false) }.is_ok());
        if !unsaved {
            // SAFETY: as above; deny and finish without asking.
            unsafe {
                let _ = args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY);
            }
            return Ok(());
        }
        // SAFETY: the args belong to this event; denying first means any failure below stays denied.
        let Ok(deferral) = (unsafe {
            let _ = args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY);
            args.GetDeferral()
        }) else {
            return Ok(());
        };
        let resolve: crate::permissions::Resolve = Box::new(move |decision| {
            let state = if decision == crate::permissions::Decision::Allow { COREWEBVIEW2_PERMISSION_STATE_ALLOW } else { COREWEBVIEW2_PERMISSION_STATE_DENY };
            // SAFETY: the args and the deferral stay alive until Complete.
            unsafe {
                let _ = args.SetState(state);
                let _ = deferral.Complete();
            }
        });
        ask(&uri, kind, resolve);
        Ok(())
    }));
    let mut token = 0i64;
    // SAFETY: the handler is reference counted by WebView2 for the life of the view.
    let _ = unsafe { core.add_PermissionRequested(&handler, &mut token) };
}
