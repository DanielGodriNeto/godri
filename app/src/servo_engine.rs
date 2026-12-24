//! Servo engine: one Servo instance and one child window shared by all
//! Servo tabs; only the active tab is painted.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::rc::Rc;

use euclid::Scale;
use servo::{
    EventLoopWaker, InputEvent, Key, KeyState, KeyboardEvent, Modifiers, MouseButton,
    MouseButtonAction, MouseButtonEvent, MouseMoveEvent, NamedKey, RenderingContext, Servo,
    ServoBuilder, WebView, WebViewBuilder, WebViewDelegate, WheelDelta, WheelEvent, WheelMode,
    WindowRenderingContext,
};
use servo::{Code, CookieSource, DevicePoint, JSValue, LoadStatus, Location, StorageType};
use url::Url;
use winit::dpi::{LogicalPosition, LogicalSize, PhysicalPosition};
use winit::event::{ElementState, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoopProxy};
use winit::keyboard::{Key as WKey, NamedKey as WNamed};
use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use winit::window::{Window, WindowId};

use crate::blocker::{self, Blocker, Load, Notifier};
use crate::engine::{Bounds, Engine, EngineKind};
use crate::https_only::{Upgrader, Verdict};
use crate::servo_menu::{self, Do, Entry, Native};
use crate::site_actions::drops_for_site;
use crate::site_prefs::SitePrefs;
use crate::UserEvent;

const MAX_WARM_VIEWS: usize = 1;
const HTTP_MEMORY_CACHE_ENTRIES: u64 = 1024;
const HTTP_DISK_CACHE_BYTES: u64 = 32 * 1024 * 1024;
const SESSION_HISTORY_LIMIT: i64 = 6;
const ASYNC_RUNTIME_WORKERS_MAX: u64 = 4;
const CANVAS_WORKERS_MAX: u64 = 2;

/// Scripts queued to run after the current Servo event-loop spin. A JS evaluation callback
/// runs while Servo holds its evaluator borrowed, so calling `evaluate_javascript` from inside
/// one panics with `RefCell already borrowed` (servo.rs:1244). The second cosmetic pass is
/// queued and flushed by `ServoHost::spin` once the spin is over.
struct Deferred<T>(RefCell<Vec<T>>);

impl<T> Default for Deferred<T> {
    fn default() -> Self {
        Self(RefCell::new(Vec::new()))
    }
}

impl<T> Deferred<T> {
    fn push(&self, item: T) {
        self.0.borrow_mut().push(item);
    }

    fn take(&self) -> Vec<T> {
        std::mem::take(&mut *self.0.borrow_mut())
    }
}

/// Coalesces bursts of background wakeups into one pending `UserEvent::ServoWake`.
#[derive(Clone, Default)]
struct WakeGate(Arc<AtomicBool>);

impl WakeGate {
    fn try_arm(&self) -> bool {
        !self.0.swap(true, Ordering::SeqCst)
    }

