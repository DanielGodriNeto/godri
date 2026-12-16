//! Chromium engine: one WebView2 child view per tab.

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use winit::dpi::{LogicalPosition, LogicalSize};
use winit::event_loop::EventLoopProxy;
use winit::window::Window;

use crate::blocker::{Blocker, Notifier, PageGuard};
use crate::downloads::{claim_fails, Downloads};
use crate::engine::{Bounds, Engine, EngineKind};
use crate::https_only::{Upgrader, Verdict};
use crate::gesture::ViewRole;
use crate::site_prefs::SitePrefs;
use crate::UserEvent;

pub fn to_rect(b: Bounds) -> wry::Rect {
    wry::Rect {
        position: LogicalPosition::new(b.x, b.y).into(),
        size: LogicalSize::new(b.width, b.height).into(),
    }
}

#[derive(Default)]
struct PageInfo {
    url: Option<String>,
    title: Option<String>,
    loading: bool,
    /// The link under the mouse, already cleaned.
    hover: Option<String>,
    /// WebView2 history/audio flags cached from events so state snapshots do not
    /// make synchronous COM calls for every open tab on every tab switch.
    can_back: bool,
    can_forward: bool,
    audible: bool,
    muted: bool,
}

/// The Win32 handle of the app window, 0 when it cannot be read (a dialog then has no owner).
fn window_hwnd(window: &Window) -> isize {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match window.window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
        _ => 0,
    }
}

/// Download handlers that save into the Downloads folder and track progress.
fn with_downloads(
    builder: wry::WebViewBuilder,
    downloads: Rc<RefCell<Downloads>>,
    proxy: EventLoopProxy<UserEvent>,
    for_agent: bool,
    owner: isize,
) -> wry::WebViewBuilder {
    let (started, started_proxy) = (downloads.clone(), proxy.clone());
    builder
        .with_download_started_handler(move |url, path| {
            let mut name = path.file_name().and_then(|n| n.to_str()).unwrap_or("download").to_string();
            if for_agent && !crate::agent::confirm_download(&url, &name) {
                return false;
            }
            let mut dir = started.borrow().dir(path);
            let ask = !for_agent && started.borrow().ask_location();
            if ask {
                // Cancelling the dialog cancels the download. The risky-file check below runs on
                // the name the user ended up with, so renaming to `.exe` cannot skip it.
                let Some((chosen_dir, chosen_name)) = crate::folder_picker::save_as(owner, &dir, &name).as_deref().and_then(crate::downloads::split_choice) else {
                    return false;
                };
                (dir, name) = (chosen_dir, chosen_name);
            }
            if !for_agent && crate::risky_download::is_runnable(&name) && !crate::risky_download::confirm(&url, &name) {
                return false;
            }
            let Some(target) = started.borrow_mut().start(&url, &dir, &name, claim_fails) else {
                let _ = started_proxy.send_event(UserEvent::DownloadRefused);
                return false;
            };
            *path = target;
            let _ = started_proxy.send_event(UserEvent::StateChanged);
            true
        })
        .with_download_completed_handler(move |url, path, ok| {
            let finished = downloads.borrow_mut().finish(&url, path.as_deref(), ok);
            if finished && ok && !for_agent && downloads.borrow().reveal_when_done() {
                if let Some(file) = &path {
                    crate::downloads::reveal(&file.to_string_lossy());
                }
            }
            let _ = proxy.send_event(UserEvent::StateChanged);
        })
}

