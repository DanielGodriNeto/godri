//! Chromium engine: one WebView2 child view per tab.

use std::cell::{Cell, OnceCell, RefCell};
use std::path::Path;
use std::rc::Rc;
use std::sync::{mpsc, Arc};

use webview2_com::Microsoft::Web::WebView2::Win32::{
    CreateCoreWebView2EnvironmentWithOptions, ICoreWebView2Environment,
    ICoreWebView2EnvironmentOptions, ICoreWebView2_3, ICoreWebView2_4, COREWEBVIEW2_DOWNLOAD_STATE,
    COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS,
};
use webview2_com::{
    take_pwstr, wait_with_pump, CoreWebView2EnvironmentOptions, CreateCoreWebView2EnvironmentCompletedHandler,
    DownloadStartingEventHandler,
    TrySuspendCompletedHandler,
};
use windows::core::{Interface, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{E_POINTER, E_UNEXPECTED};
use winit::dpi::{LogicalPosition, LogicalSize};
use winit::event_loop::EventLoopProxy;
use winit::window::Window;
use wry::{WebViewBuilderExtWindows, WebViewExtWindows};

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
    /// Last scroll offset reported by the page, kept in memory for discard/restore.
    scroll: (f64, f64),
    /// Certificate error of this tab, memory only (see `cert_alert`).
    cert: crate::cert_alert::CertAlert,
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
            if for_agent {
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

/// Gives each download started on `view` a way to be cancelled. Registered after wry's own
/// handler, so the target path is already the one `Downloads` claimed.
fn with_cancel(view: &wry::WebView, downloads: Rc<RefCell<Downloads>>) -> windows::core::Result<()> {
    let handler = DownloadStartingEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else { return Ok(()) };
        let mut path = PWSTR::null();
        // SAFETY: the event arguments are alive during the callback; `take_pwstr` frees the string.
        let (operation, path) = unsafe {
            args.ResultFilePath(&mut path)?;
            (args.DownloadOperation()?, take_pwstr(path))
        };
        let stop = move || {
            let mut state = COREWEBVIEW2_DOWNLOAD_STATE::default();
            // SAFETY: plain calls on a live operation, on the UI thread.
            unsafe {
                operation.State(&mut state).is_ok()
                    && state == COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS
                    && operation.Cancel().is_ok()
            }
        };
        downloads.borrow_mut().set_canceller(Path::new(&path), Box::new(stop));
        Ok(())
    }));
    let core: ICoreWebView2_4 = view.webview().cast()?;
    let mut token = Default::default();
    // SAFETY: the view is alive; it keeps the handler until it is destroyed.
    unsafe { core.add_DownloadStarting(&handler, &mut token) }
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
    info: Rc<RefCell<PageInfo>>,
) -> wry::WebViewBuilder {
    if !role.has_gestures() {
        return builder;
    }
    let nonce = crate::gesture::new_nonce();
    let script = crate::gesture::script(&nonce);
    // Its own nonce: a page that sees this one (it is posted on every edit) must not be able to forge gestures.
    let form_nonce = crate::gesture::new_nonce();
    let form_script = crate::form_guard::script(&form_nonce);
    let scroll_nonce = crate::gesture::new_nonce();
    let scroll_script = crate::scroll_memory::script(&scroll_nonce);
    builder
        .with_initialization_script(script)
        .with_initialization_script(form_script)
        .with_initialization_script(scroll_script)
        .with_ipc_handler(move |request| {
            if let Some(strokes) = crate::gesture::from_message(&nonce, request.body()) {
                let _ = proxy.send_event(UserEvent::Gesture(view_id, strokes.to_string()));
            } else if let Some(gesture) = crate::gesture::from_rocker_message(&nonce, request.body()) {
                let _ = proxy.send_event(UserEvent::Rocker(view_id, gesture));
            } else if let Some(dirty) = crate::form_guard::from_message(&form_nonce, request.body()) {
                form_dirty.set(dirty);
            } else if let Some((x, y)) = crate::scroll_memory::from_message(&scroll_nonce, request.body()) {
                info.borrow_mut().scroll = (x, y);
            }
        })
}

/// What a new-window request from a view becomes.
#[derive(Debug, PartialEq, Eq)]
enum PopupAction {
    /// A user tab asked for a page: open it in a Godri tab instead of a browser window.
    Open(String),
    /// An agent tab tried to open a window: cancel it and report the destination in its status.
    BlockAgent(String),
    /// No window and no report (inactive view, panel or a non-web address).
    Deny,
}

fn popup_action(role: ViewRole, active: bool, url: &str) -> PopupAction {
    if role == ViewRole::Agent {
        return match crate::page_menu::web_url(url) {
            Some(target) => PopupAction::BlockAgent(target),
            None => PopupAction::Deny,
        };
    }
    match popup_target(role, active, url) {
        Some(target) => PopupAction::Open(target),
        None => PopupAction::Deny,
    }
}