    fn reset(&self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

#[derive(Clone)]
pub struct Waker {
    proxy: EventLoopProxy<UserEvent>,
    gate: WakeGate,
}

impl Waker {
    fn new(proxy: EventLoopProxy<UserEvent>, gate: WakeGate) -> Self {
        Self { proxy, gate }
    }
}

impl EventLoopWaker for Waker {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> {
        Box::new(self.clone())
    }

    fn wake(&self) {
        if self.gate.try_arm() && self.proxy.send_event(UserEvent::ServoWake).is_err() {
            self.gate.reset();
        }
    }
}

/// Fixed-capacity LIFO pool of pre-warmed blank views.
struct WarmPool<T> {
    max: usize,
    items: Vec<T>,
}

impl<T> WarmPool<T> {
    fn new(max: usize) -> Self {
        Self { max, items: Vec::with_capacity(max) }
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.items.len()
    }

    fn needs_replenish(&self) -> bool {
        self.items.len() < self.max
    }

    fn push(&mut self, item: T) -> bool {
        if self.items.len() >= self.max {
            return false;
        }
        self.items.push(item);
        true
    }

    fn take_if(&mut self, pred: impl FnOnce(&T) -> bool) -> Option<T> {
        let ready = self.items.last().is_some_and(pred);
        ready.then(|| self.items.pop()).flatten()
    }

    #[cfg(test)]
    fn take(&mut self) -> Option<T> {
        self.items.pop()
    }

    fn drain_all(&mut self) -> Vec<T> {
        std::mem::take(&mut self.items)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BlankHistoryAction {
    KeepWaiting,
    Clear,
    StopTracking,
}

/// Decides when a warm `about:blank` view's initial history entry can be pruned after navigating.
fn warm_blank_history_action(entries: &[Url], current: usize) -> BlankHistoryAction {
    if entries.len() == 1 && current == 0 && entries[0].as_str() == "about:blank" {
        BlankHistoryAction::KeepWaiting
    } else if entries.len() == 2
        && current == 1
        && entries[0].as_str() == "about:blank"
        && entries[1].as_str() != "about:blank"
    {
        BlankHistoryAction::Clear
    } else {
        BlankHistoryAction::StopTracking
    }
}

/// Per-view "only HTTPS" decisions for navigations a Servo page starts by itself (links and
/// redirects). Top-level load/`new` decisions share the same `Upgrader` through this gate so a
/// redirect back to an address that was just upgraded is blocked instead of looping.
struct ViewHttps {
    upgrader: Rc<RefCell<Upgrader>>,
    /// Last address of the view that was allowed (for undoing a blocked bounce).
    safe: Option<String>,
}

struct HttpsGate<K: Eq + std::hash::Hash + Copy = servo::WebViewId> {
    only: Rc<Cell<bool>>,
    views: RefCell<HashMap<K, ViewHttps>>,
}

impl<K: Eq + std::hash::Hash + Copy> HttpsGate<K> {
    fn new(only: Rc<Cell<bool>>) -> Self {
        Self { only, views: RefCell::new(HashMap::new()) }
    }

    fn register(&self, id: K, upgrader: Rc<RefCell<Upgrader>>) {
        self.views.borrow_mut().insert(id, ViewHttps { upgrader, safe: None });
    }

    fn release(&self, id: K) {
        self.views.borrow_mut().remove(&id);
    }

    fn decide(&self, id: K, next: &str) -> Verdict {
        if !self.only.get() {
            return Verdict::Pass;
        }
        let Some(upgrader) = self.views.borrow().get(&id).map(|view| view.upgrader.clone()) else { return Verdict::Pass };
        let verdict = upgrader.borrow_mut().decide(next);
        verdict
    }

    fn note_safe(&self, id: K, url: &str) {
        if let Some(view) = self.views.borrow_mut().get_mut(&id) {
            view.safe = Some(url.to_string());
        }
    }

    fn safe_for(&self, id: K) -> Option<String> {
        self.views.borrow().get(&id).and_then(|view| view.safe.clone())
    }
}

/// Servo never loads `about:` pages other than `about:blank` and `about:srcdoc` (iframes). `about:memory`
/// asks every engine for a memory report, which can crash the process.
fn is_blocked_about(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("about:") && lower != "about:blank" && lower != "about:srcdoc"
}

/// True for a context-menu line that changes the page's text.
fn changes_text(native: &Native) -> bool {
    matches!(native, Native::Cut | Native::Paste)
}

/// True when a key press may change a form field's text: typed characters, deletes, Enter (it can
/// submit), paste, cut and undo/redo with Ctrl or Cmd. Releases, arrows, copy and other app
/// shortcuts do not. Unknown keys count, to be safe.
fn key_changes_text(key: &WKey, pressed: bool, command: bool) -> bool {
    if !pressed {
        return false;
    }
    match key {
        WKey::Character(c) if command => {
            let lower = c.to_ascii_lowercase();
            matches!(lower.as_str(), "v" | "x" | "z" | "y")
        }
        WKey::Character(_) => true,
        WKey::Named(WNamed::Backspace | WNamed::Delete | WNamed::Enter | WNamed::Space | WNamed::Process) => true,
        WKey::Named(_) => false,
        WKey::Dead(_) | WKey::Unidentified(_) => true,
    }
}

struct Delegate {
    proxy: EventLoopProxy<UserEvent>,
    blocker: Arc<Blocker>,
    https: HttpsGate,
    /// Main-frame addresses to load after the current spin: the http request was cancelled and
    /// its https twin takes over.
    main_nav: Rc<Deferred<(WebView, String)>>,
    /// Per-site choices; images off drops the site's image requests.
    sites: Rc<RefCell<SitePrefs>>,
    notifier: Notifier,
    /// The link under the mouse in each tab, cleaned.
    hover: RefCell<HashMap<servo::WebViewId, String>>,
    /// Requests dropped on each tab's current page.
    blocked: RefCell<HashMap<servo::WebViewId, u32>>,
    /// The page menu waiting for the user's choice. A new one replaces (and so dismisses) it.
    menu: RefCell<Option<PendingMenu>>,
    /// Numbers the menus, so a late answer about the selection cannot reach a newer menu.
    menu_seq: Cell<u64>,
    /// Currently visible active WebViewId; frames and hover/menus for hidden views are skipped.
    active_id: Cell<Option<servo::WebViewId>>,
    /// Pre-warmed hidden blank views awaiting claim; delegate events for these are suppressed.
    warm_ids: RefCell<Vec<servo::WebViewId>>,
    /// Warm views whose initial `about:blank` load completed so `load(url)` will not race.
    ready_warm_ids: RefCell<Vec<servo::WebViewId>>,
    /// Views claimed from the warm pool whose initial `about:blank` history entry should be trimmed.
    claimed_warm: RefCell<Vec<servo::WebViewId>>,
    /// Scripts waiting for the current spin to end before being evaluated: (view, page address
    /// the script was prepared for, script). The page is checked again at flush time so a
    /// navigation that happened while the script was queued drops it.
    deferred: Rc<Deferred<(WebView, String, String)>>,
    /// Gesture sender id of each live Servo tab view (`gesture::new_view_id`).
    gesture_ids: RefCell<HashMap<servo::WebViewId, u64>>,
    /// True after a right-button drag was eaten as a gesture, so Servo's own context menu is
    /// skipped once; cleared on the next right-button press.
    gesture_ate: Cell<bool>,
    /// Tabs whose page holds typed text nothing has sent yet, with the address of the document
    /// the text was typed into. Cleared when a navigation to another address completes.
    form_dirty: RefCell<HashMap<servo::WebViewId, String>>,
    /// Counts the text edits seen (keys, paste, cut); see `Engine::form_edits`.
    form_edits: std::cell::Cell<u64>,
}

/// A Servo context menu Godri shows in its own UI, and what each line does.
struct PendingMenu {
    seq: u64,
    webview: servo::WebViewId,
    menu: servo::ContextMenu,
    input: servo_menu::Input,
    /// Empty until the page has said what is selected.
    entries: Vec<Entry>,
}

/// Asks the page for the selected text, capped; empty when nothing is selected.
const SELECTION_SCRIPT: &str = "(function(){var s=String(window.getSelection?window.getSelection():'');return s.length>2000?s.slice(0,2000):s})()";

/// Bounds in-memory caches, session history pipelines, worker pools, and SpiderMonkey GC
/// growth, and disables unused XR/gamepad features while keeping CSS/JS fast paths enabled.
fn tune_preferences(preferences: &mut servo::Preferences) {
    preferences.network_http_cache_size = HTTP_MEMORY_CACHE_ENTRIES;
    preferences.network_http_disk_cache_size = HTTP_DISK_CACHE_BYTES;
    preferences.session_history_max_length = SESSION_HISTORY_LIMIT;
    preferences.thread_pool_async_runtime_workers_max = ASYNC_RUNTIME_WORKERS_MAX;
    preferences.thread_pool_canvas_workers = CANVAS_WORKERS_MAX;
    preferences.js_mem_gc_empty_chunk_count_min = 0;
    preferences.js_mem_gc_high_frequency_low_limit_mb = 64;
    preferences.js_mem_gc_high_frequency_high_limit_mb = 256;
    preferences.js_mem_gc_malloc_threshold_base_mb = 24;
    preferences.dom_webxr_enabled = false;
    preferences.dom_webxr_glwindow_enabled = false;
    preferences.dom_webxr_hands_enabled = false;
    preferences.dom_webxr_openxr_enabled = false;
    preferences.dom_gamepad_enabled = false;
}

/// Servo's preferences: tuned defaults, plus the network proxy of this run when the settings
/// chose one (Servo's own default reads the proxy variables, which "system" keeps).
///
/// Known limit: Servo's proxy connector tunnels every request with `CONNECT`, and for a plain
/// `http://` address without a port it asks for port 443. A manual proxy therefore works for
/// https pages only; http pages need Chromium.
/// Servo's global options: named profiles keep cookies, local storage and caches
/// under their own `servo/` folder; the default profile stays in memory (no config dir).
fn servo_opts(config_dir: Option<PathBuf>) -> servo::Opts {
    let mut opts = servo::Opts::default();
    opts.config_dir = config_dir;
    opts
}

fn servo_preferences() -> servo::Preferences {
    let mut preferences = servo::Preferences::default();
    tune_preferences(&mut preferences);
    if let Some((http, https)) = crate::net_proxy::current().servo_uris() {
        preferences.network_http_proxy_uri = http;
        preferences.network_https_proxy_uri = https;
        preferences.network_http_no_proxy = "localhost,127.0.0.1,::1".into();
    }
    preferences
}

/// The selected text out of the script's answer; `None` when the script failed or gave no text.
fn selection_of(result: &Result<JSValue, servo::JavaScriptEvaluationError>) -> Option<String> {
    match result {
        Ok(JSValue::String(text)) if !text.trim().is_empty() => Some(text.clone()),
        _ => None,
    }
}

/// The class names and ids out of the answer of `cosmetic::COLLECT_SCRIPT`.
fn names_of(result: &Result<JSValue, servo::JavaScriptEvaluationError>) -> Option<(Vec<String>, Vec<String>)> {
    match result {
        Ok(JSValue::String(json)) => crate::cosmetic::parse_names(json),
        _ => None,
    }
}

/// Runs the scriptlets of the page showing now (ads mode only). Servo 0.8 can add scripts that
/// run at document start only for the next load, and the right ones depend on the address, so
/// this runs when the head has been parsed: the page's scripts in the head are already done.
fn run_scriptlets(webview: &WebView, blocker: &Blocker) {
    let Some(uri) = webview.url() else { return };
    if let Some(script) = blocker.scriptlet_js(uri.as_str()) {
        webview.evaluate_javascript(script, |_| {});
    }
}

/// Hides ad elements on the page showing now (ads mode only): the site's own rules when `site`
/// is set, then the generic rules for the classes and ids the page uses. Main document only.
/// A pass whose page has been left by the time the page answers is dropped. Servo has no page
/// observer here, so elements added after the load event are caught only by a later pass.
/// True while the view is still on the page a queued cosmetic pass was prepared for.
fn deferred_matches(expected: &str, current: Option<Url>) -> bool {
    current.is_some_and(|url| url.as_str() == expected)
}

fn hide_elements(
    webview: &WebView,
    blocker: &Arc<Blocker>,
    site: bool,
    deferred: &Rc<Deferred<(WebView, String, String)>>,
) {
    if blocker.mode() != blocker::Mode::Ads {
        return;
    }
    let Some(uri) = webview.url().map(|u| u.to_string()) else { return };
    if site {
        if let Some(css) = blocker.cosmetic_css(&uri, None) {
            webview.evaluate_javascript(crate::cosmetic::inject_script(0, &css), |_| {});
        }
    }
    let (view, blocker, uri_for_push) = (webview.clone(), blocker.clone(), uri.clone());
    let deferred = deferred.clone();
    webview.evaluate_javascript(crate::cosmetic::COLLECT_SCRIPT, move |result| {
        let same_page = deferred_matches(&uri, view.url());
        let Some((classes, ids)) = names_of(&result).filter(|_| same_page) else { return };
        if let Some(css) = blocker.cosmetic_css(&uri, Some((&classes, &ids))) {
            deferred.push((view.clone(), uri_for_push.clone(), crate::cosmetic::inject_script(1, &css)));
        }
    });
}

fn native_of(action: servo::ContextMenuAction) -> Option<Native> {
    use servo::ContextMenuAction as A;
    Some(match action {
        A::GoBack => Native::Back,
        A::GoForward => Native::Forward,
        A::Reload => Native::Reload,
        A::Cut => Native::Cut,
        A::Copy => Native::Copy,
        A::Paste => Native::Paste,
        A::SelectAll => Native::SelectAll,
        _ => return None,
    })
}

fn action_of(native: Native) -> servo::ContextMenuAction {
    use servo::ContextMenuAction as A;
    match native {
        Native::Back => A::GoBack,
        Native::Forward => A::GoForward,
        Native::Reload => A::Reload,
        Native::Cut => A::Cut,
        Native::Copy => A::Copy,
        Native::Paste => A::Paste,
        Native::SelectAll => A::SelectAll,
    }
}

/// What Servo says was clicked and which of its own actions exist.
fn menu_input(menu: &servo::ContextMenu) -> servo_menu::Input {
    let info = menu.element_info();
    let natives = menu
        .items()
        .iter()
        .filter_map(|item| match item {
            servo::ContextMenuItem::Item { action, enabled, .. } => native_of(*action).map(|native| (native, *enabled)),
            servo::ContextMenuItem::Separator => None,
        })
        .collect();
    servo_menu::Input {
        link: info.link_url.as_ref().map(ToString::to_string),
        image: info.image_url.as_ref().map(ToString::to_string),
        editable: info.flags.contains(servo::ContextMenuElementInformationFlags::EditableText),
        selection: None,
        natives,
    }
}

impl Delegate {
    fn hover_of(&self, webview: servo::WebViewId) -> Option<String> {
        self.hover.borrow().get(&webview).cloned()
    }

    fn count(&self, webview: servo::WebViewId) -> u32 {
        self.blocked.borrow().get(&webview).copied().unwrap_or(0)
    }

    fn form_dirty_of(&self, webview: servo::WebViewId) -> bool {
        self.form_dirty.borrow().contains_key(&webview)
    }

    /// Records that the page's document now holds text not yet sent.
    fn mark_form_dirty(&self, webview: &WebView) {
        let address = webview.url().map(|u| u.to_string()).unwrap_or_default();
        self.form_dirty.borrow_mut().insert(webview.id(), address);
        self.form_edits.set(self.form_edits.get().wrapping_add(1));
    }

    /// A page finished loading: when its address is no longer the one the text was typed into,
    /// the old document is gone and so is its text.
    fn clear_form_dirty_after_navigation(&self, webview: &WebView) {
        let now = webview.url().map(|u| u.to_string()).unwrap_or_default();
        let mut dirty = self.form_dirty.borrow_mut();
        if dirty.get(&webview.id()).is_some_and(|marked| *marked != now) {
            dirty.remove(&webview.id());
        }
    }

    fn is_warm(&self, id: servo::WebViewId) -> bool {
        self.warm_ids.borrow().contains(&id)
    }

    fn mark_warm(&self, id: servo::WebViewId) {
        let mut warm = self.warm_ids.borrow_mut();
        if !warm.contains(&id) {
            warm.push(id);
        }
    }

    fn mark_warm_ready(&self, id: servo::WebViewId) {
        let mut ready = self.ready_warm_ids.borrow_mut();
        if !ready.contains(&id) {
            ready.push(id);
        }
    }

    fn is_warm_ready(&self, id: servo::WebViewId) -> bool {
        self.ready_warm_ids.borrow().contains(&id)
    }

    fn unmark_warm(&self, id: servo::WebViewId) {
        self.warm_ids.borrow_mut().retain(|x| *x != id);
        self.ready_warm_ids.borrow_mut().retain(|x| *x != id);
    }

    fn mark_claimed_warm(&self, id: servo::WebViewId) {
        let mut claimed = self.claimed_warm.borrow_mut();
        if !claimed.contains(&id) {
            claimed.push(id);
        }
    }

    fn clear_hover(&self, id: servo::WebViewId) {
        self.hover.borrow_mut().remove(&id);
    }

    fn clear_menu_for(&self, id: servo::WebViewId) {
        let mut pending = self.menu.borrow_mut();
        if pending.as_ref().is_some_and(|p| p.webview == id) {
            *pending = None;
        }
    }

    fn release_view(&self, id: servo::WebViewId) {
        if self.active_id.get() == Some(id) {
            self.active_id.set(None);
        }
        self.https.release(id);
        self.clear_hover(id);
        self.blocked.borrow_mut().remove(&id);
        self.form_dirty.borrow_mut().remove(&id);
        self.clear_menu_for(id);
        self.unmark_warm(id);
        self.claimed_warm.borrow_mut().retain(|x| *x != id);
    }

    fn trim_caches(&self) {
        let active = self.active_id.get();
        let mut hover = self.hover.borrow_mut();
        hover.retain(|id, _| Some(*id) == active);
        hover.shrink_to_fit();
        drop(hover);
        self.blocked.borrow_mut().shrink_to_fit();
        self.warm_ids.borrow_mut().shrink_to_fit();
        self.claimed_warm.borrow_mut().shrink_to_fit();
    }
}

impl WebViewDelegate for Delegate {
    fn notify_status_text_changed(&self, webview: WebView, status: Option<String>) {
        let id = webview.id();
        if self.is_warm(id) || self.active_id.get() != Some(id) {
            self.clear_hover(id);
            return;
        }
        let link = status.as_deref().and_then(crate::hover::clean);
        let mut hover = self.hover.borrow_mut();
        match link {
            Some(link) => hover.insert(id, link),
            None => hover.remove(&id),
        };
        drop(hover);
        let _ = self.proxy.send_event(UserEvent::StateChanged);
    }

    /// Drops the images of sites with images off, and ad and tracker requests; the page's own
    /// load only restarts the count.
    fn load_web_resource(&self, webview: WebView, load: servo::WebResourceLoad) {
        if is_blocked_about(load.request.url.as_url().as_str()) {
            let url = load.request.url.as_url().clone();
            load.intercept(servo::WebResourceResponse::new(url)).cancel();
            return;
        }
        if self.is_warm(webview.id()) {
            return;
        }
        if load.request.is_for_main_frame {
            let id = webview.id();
            self.blocked.borrow_mut().remove(&id);
            let url = load.request.url.as_url().clone();
            match self.https.decide(id, url.as_str()) {
                Verdict::Pass => {}
                Verdict::Upgrade(secure) => {
                    let response = servo::WebResourceResponse::new(url);
                    load.intercept(response).cancel();
                    self.main_nav.push((webview, secure));
                    let _ = self.proxy.send_event(UserEvent::HttpsUpgraded);
                }
                Verdict::Block => {
                    let response = servo::WebResourceResponse::new(url);
                    load.intercept(response).cancel();
                    let _ = self.proxy.send_event(UserEvent::HttpsBounced);
                }
            }
            return;
        }
        let mode = self.blocker.mode();
        if mode == blocker::Mode::Off && !self.sites.borrow().has_no_images() {
            return;
        }
        let Some(page) = webview.url() else { return };
        let kind = blocker::servo_kind(load.request.destination.as_str());
        let url = load.request.url.as_url();
        if drops_for_site(&self.sites.borrow(), Some(page.as_str()), Load::Resource(kind)) {
            let response = servo::WebResourceResponse::new(url.clone());
            load.intercept(response).cancel();
            return;
        }
        if mode == blocker::Mode::Off || !self.blocker.blocks(url.as_str(), page.as_str(), kind) {
            return;
        }
        let url = load.request.url.as_url().clone();
        *self.blocked.borrow_mut().entry(webview.id()).or_insert(0) += 1;
        let response = servo::WebResourceResponse::new(url.clone());
        load.intercept(response).cancel();
        self.notifier.wake();
    }

    /// Right-click menus go to Godri's own menu (`servo_menu`); other controls keep Servo's defaults.
    fn show_embedder_control(&self, webview: WebView, control: servo::EmbedderControl) {
        let id = webview.id();
        if self.is_warm(id) || self.active_id.get() != Some(id) {
            return;
        }
        let servo::EmbedderControl::ContextMenu(menu) = control else { return };
        if self.gesture_ate.replace(false) {
            return;
        }
        let seq = self.menu_seq.get() + 1;
        self.menu_seq.set(seq);
        let input = menu_input(&menu);
        *self.menu.borrow_mut() = Some(PendingMenu { seq, webview: id, menu, input, entries: Vec::new() });
        let proxy = self.proxy.clone();
        webview.evaluate_javascript(SELECTION_SCRIPT, move |result| {
            let _ = proxy.send_event(UserEvent::ServoMenu { seq, selection: selection_of(&result) });
        });
    }

    fn hide_embedder_control(&self, _: WebView, control: servo::EmbedderControlId) {
        let mut pending = self.menu.borrow_mut();
        if pending.as_ref().is_some_and(|p| p.menu.id() == control) {
            *pending = None;
        }
    }

    fn notify_new_frame_ready(&self, webview: WebView) {
        let id = webview.id();
        if !self.is_warm(id) && self.active_id.get() == Some(id) {
            let _ = self.proxy.send_event(UserEvent::ServoFrame);
        }
    }

    /// Server redirects do not pass through `load_web_resource` with the target address (Servo
    /// reports the first URL of the chain), so the committed address is checked here too: an
    /// open-web `http://` address is replaced by its `https://` twin when it was reached by
    /// redirect, and a bounce back to a just-upgraded address returns to the last safe page.
    fn notify_url_changed(&self, webview: WebView, url: Url) {
        let id = webview.id();
        if self.is_warm(id) {
            return;
        }
        match self.https.decide(id, url.as_str()) {
            Verdict::Pass => self.https.note_safe(id, url.as_str()),
            Verdict::Upgrade(secure) => {
                self.main_nav.push((webview, secure));
                let _ = self.proxy.send_event(UserEvent::HttpsUpgraded);
            }
            Verdict::Block => {
                let back = self.https.safe_for(id).unwrap_or_else(|| "about:blank".into());
                self.main_nav.push((webview, back));
                let _ = self.proxy.send_event(UserEvent::HttpsBounced);
            }
        }
        let _ = self.proxy.send_event(UserEvent::PageChanged);
    }

    fn notify_page_title_changed(&self, webview: WebView, _: Option<String>) {
        if !self.is_warm(webview.id()) {
            let _ = self.proxy.send_event(UserEvent::PageChanged);
        }
    }

    fn notify_history_changed(&self, webview: WebView, entries: Vec<Url>, current: usize) {
        let id = webview.id();
        if self.is_warm(id) {
            return;
        }
        let tracked = self.claimed_warm.borrow().contains(&id);
        if tracked {
            match warm_blank_history_action(&entries, current) {
                BlankHistoryAction::Clear => {
                    self.claimed_warm.borrow_mut().retain(|x| *x != id);
                    webview.clear_session_history();
                }
                BlankHistoryAction::StopTracking => {
                    self.claimed_warm.borrow_mut().retain(|x| *x != id);
                }
                BlankHistoryAction::KeepWaiting => {}
            }
        }
    }

    fn notify_crashed(&self, webview: WebView, _: String, _: Option<String>) {
        let id = webview.id();
        if self.is_warm(id) {
            self.unmark_warm(id);
            return;
        }
        let _ = self.proxy.send_event(UserEvent::ServoFailed(id, "travou"));
    }

    fn notify_load_status_changed(&self, webview: WebView, status: LoadStatus) {
        if self.is_warm(webview.id()) {
            if status == LoadStatus::Complete {
                self.mark_warm_ready(webview.id());
            }
            return;
        }
        if status == LoadStatus::Complete {
            self.clear_form_dirty_after_navigation(&webview);
        }
        let _ = self.proxy.send_event(UserEvent::PageChanged);
        if status == LoadStatus::HeadParsed {
            run_scriptlets(&webview, &self.blocker);
            hide_elements(&webview, &self.blocker, true, &self.deferred);
        }
        if status != LoadStatus::Complete {
            return;
        }
        if webview.url().is_none_or(|u| u.as_str() == "about:blank") {
            return;
        }
        // The head pass can fail while the document is still changing, so the site rules go again.
        hide_elements(&webview, &self.blocker, true, &self.deferred);
        let proxy = self.proxy.clone();
        let id = webview.id();
        webview.evaluate_javascript(crate::servo_fallback::PROBE_SCRIPT, move |result| {
            if let Some(reason) = failure_of(&result) {
                let _ = proxy.send_event(UserEvent::ServoFailed(id, reason));
            }
        });
    }
}

/// Why the probed page cannot stay in Servo (see `servo_fallback::verdict`); `None` when it
/// looks fine or the probe gave no usable answer.
fn failure_of(result: &Result<JSValue, servo::JavaScriptEvaluationError>) -> Option<&'static str> {
    let Ok(JSValue::String(json)) = result else { return None };
    crate::servo_fallback::parse(json).and_then(|probe| crate::servo_fallback::verdict(&probe))
}

pub struct ServoHost {
    pub window: Window,
    servo: Servo,
    context: Rc<WindowRenderingContext>,
    delegate: Rc<Delegate>,
    active: RefCell<Option<WebView>>,
    warm: RefCell<WarmPool<WebView>>,
    wake_gate: WakeGate,
    cursor: Cell<PhysicalPosition<f64>>,
    modifiers: Cell<Modifiers>,
    frames: Cell<u32>,
    /// Where the child window sits in the main window, for placing the page menu.
    bounds: Cell<Bounds>,
    /// Right-button drag state for mouse gestures on the active Servo tab.
    gesture: RefCell<crate::gesture::Tracker>,
}

impl ServoHost {
    pub fn new(
        event_loop: &ActiveEventLoop,
        parent: &Window,
        bounds: Bounds,
        proxy: EventLoopProxy<UserEvent>,
        blocker: Arc<Blocker>,
        sites: Rc<RefCell<SitePrefs>>,
        https_only: Rc<Cell<bool>>,
    ) -> Rc<Self> {
        let parent_handle = parent.window_handle().expect("parent handle").as_raw();
        // SAFETY: the parent window outlives this child; both live in App.
        let attrs = unsafe {
            Window::default_attributes()
                .with_parent_window(Some(parent_handle))
                .with_decorations(false)
                .with_position(LogicalPosition::new(bounds.x, bounds.y))
                .with_inner_size(LogicalSize::new(bounds.width, bounds.height))
        };
        let window = event_loop.create_window(attrs).expect("servo child window");
        let display = event_loop.display_handle().expect("display handle");
        let handle = window.window_handle().expect("child handle");
        let context = Rc::new(
            WindowRenderingContext::new(display, handle, window.inner_size())
                .expect("servo rendering context"),
        );
        let _ = context.make_current();
        let wake_gate = WakeGate::default();
        let servo = ServoBuilder::default()
            .opts(servo_opts(crate::profiles::servo_config_dir()))
            .preferences(servo_preferences())
            .event_loop_waker(Box::new(Waker::new(proxy.clone(), wake_gate.clone())))
            .build();
        servo.setup_logging();
        Rc::new(Self {
            window,
            servo,
            context,
            delegate: Rc::new(Delegate {
                notifier: Notifier::new(proxy.clone()),
                https: HttpsGate::new(https_only),
                main_nav: Rc::new(Deferred::default()),
                proxy,
                blocker,
                sites,
                blocked: RefCell::new(HashMap::new()),
                hover: RefCell::new(HashMap::new()),
                menu: RefCell::new(None),
                menu_seq: Cell::new(0),
                active_id: Cell::new(None),
                warm_ids: RefCell::new(Vec::new()),
                ready_warm_ids: RefCell::new(Vec::new()),
                claimed_warm: RefCell::new(Vec::new()),
                deferred: Rc::new(Deferred::default()),
                gesture_ids: RefCell::new(HashMap::new()),
                gesture_ate: Cell::new(false),
                form_dirty: RefCell::new(HashMap::new()),
                form_edits: std::cell::Cell::new(0),
            }),
            active: RefCell::new(None),
            warm: RefCell::new(WarmPool::new(MAX_WARM_VIEWS)),
            wake_gate,
            cursor: Cell::new(PhysicalPosition::new(0.0, 0.0)),
            modifiers: Cell::new(Modifiers::empty()),
            frames: Cell::new(0),
            bounds: Cell::new(bounds),
            gesture: RefCell::new(crate::gesture::Tracker::default()),
        })
    }

    pub fn spin(&self) {
        self.wake_gate.reset();
        self.servo.spin_event_loop();
        self.flush_deferred();
        for (view, url) in self.delegate.main_nav.take() {
            if let Ok(url) = Url::parse(&url) {
                view.load(url);
            }
        }
    }

    /// Runs scripts queued by evaluation callbacks after the spin released Servo's evaluator.
    /// A pass whose view navigated away while it waited is dropped instead of touching the new page.
    fn flush_deferred(&self) {
        for (view, uri, script) in self.delegate.deferred.take() {
            if deferred_matches(&uri, view.url()) {
                view.evaluate_javascript(script, |_| {});
            }
        }
    }

    /// Pre-warms up to `MAX_WARM_VIEWS` hidden blank `WebView` so the next Servo tab
    /// can navigate immediately instead of paying fresh `WebViewBuilder::new` cost.
    pub fn prewarm_blank(&self) {
        if !self.warm.borrow().needs_replenish() {
            return;
        }
        let blank = Url::parse("about:blank").expect("static");
        let view = WebViewBuilder::new(&self.servo, self.context.clone())
            .url(blank)
            .hidpi_scale_factor(Scale::new(self.window.scale_factor() as f32))
            .delegate(self.delegate.clone())
            .build();
        view.hide();
        view.set_focused(false);
        let id = view.id();
        self.delegate.mark_warm(id);
        if !self.warm.borrow_mut().push(view) {
            self.delegate.unmark_warm(id);
        }
    }

    fn take_warm(&self) -> Option<WebView> {
        let view = self.warm.borrow_mut().take_if(|v| self.delegate.is_warm_ready(v.id()))?;
        self.delegate.unmark_warm(view.id());
        Some(view)
    }

    fn set_active(&self, view: WebView) {
        self.delegate.active_id.set(Some(view.id()));
        *self.active.borrow_mut() = Some(view);
    }

    fn clear_active_if(&self, id: servo::WebViewId) {
        let mut active = self.active.borrow_mut();
        if active.as_ref().map(WebView::id) == Some(id) {
            *active = None;
            if self.delegate.active_id.get() == Some(id) {
                self.delegate.active_id.set(None);
            }
        }
    }

    /// Under real memory pressure, releases idle warm views and clears Servo's in-memory HTTP
    /// cache; a normal trim only shrinks delegate maps so the warm view survives to serve the
    /// next tab. `servo 0.8.0` exposes no public JS GC hook on `servo::Servo`.
    pub fn trim_memory(&self, pressure: bool) {
        if pressure {
            for view in self.warm.borrow_mut().drain_all() {
                self.delegate.unmark_warm(view.id());
            }
            self.servo.network_manager().clear_cache();
        }
        self.delegate.trim_caches();
    }

    pub fn paint(&self) {
        let active = self.active.borrow();
        let Some(view) = active.as_ref() else { return };
        view.paint();
        self.debug_snapshot();
        drop(active);
        self.context.present();
        crate::metrics::frame();
    }

    /// With GODRI_SNAPSHOT=<file.ppm>, saves the framebuffer after 20 frames.
    /// Window capture tools cannot see GL child windows; this can.
    fn debug_snapshot(&self) {
        let Ok(path) = std::env::var("GODRI_SNAPSHOT") else { return };
        let frames = self.frames.get() + 1;
        self.frames.set(frames);
        if frames != 20 {
            return;
        }
        let size = self.window.inner_size();
        let rect = servo::DeviceIntRect::from_size(servo::DeviceIntSize::new(
            size.width as i32,
            size.height as i32,
        ));
        let Some(image) = self.context.read_to_image(rect) else { return };
        let mut ppm = format!("P6 {} {} 255\n", image.width(), image.height()).into_bytes();
        for px in image.pixels() {
            ppm.extend_from_slice(&px.0[..3]);
        }
        let _ = std::fs::write(path, ppm);
    }

    fn set_bounds(&self, b: Bounds) {
        self.bounds.set(b);
        self.window.set_outer_position(LogicalPosition::new(b.x, b.y));
        let _ = self
            .window
            .request_inner_size(LogicalSize::new(b.width, b.height));
    }

    fn on_resized(&self) {
        let size = self.window.inner_size();
        self.context.resize(size);
        if let Some(view) = self.active.borrow().as_ref() {
            view.resize(size);
            self.window.request_redraw();
        }
    }

    /// The page has said what is selected: builds the lines of menu `seq`. False (and the menu is
    /// dismissed) when it has nothing to show; false too when `seq` is not the waiting menu.
    pub fn menu_ready(&self, seq: u64, selection: Option<String>) -> bool {
        let mut slot = self.delegate.menu.borrow_mut();
        let Some(pending) = slot.as_mut().filter(|p| p.seq == seq) else { return false };
        pending.input.selection = selection;
        pending.entries = servo_menu::entries(&pending.input);
        if pending.entries.is_empty() {
            *slot = None;
            return false;
        }
        true
    }

    /// The UI closed the menu without a choice: Servo is told the menu is gone.
    pub fn menu_close(&self) {
        *self.delegate.menu.borrow_mut() = None;
    }

    /// The waiting page menu as JSON for the UI: where to draw it (logical pixels of the main
    /// window, at the mouse) and its lines. `None` when no menu waits.
    pub fn menu_json(&self) -> Option<String> {
        let pending = self.delegate.menu.borrow();
        let entries = &pending.as_ref()?.entries;
        let (cursor, scale, bounds) = (self.cursor.get(), self.window.scale_factor(), self.bounds.get());
        let items: Vec<serde_json::Value> = servo_menu::lines(entries)
            .into_iter()
            .map(|(label, enabled, sep)| if sep { serde_json::json!({ "sep": true }) } else { serde_json::json!({ "label": label, "enabled": enabled }) })
            .collect();
        Some(serde_json::json!({ "x": bounds.x + cursor.x / scale, "y": bounds.y + cursor.y / scale, "items": items }).to_string())
    }

    /// The user chose line `index` of the waiting menu. Servo's own actions run here; what Godri
    /// does (open a page, copy) is handed back with the view the menu belongs to. A bad index or a
    /// disabled line just closes the menu.
    pub fn menu_pick(&self, index: usize) -> Option<(servo::WebViewId, Do)> {
        let pending = self.delegate.menu.borrow_mut().take()?;
        let what = servo_menu::chosen(&pending.entries, index)?.clone();
        match what {
            Do::Native(native) => {
                // Paste and cut change the page's text, so mark the tab before Servo acts.
                if changes_text(&native) {
                    if let Some(view) = self.active.borrow().as_ref().filter(|v| v.id() == pending.webview) {
                        self.delegate.mark_form_dirty(view);
                    }
                }
                pending.menu.select(action_of(native));
                None
            }
            other => Some((pending.webview, other)),
        }
    }

    pub fn window_id(&self) -> WindowId {
        self.window.id()
    }

    /// Ctrl, Shift and Alt as this window last reported them.
    pub fn held_modifiers(&self) -> crate::shortcut_keys::Held {
        let m = self.modifiers.get();
        crate::shortcut_keys::Held {
            ctrl: m.contains(Modifiers::CONTROL),
            shift: m.contains(Modifiers::SHIFT),
            alt: m.contains(Modifiers::ALT),
        }
    }

    /// Feeds an event of the Servo child window into the active tab.
    pub fn handle_event(&self, event: &WindowEvent) {
        if let WindowEvent::Resized(_) = event {
            self.on_resized();
            return;
        }
        if let WindowEvent::RedrawRequested = event {
            self.paint();
            return;
        }
        let active = self.active.borrow();
        let Some(view) = active.as_ref() else { return };
        if self.marks_form_dirty(event) {
            self.delegate.mark_form_dirty(view);
        }
        let input = self.translate(event);
        self.track_gesture(event, view.id());
        if let Some(input) = input {
            view.notify_input_event(input);
        }
    }

    /// Feeds the right-button drag and the two-button rocker to the gesture tracker. On release,
    /// a valid pattern goes to the core as `UserEvent::Gesture`; a rocker press goes as
    /// `UserEvent::Rocker`. In both cases Servo's context menu for that click is skipped.
    fn track_gesture(&self, event: &WindowEvent, view: servo::WebViewId) {
        // winit reports physical pixels; the stroke reducer (like the Chromium page script) works
        // in logical pixels, so a 30 px step means the same on any display scale.
        let scale = self.window.scale_factor().max(0.01);
        let pos = |p: &PhysicalPosition<f64>| (p.x / scale, p.y / scale);
        let rocker = |gesture: crate::gesture::Gesture| {
            let Some(id) = self.delegate.gesture_ids.borrow().get(&view).copied() else { return };
            self.delegate.gesture_ate.set(true);
            *self.delegate.menu.borrow_mut() = None;
            let _ = self.delegate.proxy.send_event(UserEvent::Rocker(id, gesture));
        };
        match event {
            WindowEvent::MouseInput { state: ElementState::Pressed, button: winit::event::MouseButton::Right, .. } => {
                let gesture = self.gesture.borrow_mut().press_right(pos(&self.cursor.get()));
                if let Some(gesture) = gesture {
                    rocker(gesture);
                } else {
                    self.delegate.gesture_ate.set(false);
                }
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: winit::event::MouseButton::Left, .. } => {
                if let Some(gesture) = self.gesture.borrow_mut().press_left() {
                    rocker(gesture);
                }
            }
            WindowEvent::MouseInput { state: ElementState::Released, button: winit::event::MouseButton::Left, .. } => {
                self.gesture.borrow_mut().release_left();
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.gesture.borrow_mut().motion((position.x / scale, position.y / scale));
            }
            WindowEvent::MouseInput { state: ElementState::Released, button: winit::event::MouseButton::Right, .. } => {
                let strokes = self.gesture.borrow_mut().release_right(pos(&self.cursor.get()));
                let Some(strokes) = strokes else { return };
                let Some(id) = self.delegate.gesture_ids.borrow().get(&view).copied() else { return };
                self.delegate.gesture_ate.set(true);
                *self.delegate.menu.borrow_mut() = None;
                let _ = self.delegate.proxy.send_event(UserEvent::Gesture(id, strokes));
            }
            _ => {}
        }
    }

    /// True when the event may change a form field's text: see `key_changes_text`. IME text and
    /// dropped files count too, to be safe.
    fn marks_form_dirty(&self, event: &WindowEvent) -> bool {
        let mods = self.modifiers.get();
        let command = mods.contains(Modifiers::CONTROL) || mods.contains(Modifiers::META);
        match event {
            WindowEvent::KeyboardInput { event: key, .. } => {
                key_changes_text(&key.logical_key, key.state == ElementState::Pressed, command)
            }
            WindowEvent::Ime(winit::event::Ime::Commit(_) | winit::event::Ime::Preedit(..))
            | WindowEvent::DroppedFile(_) => true,
            _ => false,
        }
    }

    fn point(&self) -> DevicePoint {
        let p = self.cursor.get();
        DevicePoint::new(p.x as f32, p.y as f32)
    }

    fn translate(&self, event: &WindowEvent) -> Option<InputEvent> {
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor.set(*position);
                Some(InputEvent::MouseMove(MouseMoveEvent::new(self.point().into())))
            }
            WindowEvent::MouseInput { state, button, .. } => {
                self.window.focus_window();
                Some(InputEvent::MouseButton(MouseButtonEvent::new(
                    mouse_action(*state),
                    mouse_button(*button),
                    self.point().into(),
                )))
            }
            WindowEvent::MouseWheel { delta, .. } => {
                Some(InputEvent::Wheel(WheelEvent::new(wheel_delta(*delta), self.point().into())))
            }
            WindowEvent::ModifiersChanged(m) => {
                self.modifiers.set(modifiers(m.state()));
                None
            }
            WindowEvent::Focused(false) => {
                // Leaving the window with a key held: the release never arrives here, so no modifier stays stuck.
                self.modifiers.set(Modifiers::empty());
                None
            }
            WindowEvent::KeyboardInput { event, is_synthetic, .. }
                if !crate::shortcut_keys::is_phantom_press(event.state, *is_synthetic) =>
            {
                self.keyboard(event)
            }
            _ => None,
        }
    }

    fn keyboard(&self, event: &winit::event::KeyEvent) -> Option<InputEvent> {
        let key = logical_key(&event.logical_key)?;
        let state = match event.state {
            ElementState::Pressed => KeyState::Down,
            ElementState::Released => KeyState::Up,
        };
        let kb = keyboard_types::KeyboardEvent {
            state,
            key,
            code: physical_code(&event.physical_key),
            location: key_location(event.location),
            modifiers: self.modifiers.get(),
            repeat: event.repeat,
            is_composing: false,
        };
        Some(InputEvent::Keyboard(KeyboardEvent::new(kb)))
    }
}

fn mouse_action(state: ElementState) -> MouseButtonAction {
    match state {
        ElementState::Pressed => MouseButtonAction::Down,
        ElementState::Released => MouseButtonAction::Up,
    }
}

fn mouse_button(button: winit::event::MouseButton) -> MouseButton {
    match button {
        winit::event::MouseButton::Left => MouseButton::Primary,
        winit::event::MouseButton::Middle => MouseButton::Auxiliary,
        winit::event::MouseButton::Right => MouseButton::Secondary,
        _ => MouseButton::Primary,
    }
}

fn wheel_delta(delta: MouseScrollDelta) -> WheelDelta {
    let (x, y, mode) = match delta {
        MouseScrollDelta::LineDelta(dx, dy) => ((dx * 76.0) as f64, (dy * 76.0) as f64, WheelMode::DeltaLine),
        MouseScrollDelta::PixelDelta(d) => (d.x, d.y, WheelMode::DeltaPixel),
    };
    WheelDelta { x, y, z: 0.0, mode }
}

fn modifiers(state: winit::keyboard::ModifiersState) -> Modifiers {
    let mut m = Modifiers::empty();
    m.set(Modifiers::SHIFT, state.shift_key());
    m.set(Modifiers::CONTROL, state.control_key());
    m.set(Modifiers::ALT, state.alt_key());
    m.set(Modifiers::META, state.super_key());
    m
}

/// winit and keyboard-types both follow the W3C UI Events names
/// ("KeyA", "Enter"), so the Debug name of one parses as the other.
fn logical_key(key: &WKey) -> Option<Key> {
    match key {
        WKey::Character(s) => Some(Key::Character(s.to_string())),
        WKey::Named(WNamed::Space) => Some(Key::Character(" ".into())),
        WKey::Named(n) => format!("{n:?}").parse::<NamedKey>().ok().map(Key::Named),
        WKey::Dead(_) | WKey::Unidentified(_) => None,
    }
}

fn physical_code(key: &winit::keyboard::PhysicalKey) -> Code {
    match key {
        winit::keyboard::PhysicalKey::Code(c) => format!("{c:?}").parse().unwrap_or(Code::Unidentified),
        winit::keyboard::PhysicalKey::Unidentified(_) => Code::Unidentified,
    }
}

fn key_location(location: winit::keyboard::KeyLocation) -> Location {
    match location {
        winit::keyboard::KeyLocation::Standard => Location::Standard,
        winit::keyboard::KeyLocation::Left => Location::Left,
        winit::keyboard::KeyLocation::Right => Location::Right,
        winit::keyboard::KeyLocation::Numpad => Location::Numpad,
    }
}

/// The "only HTTPS" decision for a top-level Servo address. Off passes everything through;
/// on upgrades open-web `http://` and blocks a bounce back right after an upgrade.
fn servo_verdict(https_only: bool, upgrader: &mut Upgrader, next: &str) -> Verdict {
    if https_only {
        upgrader.decide(next)
    } else {
        Verdict::Pass
    }
}

pub struct ServoEngine {
    host: Rc<ServoHost>,
    view: WebView,
    https_only: Rc<Cell<bool>>,
    upgrader: Rc<RefCell<Upgrader>>,
    /// Sender id of this tab's gesture events (native right-button tracker).
    view_id: u64,
}

/// Wraps an expression script so Servo hands its value back as a JSON string (`JSValue::String`)
/// instead of an object the embedder API cannot carry.
fn json_script(js: &str) -> String {
    format!("(function(){{try{{return JSON.stringify(({js}));}}catch(e){{return '';}}}})()")
}

impl ServoEngine {
    /// `cookies` (Set-Cookie strings) go into Servo's store before the first request.
    pub fn new(host: Rc<ServoHost>, url: &str, cookies: &[String], https_only: Rc<Cell<bool>>) -> Self {
        let upgrader = Rc::new(RefCell::new(Upgrader::default()));
        let (target, upgraded) = match servo_verdict(https_only.get(), &mut upgrader.borrow_mut(), url) {
            Verdict::Upgrade(secure) => (secure, true),
            Verdict::Pass => (url.to_string(), false),
            Verdict::Block => ("about:blank".to_string(), false),
        };
        if upgraded {
            let _ = host.delegate.proxy.send_event(UserEvent::HttpsUpgraded);
        }
        let url = Url::parse(&target).unwrap_or_else(|_| Url::parse("about:blank").expect("static"));
        let store = host.servo.site_data_manager();
        for raw in cookies {
            if let Ok(cookie) = cookie::Cookie::parse(raw.clone()) {
                store.set_cookie_for_url(url.clone(), cookie, None);
            }
        }
        let view = if let Some(warm) = host.take_warm() {
            warm.set_hidpi_scale_factor(Scale::new(host.window.scale_factor() as f32));
            if url.as_str() != "about:blank" {
                host.delegate.mark_claimed_warm(warm.id());
                warm.load(url);
            }
            warm
        } else {
            WebViewBuilder::new(&host.servo, host.context.clone())
                .url(url)
                .hidpi_scale_factor(Scale::new(host.window.scale_factor() as f32))
                .delegate(host.delegate.clone())
                .build()
        };
        let view_id = crate::gesture::new_view_id();
        host.delegate.gesture_ids.borrow_mut().insert(view.id(), view_id);
        host.delegate.https.register(view.id(), upgrader.clone());
        let _ = host.delegate.proxy.send_event(UserEvent::PrewarmServo);
        Self { host, view, https_only, upgrader, view_id }
    }