/// Injects the gesture script and listens for its messages. Only normal tabs
/// get it: agent tabs and web panels have no script and no IPC handler.
/// The message carries this view's id, so the core can tell who sent it.
fn with_gestures(
    builder: wry::WebViewBuilder,
    role: ViewRole,
    view_id: u64,
    proxy: EventLoopProxy<UserEvent>,
    form_dirty: Rc<Cell<bool>>,
) -> wry::WebViewBuilder {
    if !role.has_gestures() {
        return builder;
    }
    let nonce = crate::gesture::new_nonce();
    let script = crate::gesture::script(&nonce);
    // Its own nonce: a page that sees this one (it is posted on every edit) must not be able to forge gestures.
    let form_nonce = crate::gesture::new_nonce();
    let form_script = crate::form_guard::script(&form_nonce);
    builder.with_initialization_script(script).with_initialization_script(form_script).with_ipc_handler(move |request| {
        if let Some(strokes) = crate::gesture::from_message(&nonce, request.body()) {
            let _ = proxy.send_event(UserEvent::Gesture(view_id, strokes.to_string()));
        } else if let Some(dirty) = crate::form_guard::from_message(&form_nonce, request.body()) {
            form_dirty.set(dirty);
        }
    })
}

/// Decides each top-level navigation: agent views stay inside the agent rules; normal tabs
/// with "only HTTPS" on hand an `http://` address back to the core as its `https://` twin.
fn navigation_handler(role: ViewRole, view_id: u64, https_only: Rc<Cell<bool>>, proxy: EventLoopProxy<UserEvent>) -> impl Fn(String) -> bool + 'static {
    let upgrader = RefCell::new(Upgrader::default());
    move |next| {
        if role == ViewRole::Agent {
            return crate::agent::rules::allows_navigation(&next);
        }
        if !role.is_user_tab() || !https_only.get() {
            return true;
        }
        match upgrader.borrow_mut().decide(&next) {
            Verdict::Pass => true,
            Verdict::Upgrade(secure) => {
                let _ = proxy.send_event(UserEvent::HttpsUpgrade(view_id, secure));
                false
            }
            Verdict::Block => {
                let _ = proxy.send_event(UserEvent::HttpsBounced);
                false
            }
        }
    }
}

/// Drops ad and tracker requests, hides ad elements and applies the site's choices (images
/// and scripts off) in normal tabs. Agent tabs and web panels are never filtered.
fn with_blocking(view: &Rc<wry::WebView>, role: ViewRole, blocker: Arc<Blocker>, sites: Rc<RefCell<SitePrefs>>, info: Rc<RefCell<PageInfo>>, guard: Rc<PageGuard>, proxy: EventLoopProxy<UserEvent>) {
    if !role.is_user_tab() {
        return;
    }
    // Weak: WebView2 owns this handler, so a strong reference would make the view live forever.
    let (script_view, script_sites) = (Rc::downgrade(view), sites.clone());
    crate::webview2_ext::on_navigation_start(view, move |uri| {
        if let Some(view) = script_view.upgrade() {
            crate::webview2_ext::set_scripts_enabled(&view, !script_sites.borrow().for_url(uri).no_scripts);
        }
    });
    let nav_guard = guard.clone();
    crate::webview2_ext::on_navigation_start(view, move |uri| nav_guard.navigating(uri));
    let notifier = Notifier::new(proxy);
    let cosmetic = blocker.clone();
    crate::webview2_ext::on_cosmetics(view, move |uri, found| cosmetic.cosmetic_css(uri, found));
    let scriptlets = blocker.clone();
    crate::webview2_ext::on_page_script(view, move |uri| scriptlets.scriptlet_js(uri));
    crate::webview2_ext::on_requests(view, move |uri, load| {
        let page = info.borrow().url.clone();
        if crate::site_actions::drops_for_site(&sites.borrow(), page.as_deref(), load) {
            return true;
        }
        let dropped = guard.should_drop(&blocker, uri, page.as_deref(), load);
        if dropped {
            notifier.wake();
        }
        dropped
    });
}

pub struct ChromiumEngine {
    view: Rc<wry::WebView>,
    /// Sender id of this view's gesture messages.
    view_id: u64,
    /// `CapturePreview` only completes for a shown view.
    visible: Cell<bool>,
    /// Where the view belongs, for putting it back after an off-screen capture.
    bounds: Rc<Cell<Bounds>>,
    info: Rc<RefCell<PageInfo>>,
    /// Requests dropped by the blocker on this page.
    guard: Rc<PageGuard>,
    /// The page holds typed text nothing has sent yet.
    form_dirty: Rc<Cell<bool>>,
    /// Prompts this view raised are denied when it goes away.
    permissions: crate::permissions::Shared,
}