/// Address a popup request (`window.open`, `target=_blank`) opens in a Godri tab.
/// Only user tabs, while the view is still active, may open http(s) pages; agent tabs and
/// panels stay in control of their own views.
fn popup_target(role: ViewRole, active: bool, url: &str) -> Option<String> {
    (active && role.is_user_tab()).then(|| crate::page_menu::web_url(url)).flatten()
}

/// Decides each top-level navigation: agent views stay inside the agent rules; normal tabs
/// with "only HTTPS" on hand an `http://` address back to the core as its `https://` twin.
fn navigation_handler(role: ViewRole, view_id: u64, https_only: Rc<Cell<bool>>, proxy: EventLoopProxy<UserEvent>, active: Rc<Cell<bool>>, permissions: crate::permissions::Shared) -> impl Fn(String) -> bool + 'static {
    let upgrader = RefCell::new(Upgrader::default());
    move |next| {
        // What the page being left was still asking is denied.
        if crate::permissions::leave_page(&permissions, view_id) {
            let _ = proxy.send_event(UserEvent::StateChanged);
        }
        if !active.get() {
            return true;
        }
        if role == ViewRole::Agent {
            return crate::agent::rules::check_agent_navigation(&next);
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
#[allow(clippy::too_many_arguments)]
fn with_blocking(view: &Rc<wry::WebView>, role: ViewRole, blocker: Arc<Blocker>, sites: Rc<RefCell<SitePrefs>>, info: Rc<RefCell<PageInfo>>, guard: Rc<PageGuard>, proxy: EventLoopProxy<UserEvent>, active: Rc<Cell<bool>>) -> Option<Rc<crate::webview2_ext::RequestFilter>> {
    if !role.is_user_tab() {
        return None;
    }
    let notifier = Notifier::new(proxy);
    let (req_blocker, req_sites, req_on) = (blocker.clone(), sites.clone(), active.clone());
    let (decide_blocker, decide_sites, decide_guard) = (blocker.clone(), sites.clone(), guard.clone());
    let requests = crate::webview2_ext::on_requests(
        view,
        move || req_on.get() && (req_blocker.mode() != crate::blocker::Mode::Off || req_sites.borrow().has_no_images()),
        move |uri, load| {
            let info_ref = info.borrow();
            let page = info_ref.url.as_deref();
            if crate::site_actions::drops_for_site(&decide_sites.borrow(), page, load) {
                return true;
            }
            let dropped = decide_guard.should_drop(&decide_blocker, uri, page, load);
            if dropped {
                notifier.wake();
            }
            dropped
        },
    );
    // Weak: WebView2 owns this handler, so a strong reference would make the view live forever.
    let (script_view, script_sites, nav_guard, nav_active) = (Rc::downgrade(view), sites, guard, active.clone());
    let nav_filter = requests.clone();
    let scripts_enabled = Cell::new(true);
    // Observe-only certificate signal. Older runtimes raise no event: the tab stays neutral.
    let cert_info = info.clone();
    if !crate::webview2_ext::on_server_certificate_error(view, move |uri| {
        cert_info.borrow_mut().cert.error_detected(uri);
    }) {
        static NOTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if !NOTED.swap(true, std::sync::atomic::Ordering::Relaxed) {
            eprintln!("godri: runtime sem evento de certificado (ICoreWebView2_14); aviso desligado");
        }
    }
    let done_info = info.clone();
    crate::webview2_ext::on_navigation_completed(view, move |success| {
        done_info.borrow_mut().cert.navigation_completed(success);
    });
    crate::webview2_ext::on_navigation_start(view, move |uri| {
        if !nav_active.get() {
            return;
        }
        if let Some(filter) = &nav_filter {
            filter.sync();
        }
        nav_guard.navigating(uri);
        let prefs = script_sites.borrow();
        let wanted = if !prefs.has_no_scripts() && scripts_enabled.get() {
            true
        } else {
            !prefs.for_url(uri).no_scripts
        };
        drop(prefs);
        if scripts_enabled.replace(wanted) != wanted {
            if let Some(view) = script_view.upgrade() {
                crate::webview2_ext::set_scripts_enabled(&view, wanted);
            }
        }
    });
    let (cosmetic, cosmetic_active, cos_on) = (blocker.clone(), blocker.clone(), active.clone());
    crate::webview2_ext::on_cosmetics(
        view,
        move || cos_on.get() && cosmetic_active.mode() == crate::blocker::Mode::Ads && cosmetic_active.ready(),
        move |uri, found| cosmetic.cosmetic_css(uri, found),
    );
    let (scriptlets, scriptlets_active, scr_on) = (blocker.clone(), blocker, active);
    crate::webview2_ext::on_page_script(
        view,
        move || scr_on.get() && scriptlets_active.mode() == crate::blocker::Mode::Ads && scriptlets_active.ready(),
        move |uri| scriptlets.scriptlet_js(uri),
    );
    requests
}

/// Script that navigates the current document while replacing its history entry, so the
/// bootstrap/warm `about:blank` does not stay behind as a Back target.
fn replace_script(url: &str) -> String {
    format!("location.replace({})", serde_json::to_string(url).unwrap_or_else(|_| "\"about:blank\"".into()))
}

/// First real navigation of a view that was created on `about:blank`: replaces that entry.
fn navigate_initial(view: &wry::WebView, url: &str) -> wry::Result<()> {
    if view.evaluate_script(&replace_script(url)).is_err() {
        view.load_url(url)?;
    }
    Ok(())
}

/// True for the bootstrap `about:blank` load events of a view that was created with a real
/// address: they must not clear the loading flag or overwrite the page URL while the real
/// navigation is pending (and they must not count as a page change).
fn ignore_bootstrap_blank(initial_is_blank: bool, event_url: &str) -> bool {
    !initial_is_blank && event_url.eq_ignore_ascii_case("about:blank")
}

/// Only normal user tabs (`ViewRole::Tab`) may claim or populate a pre-warmed WebView2.
/// Private tabs (`InPrivate`) and AI agent tabs MUST remain strictly isolated and never
/// share or reuse a pre-warmed view with the default profile.
pub fn allows_warm(role: ViewRole) -> bool {
    role == ViewRole::Tab
}

/// Wry's default disabled features combined with unused Chromium background features so
/// the single `--disable-features` switch preserves both sets.
const LEAN_DISABLED_FEATURES: &str =
    "msWebOOUI,msPdfOOUI,msSmartScreenProtection,Translate,OptimizationHints,MediaRouter";

const LEAN_BROWSER_FLAGS: &[&str] = &[
    "--disable-background-networking",
    "--disable-breakpad",
    "--disable-component-update",
    "--disable-domain-reliability",
    // Many tabs share a small renderer pool instead of one renderer each.
    "--renderer-process-limit=4",
    "--process-per-site",
];

fn parse_devtools_port(value: &str) -> Option<u16> {
    value.trim().parse::<u16>().ok().filter(|p| *p >= 1024)
}

pub(crate) fn build_browser_args(devtools_port: Option<&str>, proxy_arg: Option<&str>) -> String {
    let mut args = format!("--disable-features={LEAN_DISABLED_FEATURES}");
    for flag in LEAN_BROWSER_FLAGS {
        args.push(' ');
        args.push_str(flag);
    }
    if let Some(port) = devtools_port.and_then(parse_devtools_port) {
        args.push_str(&format!(
            " --remote-debugging-port={port} --remote-debugging-address=127.0.0.1"
        ));
    }
    if let Some(proxy) = proxy_arg {
        args.push(' ');
        args.push_str(proxy);
    }
    args
}

/// Builds lean Chromium browser arguments while keeping DevTools port and proxy settings intact.
pub fn lean_browser_args() -> String {
    let port = std::env::var("GODRI_DEVTOOLS_PORT").ok();
    let proxy = crate::net_proxy::current().chromium_arg();
    build_browser_args(port.as_deref(), proxy.as_deref())
}

thread_local! {
    static SHARED_DEFAULT_ENV: RefCell<Option<ICoreWebView2Environment>> = const { RefCell::new(None) };
}

fn create_shared_environment(user_data_dir: Option<&Path>) -> Option<ICoreWebView2Environment> {
    let data_directory = user_data_dir.map(|p| HSTRING::from(p.as_os_str())).unwrap_or_default();
    let options = CoreWebView2EnvironmentOptions::default();
    // SAFETY: `options` is uniquely owned here before its COM interface is passed to WebView2.
    unsafe {
        options.set_additional_browser_arguments(lean_browser_args());
        options.set_are_browser_extensions_enabled(true);
    }
    let (tx, rx) = mpsc::channel();
    let handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
        move |error_code, environment| {
            let result = (|| -> windows::core::Result<ICoreWebView2Environment> {
                error_code?;
                environment.ok_or_else(|| windows::core::Error::from(E_POINTER))
            })();
            tx.send(result)
                .map_err(|_| windows::core::Error::from(E_UNEXPECTED))
        },
    ));
    // SAFETY: `data_directory`, options COM interface, and handler outlive the call; WebView2 retains
    // its own COM reference to `handler` until the async creation completes.
    unsafe {
        CreateCoreWebView2EnvironmentWithOptions(
            PCWSTR::null(),
            &data_directory,
            &ICoreWebView2EnvironmentOptions::from(options),
            &handler,
        )
        .ok()?;
    }
    wait_with_pump(rx).ok()?.ok()
}