    /// Hides and unfocuses this view, clearing transient hover/menu state and releasing
    /// the host's active slot if this view held it.
    pub fn hide(&self) {
        self.view.hide();
        self.view.set_focused(false);
        self.host.clear_active_if(self.view.id());
        self.host.delegate.clear_hover(self.view.id());
        self.host.delegate.clear_menu_for(self.view.id());
    }
}

impl Engine for ServoEngine {
    fn kind(&self) -> EngineKind {
        EngineKind::Servo
    }

    fn blocked(&self) -> u32 {
        self.host.delegate.count(self.view.id())
    }

    fn hover_url(&self) -> Option<String> {
        self.host.delegate.hover_of(self.view.id())
    }

    fn load(&self, url: &str) {
        let verdict = servo_verdict(self.https_only.get(), &mut self.upgrader.borrow_mut(), url);
        let target = match verdict {
            Verdict::Pass => url.to_string(),
            Verdict::Upgrade(secure) => {
                let _ = self.host.delegate.proxy.send_event(UserEvent::HttpsUpgraded);
                secure
            }
            Verdict::Block => {
                let _ = self.host.delegate.proxy.send_event(UserEvent::HttpsBounced);
                return;
            }
        };
        if let Ok(url) = Url::parse(&target) {
            self.view.load(url);
        }
    }