impl ChromiumEngine {
    /// `cookies` (Set-Cookie strings) are installed before the page loads,
    /// so a login carried over from Servo is in place on the first request.
    pub fn new(
        window: &Window,
        url: &str,
        cookies: &[String],
        bounds: Bounds,
        proxy: EventLoopProxy<UserEvent>,
        downloads: Rc<RefCell<Downloads>>,
        role: ViewRole,
        blocker: Arc<Blocker>,
        sites: Rc<RefCell<SitePrefs>>,
        autofill: bool,
        https_only: Rc<Cell<bool>>,
        permissions: crate::permissions::Shared,
    ) -> wry::Result<Self> {
        let for_agent = role == ViewRole::Agent;
        let first_url = if cookies.is_empty() { url } else { "about:blank" };
        let info = Rc::new(RefCell::new(PageInfo::default()));
        let (title_info, title_proxy) = (info.clone(), proxy.clone());
        let (load_info, load_proxy) = (info.clone(), proxy.clone());
        let key_proxy = proxy.clone();
        let gesture_proxy = proxy.clone();
        let guard_proxy = proxy.clone();
        let upgrade_proxy = proxy.clone();
        let view_id = crate::gesture::new_view_id();
        let builder = with_downloads(crate::extensions::enable(crate::devtools::apply(wry::WebViewBuilder::new().with_incognito(role.in_private_profile()))), downloads, proxy.clone(), for_agent, window_hwnd(window));
        let form_dirty = Rc::new(Cell::new(false));
        let load_dirty = form_dirty.clone();
        let navigation = navigation_handler(role, view_id, https_only, upgrade_proxy);
        let view_slot = Rc::new(OnceCell::<Rc<wry::WebView>>::new());
        let load_view = view_slot.clone();
        let view = with_gestures(builder, role, view_id, gesture_proxy, form_dirty.clone())
            .with_navigation_handler(navigation)
            .with_url(first_url)
            .with_bounds(to_rect(bounds))
            .with_document_title_changed_handler(move |title| {
                title_info.borrow_mut().title = Some(title);
                let _ = title_proxy.send_event(UserEvent::PageChanged);
            })
            .with_on_page_load_handler(move |event, url| {
                if matches!(event, wry::PageLoadEvent::Started) {
                    load_dirty.set(false);
                }
                let flags = load_view.get().map(|v| crate::webview2_ext::history_flags(v));
                let mut info = load_info.borrow_mut();
                info.url = Some(url);
                info.loading = matches!(event, wry::PageLoadEvent::Started);
                if let Some((back, forward)) = flags {
                    info.can_back = back;
                    info.can_forward = forward;
                }
                drop(info);
                let _ = load_proxy.send_event(UserEvent::PageChanged);
            })
            .build_as_child(window)?;
        let view = Rc::new(view);
        let _ = view_slot.set(view.clone());
        {
            let mut page = info.borrow_mut();
            let (back, forward) = crate::webview2_ext::history_flags(&view);
            page.can_back = back;
            page.can_forward = forward;
            page.audible = crate::webview2_ext::playing_audio(&view);
            page.muted = crate::webview2_ext::is_muted(&view);
        }
        let (hover_info, hover_proxy) = (info.clone(), guard_proxy.clone());
        crate::webview2_ext::on_status_text(&view, move |text| {
            hover_info.borrow_mut().hover = crate::hover::clean(&text);
            let _ = hover_proxy.send_event(UserEvent::StateChanged);
        });
        let asker = match role {
            ViewRole::Tab => crate::permissions::Asker::Tab,
            ViewRole::Private => crate::permissions::Asker::Private,
            ViewRole::Panel => crate::permissions::Asker::Panel,
            ViewRole::Agent => crate::permissions::Asker::Agent,
        };
        let (hub, perm_proxy) = (permissions.clone(), guard_proxy.clone());
        crate::webview2_ext::on_permission(&view, move |uri, kind, resolve| {
            let outcome = hub.borrow_mut().request(asker, view_id, uri, kind, resolve, std::time::Instant::now());
            match outcome {
                crate::permissions::Outcome::Now(decision, resolve) => resolve(decision),
                crate::permissions::Outcome::Asked(_) => {
                    let _ = perm_proxy.send_event(UserEvent::StateChanged);
                }
            }
        });
        let (audio_info, audio_view, audio_proxy) = (info.clone(), Rc::downgrade(&view), proxy.clone());
        crate::webview2_ext::on_audio_change(&view, move || {
            let audible = audio_view.upgrade().is_some_and(|v| crate::webview2_ext::playing_audio(&v));
            audio_info.borrow_mut().audible = audible;
            let _ = audio_proxy.send_event(UserEvent::StateChanged);
        });
        crate::webview2_ext::on_key_down(&view, move |vk, ctrl, shift, alt| {
            let Some(press) = crate::shortcut_keys::translate(vk, ctrl, shift, alt).filter(crate::shortcut_keys::swallow) else {
                return false;
            };
            let _ = key_proxy.send_event(UserEvent::Key(press));
            true
        });
        if role.is_user_tab() {
            let menu_proxy = guard_proxy.clone();
            crate::webview2_ext::on_context_menu(&view, move |placement, goal| {
                let _ = menu_proxy.send_event(UserEvent::PageMenuOpen(view_id, placement, goal));
            });
        }
        crate::webview2_ext::set_password_autofill(&view, role.autofill(autofill));
        let guard = Rc::new(PageGuard::default());
        with_blocking(&view, role, blocker, sites, info.clone(), guard.clone(), guard_proxy);
        if !cookies.is_empty() {
            for raw in cookies {
                if let Ok(cookie) = cookie::Cookie::parse(raw.as_str()) {
                    let _ = view.set_cookie(&cookie);
                }
            }
            view.load_url(url)?;
        }
        Ok(Self { view, view_id, visible: Cell::new(true), bounds: Rc::new(Cell::new(bounds)), info, guard, form_dirty, permissions })
    }