/// Returns a shared WebView2 environment configured with lean browser arguments and
/// extensions enabled so native-UI Chromium tabs share a single browser process.
/// When `user_data_dir` is `None`, caches the default environment on the UI thread.
pub fn shared_environment(user_data_dir: Option<&Path>) -> Option<ICoreWebView2Environment> {
    if user_data_dir.is_none() {
        if let Some(existing) = SHARED_DEFAULT_ENV.with(|cell| cell.borrow().clone()) {
            return Some(existing);
        }
    }
    let env = create_shared_environment(user_data_dir)?;
    if user_data_dir.is_none() {
        SHARED_DEFAULT_ENV.with(|cell| {
            *cell.borrow_mut() = Some(env.clone());
        });
    }
    Some(env)
}

fn should_suspend_on_hide(active: bool, audible: bool, loading: bool, role: ViewRole) -> bool {
    active && !audible && !loading && role != ViewRole::Panel
}

#[derive(Default)]
struct SuspendState {
    suspended: Cell<bool>,
    epoch: Cell<u64>,
}

impl SuspendState {
    fn begin_suspend(&self) -> u64 {
        self.epoch.get()
    }

    fn finish_suspend(&self, token: u64, ok: bool) {
        if ok && self.epoch.get() == token {
            self.suspended.set(true);
        }
    }