    fn back(&self) {
        if self.view.can_go_back() {
            self.view.go_back(1);
        }
    }

    fn find(&self, text: &str, backwards: bool, clear: bool, done: Box<dyn Fn(String) + Send>) -> bool {
        self.view.evaluate_javascript(crate::find::servo_script(text, backwards, clear), move |result| {
            if let Ok(JSValue::String(json)) = result {
                done(json);
            }
        });
        true
    }

    /// Runs `js` (an expression, such as the reader extraction) in Servo and hands back its JSON
    /// text. This is what gives Servo the reader view, feed detection and page text reading.
    fn eval(&self, js: &str, done: Box<dyn Fn(String) + Send>) -> bool {
        self.view.evaluate_javascript(json_script(js), move |result| {
            if let Ok(JSValue::String(json)) = result {
                done(json);
            }
        });
        true
    }

    fn can_go_back(&self) -> bool {
        self.view.can_go_back()
    }

    fn can_go_forward(&self) -> bool {
        self.view.can_go_forward()
    }

    fn forward(&self) {
        if self.view.can_go_forward() {
            self.view.go_forward(1);
        }
    }

    fn reload(&self) {
        self.view.reload();
    }

    /// Servo has no API to cancel a load.
    fn stop(&self) {}

    fn set_zoom(&self, level: f64) {
        self.view.set_page_zoom(level as f32);
    }