    fn run(&self, js: &str) {
        let _ = self.view.evaluate_script(js);
    }
}

/// Far outside the window: shown for the compositor, never seen by the user.
const PARKED: Bounds = Bounds { x: -30_000.0, y: 0.0, width: 1280.0, height: 800.0 };

impl ChromiumEngine {
    /// A hidden page renders no frames, so its capture would wait for a timeout.
    /// The view is shown far outside the window for the capture, then hidden again.
    fn capture_parked(&self, png: bool, done: Box<dyn FnOnce(Option<Vec<u8>>)>) -> bool {
        let (view, home) = (self.view.clone(), self.bounds.clone());
        let _ = view.set_bounds(to_rect(PARKED));
        let _ = view.set_visible(true);
        let started = crate::webview2_ext::capture(&self.view, png, Box::new(move |bytes| {
            let _ = view.set_bounds(to_rect(home.get()));
            let _ = view.set_visible(false);
            done(bytes);
        }));
        if !started {
            let _ = self.view.set_bounds(to_rect(self.bounds.get()));
            let _ = self.view.set_visible(false);
        }
        started
    }
}

impl Drop for ChromiumEngine {
    fn drop(&mut self) {
        let handles = self.permissions.borrow_mut().drop_view(self.view_id);
        crate::permissions::deny_all(handles);
    }
}

impl Engine for ChromiumEngine {
    fn destroy(&self) -> bool {
        crate::webview2_ext::close_view(&self.view)
    }

    fn kind(&self) -> EngineKind {
        EngineKind::Chromium
    }

    fn load(&self, url: &str) {
        if self.view.load_url(url).is_ok() {
            self.info.borrow_mut().loading = true;
        }
    }