    fn clear(&self) -> bool {
        self.epoch.set(self.epoch.get().wrapping_add(1));
        self.suspended.replace(false)
    }

    fn is_suspended(&self) -> bool {
        self.suspended.get()
    }
}

/// Pre-warmed hidden WebView2 bound strictly to `ViewRole::Tab` (default profile).
pub struct WarmView {
    engine: ChromiumEngine,
    active: Rc<Cell<bool>>,
}

impl WarmView {
    pub fn destroy(self) {
        let _ = self.engine.destroy();
    }
}

pub struct ChromiumEngine {
    view: Rc<wry::WebView>,
    /// Sender id of this view's gesture messages.
    view_id: u64,
    /// `CapturePreview` only completes for a shown view.
    visible: Cell<bool>,
    /// Tracks renderer suspension state and invalidates stale async `TrySuspend` completions.
    suspend_state: Rc<SuspendState>,
    /// Scroll offset to apply once the page finishes loading (after a discard/restore).
    pending_scroll: Rc<Cell<Option<(f64, f64)>>>,
    /// False only while an unclaimed `WarmView` is waiting in the pool.
    active: Rc<Cell<bool>>,
    role: ViewRole,
    /// Where the view belongs, for putting it back after an off-screen capture.
    bounds: Rc<Cell<Bounds>>,
    info: Rc<RefCell<PageInfo>>,
    /// Requests dropped by the blocker on this page.
    guard: Rc<PageGuard>,
    /// The page holds typed text nothing has sent yet.
    form_dirty: Rc<Cell<bool>>,
    /// Prompts this view raised are denied when it goes away.
    permissions: crate::permissions::Shared,
    /// Attached WebView2 request filter, toggled with the blocker and site preferences.
    request_filter: Option<Rc<crate::webview2_ext::RequestFilter>>,
}

impl ChromiumEngine {
    /// Pre-warms a hidden `about:blank` WebView2 for a future `ViewRole::Tab`.
    #[allow(clippy::too_many_arguments)]
    pub fn prewarm(
        window: &Window,
        env: Option<&ICoreWebView2Environment>,
        bounds: Bounds,
        proxy: EventLoopProxy<UserEvent>,
        downloads: Rc<RefCell<Downloads>>,
        blocker: Arc<Blocker>,
        sites: Rc<RefCell<SitePrefs>>,
        autofill: bool,
        https_only: Rc<Cell<bool>>,
        permissions: crate::permissions::Shared,
    ) -> wry::Result<WarmView> {
        let _span = crate::startup_trace::span("ChromiumEngine::prewarm");
        let active = Rc::new(Cell::new(false));
        let engine = Self::build_inner(
            window,
            env,
            "about:blank",
            &[],
            bounds,
            proxy,
            downloads,
            ViewRole::Tab,
            blocker,
            sites,
            autofill,
            https_only,
            permissions,
            false,
            active.clone(),
        )?;
        Ok(WarmView { engine, active })
    }

    /// Claims a pre-warmed `WarmView` for a `ViewRole::Tab` navigation.
    pub fn claim_warm(
        warm: WarmView,
        url: &str,
        cookies: &[String],
        bounds: Bounds,
        autofill: bool,
    ) -> wry::Result<Self> {
        let _span = crate::startup_trace::span("ChromiumEngine::claim_warm");
        let WarmView { engine, active } = warm;
        engine.clear_suspended_and_resume();
        *engine.info.borrow_mut() = PageInfo { loading: true, ..PageInfo::default() };
        engine.pending_scroll.set(None);
        engine.form_dirty.set(false);
        engine.guard.reset();
        engine.bounds.set(bounds);
        let _ = engine.view.set_bounds(to_rect(bounds));
        crate::webview2_ext::set_password_autofill(&engine.view, ViewRole::Tab.autofill(autofill));
        active.set(true);
        // The warm view was built inactive (filter detached); attach it before the first request.
        engine.sync_request_filter();
        if !cookies.is_empty() {
            for raw in cookies {
                if let Ok(cookie) = cookie::Cookie::parse(raw.as_str()) {
                    let _ = engine.view.set_cookie(&cookie);
                }
            }
        }
        navigate_initial(&engine.view, url)?;
        Ok(engine)
    }