    fn loading(&self) -> bool {
        self.view.load_status() != LoadStatus::Complete
    }

    fn set_visible(&self, visible: bool) {
        if !visible {
            self.hide();
            return;
        }
        self.view.show();
        self.view.resize(self.host.window.inner_size());
        self.view.set_focused(true);
        self.host.set_active(self.view.clone());
        self.host.window.set_visible(true);
        self.host.window.request_redraw();
    }

    fn suspend(&self) {
        self.hide();
    }

    fn form_dirty(&self) -> bool {
        self.host.delegate.form_dirty_of(self.view.id())
    }

    fn form_edits(&self) -> u64 {
        self.host.delegate.form_edits.get()
    }

    fn set_bounds(&self, bounds: Bounds) {
        self.host.set_bounds(bounds);
    }

    fn snapshot(&self) -> (Option<String>, Option<String>) {
        (self.view.url().map(|u| u.to_string()), self.view.page_title())
    }

    fn cookies(&self, url: &str) -> Vec<String> {
        let Ok(url) = Url::parse(url) else { return Vec::new() };
        self.host
            .servo
            .site_data_manager()
            .cookies_for_url(url, CookieSource::HTTP)
            .iter()
            .map(ToString::to_string)
            .collect()
    }

    fn clear_site_data(&self, url: &str) -> bool {
        let Some(site) = crate::site_info::site_of(url) else { return false };
        self.host.servo.site_data_manager().clear_site_data(
            &[site.as_str()],
            StorageType::Cookies | StorageType::Local | StorageType::Session,
        );
        true
    }