    fn back(&self) {
        self.run("history.back()");
    }

    fn forward(&self) {
        self.run("history.forward()");
    }

    fn reload(&self) {
        let _ = self.view.reload();
    }

    fn stop(&self) {
        self.run("window.stop()");
    }

    fn set_mobile(&self, mobile: bool) -> bool {
        crate::webview2_ext::set_mobile(&self.view, mobile)
    }

    fn set_zoom(&self, level: f64) {
        let _ = self.view.zoom(level);
    }

    fn loading(&self) -> bool {
        self.info.borrow().loading
    }

    fn set_visible(&self, visible: bool) {
        let changed = self.visible.replace(visible) != visible;
        // Back to Normal before the page shows, Low only once it is hidden: the page is never
        // visible while WebView2 still trims it.
        if changed && visible {
            crate::webview2_ext::apply_memory_level(&self.view, true);
        }
        let _ = self.view.set_visible(visible);
        if changed && !visible {
            crate::webview2_ext::apply_memory_level(&self.view, false);
        }
    }

    fn suspend(&self) {
        // WebView2 only suspends hidden views, and a page playing sound must go on.
        if !self.visible.get() && !self.audible() {
            crate::webview2_ext::try_suspend(&self.view);
        }
    }

    fn set_bounds(&self, bounds: Bounds) {
        self.bounds.set(bounds);
        let _ = self.view.set_bounds(to_rect(bounds));
    }

    fn snapshot(&self) -> (Option<String>, Option<String>) {
        let info = self.info.borrow();
        (info.url.clone(), info.title.clone())
    }

    fn eval(&self, js: &str, done: Box<dyn Fn(String) + Send>) -> bool {
        // Scripts do not run in a suspended page.
        crate::webview2_ext::resume(&self.view);
        self.view.evaluate_script_with_callback(js, done).is_ok()
    }

    fn capture(&self, png: bool, done: Box<dyn FnOnce(Option<Vec<u8>>)>) -> bool {
        if self.visible.get() {
            return crate::webview2_ext::capture(&self.view, png, done);
        }
        self.capture_parked(png, done)
    }

    fn capture_full(&self, done: Box<dyn FnOnce(Option<Vec<u8>>)>) -> bool {
        crate::webview2_ext::capture_full(&self.view, done)
    }

    fn print(&self) -> bool {
        crate::webview2_ext::print_ui(&self.view)
    }

    fn save_pdf(&self, path: &std::path::Path, options: crate::print::PdfOptions, done: Box<dyn FnOnce(bool)>) -> bool {
        crate::webview2_ext::print_to_pdf(&self.view, path, options, done)
    }

    fn view_id(&self) -> Option<u64> {
        Some(self.view_id)
    }

    fn blocked(&self) -> u32 {
        self.guard.blocked()
    }

    fn hover_url(&self) -> Option<String> {
        self.info.borrow().hover.clone()
    }

    fn can_go_back(&self) -> bool {
        self.info.borrow().can_back
    }

    fn can_go_forward(&self) -> bool {
        self.info.borrow().can_forward
    }

    fn form_dirty(&self) -> bool {
        self.form_dirty.get()
    }

    fn audible(&self) -> bool {
        self.info.borrow().audible
    }

    fn muted(&self) -> bool {
        self.info.borrow().muted
    }

    fn on_focus(&self, handler: Box<dyn Fn()>) {
        crate::webview2_ext::on_got_focus(&self.view, handler);
    }

    fn set_password_autofill(&self, on: bool) {
        crate::webview2_ext::set_password_autofill(&self.view, on);
    }

    fn set_muted(&self, muted: bool) {
        crate::webview2_ext::set_muted(&self.view, muted);
        self.info.borrow_mut().muted = crate::webview2_ext::is_muted(&self.view);
    }

    fn cookies(&self, url: &str) -> Vec<String> {
        self.view
            .cookies_for_url(url)
            .map(|list| list.iter().map(ToString::to_string).collect())
            .unwrap_or_default()
    }
}