    /// `cookies` (Set-Cookie strings) are installed before the page loads,
    /// so a login carried over from Servo is in place on the first request.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        window: &Window,
        env: Option<&ICoreWebView2Environment>,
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
        let _span = crate::startup_trace::span("ChromiumEngine::new");
        let active = Rc::new(Cell::new(true));
        Self::build_inner(
            window,
            env,
            url,
            cookies,
            bounds,
            proxy,
            downloads,
            role,
            blocker,
            sites,
            autofill,
            https_only,
            permissions,
            true,
            active,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn build_inner(
        window: &Window,
        env: Option<&ICoreWebView2Environment>,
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
        visible: bool,
        active: Rc<Cell<bool>>,
    ) -> wry::Result<Self> {
        let for_agent = role == ViewRole::Agent;
        let initial_is_blank = url.eq_ignore_ascii_case("about:blank");
        let initial_loading = !initial_is_blank;
        let info = Rc::new(RefCell::new(PageInfo { loading: initial_loading, ..PageInfo::default() }));
        let (title_info, title_proxy, title_active) = (info.clone(), proxy.clone(), active.clone());
        let (load_info, load_proxy, load_active) = (info.clone(), proxy.clone(), active.clone());
        let audio_active = active.clone();
        let (key_proxy, key_active) = (proxy.clone(), active.clone());
        let gesture_proxy = proxy.clone();
        let guard_proxy = proxy.clone();
        let upgrade_proxy = proxy.clone();
        let view_id = crate::gesture::new_view_id();
        let mut builder = wry::WebViewBuilder::new()
            .with_incognito(role.in_private_profile())
            .with_visible(visible)
            .with_additional_browser_args(lean_browser_args());
        if let Some(env) = env.cloned().or_else(|| shared_environment(None)) {
            builder = builder.with_environment(env);
        }
        let builder = with_downloads(crate::extensions::enable(builder), downloads.clone(), proxy.clone(), for_agent, window_hwnd(window));
        let form_dirty = Rc::new(Cell::new(false));
        let load_dirty = form_dirty.clone();
        let pending_scroll = Rc::new(Cell::new(None));
        let load_scroll = pending_scroll.clone();
        let navigation = navigation_handler(role, view_id, https_only, upgrade_proxy, active.clone(), permissions.clone());
        let popup_proxy = proxy.clone();
        let popup_active = active.clone();
        let builder = builder.with_new_window_req_handler(move |url, _features| {
            match popup_action(role, popup_active.get(), &url) {
                PopupAction::Open(target) => {
                    let _ = popup_proxy.send_event(UserEvent::NewWindowOpen(view_id, target));
                }
                PopupAction::BlockAgent(target) => {
                    let _ = popup_proxy.send_event(UserEvent::AgentPopupBlocked(view_id, target));
                }
                PopupAction::Deny => {}
            }
            wry::NewWindowResponse::Deny
        });
        let view_slot = Rc::new(OnceCell::<Rc<wry::WebView>>::new());
        let load_view = view_slot.clone();
        let build_span = crate::startup_trace::span("ChromiumEngine::build_as_child");
        let view = with_gestures(builder, role, view_id, gesture_proxy, form_dirty.clone(), info.clone())
            .with_navigation_handler(navigation)
            // Load the first page only after the blocking handlers are registered below;
            // navigating here would race the DOMContentLoaded/NavigationCompleted listeners.
            .with_url("about:blank")
            .with_bounds(to_rect(bounds))
            .with_document_title_changed_handler(move |title| {
                if !title_active.get() {
                    return;
                }
                title_info.borrow_mut().title = Some(title);
                let _ = title_proxy.send_event(UserEvent::PageChanged);
            })
            .with_on_page_load_handler(move |event, url| {
                if !load_active.get() {
                    return;
                }
                if ignore_bootstrap_blank(initial_is_blank, &url) {
                    return;
                }
                if matches!(event, wry::PageLoadEvent::Started) {
                    load_dirty.set(false);
                }
                let flags = load_view.get().map(|v| crate::webview2_ext::history_flags(v));
                let mut info = load_info.borrow_mut();
                if matches!(event, wry::PageLoadEvent::Started) && info.url.as_deref().is_some_and(|old| old != url) {
                    info.scroll = (0.0, 0.0);
                }
                info.url = Some(url);
                info.loading = matches!(event, wry::PageLoadEvent::Started);
                if let Some((back, forward)) = flags {
                    info.can_back = back;
                    info.can_forward = forward;
                }
                drop(info);
                if matches!(event, wry::PageLoadEvent::Finished) {
                    if let Some((x, y)) = load_scroll.take() {
                        load_info.borrow_mut().scroll = (x, y);
                        if let Some(view) = load_view.get() {
                            let _ = view.evaluate_script(&format!("window.scrollTo({x},{y})"));
                        }
                    }
                }
                let _ = load_proxy.send_event(UserEvent::PageChanged);
            })
            .build_as_child(window)?;
        drop(build_span);
        let view = Rc::new(view);
        let _ = view_slot.set(view.clone());
        // Without it the download still works; it just reports that it cannot be cancelled.
        let _ = with_cancel(&view, downloads);
        {
            let mut page = info.borrow_mut();
            let (back, forward) = crate::webview2_ext::history_flags(&view);
            page.can_back = back;
            page.can_forward = forward;
            page.audible = crate::webview2_ext::playing_audio(&view);
            page.muted = crate::webview2_ext::is_muted(&view);
        }
        let (hover_info, hover_proxy, hover_active) = (info.clone(), guard_proxy.clone(), active.clone());
        crate::webview2_ext::on_status_text(&view, move |text| {
            if !hover_active.get() {
                return;
            }
            let cleaned = crate::hover::clean(&text);
            hover_info.borrow_mut().hover = cleaned.clone();
            let _ = hover_proxy.send_event(UserEvent::Hover(cleaned.unwrap_or_default()));
        });
        let asker = match role {
            ViewRole::Tab => crate::permissions::Asker::Tab,
            ViewRole::Private => crate::permissions::Asker::Private,
            ViewRole::Panel => crate::permissions::Asker::Panel,
            ViewRole::Agent => crate::permissions::Asker::Agent,
        };
        let (hub, perm_proxy) = (permissions.clone(), guard_proxy.clone());
        let refused_hub = hub.clone();
        let refused_proxy = perm_proxy.clone();
        let watched = crate::webview2_permissions::on_permission(
            &view,
            asker,
            move |uri, top, kind, resolve| {
                // A hub already borrowed drops `resolve` unanswered: the request stays denied.
                let Ok(mut open_hub) = hub.try_borrow_mut() else { return };
                let outcome = open_hub.request_from(asker, view_id, uri, top, kind, resolve, std::time::Instant::now());
                drop(open_hub);
                match outcome {
                    crate::permissions::Outcome::Now(decision, resolve) => resolve(decision),
                    crate::permissions::Outcome::Asked(_) => {
                        let _ = perm_proxy.send_event(UserEvent::StateChanged);
                    }
                }
            },
            move |why| {
                let Ok(mut open_hub) = refused_hub.try_borrow_mut() else { return };
                match why {
                    crate::webview2_permissions::Refused::Unknown => open_hub.note_unknown(view_id),
                    crate::webview2_permissions::Refused::Frame => open_hub.note_frame_blocked(view_id),
                }
                drop(open_hub);
                let _ = refused_proxy.send_event(UserEvent::StateChanged);
            },
        );
        if !watched {
            // Without a handler the engine would answer by itself: do not use this view.
            return Err(wry::Error::UnsupportedWindowHandle);
        }
        let (audio_info, audio_view, audio_proxy) = (info.clone(), Rc::downgrade(&view), proxy.clone());
        crate::webview2_ext::on_audio_change(&view, move || {
            let audible = audio_view.upgrade().is_some_and(|v| crate::webview2_ext::playing_audio(&v));
            audio_info.borrow_mut().audible = audible;
            if audio_active.get() {
                let _ = audio_proxy.send_event(UserEvent::StateChanged);
            }
        });
        let native = crate::use_native_ui();
        let filter = crate::shortcut_keys::filter_for(native);
        crate::webview2_ext::on_key_down(&view, move |vk, ctrl, shift, alt, was_down| {
            if !key_active.get() {
                return false;
            }
            let Some(press) = crate::shortcut_keys::translate(vk, ctrl, shift, alt).filter(filter) else {
                return false;
            };
            if native && crate::shortcut_keys::repeat_ignored(&press, was_down) {
                return true;
            }
            let _ = key_proxy.send_event(UserEvent::Key(press));
            true
        });
        if role.is_user_tab() {
            let menu_proxy = guard_proxy.clone();
            let note_proxy = guard_proxy.clone();
            let probe_proxy = guard_proxy.clone();
            let probe = std::env::var_os("GODRI_DEVTOOLS_PORT").is_some();
            crate::webview2_ext::on_context_menu(
                &view,
                move |placement, goal| {
                    let _ = menu_proxy.send_event(UserEvent::PageMenuOpen(view_id, placement, goal));
                },
                move |text| {
                    let _ = note_proxy.send_event(UserEvent::PageNote(view_id, text));
                },
                move |json| {
                    if probe {
                        let _ = probe_proxy.send_event(UserEvent::PageMenuProbe(json));
                    }
                },
            );
        }
        crate::webview2_ext::set_password_autofill(&view, role.autofill(autofill));
        let guard = Rc::new(PageGuard::default());
        let request_filter = with_blocking(&view, role, blocker, sites, info.clone(), guard.clone(), guard_proxy, active.clone());
        for raw in cookies {
            if let Ok(cookie) = cookie::Cookie::parse(raw.as_str()) {
                let _ = view.set_cookie(&cookie);
            }
        }
        if !url.eq_ignore_ascii_case("about:blank") {
            info.borrow_mut().loading = true;
            navigate_initial(&view, url)?;
        }
        Ok(Self {
            view,
            view_id,
            visible: Cell::new(visible),
            suspend_state: Rc::new(SuspendState::default()),
            pending_scroll,
            active,
            role,
            bounds: Rc::new(Cell::new(bounds)),
            info,
            guard,
            form_dirty,
            permissions,
            request_filter,
        })
    }

    /// Hides the view and suspends loaded, silent user tabs (no memory target mixing).
    pub fn hide(&self) {
        self.visible.set(false);
        let _ = self.view.set_visible(false);
        let (audible, loading) = {
            let info = self.info.borrow();
            (info.audible, info.loading)
        };
        if should_suspend_on_hide(self.active.get(), audible, loading, self.role) {
            self.try_suspend_view();
        }
    }

    /// Resumes any suspended renderer and shows the view.
    pub fn show(&self) {
        self.clear_suspended_and_resume();
        self.visible.set(true);
        let _ = self.view.set_visible(true);
        self.sync_request_filter();
    }

    fn try_suspend_view(&self) {
        if self.visible.get() || self.suspend_state.is_suspended() {
            return;
        }
        let Ok(core3) = self.view.webview().cast::<ICoreWebView2_3>() else {
            return;
        };
        let token = self.suspend_state.begin_suspend();
        let state = self.suspend_state.clone();
        let handler = TrySuspendCompletedHandler::create(Box::new(move |result, ok| {
            state.finish_suspend(token, result.is_ok() && ok);
            Ok(())
        }));
        // SAFETY: `core3` and `handler` are live COM objects on the event-loop thread.
        let _ = unsafe { core3.TrySuspend(&handler) };
    }

    fn clear_suspended_and_resume(&self) {
        let was_suspended = self.suspend_state.clear();
        if was_suspended || !self.visible.get() {
            if let Ok(core3) = self.view.webview().cast::<ICoreWebView2_3>() {
                // SAFETY: plain `Resume` call on a live `ICoreWebView2_3` interface.
                let _ = unsafe { core3.Resume() };
            }
        }
    }

    fn run(&self, js: &str) {
        let _ = self.view.evaluate_script(js);
    }

    /// Applies a pending scroll restore now (the page is already loaded).
    fn apply_pending_scroll(&self) {
        let Some((x, y)) = self.pending_scroll.take() else { return };
        self.info.borrow_mut().scroll = (x, y);
        let _ = self.view.evaluate_script(&format!("window.scrollTo({x},{y})"));
    }
}

/// Far outside the window: shown for the compositor, never seen by the user.
const PARKED: Bounds = Bounds { x: -30_000.0, y: 0.0, width: 1280.0, height: 800.0 };

impl ChromiumEngine {
    /// A hidden page renders no frames, so its capture would wait for a timeout.
    /// The view is shown far outside the window for the capture, then hidden again.
    fn capture_parked(&self, png: bool, done: Box<dyn FnOnce(Option<Vec<u8>>)>) -> bool {
        self.clear_suspended_and_resume();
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
        self.clear_suspended_and_resume();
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
        self.clear_suspended_and_resume();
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

    fn cert_error(&self) -> Option<String> {
        self.info.borrow().cert.uri().map(str::to_owned)
    }

    fn set_visible(&self, visible: bool) {
        if self.visible.get() == visible {
            return;
        }
        if visible {
            self.show();
        } else {
            self.hide();
        }
    }

    fn suspend(&self) {
        // WebView2 only suspends hidden views, and a page playing sound must go on.
        if !self.visible.get() && self.active.get() && !self.audible() {
            self.try_suspend_view();
        }
    }

    fn scroll(&self) -> (f64, f64) {
        self.info.borrow().scroll
    }

    fn scroll_to(&self, x: f64, y: f64) {
        if !crate::scroll_memory::valid(x, y) || (x == 0.0 && y == 0.0) {
            return;
        }
        self.pending_scroll.set(Some((x, y)));
        if !self.info.borrow().loading {
            self.apply_pending_scroll();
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
        self.clear_suspended_and_resume();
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

    fn sync_request_filter(&self) {
        if let Some(filter) = &self.request_filter {
            filter.sync();
        }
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

    fn clear_site_data(&self, url: &str) -> bool {
        crate::webview2_ext::clear_site_data(&self.view, url)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bootstrap_blank_load_events_are_ignored_for_real_pages() {
        assert!(ignore_bootstrap_blank(false, "about:blank"));
        assert!(ignore_bootstrap_blank(false, "ABOUT:BLANK"));
        assert!(!ignore_bootstrap_blank(true, "about:blank"));
        assert!(!ignore_bootstrap_blank(false, "https://example.com/"));
    }

    #[test]
    fn initial_navigation_replaces_the_blank_history_entry() {
        assert_eq!(replace_script("https://example.com/a?b=1"), "location.replace(\"https://example.com/a?b=1\")");
        assert_eq!(replace_script("https://a.com/\"x"), "location.replace(\"https://a.com/\\\"x\")");
    }

    #[test]
    fn lean_browser_args_preserve_wry_defaults_without_disabling_gpu() {
        let args = build_browser_args(None, None);
        assert!(args.contains("--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,Translate,OptimizationHints,MediaRouter"));
        assert!(args.contains("--disable-background-networking"));
        assert!(args.contains("--disable-breakpad"));
        assert!(args.contains("--disable-component-update"));
        assert!(args.contains("--disable-domain-reliability"));
        assert!(args.contains("--renderer-process-limit=4"));
        assert!(args.contains("--process-per-site"));
        assert!(!args.contains("--disable-gpu"));
    }

    #[test]
    fn lean_browser_args_include_valid_devtools_port_and_proxy() {
        let args = build_browser_args(Some("9335"), Some("--proxy-server=http://127.0.0.1:8080"));
        assert!(args.contains("--remote-debugging-port=9335"));
        assert!(args.contains("--remote-debugging-address=127.0.0.1"));
        assert!(args.ends_with(" --proxy-server=http://127.0.0.1:8080"));

        let bad_port = build_browser_args(Some("80"), None);
        assert!(!bad_port.contains("--remote-debugging-port"));
    }

    #[test]
    fn popup_requests_open_user_tabs_with_http_urls_only() {
        assert_eq!(popup_target(ViewRole::Tab, true, "https://example.com/a"), Some("https://example.com/a".into()));
        assert_eq!(popup_target(ViewRole::Private, true, "http://127.0.0.1:9/page/b"), Some("http://127.0.0.1:9/page/b".into()));
        assert_eq!(popup_target(ViewRole::Tab, true, "javascript:alert(1)"), None);
        assert_eq!(popup_target(ViewRole::Tab, true, "file:///C:/x"), None);
        assert_eq!(popup_target(ViewRole::Agent, true, "https://example.com"), None);
        assert_eq!(popup_target(ViewRole::Panel, true, "https://example.com"), None);
        assert_eq!(popup_target(ViewRole::Tab, false, "https://example.com"), None);
    }

    #[test]
    fn agent_popups_are_cancelled_and_reported_in_status() {
        assert_eq!(popup_action(ViewRole::Agent, true, "https://evil.example/x"), PopupAction::BlockAgent("https://evil.example/x".into()));
        assert_eq!(popup_action(ViewRole::Agent, false, "http://127.0.0.1:9/a"), PopupAction::BlockAgent("http://127.0.0.1:9/a".into()));
        assert_eq!(popup_action(ViewRole::Agent, true, "javascript:alert(1)"), PopupAction::Deny);
        assert_eq!(popup_action(ViewRole::Tab, true, "https://example.com/a"), PopupAction::Open("https://example.com/a".into()));
        assert_eq!(popup_action(ViewRole::Panel, true, "https://example.com/a"), PopupAction::Deny);
    }

    #[test]
    fn suspend_on_hide_skips_unclaimed_audible_loading_and_panel_views() {
        assert!(should_suspend_on_hide(true, false, false, ViewRole::Tab));
        assert!(should_suspend_on_hide(true, false, false, ViewRole::Private));
        assert!(!should_suspend_on_hide(false, false, false, ViewRole::Tab));
        assert!(!should_suspend_on_hide(true, true, false, ViewRole::Tab));
        assert!(!should_suspend_on_hide(true, false, true, ViewRole::Tab));
        assert!(!should_suspend_on_hide(true, false, false, ViewRole::Panel));
    }

    #[test]
    fn suspend_state_clears_immediately_and_drops_stale_completions() {
        let state = SuspendState::default();
        let token = state.begin_suspend();
        state.finish_suspend(token, true);
        assert!(state.is_suspended());
        assert!(state.clear());
        assert!(!state.is_suspended());

        let stale = state.begin_suspend();
        assert!(!state.clear());
        state.finish_suspend(stale, true);
        assert!(!state.is_suspended());

        let current = state.begin_suspend();
        state.finish_suspend(current, false);
        assert!(!state.is_suspended());
    }
}