    /// Servo reads the page back from its own render target once the page has painted. PNG only:
    /// the thumbnail path asks for JPEG and keeps going without one.
    fn capture(&self, png: bool, done: Box<dyn FnOnce(Option<Vec<u8>>)>) -> bool {
        if !png {
            return false;
        }
        self.view.take_screenshot(None, move |result| done(result.ok().and_then(|image| crate::capture::encode_png(&image))));
        true
    }

    fn focus_page(&self) {
        self.view.set_focused(true);
    }

    fn servo_id(&self) -> Option<servo::WebViewId> {
        Some(self.view.id())
    }

    fn view_id(&self) -> Option<u64> {
        Some(self.view_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winit::keyboard::{KeyCode, PhysicalKey};

    #[test]
    fn maps_named_and_character_keys() {
        assert_eq!(logical_key(&WKey::Named(WNamed::Enter)), Some(Key::Named(NamedKey::Enter)));
        assert_eq!(logical_key(&WKey::Named(WNamed::F5)), Some(Key::Named(NamedKey::F5)));
        assert_eq!(logical_key(&WKey::Character("á".into())), Some(Key::Character("á".into())));
        assert_eq!(logical_key(&WKey::Named(WNamed::Space)), Some(Key::Character(" ".into())));
    }

    #[test]
    fn eval_scripts_are_wrapped_so_servo_returns_json_text() {
        let wrapped = json_script("(function(){return {a:1};})()");
        assert!(wrapped.starts_with("(function(){try{return JSON.stringify(("), "{wrapped}");
        assert!(wrapped.ends_with("));}catch(e){return '';}})()"), "{wrapped}");
        assert!(wrapped.contains("(function(){return {a:1};})()"));
        let article = json_script(crate::reader::SCRIPT);
        assert!(article.contains("JSON.stringify(("));
    }

    #[test]
    fn collected_names_come_from_a_string_answer_only() {
        let answer = Ok(JSValue::String(r#"{"c":["ad"],"i":["top"]}"#.to_string()));
        assert_eq!(names_of(&answer), Some((vec!["ad".to_string()], vec!["top".to_string()])));
        assert_eq!(names_of(&Ok(JSValue::Number(1.0))), None);
        assert_eq!(names_of(&Ok(JSValue::String("not json".into()))), None);
        assert_eq!(names_of(&Err(servo::JavaScriptEvaluationError::WebViewNotReady)), None);
    }

    #[test]
    fn maps_physical_codes() {
        assert_eq!(physical_code(&PhysicalKey::Code(KeyCode::KeyA)), Code::KeyA);
        assert_eq!(physical_code(&PhysicalKey::Code(KeyCode::Digit1)), Code::Digit1);
        assert_eq!(physical_code(&PhysicalKey::Code(KeyCode::ArrowLeft)), Code::ArrowLeft);
    }

    #[test]
    fn warm_pool_enforces_max_capacity_and_replenishes() {
        let mut pool = WarmPool::new(MAX_WARM_VIEWS);
        assert_eq!(pool.len(), 0);
        assert!(pool.needs_replenish());

        assert!(pool.push("blank-1"));
        assert_eq!(pool.len(), 1);
        assert!(!pool.needs_replenish());
        assert!(!pool.push("blank-2"));
        assert_eq!(pool.len(), 1);

        assert_eq!(pool.take(), Some("blank-1"));
        assert_eq!(pool.len(), 0);
        assert!(pool.needs_replenish());
        assert_eq!(pool.take(), None);

        assert!(pool.push("blank-3"));
        assert_eq!(pool.drain_all(), vec!["blank-3"]);
        assert_eq!(pool.len(), 0);
        assert!(pool.needs_replenish());
    }

    #[test]
    fn deferred_scripts_wait_for_the_flush() {
        let q: Deferred<(u32, &str)> = Deferred::default();
        assert!(q.take().is_empty());
        q.push((1, "first"));
        q.push((2, "second"));
        assert_eq!(q.take(), vec![(1, "first"), (2, "second")]);
        assert!(q.take().is_empty());
    }

    #[test]
    fn servo_https_only_upgrades_open_web_and_blocks_bounces() {
        let mut up = Upgrader::default();
        assert_eq!(servo_verdict(false, &mut up, "http://example.com/"), Verdict::Pass);
        assert_eq!(servo_verdict(true, &mut up, "http://example.com/"), Verdict::Upgrade("https://example.com/".into()));
        assert_eq!(servo_verdict(true, &mut up, "http://example.com/"), Verdict::Block);
        assert_eq!(servo_verdict(true, &mut up, "https://example.com/"), Verdict::Pass);
        assert_eq!(servo_verdict(true, &mut up, "http://127.0.0.1:8080/"), Verdict::Pass);
    }

    #[test]
    fn internal_servo_navigations_use_the_same_https_decisions_as_loads() {
        let only = Rc::new(Cell::new(true));
        let gate = HttpsGate::<u32>::new(only.clone());
        let upgrader = Rc::new(RefCell::new(Upgrader::default()));
        let id = 7;
        assert_eq!(gate.decide(id, "http://example.com/"), Verdict::Pass, "unregistered view");
        gate.register(id, upgrader.clone());
        assert_eq!(gate.decide(id, "http://example.com/"), Verdict::Upgrade("https://example.com/".into()));
        assert_eq!(gate.decide(id, "http://example.com/"), Verdict::Block, "redirect back to the upgraded address");
        assert_eq!(gate.decide(id, "https://example.com/"), Verdict::Pass);
        assert_eq!(gate.decide(id, "http://127.0.0.1:8080/"), Verdict::Pass);
        gate.note_safe(id, "https://example.com/");
        assert_eq!(gate.safe_for(id).as_deref(), Some("https://example.com/"));
        only.set(false);
        assert_eq!(gate.decide(id, "http://example.org/"), Verdict::Pass, "setting off passes");
        gate.release(id);
        assert_eq!(gate.safe_for(id), None);
        only.set(true);
        assert_eq!(gate.decide(id, "http://example.org/"), Verdict::Pass, "released view");
    }

    #[test]
    fn deferred_scripts_drop_pages_left_before_the_flush() {
        let a = Url::parse("https://example.com/a").ok();
        let b = Url::parse("https://example.com/b").ok();
        assert!(deferred_matches("https://example.com/a", a.clone()));
        assert!(!deferred_matches("https://example.com/a", b));
        assert!(!deferred_matches("https://example.com/a", None));
    }

    #[test]
    fn wake_gate_coalesces_until_reset() {
        let gate = WakeGate::default();
        assert!(gate.try_arm());
        assert!(!gate.try_arm());
        assert!(!gate.try_arm());
        gate.reset();
        assert!(gate.try_arm());
        assert!(!gate.try_arm());
    }

    #[test]
    fn warm_blank_history_action_prunes_only_initial_blank_entry() {
        let blank = Url::parse("about:blank").unwrap();
        let site = Url::parse("https://example.com").unwrap();
        let next = Url::parse("https://example.com/2").unwrap();

        assert_eq!(
            warm_blank_history_action(&[blank.clone()], 0),
            BlankHistoryAction::KeepWaiting
        );
        assert_eq!(
            warm_blank_history_action(&[blank.clone(), site.clone()], 1),
            BlankHistoryAction::Clear
        );
        assert_eq!(
            warm_blank_history_action(&[site.clone()], 0),
            BlankHistoryAction::StopTracking
        );
        assert_eq!(
            warm_blank_history_action(&[site, next], 1),
            BlankHistoryAction::StopTracking
        );
    }

    #[test]
    fn servo_options_keep_the_default_ephemeral_and_use_the_profile_dir_when_named() {
        assert_eq!(servo_opts(None).config_dir, None);
        let dir = std::path::PathBuf::from(r"C:\Users\x\AppData\Local\Godri\profiles\trabalho\servo");
        assert_eq!(servo_opts(Some(dir.clone())).config_dir, Some(dir));
    }

    #[test]
    fn tuned_preferences_bound_caches_and_disable_unused_subsystems() {
        let mut prefs = servo::Preferences::default();
        tune_preferences(&mut prefs);

        assert_eq!(prefs.network_http_cache_size, HTTP_MEMORY_CACHE_ENTRIES);
        assert_eq!(prefs.network_http_disk_cache_size, HTTP_DISK_CACHE_BYTES);
        assert_eq!(prefs.session_history_max_length, SESSION_HISTORY_LIMIT);
        assert_eq!(prefs.thread_pool_async_runtime_workers_max, ASYNC_RUNTIME_WORKERS_MAX);
        assert_eq!(prefs.thread_pool_canvas_workers, CANVAS_WORKERS_MAX);
        assert_eq!(prefs.js_mem_gc_empty_chunk_count_min, 0);
        assert_eq!(prefs.js_mem_gc_high_frequency_low_limit_mb, 64);
        assert_eq!(prefs.js_mem_gc_high_frequency_high_limit_mb, 256);
        assert_eq!(prefs.js_mem_gc_malloc_threshold_base_mb, 24);
        assert!(!prefs.dom_webxr_enabled);
        assert!(!prefs.dom_webxr_glwindow_enabled);
        assert!(!prefs.dom_webxr_hands_enabled);
        assert!(!prefs.dom_webxr_openxr_enabled);
        assert!(!prefs.dom_gamepad_enabled);
        assert!(prefs.dom_parallel_css_parsing_enabled);
        assert!(prefs.layout_style_sharing_cache_enabled);
        assert!(prefs.js_offthread_compilation_enabled);
    }

    #[test]
    fn about_pages_are_blocked_except_blank() {
        assert!(is_blocked_about("about:memory"));
        assert!(is_blocked_about("ABOUT:Memory"));
        assert!(is_blocked_about("about:config"));
        assert!(is_blocked_about("about:srcdocx"));
        assert!(!is_blocked_about(" about:srcdoc "));
        assert!(!is_blocked_about("about:blank"));
        assert!(!is_blocked_about("https://example.com/about:memory"));
        assert!(!is_blocked_about("https://example.com/"));
    }

    #[test]
    fn only_text_changing_keys_mark_a_form_dirty() {
        use winit::keyboard::{Key, NamedKey};
        let typed = |s: &str| Key::Character(s.into());
        assert!(key_changes_text(&typed("a"), true, false));
        assert!(key_changes_text(&typed("A"), true, false));
        assert!(key_changes_text(&Key::Named(NamedKey::Backspace), true, false));
        assert!(key_changes_text(&Key::Named(NamedKey::Delete), true, false));
        assert!(key_changes_text(&Key::Named(NamedKey::Enter), true, false));
        assert!(key_changes_text(&typed("v"), true, true), "paste");
        assert!(key_changes_text(&typed("X"), true, true), "cut");
        assert!(key_changes_text(&Key::Dead(None), true, false), "unknown keys count");
        assert!(!key_changes_text(&typed("c"), true, true), "copy keeps the text");
        assert!(!key_changes_text(&typed("t"), true, true), "app shortcut");
        assert!(!key_changes_text(&Key::Named(NamedKey::ArrowLeft), true, false));
        assert!(!key_changes_text(&typed("a"), false, false), "key release");
        assert!(key_changes_text(&Key::Named(NamedKey::Space), true, false), "space types a space");
    }

    #[test]
    fn menu_paste_and_cut_mark_a_form_dirty() {
        assert!(changes_text(&Native::Paste));
        assert!(changes_text(&Native::Cut));
        assert!(!changes_text(&Native::Copy));
        assert!(!changes_text(&Native::SelectAll));
    }

    #[test]
    fn no_memory_report_request_in_app_source() {
        let forbidden = [
            concat!("create_memory", "_report"),
            concat!("request_memory", "_report"),
        ];
        let mut stack = vec![std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src")];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).expect("read src dir") {
                let path = entry.expect("dir entry").path();
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
                    let src = std::fs::read_to_string(&path).expect("read rs file");
                    for needle in forbidden {
                        assert!(!src.contains(needle), "found {needle} in {}", path.display());
                    }
                }
            }
        }
    }
}

impl Drop for ServoHost {
    fn drop(&mut self) {
        if let Some(view) = self.active.borrow_mut().take() {
            self.delegate.release_view(view.id());
        }
        for view in self.warm.borrow_mut().drain_all() {
            self.delegate.release_view(view.id());
        }
    }
}

impl Drop for ServoEngine {
    fn drop(&mut self) {
        self.host.delegate.gesture_ids.borrow_mut().remove(&self.view.id());
        self.host.clear_active_if(self.view.id());
        self.host.delegate.release_view(self.view.id());
    }
}
