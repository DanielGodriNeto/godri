//! Godri: browser chrome in a WebView2 UI layer, page content in Servo
//! or Chromium depending on the site.

#![windows_subsystem = "windows"]

mod agent;
mod ai_automations;
mod ai_boost;
mod ai_chat;
mod ai_http;
mod ai_mcp;
mod ai_mcp_host;
mod ai_nl;
mod ai_nl_host;
mod ai_provider;
mod ai_service;
mod ai_skills;
mod ai_test_host;
mod assistant;
mod assistant_model;
mod blocker;
mod blocker_cache;
mod blocker_lists;
mod capture;
mod chromium_engine;
mod clear_on_close;
mod closing;
mod clear_run;
mod clipboard;
mod closed;
mod commands;
mod crx;
mod event_scope;
mod crx_sig;
mod cookie_transfer;
mod cosmetic;
mod download_dir;
mod default_browser;
mod downloads;
mod download_accel;
mod devtools;
mod embed_index;
mod engine;
mod ext_install;
mod ext_manifest;
mod ext_profile;
mod extensions;
mod feeds;
mod feeds_host;
mod translate_host;
mod feed_parse;
mod factory;
mod filter_lists;
mod find;
mod folder_picker;
mod form_guard;
mod gesture;
mod coopen;
mod grouping;
mod hover;
mod notes;
mod workspace_rules;
mod tab_policy;
mod https_only;
mod http_get;
mod http_wire;
mod hibernate;
mod history;
mod history_log;
mod import_browser;
mod instance;
mod ipc_gate;
mod jumplist;
mod library;
mod list_rules;
mod memory;
mod metrics;
mod migrate;
mod native_ui;
mod omnibox;
mod model;
mod net_guard;
mod net_proxy;
mod obscura;
mod page_actions_host;
mod page_menu;
mod pinned_get;
mod permissions;
#[cfg(test)]
mod perf_bench;
mod pip;
mod popup_layer;
mod pwa;
mod print;
mod profiles;
#[cfg(test)]
mod proptest;
#[cfg(test)]
mod proptest_agent;
#[cfg(test)]
mod proptest_net;
mod protocol;
mod reader;
mod risky_download;
mod router;
mod reuse;
mod rules;
mod saved_sessions;
#[cfg(test)]
mod scriptlet_browser;
mod servo_engine;
mod servo_fallback;
mod servo_menu;
mod scriptlets;
mod scroll_memory;
mod secret_store;
mod session;
mod site_actions;
mod site_info;
mod site_prefs;
mod settings;
mod sha256;
mod shortcut_keys;
mod state;
mod startup_trace;
mod store;
mod suggest;
mod tab_meta;
mod tabs;
mod translate;
mod tile;
mod tile_layouts;
mod webpanels;
mod webview2_ext;
mod winhttp;
mod writer;
mod zip_check;

#[cfg(test)]
mod prop_tests;

use std::cell::{Cell, RefCell};
use std::error::Error;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::platform::windows::WindowAttributesExtWindows;
use winit::window::{Window, WindowId};

use commands::{UiCommand, WindowCommand};
use downloads::Downloads;
use engine::Bounds;
use factory::EngineFactory;
use model::Model;
use tabs::Tabs;

/// A message from the UI page. It can carry an API key, so Debug never shows it.
/// The flag says the page's origin is the embedded UI (`protocol::ui_origin_ok`).
pub struct UiBody(pub String, pub bool);

impl std::fmt::Debug for UiBody {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "UiBody(<{} bytes>, from_ui: {})", self.0.len(), self.1)
    }
}

#[derive(Debug)]
pub enum UserEvent {
    ServoWake,
    ServoFrame,
    PageChanged,
    /// Something outside a page changed (a download); the UI needs a snapshot.
    StateChanged,
    /// The file writer could not save a file; user-facing text.
    SaveFailed(String),
    /// Servo crashed or showed nothing; the reason is user-facing text.
    ServoFailed(servo::WebViewId, &'static str),
    Ui(UiBody),
    /// A mouse button went down while popups are open over the page.
    PopupPress,
    /// Link under pointer changed: lightweight callback without full state snapshot.
    Hover(String),
    /// A page answered a find-in-page search (JSON text from `find::parse_result`).
    FindResult(String),
    /// A page answered the Picture-in-Picture script: tab id, poll attempt, JSON text.
    PictureInPicture(u32, u32, String),
    /// Time to read the Picture-in-Picture answer again: tab id, attempt.
    PictureInPicturePoll(u32, u32),
    /// The active page answered the install-as-app script: JSON text.
    PwaPage(String),
    /// A page thumbnail (JPEG bytes) for tab `id`.
    Thumb(u32, Vec<u8>),
    /// A page's answer to the reader-view script: tab id, the page URL asked, JSON text.
    Reader(u32, String, String),
    /// A tab's text for the assistant: request, tab id, the page URL asked, JSON text.
    AssistantPage(u64, u32, String, String),
    /// The assistant's reply for a request: request number and the JSON for `onAssistant`.
    AssistantAnswer(u64, String),
    /// A research task ended: request number and the JSON for `onObscura`.
    ObscuraDone(u64, String),
    /// A tab's text for a translation: request, tab id, the page URL asked, JSON text.
    TranslatePage(u64, u32, String, String),
    /// A translation ended: request number and the JSON for `onTranslate`.
    TranslateDone(u64, String),
    /// The AI connection test ended: the JSON for `onAiTest`.
    AiTestDone(String),
    /// An MCP handshake probe ended: the JSON for `onMcpTest`.
    McpTestDone(String),
    /// A feed refresh round finished (worker thread).
    FeedsFetched(Vec<feeds::Fetched>),
    /// The feeds a page announces: JSON text from the detection script, and the page URL asked.
    FeedCandidates(String, String),
    /// A command from an AI agent on the pipe (docs/AI-MODE.md).
    Agent(agent::AgentJob),
    /// A PNG of the active page (`None` when the capture failed); `true` when the UI will crop it.
    Shot(capture::Delivery, Option<Vec<u8>>),
    /// A Godri shortcut pressed while a Chromium page had the keyboard.
    Key(shortcut_keys::KeyPress),
    /// A gesture message: the sending view's id and the stroke pattern.
    Gesture(u64, String),
    /// A two-button (rocker) gesture from the active page: sending view and fixed action.
    Rocker(u64, gesture::Gesture),
    /// The view of tab `id` took the keyboard focus (a click inside a tile).
    TileFocus(u32),
    /// The page menu of the Chromium view `u64` asks to open a page.
    PageMenuOpen(u64, page_menu::Placement, page_menu::Goal),
    /// The page menu of the Chromium view `u64` asks to save the selected excerpt `String` as a note.
    PageNote(u64, String),
    /// A Chromium user tab view `u64` requested a popup (`window.open`, `target=_blank`).
    NewWindowOpen(u64, String),
    /// A Chromium agent view `u64` tried to open a window; cancelled and recorded as `blocked_popup`.
    AgentPopupBlocked(u64, String),
    /// Test probe of the Chromium page menu built for a right-click (devtools/harness only).
    PageMenuProbe(String),
    /// A Servo page menu is waiting for the UI to draw it.
    /// Servo wants a page menu: `seq` numbers it, `selection` is what the page has selected.
    ServoMenu { seq: u64, selection: Option<String> },
    /// Servo answered a memory report request; parsed per tab and discarded.
    ServoMemoryReport(Box<servo::profile_traits::mem::MemoryReportResult>),
    /// Search suggestions for the numbered request `seq` (the engine's phrases, maybe none).
    Suggestions(u64, Vec<String>),
    /// A history page was embedded in the background: history id and its vector.
    SemanticIndexed(u64, Vec<f32>),
    /// The address bar query embedding finished for request `seq` (vector, or none on failure).
    OmniboxVector(u64, Option<Vec<f32>>),
    /// A PDF save finished: the file, or `None` when it failed.
    PdfSaved(Option<std::path::PathBuf>),
    /// A download was cancelled because no free file name was left in Downloads.
    DownloadRefused,
    /// The folder picker returned a folder for downloads; it still has to be validated.
    DownloadDirPicked(std::path::PathBuf),
    /// An extension package was downloaded, checked and unpacked (or failed); it waits for the user's yes.
    ExtPrepared(Result<ext_install::Prepared, ext_install::InstallError>),
    /// A Chromium view tried to open an `http://` page while "only HTTPS" is on: the view id and the `https://` address to open instead.
    HttpsUpgrade(u64, String),
    /// A Servo tab was opened as `https://` instead of `http://` by the "only HTTPS" setting.
    HttpsUpgraded,
    /// A site sent an "only HTTPS" tab back from `https://` to `http://`; the move was cancelled.
    HttpsBounced,
    /// The user picked an unpacked extension folder.
    ExtFolderPicked(std::path::PathBuf),
    /// The installed extensions, for the settings page.
    ExtList(Vec<ext_profile::Installed>),
    /// Something changed in the extensions; ask WebView2 for the list again.
    ExtRefresh,
    /// A line about an extension action, for a toast.
    ExtMessage(String),
    /// Pre-warms a hidden WebView2 for future normal user tabs.
    PrewarmWebView,
    /// Pre-warms the hidden Servo host on idle after first paint.
    PrewarmServo,
    /// Builds the engine of the active tab opened lazily from the command line.
    LoadActiveTab,
    /// Masked API key hints read from the Credential Manager on a worker thread.
    AiKeyHints(std::collections::BTreeMap<&'static str, String>),
    /// Runs the next scripted measurement action (CLI driver).
    MeasureStep,
}

/// Startup reveal gate: the main window is created hidden and shown exactly once, when
/// the first frame is ready (native paint or legacy `UiCommand::Ready`). Extra
/// `RedrawRequested` events are ignored so first-paint work never repeats.
#[derive(Debug, Default)]
struct StartupReveal {
    first_paint_done: bool,
}

impl StartupReveal {
    /// Marks the first frame ready; true only on the first call (when the window must be shown).
    fn first_frame_ready(&mut self) -> bool {
        if self.first_paint_done {
            return false;
        }
        self.first_paint_done = true;
        true
    }
}

fn window_bounds(window: &Window) -> Bounds {
    let size: LogicalSize<f64> = window.inner_size().to_logical(window.scale_factor());
    Bounds { x: 0.0, y: 0.0, width: size.width.max(1.0), height: size.height.max(1.0) }
}

fn full_rect(window: &Window) -> wry::Rect {
    chromium_engine::to_rect(window_bounds(window))
}

fn unix_now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// True when the active tab is the settings page, the only consumer of the AI key hints.
fn wants_ai_key_hints(active_url: Option<&str>) -> bool {
    active_url.is_some_and(|url| url.starts_with("godri://settings"))
}

/// Milliseconds from a Unix millisecond timestamp to the next whole minute.
fn millis_to_next_minute(ms: u128) -> u64 {
    60_000 - (ms % 60_000) as u64
}

/// Next local minute boundary (local offsets are whole minutes, so UTC-aligned).
/// Frame interval of the native start-page koi animation.
const KOI_FRAME: Duration = Duration::from_millis(66);

fn next_minute_deadline() -> Instant {
    let ms = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
    Instant::now() + Duration::from_millis(millis_to_next_minute(ms).max(1))
}

/// The UI layer covers the whole window; it must stay below the content views.
mod zorder {
    use std::ffi::c_void;
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use winit::window::Window;

    type Hwnd = *mut c_void;
    const HWND_BOTTOM: Hwnd = 1 as Hwnd;
    const FLAGS: u32 = 0x0001 | 0x0002 | 0x0010; // NOSIZE | NOMOVE | NOACTIVATE

    #[link(name = "user32")]
    extern "system" {
        fn FindWindowExW(parent: Hwnd, after: Hwnd, class: *const u16, title: *const u16) -> Hwnd;
        fn SetWindowPos(h: Hwnd, after: Hwnd, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
    }

    pub fn window_hwnd(window: &Window) -> Option<isize> {
        let RawWindowHandle::Win32(h) = window.window_handle().ok()?.as_raw() else { return None };
        Some(h.hwnd.get())
    }

    /// First WebView2 host created under `window`: the UI layer.
    pub fn first_webview(window: &Window) -> Option<isize> {
        let RawWindowHandle::Win32(h) = window.window_handle().ok()?.as_raw() else { return None };
        let class: Vec<u16> = "WRY_WEBVIEW\0".encode_utf16().collect();
        // SAFETY: valid parent HWND and NUL-terminated class name.
        let found = unsafe {
            FindWindowExW(h.hwnd.get() as Hwnd, std::ptr::null_mut(), class.as_ptr(), std::ptr::null())
        };
        (!found.is_null()).then_some(found as isize)
    }

    pub fn send_to_bottom(hwnd: isize) {
        // SAFETY: hwnd came from FindWindowExW and lives as long as the UI view.
        unsafe { SetWindowPos(hwnd as Hwnd, HWND_BOTTOM, 0, 0, 0, 0, FLAGS) };
    }
}

fn use_native_ui() -> bool {
    std::env::var_os("GODRI_WEBVIEW_UI").is_none()
        && !std::env::args().any(|a| a == "--webview-ui")
}

fn build_legacy_ui(
    window: &Window,
    proxy: &EventLoopProxy<UserEvent>,
) -> (
    wry::WebView,
    Option<isize>,
    webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Environment,
) {
    let ui_proxy = proxy.clone();
    let ui = extensions::enable(devtools::apply(wry::WebViewBuilder::new()))
        .with_custom_protocol(protocol::SCHEME.into(), protocol::handle)
        .with_url(protocol::INDEX_URL)
        .with_bounds(full_rect(window))
        .with_ipc_handler(move |req| {
            let from_ui = protocol::ui_origin_ok(req.uri());
            let _ = ui_proxy.send_event(UserEvent::Ui(UiBody(req.body().clone(), from_ui)));
        })
        .build_as_child(window)
        .expect("ui webview");
    startup_trace::mark("ui webview built");
    let ui_hwnd = zorder::first_webview(window);
    let shared_env = {
        use wry::WebViewExtWindows;
        ui.environment()
    };
    (ui, ui_hwnd, shared_env)
}

struct Browser {
    window: Rc<Window>,
    ui: Option<wry::WebView>,
    native: Option<native_ui::NativeChrome>,
    native_toast: Option<String>,
    ui_hwnd: Option<isize>,
    /// Extension popup: its own WebView2 view with the extension origin and no UI IPC handler.
    ext_popup: Option<extensions::ExtensionPopup>,
    /// Popup rects (physical pixels) the raised UI layer is clipped to; empty when it sits below.
    popup_px: Vec<popup_layer::PxRect>,
    /// True while the UI child window is already below all page views.
    ui_bottom: bool,
    /// Cutouts and window size of the last raised UI cover, to skip identical raises.
    ui_cutouts: Vec<popup_layer::PxRect>,
    ui_cover_size: (i32, i32),
    /// Last maximized state sent to the UI (avoids a script call on every resize event).
    last_maximized: Option<bool>,
    model: Model,
    /// Cached JSON slices for delta state pushes (`onStatePatch`).
    state_cache: state::StateCache,
    /// Last session JSON written, to skip identical writes.
    saved_session: String,
    /// Last session fingerprint serialized, to skip serialization when unchanged.
    saved_session_hash: Option<u64>,
    /// The exit-time clear began: the session is never written again.
    exiting: bool,
    /// Rate limit for gesture-opened tabs.
    gestures: gesture::Gate,
    /// Pages of the assistant question in progress.
    assistant: assistant::Collector,
    /// A research task is running (one at a time).
    obscura_busy: bool,
    feeds: feeds::Hub,
    /// False until the feed files are read on first use (keeps disk I/O off startup).
    feeds_loaded: bool,
    /// The translation in progress: request, start time, language tag.
    translating: Option<(u64, i64, String)>,
    /// Startup reveal gate (hidden window shown once after the first frame).
    startup: StartupReveal,
    /// The AI key hints were requested (only when the settings page becomes active).
    ai_hints_requested: bool,
    /// Last app memory MB published to the UI (status-bar RAM readout).
    last_app_mb: u64,
    /// Next minute boundary when the native start-page clock should be updated.
    clock_deadline: Instant,
    /// Next frame of the native start-page koi animation (~15 fps while visible).
    koi_deadline: Instant,
    /// Next periodic memory-pressure check while hidden tabs could be reclaimed.
    memory_poll: Option<Instant>,
    /// Scripted measurement actions and the next one to run (CLI driver).
    measure_actions: Vec<metrics::MeasureAction>,
    measure_next: usize,
    measure_await_paint: bool,
    measure_wait_until: Option<Instant>,
    measure_paint_deadline: Option<Instant>,
    proxy: EventLoopProxy<UserEvent>,
}

/// The last saves. Every way out ends here, including an event loop error.
impl Drop for Browser {
    fn drop(&mut self) {
        instance::announce_closing();
        self.window.set_visible(false);
        if !self.exiting {
            self.save_session();
            self.model.tabs.save_reuse();
        }
        let model = &mut self.model;
        let report = closing::finish(closing::CLOSE_LIMIT, |limit| model.finish_history(limit), writer::barrier);
        if let Some(dir) = store::data_dir() {
            closing::record(&dir, report);
        }
    }
}

/// The real steps of the exit-time clear on the running browser.
struct ExitClear<'a> {
    browser: &'a mut Browser,
    plan: clear_on_close::Plan,
}

impl clear_on_close::ExitSteps for ExitClear<'_> {
    fn save_session(&mut self) {
        self.browser.save_session();
    }

    fn hide_window(&mut self) {
        self.browser.exiting = true;
        self.browser.window.set_visible(false);
    }

    fn destroy_views(&mut self) -> bool {
        self.browser.model.tabs.destroy_views()
    }

    fn clear_engine(&mut self) -> bool {
        self.browser.ui.as_ref().is_none_or(|ui| {
            clear_run::clear_engine_blocking(ui, &self.plan, clear_on_close::WAIT_AT_EXIT)
        })
    }

    fn erase_files(&mut self) -> bool {
        // Queued saves and erases land first, or they would undo the clear.
        closing::erase_after_drain(|| writer::barrier(closing::CLOSE_LIMIT), || clear_on_close::erase_files(&self.plan))
    }
}

/// Minimum interval between memory-pressure checks while hidden tabs exist.
const MEMORY_POLL_INTERVAL: Duration = Duration::from_secs(30);

/// Original Godri koi vector master on a 64x64 grid: `(x, y, w, h, 0xRRGGBB)`.
/// Rendered at the exact physical size needed by the monitor DPI so the
/// window/taskbar icon stays sharp instead of scaling one fixed bitmap.
const KOI_RECTS: &[(f64, f64, f64, f64, u32)] = &[
    (4.0, 4.0, 56.0, 56.0, 0x143546),
    (8.0, 8.0, 48.0, 6.0, 0x1d4a5e),
    (8.0, 50.0, 48.0, 6.0, 0x1d4a5e),
    (14.0, 30.0, 10.0, 8.0, 0x3b7f8f),
    (20.0, 24.0, 18.0, 16.0, 0xe86a3c),
    (26.0, 20.0, 18.0, 20.0, 0xf5b041),
    (34.0, 22.0, 14.0, 16.0, 0xf7e3c4),
    (44.0, 24.0, 8.0, 12.0, 0xe86a3c),
    (48.0, 20.0, 10.0, 8.0, 0xd9533f),
    (12.0, 20.0, 10.0, 8.0, 0xd9533f),
    (20.0, 18.0, 8.0, 8.0, 0xf5b041),
    (30.0, 38.0, 12.0, 8.0, 0xf5b041),
    (38.0, 16.0, 8.0, 6.0, 0xf7e3c4),
    (40.0, 28.0, 4.0, 4.0, 0x143546),
    (15.0, 15.0, 4.0, 4.0, 0x8fd3e8),
    (51.0, 40.0, 4.0, 4.0, 0x8fd3e8),
    (46.0, 46.0, 3.0, 3.0, 0x8fd3e8),
];

fn app_icon(px: u32) -> Option<winit::window::Icon> {
    let size = px.clamp(16, 256);
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    let scale = 64.0 / size as f64;
    for y in 0..size {
        for x in 0..size {
            let gx = (x as f64 + 0.5) * scale;
            let gy = (y as f64 + 0.5) * scale;
            if (gx < 4.0 || gx > 60.0) && (gy < 4.0 || gy > 60.0) {
                continue;
            }
            let mut color = [0u8; 4];
            for &(rx, ry, rw, rh, c) in KOI_RECTS {
                if gx >= rx && gx < rx + rw && gy >= ry && gy < ry + rh {
                    color = [
                        ((c >> 16) & 0xff) as u8,
                        ((c >> 8) & 0xff) as u8,
                        (c & 0xff) as u8,
                        255,
                    ];
                }
            }
            let o = ((y * size + x) * 4) as usize;
            rgba[o..o + 4].copy_from_slice(&color);
        }
    }
    winit::window::Icon::from_rgba(rgba, size, size).ok()
}

impl Browser {
    fn new(event_loop: &ActiveEventLoop, proxy: EventLoopProxy<UserEvent>, boot_settings: settings::Settings) -> Self {
        let attrs = Window::default_attributes()
            .with_title(profiles::window_title())
            .with_decorations(false)
            .with_undecorated_shadow(true)
            .with_window_icon(app_icon(64))
            .with_inner_size(LogicalSize::new(1400.0, 880.0))
            .with_visible(false);
        startup_trace::mark("resumed: creating main window");
        let window = Rc::new(event_loop.create_window(attrs).expect("main window"));
        startup_trace::mark("main window created");
        let (ui, native, ui_hwnd, shared_env) = if use_native_ui() {
            match native_ui::NativeChrome::new(&window, &boot_settings) {
                Ok(native) => {
                    startup_trace::mark("native chrome built");
                    (None, Some(native), None, None)
                }
                Err(_) => {
                    let (u, hwnd, env) = build_legacy_ui(&window, &proxy);
                    (Some(u), None, hwnd, Some(env))
                }
            }
        } else {
            let (u, hwnd, env) = build_legacy_ui(&window, &proxy);
            (Some(u), None, hwnd, Some(env))
        };
        let restore = clear_left_over(ui.as_ref()) && !metrics::cli_driver();
        let agent_mode = boot_settings.agent_mode();
        let agent = if metrics::cli_driver() { None } else { agent::start(proxy.clone(), agent_mode) };
        let mut model = build_model(&window, proxy.clone(), agent, restore, shared_env, boot_settings);
        if let Some(n) = &native {
            model.tabs.set_layout(n.content_bounds());
        }
        startup_trace::mark("model built");
        if ui_hwnd.is_some() {
            let poll_proxy = proxy.clone();
            popup_layer::spawn_press_poller(move || {
                let _ = poll_proxy.send_event(UserEvent::PopupPress);
            });
        }
        let measure_actions = if metrics::cli_driver() { metrics::driver_actions().to_vec() } else { Vec::new() };
        let mut browser = Self { window, ui, native, native_toast: None, ui_hwnd, ext_popup: None, popup_px: Vec::new(), ui_bottom: false, ui_cutouts: Vec::new(), ui_cover_size: (0, 0), last_maximized: None, model, state_cache: state::StateCache::default(), saved_session: String::new(), saved_session_hash: None, exiting: false, gestures: gesture::Gate::default(), assistant: assistant::Collector::default(), obscura_busy: false, feeds: feeds::Hub::default(), feeds_loaded: false, translating: None, startup: StartupReveal::default(), ai_hints_requested: false, last_app_mb: memory::app_megabytes(), clock_deadline: next_minute_deadline(),
            koi_deadline: Instant::now(), memory_poll: None, measure_actions, measure_next: 0, measure_await_paint: false, measure_wait_until: None, measure_paint_deadline: None, proxy };
        if let Some(hwnd) = zorder::window_hwnd(&browser.window) {
            closing::watch_end_session(hwnd, browser.model.history_flusher());
        }
        browser.lower_ui();
        browser.sync_native();
        if let Some(native) = &mut browser.native {
            // The window is still hidden: paint the first frame into the backbuffer before
            // revealing it, so the user never sees an unpainted/blank window.
            native.paint();
            startup_trace::mark("first frame painted");
        }
        if browser.native.is_some() {
            browser.on_first_paint();
        }
        startup_trace::mark("browser ready");
        browser
    }

    /// Triggers idle engine prewarming once the first frame has painted so startup
    /// `first paint done` is never delayed by WebView2 or Servo initialization.
    ///
    /// Also reveals the window created hidden: native paints its first frame before calling
    /// this; the legacy path reports `Ready` once its WebView2 UI booted. Showing happens
    /// once, on the first call, with `set_visible(true)` followed by `request_redraw`.
    fn on_first_paint(&mut self) {
        if !self.startup.first_frame_ready() {
            return;
        }
        self.window.set_visible(true);
        self.window.request_redraw();
        startup_trace::mark("window shown");
        metrics::action_end();
        startup_trace::mark("first paint done");
        // Revive the active lazy CLI tab after the frame is up.
        let _ = self.proxy.send_event(UserEvent::LoadActiveTab);
        self.maybe_load_ai_hints();
        let bms: Vec<(String, String)> = self
            .model
            .library
            .bookmarks
            .iter()
            .map(|b| (b.title.clone(), b.url.clone()))
            .collect();
        if metrics::cli_driver() {
            self.schedule_measure_next();
        } else {
            jumplist::install_async(bms);
            self.schedule_idle_prewarm();
        }
    }

    fn schedule_measure_next(&self) {
        if metrics::cli_driver() {
            let _ = self.proxy.send_event(UserEvent::MeasureStep);
        }
    }

    fn start_measure_wait(&mut self) {
        self.measure_await_paint = true;
        if metrics::cli_driver() {
            self.measure_paint_deadline = Some(Instant::now() + std::time::Duration::from_millis(1500));
        }
    }

    fn finish_measure_paint(&mut self) {
        self.measure_await_paint = false;
        self.measure_paint_deadline = None;
        metrics::action_end();
        self.schedule_measure_next();
    }

    fn finish_measured_dispatch(&mut self, toast: Option<String>) {
        self.push_state();
        if metrics::enabled() && self.native.is_some() {
            self.start_measure_wait();
        } else {
            metrics::action_end();
            self.schedule_measure_next();
        }
        if let Some(message) = toast {
            self.toast(&message);
        }
    }

    /// Finishes a command that only reports a refusal message: no state changed, so skip the
    /// full state serialization/push and render only the toast.
    fn finish_message_only(&mut self, toast: Option<String>) {
        if metrics::enabled() && self.native.is_some() {
            self.start_measure_wait();
        } else {
            metrics::action_end();
            self.schedule_measure_next();
        }
        if let Some(message) = toast {
            self.toast(&message);
        }
    }

    fn run_ui_action(&mut self, cmd: UiCommand, name: &'static str) {
        metrics::action_begin(name);
        let skip_push = matches!(cmd, UiCommand::Print);
        let toast = self.model.dispatch(cmd, unix_now());
        if skip_push && toast.is_some() {
            self.finish_message_only(toast);
        } else {
            self.finish_measured_dispatch(toast);
        }
    }

    fn run_measure_step(&mut self, event_loop: &ActiveEventLoop) {
        if self.measure_next >= self.measure_actions.len() {
            metrics::action_end();
            let json = metrics::report_json();
            metrics::finish();
            println!("{json}");
            let _ = std::io::Write::flush(&mut std::io::stdout());
            event_loop.exit();
            return;
        }
        let action = self.measure_actions[self.measure_next].clone();
        self.measure_next += 1;
        match action {
            metrics::MeasureAction::Wait(ms) => {
                metrics::action_begin("wait");
                self.measure_wait_until = Some(Instant::now() + std::time::Duration::from_millis(ms));
            }
            metrics::MeasureAction::Reload => self.run_ui_action(UiCommand::Reload, "reload"),
            metrics::MeasureAction::NewTab(url) => self.run_ui_action(UiCommand::NewTab { url }, "new_tab"),
            metrics::MeasureAction::Navigate(url) => self.run_ui_action(UiCommand::Navigate { text: url }, "navigate"),
            metrics::MeasureAction::Select(id) => self.run_ui_action(UiCommand::Select { id }, "select"),
            metrics::MeasureAction::Close(id) => self.run_ui_action(UiCommand::Close { id }, "close"),
        }
    }

    /// Queues asynchronous prewarming for any engine not already initialized by CLI or restored
    /// tabs, matching the engines the open tabs will use under the active policy.
    fn schedule_idle_prewarm(&self) {
        let (chromium, servo) = self.model.tabs.prewarm_plan(self.model.settings.engine_policy());
        if servo && self.model.tabs.needs_servo_prewarm() {
            let _ = self.proxy.send_event(UserEvent::PrewarmServo);
        }
        if chromium && self.model.tabs.needs_prewarm() {
            self.model.tabs.request_chromium_prewarm();
        }
    }

    /// UI layer below the pages, or raised and clipped to the open popups so they show above the page.
    fn lower_ui(&mut self) {
        let raised = self.model.tabs.raised_popups();
        let ext_open = self.ext_popup.is_some();
        let Some(hwnd) = self.ui_hwnd else {
            popup_layer::set_active(ext_open);
            return;
        };
        if raised.is_empty() && self.ui_bottom {
            popup_layer::set_active(ext_open);
            return;
        }
        let scale = self.window.scale_factor();
        let rects = popup_layer::to_physical(raised, scale);
        if rects.is_empty() {
            popup_layer::set_active(ext_open);
            if self.ui_bottom {
                return;
            }
            if !self.popup_px.is_empty() {
                popup_layer::lower_full(hwnd);
            } else {
                zorder::send_to_bottom(hwnd);
            }
            self.popup_px.clear();
            self.ui_cutouts.clear();
            self.ui_bottom = true;
            return;
        }
        let size = self.window.inner_size();
        let cover_size = (size.width as i32, size.height as i32);
        let cutouts = popup_layer::to_physical(&self.model.tabs.page_cutouts(), scale);
        popup_layer::set_active(true);
        if !self.ui_bottom && self.popup_px == rects && self.ui_cutouts == cutouts && self.ui_cover_size == cover_size {
            return;
        }
        let cover = popup_layer::Cover { window: cover_size, cutouts: cutouts.clone(), popups: rects.clone() };
        popup_layer::raise_clipped(hwnd, &cover);
        self.popup_px = rects;
        self.ui_cutouts = cutouts;
        self.ui_cover_size = cover_size;
        self.ui_bottom = false;
    }

    /// A press while popups are open: outside an extension popup it closes; outside the UI's
    /// popups it asks the UI to close them.
    fn popup_press(&mut self) {
        let (Some((x, y)), Ok(origin)) = (popup_layer::cursor(), self.window.inner_position()) else { return };
        let (cx, cy) = (x - origin.x, y - origin.y);
        if let Some(popup) = &self.ext_popup {
            let px = popup_layer::to_physical(&[popup.rect], self.window.scale_factor());
            if popup_layer::contains(&px, cx, cy) {
                return;
            }
            self.close_ext_popup();
        }
        let Some(ui) = &self.ui else { return };
        if popup_layer::contains(&self.popup_px, cx, cy) {
            return;
        }
        let _ = ui.evaluate_script("window.godri && window.godri.onPopupDismiss && window.godri.onPopupDismiss()");
    }

    /// Opens the extension popup anchored at its toolbar icon rect; clicking the same icon closes it.
    fn open_ext_popup(&mut self, id: &str, anchor: Bounds) {
        if !crate::crx::is_extension_id(id) {
            return;
        }
        if self.ext_popup.as_ref().is_some_and(|p| p.id == id) {
            self.close_ext_popup();
            return;
        }
        self.close_ext_popup();
        let Some(url) = extensions::popup_url(id) else {
            let _ = self.proxy.send_event(UserEvent::ExtMessage("Esta extensão não tem popup.".into()));
            return;
        };
        let env = self.ui.as_ref().map(|ui| {
            use wry::WebViewExtWindows;
            ui.environment()
        });
        let bounds = extensions::popup_bounds(anchor, window_bounds(&self.window));
        match extensions::build_popup(self.window.as_ref(), env, id, &url, bounds) {
            Ok(popup) => {
                self.ext_popup = Some(popup);
                self.lower_ui();
            }
            Err(_) => {
                let _ = self.proxy.send_event(UserEvent::ExtMessage("Não consegui abrir o popup da extensão.".into()));
            }
        }
    }

    fn close_ext_popup(&mut self) {
        if self.ext_popup.take().is_some() {
            self.lower_ui();
        }
    }

    /// The user quits. With "clear on close" on (and no other Godri on this profile), the plan is
    /// saved (unless history is erased), written to the marker, the window is hidden, every page
    /// view is destroyed, and only then the engine is cleared with a timeout. Finished: the Godri
    /// files go and the marker is removed. Failed or timed out: the marker stays and the next
    /// start clears before loading any tab.
    fn clear_before_exit(&mut self) {
        let waiting = self.model.permissions.borrow_mut().drain();
        permissions::deny_all(waiting);
        use clear_on_close::{marker_path, may_clear, run_exit_in};
        let plan = self.model.settings.clear_on_close();
        if plan.as_ref().is_none_or(|p| !p.history) {
            self.model.flush_history();
            // `Drop` saves nothing once the clear began.
            self.model.tabs.save_reuse();
        }
        let Some(plan) = plan else { return };
        let Some(marker) = marker_path() else { return };
        if !may_clear(instance::is_first()) {
            return;
        }
        if plan.history {
            self.model.discard_history();
        }
        run_exit_in(&marker, &plan, &mut ExitClear { browser: self, plan });
    }

    /// The user closed the app: the window goes at once, the saving finishes behind it.
    fn request_close(&mut self, event_loop: &ActiveEventLoop) {
        instance::announce_closing();
        self.window.set_visible(false);
        self.clear_before_exit();
        event_loop.exit();
    }

    /// Writes the open tabs to disk when they differ from the last write. Never after the exit
    /// clear began: that would put the URLs back.
    fn save_session(&mut self) {
        if self.exiting || metrics::cli_driver() {
            return;
        }
        let hash = self.model.tabs.session_hash();
        if self.saved_session_hash == Some(hash) {
            return;
        }
        let session = self.model.tabs.session();
        let Ok(json) = serde_json::to_string(&session) else { return };
        if json != self.saved_session {
            crate::session::save_json(&json);
            self.saved_session = json;
        }
        self.saved_session_hash = Some(hash);
    }

    fn sync_native(&mut self) {
        self.ensure_feeds_loaded();
        if let Some(native) = &mut self.native {
            let views = self.model.tabs.view();
            let mut snap = native_ui::snapshot_from_tabs(
                &views,
                self.window.is_maximized(),
                self.native_toast.clone(),
            );
            snap.bookmarks = self
                .model
                .library
                .bookmarks
                .iter()
                .take(30)
                .map(|b| (b.title.clone(), b.url.clone()))
                .collect();
            snap.history = self
                .model
                .library
                .history
                .iter()
                .take(30)
                .map(|h| (h.title.clone(), h.url.clone()))
                .collect();
            snap.downloads = self
                .model
                .downloads
                .borrow()
                .items()
                .iter()
                .take(30)
                .map(|d| (d.file.clone(), format!("{:?}", d.state)))
                .collect();
            snap.notes = self
                .model
                .library
                .notes
                .iter()
                .take(30)
                .map(|n| (n.text.clone(), n.url.clone().unwrap_or_default()))
                .collect();
            snap.reading = self
                .model
                .library
                .reading
                .iter()
                .take(30)
                .map(|r| (r.title.clone(), r.url.clone()))
                .collect();
            snap.feeds = self.feeds.sidebar_rows();
            snap.memory_mb = memory::app_megabytes();
            snap.workspaces = self.model.tabs.workspaces().to_vec();

            let v = self.model.settings.value();
            let blocker_mode = match self.model.settings.adblock_mode() {
                crate::blocker::Mode::Ads => "ads",
                crate::blocker::Mode::Trackers => "trackers",
                crate::blocker::Mode::Off => "off",
            };
            let https_only = self.model.settings.https_only();
            let clear_on_close = self.model.settings.clear_on_close().is_some();
            let proxy_mode = match v.get("proxyMode").and_then(|x| x.as_str()) {
                Some("none") => 1,
                _ => 0,
            };
            let parallel_downloads = v
                .get("parallelDownloads")
                .and_then(|x| x.as_bool())
                .unwrap_or(true);
            let ai_provider = match v
                .get("aiProvider")
                .and_then(|p| p.get("kind"))
                .and_then(|k| k.as_str())
            {
                Some("openai") => 1,
                Some("anthropic") => 2,
                Some("ollama") => 3,
                Some("lmstudio") => 4,
                _ => 0,
            };
            let agent_mode = self.model.settings.agent_mode();
            let mods: Vec<bool> = native_ui::settings::MOD_NAMES
                .iter()
                .map(|name| {
                    v.get("visualMods")
                        .and_then(|m| m.get(*name))
                        .and_then(|b| b.as_bool())
                        .unwrap_or(false)
                })
                .collect();

            let snap_changed = snap != native.state.snap;
            let profile = self.model.profile.clone();
            let profiles = self.model.profiles.clone();
            let state_changed = native.state.blocker_mode != blocker_mode
                || native.state.https_only != https_only
                || native.state.clear_on_close != clear_on_close
                || native.state.proxy_mode != proxy_mode
                || native.state.parallel_downloads != parallel_downloads
                || native.state.ai_provider != ai_provider
                || native.state.agent_mode != agent_mode
                || native.state.mods != mods
                || native.state.profile != profile
                || native.state.profiles != profiles;
            if !snap_changed && !state_changed {
                return;
            }
            if snap_changed {
                native.state.apply_snapshot(snap);
            }
            native.state.blocker_mode = blocker_mode;
            native.state.https_only = https_only;
            native.state.clear_on_close = clear_on_close;
            native.state.proxy_mode = proxy_mode;
            native.state.parallel_downloads = parallel_downloads;
            native.state.ai_provider = ai_provider;
            native.state.agent_mode = agent_mode;
            native.state.mods = mods;
            native.state.profile = profile;
            native.state.profiles = profiles;
            native.refresh_panel_scroll();
            native.invalidate_full();
            if self.startup.first_paint_done {
                self.window.request_redraw();
            }
        }
    }

    fn apply_native_setting(&mut self, idx: usize) {
        let Some(edit) = self
            .native
            .as_ref()
            .and_then(|n| native_ui::settings::edit_at(&n.state, &n.theme, idx))
        else {
            return;
        };
        let mut obj = self.model.settings.value().as_object().cloned().unwrap_or_default();
        obj.insert(edit.key.to_string(), edit.value);
        let toast = self.model.dispatch(
            UiCommand::SettingsSet { settings: serde_json::Value::Object(obj) },
            unix_now(),
        );
        if let Some(native) = &mut self.native {
            native.theme = native_ui::theme::from_settings(&self.model.settings);
            native.refresh_panel_scroll();
            native.invalidate_full();
            self.window.request_redraw();
        }
        if let Some(message) = toast {
            self.native_toast = Some(message);
        }
        self.push_state();
    }

    fn handle_native_action(&mut self, act: native_ui::NativeAction) -> bool {
        use native_ui::NativeAction as A;
        let cmd = match act {
            A::None => return false,
            A::Redraw => {
                if let Some(n) = &mut self.native {
                    if !n.has_damage() {
                        n.invalidate_full();
                    }
                }
                self.window.request_redraw();
                return false;
            }
            A::FocusOmnibox => {
                self.window.set_ime_allowed(true);
                if self.model.settings.engine_policy() != crate::settings::EnginePolicy::Servo {
                    self.model.tabs.request_chromium_prewarm();
                } else if self.model.tabs.needs_servo_prewarm() {
                    let _ = self.proxy.send_event(UserEvent::PrewarmServo);
                }
                if let Some(n) = &mut self.native {
                    n.invalidate_omnibox();
                }
                self.window.request_redraw();
                return false;
            }
            A::ToggleSetting(idx) => {
                self.apply_native_setting(idx);
                return false;
            }
            A::OpenProfile(slug) => {
                let toast = self.model.dispatch(UiCommand::ProfileOpen { slug }, unix_now());
                if toast.is_some() {
                    self.native_toast = toast;
                }
                self.sync_native();
                if self.native.is_some() {
                    if self.native_toast.is_some() {
                        self.window.request_redraw();
                    }
                } else {
                    self.push_state_only();
                }
                return false;
            }
            A::CreateProfile(name) => {
                let copy_default = self.native.as_ref().is_some_and(|n| n.state.profile_copy);
                let toast = self.model.dispatch(UiCommand::ProfileCreate { name: Some(name), copy_default }, unix_now());
                self.native_toast = toast;
                if let Some(n) = &mut self.native {
                    n.state.profile_name.blur_with("");
                    n.state.profile_editing = None;
                }
                self.sync_native();
                self.push_state_only();
                self.window.request_redraw();
                return false;
            }
            A::RenameProfile(slug, name) => {
                let toast = self.model.dispatch(UiCommand::ProfileRename { slug, name }, unix_now());
                self.native_toast = toast;
                if let Some(n) = &mut self.native {
                    n.state.profile_name.blur_with("");
                    n.state.profile_editing = None;
                }
                self.sync_native();
                self.push_state_only();
                self.window.request_redraw();
                return false;
            }
            A::RemoveProfile(slug) => {
                let toast = self.model.dispatch(UiCommand::ProfileRemove { slug }, unix_now());
                self.native_toast = toast;
                if let Some(n) = &mut self.native {
                    n.state.profile_remove = None;
                }
                self.sync_native();
                self.push_state_only();
                self.window.request_redraw();
                return false;
            }
            A::CycleProfileColor => {
                let toast = self.model.dispatch(UiCommand::ProfileColorCycle, unix_now());
                self.native_toast = toast;
                self.sync_native();
                self.push_state_only();
                self.window.request_redraw();
                return false;
            }
            A::OpenPanelUrl(text) => UiCommand::Navigate { text },
            A::CycleBlocker => {
                let mut obj = self.model.settings.value().as_object().cloned().unwrap_or_default();
                let next = match obj.get("adblock").and_then(|v| v.as_str()).unwrap_or("off") {
                    "ads" => "trackers",
                    "trackers" => "off",
                    _ => "ads",
                };
                obj.insert("adblock".into(), serde_json::json!(next));
                let toast = self.model.dispatch(
                    UiCommand::SettingsSet { settings: serde_json::Value::Object(obj) },
                    unix_now(),
                );
                if let Some(message) = toast {
                    self.native_toast = Some(message);
                }
                self.push_state();
                return false;
            }
            A::PinTab(id, pinned) => UiCommand::Pin { id, pinned },
            A::SetGroup(id, group) => UiCommand::SetGroup { id, group },
            A::SwitchWorkspace(ws) => {
                let views = self.model.tabs.view();
                let Some(tab) = views.iter().find(|t| t.workspace == ws) else { return false };
                UiCommand::Select { id: tab.id }
            }
            A::LayoutChanged => {
                if let Some(n) = &mut self.native {
                    let bounds = n.content_bounds();
                    self.model.tabs.set_layout(bounds);
                    n.refresh_panel_scroll();
                    n.invalidate_full();
                }
                self.window.request_redraw();
                return false;
            }
            A::WinMin => {
                self.window.set_minimized(true);
                return false;
            }
            A::WinMax | A::ToggleMaximize => {
                self.window.set_maximized(!self.window.is_maximized());
                self.sync_native();
                return false;
            }
            A::WinClose => return true,
            A::DragWindow => {
                let _ = self.window.drag_window();
                return false;
            }
            A::SelectTab(id) => UiCommand::Select { id },
            A::CloseTab(id) => UiCommand::Close { id },
            A::NewTab(url) => UiCommand::NewTab { url },
            A::Navigate(text) => UiCommand::Navigate { text },
            A::Back => UiCommand::Back,
            A::Forward => UiCommand::Forward,
            A::Reload => UiCommand::Reload,
            A::SwapEngine => UiCommand::Swap,
            A::Zoom(level) => UiCommand::Zoom { level },
            A::SelectIndex(idx) => {
                let Some(id) = self.model.tabs.view().get(idx).map(|t| t.id) else { return false };
                UiCommand::Select { id }
            }
            A::CycleTab(next) => {
                let views = self.model.tabs.view();
                if views.len() < 2 {
                    return false;
                }
                let cur = views.iter().position(|t| t.active).unwrap_or(0);
                let idx = if next { (cur + 1) % views.len() } else { (cur + views.len() - 1) % views.len() };
                UiCommand::Select { id: views[idx].id }
            }
        };
        let name = cmd.metric_name();
        metrics::action_begin(name);
        let skip_push = matches!(cmd, UiCommand::Print);
        self.native_toast = self.model.dispatch(cmd, unix_now());
        if skip_push && self.native_toast.is_some() {
            self.push_state_only();
        } else {
            self.push_state();
        }
        if metrics::enabled() && self.native.is_some() {
            self.start_measure_wait();
        } else {
            metrics::action_end();
            self.schedule_measure_next();
        }
        false
    }

    fn push_state(&mut self) {
        self.save_session();
        self.push_state_only();
    }

    /// Reads the masked AI key hints from the Credential Manager off the main thread, only
    /// once the settings page (the only consumer of `keyHints`) becomes the active tab.
    fn maybe_load_ai_hints(&mut self) {
        if self.ai_hints_requested || !wants_ai_key_hints(self.model.tabs.active_url()) {
            return;
        }
        self.ai_hints_requested = true;
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let hints = crate::ai_service::key_hints(&crate::secret_store::CredentialManager);
            let _ = proxy.send_event(UserEvent::AiKeyHints(hints));
        });
    }

    fn push_state_only(&mut self) {
        self.maybe_load_ai_hints();
        if self.native.is_some() {
            self.sync_native();
        }
        if self.ui.is_none() {
            return;
        }
        self.lower_ui();
        let Some(push) = self.model.state_push(&mut self.state_cache) else { return };
        let script = match push {
            state::StatePush::Full(json) => format!("window.godri && window.godri.onState && window.godri.onState({json})"),
            state::StatePush::Patch(json) => format!("window.godri && window.godri.onStatePatch && window.godri.onStatePatch({json})"),
        };
        if let Some(ui) = &self.ui {
            let _ = ui.evaluate_script(&script);
        }
    }

    fn toast(&mut self, message: &str) {
        if self.native.is_some() {
            self.native_toast = Some(message.to_string());
            self.sync_native();
        }
        let Some(ui) = &self.ui else { return };
        let json = serde_json::to_string(message).unwrap_or_else(|_| "\"\"".into());
        let script = format!("window.godri && window.godri.onToast && window.godri.onToast({json})");
        let _ = ui.evaluate_script(&script);
    }

    /// Sends the lock panel data for the active tab (`null` for pages without a site).
    fn site_info(&self) {
        let json = serde_json::to_string(&self.model.site_info()).unwrap_or_else(|_| "null".into());
        let Some(ui) = &self.ui else { return };
        let _ = ui.evaluate_script(&format!("window.godri && window.godri.onSiteInfo && window.godri.onSiteInfo({json})"));
    }

    fn thumb(&self, id: u32, jpeg: &[u8]) {
        let Some(ui) = &self.ui else { return };
        let url = serde_json::to_string(&capture::data_url("image/jpeg", jpeg)).unwrap_or_else(|_| "\"\"".into());
        let script = format!("window.godri && window.godri.onThumb && window.godri.onThumb({id},{url})");
        let _ = ui.evaluate_script(&script);
    }

    /// An article arrived for tab `id`: show it, or say there is none.
    fn reader_ready(&mut self, id: u32, url: &str, json: &str) {
        let Some(article) = self.model.tabs.open_reader(id, url, json) else {
            self.toast("Não encontrei um artigo nesta página.");
            return;
        };
        self.push_state();
        let Some(ui) = &self.ui else { return };
        let script = format!("window.godri && window.godri.onReader && window.godri.onReader({id},{article})");
        let _ = ui.evaluate_script(&script);
    }

    /// Sends the assistant's reply (JSON) to the panel.
    fn assistant_reply(&self, json: &str) {
        let Some(ui) = &self.ui else { return };
        let _ = ui.evaluate_script(&format!("window.godri && window.godri.onAssistant && window.godri.onAssistant({json})"));
    }

    fn push_hover(&self, url: &str) {
        let Some(ui) = self.ui.as_ref() else {
            return;
        };
        let json = serde_json::to_string(url).unwrap_or_else(|_| "\"\"".into());
        let _ = ui.evaluate_script(&format!("window.godri && window.godri.onHover && window.godri.onHover({json})"));
    }

    /// A question from the assistant panel: checks it, asks for consent where needed, then
    /// asks each tab for its text. Private tabs never enter; agent tabs need consent.
    fn assistant_ask(&mut self, req: u64, mode: assistant::Mode, ids: &[u32], question: Option<&str>, confirmed: &[u32]) {
        let question = match assistant::clean_question(mode, question) {
            Ok(q) => q,
            Err(message) => return self.assistant_reply(&assistant::error_json(req, message)),
        };
        let context = assistant::ContextSet::from_ids(ids);
        let tabs: Vec<_> = context.tabs.iter().copied().filter_map(|id| self.model.tabs.assistant_tab(id)).filter(|t| t.in_context()).collect();
        if tabs.is_empty() {
            return self.assistant_reply(&assistant::error_json(req, "Não há aba para ler."));
        }
        let ask_first: Vec<(u32, String)> = tabs.iter().filter(|t| assistant::needs_consent(t.agent, t.private) && !confirmed.contains(&t.id)).map(|t| (t.id, t.title.clone())).collect();
        if !ask_first.is_empty() {
            return self.assistant_reply(&assistant::consent_json(req, &ask_first));
        }
        let readable: Vec<u32> = tabs.iter().filter(|t| t.readable).map(|t| t.id).collect();
        let skipped: Vec<u32> = tabs.iter().filter(|t| !t.readable).map(|t| t.id).collect();
        if readable.is_empty() {
            return self.assistant_reply(&assistant::error_json(req, "Só dá para ler páginas web abertas em abas Chromium (não hibernadas)."));
        }
        if !self.assistant.begin(req, mode, question, &readable, skipped, unix_now()) {
            return self.assistant_reply(&assistant::error_json(req, "Espere a resposta anterior terminar."));
        }
        for id in readable {
            if !self.model.tabs.read_for_assistant(req, id) {
                self.assistant_page(req, id, "", "");
            }
        }
    }

    /// A tab's text arrived. When the last one is in, the model is asked on a worker thread.
    fn assistant_page(&mut self, req: u64, id: u32, url: &str, json: &str) {
        let page = reader::parse(json).and_then(|article| assistant::page_from_article(id, url, &article));
        let Some(ready) = self.assistant.page(req, id, page, unix_now()) else { return };
        if ready.pages.is_empty() {
            self.assistant.finish(req);
            return self.assistant_reply(&assistant::error_json(req, "Não achei texto para ler nas abas escolhidas."));
        }
        let Some(nonce) = assistant::fresh_nonce() else {
            self.assistant.finish(req);
            return self.assistant_reply(&assistant::error_json(req, "Não foi possível proteger o pedido; nada foi enviado."));
        };
        let proxy = self.proxy.clone();
        let provider = self.model.settings.ai_provider();
        let boost = self.model.settings.ai_boost();
        std::thread::spawn(move || {
            let ask = |system: &str, user: &str| assistant_model::ask_model(provider.as_ref(), &ai_boost::boosted_system(system, boost.as_deref()), user);
            let json = match assistant::answer(ready.mode, &ready.question, &ready.pages, &nonce, ask) {
                Ok(answer) => assistant::done_json(ready.req, &answer, &ready.skipped),
                Err(error) => assistant::model_error_json(ready.req, &error),
            };
            let _ = proxy.send_event(UserEvent::AssistantAnswer(ready.req, json));
        });
    }

    /// Starts a research task on a worker thread (the helper start and the model calls block).
    fn obscura_run(&mut self, req: u64, task: &str) {
        let reply = |json: String| self.reply_obscura(&json);
        let Some(task) = obscura::clean_task(task) else { return reply(obscura_error(req, "Escreva o que pesquisar.")) };
        if self.obscura_busy {
            return reply(obscura_error(req, "Espere a pesquisa anterior terminar."));
        }
        let Some(provider) = self.model.settings.ai_provider() else { return reply(obscura_error(req, "Escolha um modelo de IA nas configurações.")) };
        self.obscura_busy = true;
        let proxy = self.proxy.clone();
        let path = self.model.settings.obscura_path().map(str::to_string);
        let stealth = obscura::consent::load().effective();
        std::thread::spawn(move || {
            let send = |req: u64, json: String| {
                let _ = proxy.send_event(UserEvent::ObscuraDone(req, json));
            };
            // A panic still sends `ObscuraDone`, so `obscura_busy` is always cleared.
            obscura::run_reported(req, send, || {
                let mut ask = |request: &ai_chat::ChatRequest| ai_chat::complete(&provider, request);
                let result = obscura::session::run_task(path.as_deref(), stealth, &task, &mut ask);
                obscura::result_json(req, &result)
            });
        });
    }

    fn obscura_done(&mut self, _req: u64, json: &str) {
        self.obscura_busy = false;
        self.reply_obscura(json);
    }

    fn reply_obscura(&self, json: &str) {
        if let Some(ui) = &self.ui {
            let _ = ui.evaluate_script(&format!("window.godri && window.godri.onObscura && window.godri.onObscura({json})"));
        }
    }

    /// Sends the default-browser registration status to the UI with an optional message.
    fn reply_default_browser(&self, message: Option<&str>) {
        let mut status = default_browser::status();
        status.message = message.map(str::to_string);
        let json = serde_json::to_string(&status).unwrap_or_else(|_| "{}".into());
        if let Some(ui) = &self.ui {
            let _ = ui.evaluate_script(&format!(
                "window.godri && window.godri.onDefaultBrowser && window.godri.onDefaultBrowser({json})"
            ));
        }
    }

    /// Writes the per-user default-browser registration for this executable.
    fn default_browser_register(&mut self) {
        let result = default_browser::current_exe().and_then(|exe| default_browser::register(&exe));
        match result {
            Ok(()) => self.reply_default_browser(Some(
                "Godri registrado. Escolha Godri em Configurações do Windows > Aplicativos > Aplicativos padrão.",
            )),
            Err(e) => self.reply_default_browser(Some(&format!("Não foi possível registrar o Godri: {e}"))),
        }
    }

    /// The model call of `req` ended; shows the reply unless the request was dropped meanwhile.
    fn assistant_answer(&mut self, req: u64, json: &str) {
        let wanted = self.assistant.is_current(req);
        self.assistant.finish(req);
        if wanted {
            self.assistant_reply(json);
        }
    }

    /// A capture arrived: save it whole, or give it to the UI to crop or copy.
    fn shot_ready(&mut self, delivery: capture::Delivery, png: Option<Vec<u8>>) {
        let Some(png) = png else { return self.toast("Não foi possível capturar a página.") };
        if delivery == capture::Delivery::Save || self.ui.is_none() {
            return self.toast(&commands::saved_capture_message(capture::save_page_capture(&png)));
        }
        let Some(ui) = &self.ui else { return };
        let url = serde_json::to_string(&capture::data_url("image/png", &png)).unwrap_or_else(|_| "\"\"".into());
        let mode = delivery.ui_mode();
        if delivery == capture::Delivery::Copy {
            // The clipboard API only works in a focused document.
            let _ = ui.focus();
        }
        let script = format!("window.godri && window.godri.onCapture && window.godri.onCapture({url},\"{mode}\")");
        let _ = ui.evaluate_script(&script);
    }

    /// Hands the keyboard to the UI and replays the shortcut there.
    fn page_key(&mut self, press: &shortcut_keys::KeyPress) {
        if let Some(native) = &mut self.native {
            self.window.focus_window();
            let act = native.state.on_shortcut(press);
            let _ = self.handle_native_action(act);
            return;
        }
        if let Some(ui) = &self.ui {
            let _ = ui.focus();
            let _ = ui.evaluate_script(&shortcut_keys::replay_script(press));
        }
    }

    /// Runs what a mouse gesture on the active page asks for.
    fn page_gesture(&mut self, sender: u64, strokes: &str) {
        let Some(gesture) = self.model.settings.gesture_action(strokes) else { return };
        let (on, active) = (self.model.tabs.gestures_on(), self.model.tabs.active_view_id());
        if !self.gestures.admit(on, sender, active, gesture, Instant::now()) {
            return;
        }
        let command = match gesture {
            gesture::Gesture::Back => UiCommand::Back,
            gesture::Gesture::Forward => UiCommand::Forward,
            gesture::Gesture::Reload => UiCommand::Reload,
            gesture::Gesture::NewTab => UiCommand::NewTab { url: None },
            gesture::Gesture::CloseTab => match self.model.tabs.active_id() {
                Some(id) => UiCommand::Close { id },
                None => return,
            },
        };
        let _ = self.model.dispatch(command, unix_now());
        self.push_state();
    }

    /// Runs a two-button (rocker) gesture on the active page. Fixed to back/forward and gated
    /// by both the mouse-gesture and rocker settings, the active view and the same rate limiter.
    fn page_rocker(&mut self, sender: u64, gesture: gesture::Gesture) {
        let command = match gesture {
            gesture::Gesture::Back => UiCommand::Back,
            gesture::Gesture::Forward => UiCommand::Forward,
            _ => return,
        };
        let (on, active) = (self.model.tabs.gestures_on() && self.model.tabs.rocker_on(), self.model.tabs.active_view_id());
        if !self.gestures.admit(on, sender, active, gesture, Instant::now()) {
            return;
        }
        let _ = self.model.dispatch(command, unix_now());
        self.push_state();
    }

    fn page_menu_open(&mut self, view_id: u64, placement: page_menu::Placement, goal: &page_menu::Goal) {
        if self.model.open_from_view(view_id, goal, placement) {
            self.push_state();
        }
    }

    /// An agent view tried to open a new window: it was cancelled; the destination goes to the
    /// tab's agent status (`blocked_popup`) so the agent can ask for it with `open`/`goto`.
    fn agent_popup_blocked(&mut self, view_id: u64, url: &str) {
        self.model.tabs.agent_block_popup(view_id, url);
    }

    /// Saves a page excerpt chosen in the Chromium page menu as a note linked to that page.
    fn page_note(&mut self, view_id: u64, text: &str) {
        let Some(url) = self.model.tabs.url_of_view(view_id) else { return };
        if !self.model.library.save_note(None, "", Some(url), Some(text.to_string()), unix_now()) {
            return;
        }
        crate::library::save(&self.model.library, crate::library::Dirty::Notes);
        self.push_state();
        if let Some(ui) = &self.ui {
            let _ = ui.evaluate_script("window.T && T.toast && T.toast.show('Trecho salvo em Notas')");
        } else {
            self.native_toast = Some("Trecho salvo em Notas".into());
        }
    }

    fn page_menu_probe(&self, json: &str) {
        let Some(ui) = &self.ui else { return };
        let _ = ui.evaluate_script(&format!("window.godri && window.godri.onPageMenuProbe && window.godri.onPageMenuProbe({json})"));
    }

    /// Hands the waiting Servo page menu to the UI, which draws it.
    fn show_servo_menu(&self, seq: u64, selection: Option<String>) {
        let Some(ui) = &self.ui else { return };
        let Some(host) = self.model.tabs.servo_host() else { return };
        if !host.menu_ready(seq, selection) {
            return;
        }
        let Some(json) = host.menu_json() else { return };
        let _ = ui.evaluate_script(&format!("window.godri && window.godri.onPageMenu && window.godri.onPageMenu({json})"));
    }

    fn suggestions(&mut self, seq: u64, list: &[String]) {
        let mut redraw = false;
        if let Some(native) = &mut self.native {
            if native.state.suggest_seq == seq {
                native.invalidate_suggestions();
                native.state.suggestions = list.to_vec();
                native.invalidate_suggestions();
                native.invalidate_omnibox();
                redraw = true;
            }
        }
        if redraw {
            self.window.request_redraw();
        }
        let Some(ui) = &self.ui else { return };
        let json = serde_json::to_string(list).unwrap_or_else(|_| "[]".into());
        let script = format!("window.godri && window.godri.onSuggest && window.godri.onSuggest({seq},{json})");
        let _ = ui.evaluate_script(&script);
    }

    fn find_result(&self, json: &str) {
        let Some(ui) = &self.ui else { return };
        let script = format!("window.godri && window.godri.onFind && window.godri.onFind({json})");
        let _ = ui.evaluate_script(&script);
    }

    /// Runs a native window command. Returns `true` when the app must quit.
    fn on_window(&self, cmd: WindowCommand) -> bool {
        match cmd {
            WindowCommand::WindowDrag => {
                let _ = self.window.drag_window();
            }
            WindowCommand::WindowResize { direction } => {
                if let Some(direction) = commands::resize_direction(&direction) {
                    let _ = self.window.drag_resize_window(direction);
                }
            }
            WindowCommand::WindowMinimize => self.window.set_minimized(true),
            WindowCommand::WindowToggleMaximize => self.window.set_maximized(!self.window.is_maximized()),
            WindowCommand::WindowClose => return true,
        }
        false
    }

    /// Tells the UI whether the window is maximized, so the button shows the right icon.
    fn push_window_state(&mut self) {
        let maximized = self.window.is_maximized();
        if self.last_maximized == Some(maximized) {
            return;
        }
        self.last_maximized = Some(maximized);
        if let Some(ui) = &self.ui {
            let script = format!("window.godri && window.godri.onWindowState && window.godri.onWindowState({{maximized:{maximized}}})");
            let _ = ui.evaluate_script(&script);
        }
    }

    /// Handles one UI message. Returns `true` when the app must quit.
    fn on_ui(&mut self, body: &str) -> bool {
        if let Some(cmd) = WindowCommand::parse(body) {
            return self.on_window(cmd);
        }
        if let Some(cmd) = extensions::ExtCommand::parse(body) {
            match cmd {
                extensions::ExtCommand::ExtPopup { id, x, y, width, height } => {
                    self.open_ext_popup(&id, Bounds { x, y, width, height });
                }
                extensions::ExtCommand::ExtPopupClose => self.close_ext_popup(),
                other => {
                    if let Some(ui) = &self.ui {
                        extensions::handle(other, ui, &self.proxy);
                    }
                }
            }
            return false;
        }
        if let Some(cmd) = import_browser::ImportCommand::parse(body) {
            self.on_import(cmd);
            return false;
        }
        self.on_model_command(body);
        false
    }

    /// Handles browser-import commands. The core gate (`confirm`) runs before any read; replies
    /// carry counts and safe messages only, never passwords, cookies or file contents.
    fn on_import(&mut self, cmd: import_browser::ImportCommand) {
        use import_browser::{ImportCommand as C, ImportError};
        let local = import_browser::local_app_data();
        match cmd {
            C::ImportBrowsers => {
                let profiles = local.as_deref().map(import_browser::detect_browsers).unwrap_or_default();
                self.import_reply(serde_json::json!({"kind": "browsers", "ok": true, "profiles": profiles}));
            }
            C::ImportPreferences { browser, profile, confirm } => {
                let result = local
                    .ok_or(ImportError::Io)
                    .and_then(|root| import_browser::read_preferences_from(&root, &browser, &profile, confirm));
                match result {
                    Ok(prefs) => {
                        if !prefs.settings.is_empty() {
                            let mut obj = self.model.settings.value().as_object().cloned().unwrap_or_default();
                            for (key, value) in &prefs.settings {
                                obj.insert(key.clone(), value.clone());
                            }
                            let _ = self.model.dispatch(
                                UiCommand::SettingsSet { settings: serde_json::Value::Object(obj) },
                                unix_now(),
                            );
                            self.push_state();
                        }
                        let message = format!(
                            "Preferências importadas: {} reconhecida(s), {} aplicada(s).",
                            prefs.values.len(),
                            prefs.settings.len()
                        );
                        self.import_reply(serde_json::json!({"kind": "preferences", "ok": true, "message": message}));
                    }
                    Err(error) => self.import_error_reply("preferences", error),
                }
            }
            C::ImportExtensions { browser, profile, confirm } => {
                let result = local.ok_or(ImportError::Io).and_then(|root| {
                    import_browser::import_extension_folders(&root, &browser, &profile, confirm)
                });
                match result {
                    Ok(folders) => {
                        if let Some(ui) = &self.ui {
                            for folder in &folders {
                                extensions::folder_picked(folder, ui, &self.proxy);
                            }
                        }
                        let message = if folders.is_empty() {
                            "Nenhuma extensão encontrada neste perfil.".to_string()
                        } else {
                            format!("{} extensão(ões) encontrada(s). Confirme cada uma para instalar.", folders.len())
                        };
                        self.import_reply(serde_json::json!({"kind": "extensions", "ok": true, "message": message}));
                    }
                    Err(error) => self.import_error_reply("extensions", error),
                }
            }
            C::ImportPasswords { csv, confirm } => {
                match import_browser::import_passwords(&csv, confirm, &crate::secret_store::CredentialManager) {
                    Ok(report) => {
                        let message = format!(
                            "Senhas: {} gravada(s) protegida(s), {} ignorada(s), {} falha(s).",
                            report.imported, report.skipped, report.failed
                        );
                        self.import_reply(serde_json::json!({"kind": "passwords", "ok": true, "message": message}));
                    }
                    Err(error) => self.import_error_reply("passwords", error),
                }
            }
            C::ImportCookies { data, confirm } => match import_browser::plan_cookies(&data, confirm) {
                Ok(plan) => {
                    let applied = match &self.ui {
                        Some(ui) => import_browser::apply_cookies(ui, &plan, confirm),
                        None => Err(ImportError::Storage),
                    };
                    match applied {
                        Ok(added) => {
                            let ignored = plan.skipped + plan.importable.len().saturating_sub(added);
                            let mut message = format!("Cookies importados: {} adicionado(s), {} ignorado(s).", added, ignored);
                            if let Some(warning) = plan.warning() {
                                message.push(' ');
                                message.push_str(&warning);
                            }
                            self.import_reply(serde_json::json!({"kind": "cookies", "ok": true, "message": message}));
                        }
                        Err(error) => self.import_error_reply("cookies", error),
                    }
                }
                Err(error) => self.import_error_reply("cookies", error),
            },
        }
    }

    fn import_error_reply(&self, kind: &str, error: import_browser::ImportError) {
        self.import_reply(serde_json::json!({"kind": kind, "ok": false, "message": error.message()}));
    }

    fn import_reply(&self, value: serde_json::Value) {
        let Some(ui) = &self.ui else { return };
        let json = serde_json::to_string(&value).unwrap_or_else(|_| "{}".into());
        let _ = ui.evaluate_script(&format!(
            "window.godri && window.godri.onImport && window.godri.onImport({json})"
        ));
    }

    fn on_model_command(&mut self, body: &str) {
        let Some(cmd) = UiCommand::parse(body) else { return };
        if matches!(cmd, UiCommand::Ready) {
            self.state_cache.reset();
            self.on_first_paint();
        }
        if let UiCommand::OmniboxQuery { text, seq } = &cmd {
            if !text.is_empty() {
                if self.model.settings.engine_policy() == crate::settings::EnginePolicy::Servo {
                    if self.model.tabs.needs_servo_prewarm() {
                        let _ = self.proxy.send_event(UserEvent::PrewarmServo);
                    }
                } else if self.model.tabs.needs_prewarm() {
                    self.model.tabs.request_chromium_prewarm();
                }
            }
            if self.model.start_semantic_query(text, *seq) {
                return;
            }
            if let Some(ui) = &self.ui {
                let _ = ui.evaluate_script(&self.model.omnibox_script(text, *seq, unix_now()));
            }
            return;
        }
        if let UiCommand::SuggestQuery { text, seq } = &cmd {
            self.model.suggest(text, *seq);
            return;
        }
        if let UiCommand::AssistantAsk { req, mode, ids, question, confirm } = cmd {
            self.assistant_ask(req, mode, &ids, question.as_deref(), &confirm.unwrap_or_default());
            return;
        }
        if let UiCommand::ObscuraRun { req, task } = cmd {
            self.obscura_run(req, &task);
            return;
        }
        if let UiCommand::Translate { req, id, lang, confirm } = cmd {
            self.translate_ask(req, id, &lang, confirm.unwrap_or(false));
            return;
        }
        if matches!(cmd, UiCommand::AiTest) {
            self.ai_test();
            return;
        }
        if matches!(cmd, UiCommand::DefaultBrowserGet) {
            self.reply_default_browser(None);
            return;
        }
        if matches!(cmd, UiCommand::DefaultBrowserRegister) {
            self.default_browser_register();
            return;
        }
        if matches!(cmd, UiCommand::DefaultBrowserOpenSettings) {
            if default_browser::open_settings().is_err() {
                self.toast("Não foi possível abrir as Configurações do Windows.");
            }
            return;
        }
        if let UiCommand::NlCommand { text } = cmd {
            self.nl_command(&text);
            return;
        }
        if let UiCommand::McpTest { url, index } = cmd {
            self.mcp_test(url.as_deref(), index);
            return;
        }
        if matches!(cmd, UiCommand::SiteInfo) {
            self.site_info();
            return;
        }
        if self.page_action_command(&cmd) {
            return;
        }
        if self.feed_command(&cmd) {
            return;
        }
        if matches!(cmd, UiCommand::Ready) {
            self.push_state();
            return;
        }
        if cmd.is_silent() {
            let _ = self.model.dispatch(cmd, unix_now());
            self.lower_ui();
            return;
        }
        let name = cmd.metric_name();
        self.run_ui_action(cmd, name);
    }

    /// Runs the scheduled idle work once: feeds due, hibernation/blocker/permission checks.
    fn run_periodic(&mut self) {
        self.feeds_tick();
        self.poll_servo_memory();
        let app_mb = memory::app_megabytes();
        let memory_changed = app_mb != self.last_app_mb;
        if self.model.tick() || memory_changed {
            self.last_app_mb = app_mb;
            self.push_state();
        }
        let downloading = self.model.downloads.borrow().any_running();
        self.memory_poll = self.needs_memory_poll(downloading).then(|| Instant::now() + MEMORY_POLL_INTERVAL);
    }

    fn needs_memory_poll(&self, downloading: bool) -> bool {
        !downloading && self.model.settings.memory_ceiling_mb() > 0 && self.model.tabs.has_unloadable()
    }

    /// Asks Servo for a per-tab memory report when the sampling policy allows it.
    fn poll_servo_memory(&mut self) {
        let now = Instant::now();
        let ceiling = self.model.settings.memory_ceiling_mb();
        if !self.model.tabs.servo_memory_due(now, ceiling) {
            return;
        }
        self.model.tabs.note_servo_memory_sample(now);
        if let Some(host) = self.model.tabs.servo_host() {
            let _ = host.request_memory_report(self.proxy.clone());
        }
    }

    /// Schedules the next real deadline; `None` means sleep until the next input event.
    fn next_wake(&mut self, now: Instant) -> Option<Instant> {
        let mut next: Option<Instant> = None;
        let mut merge = |at: Instant| {
            next = Some(match next {
                Some(cur) => cur.min(at),
                None => at,
            });
        };
        let downloading = self.model.downloads.borrow().any_running();
        if let Some(at) = self.model.tabs.idle_deadline(now, self.model.settings.hibernate_minutes(), downloading) {
            merge(at);
        }
        if let Some(at) = self.model.tabs.thumb_deadline() {
            merge(at);
        }
        if let Some(at) = self.model.next_permission_deadline() {
            merge(at);
        }
        if let Some(at) = self.model.next_blocker_deadline(now) {
            merge(at);
        }
        let unix = unix_now();
        if self.feeds_loaded {
            if let Some(due) = self.feeds.next_due(unix) {
                merge(if due <= unix { now } else { now + Duration::from_secs((due - unix) as u64) });
            }
        } else {
            // Feeds load on first use (off the startup path); check them once soon after.
            merge(now + Duration::from_secs(30));
        }
        if self.needs_memory_poll(downloading) {
            let at = *self.memory_poll.get_or_insert(now + MEMORY_POLL_INTERVAL);
            merge(at);
        } else {
            self.memory_poll = None;
        }
        if let Some(at) = self.model.tabs.servo_memory_deadline(now, self.model.settings.memory_ceiling_mb()) {
            merge(at);
        }
        if self.native.as_ref().is_some_and(|n| n.state.snap.active_url.starts_with("godri://")) {
            merge(self.clock_deadline);
            if self.koi_visible() {
                merge(self.koi_deadline);
            }
        }
        next
    }

    /// Koi only animates while the window is shown and not minimized (CPU: measured ~8% of one core at 15 fps in 1600x1000, release-iter).
    fn koi_visible(&self) -> bool {
        self.window.is_visible().unwrap_or(true) && !self.window.is_minimized().unwrap_or(false)
    }

    fn update_koi(&mut self) {
        let now = Instant::now();
        let dt = KOI_FRAME.as_secs_f64();
        self.koi_deadline = now + KOI_FRAME;
        if !self.koi_visible() {
            return;
        }
        if let Some(native) = &mut self.native {
            if native.state.open_menu.is_none() && native.tick_koi(dt) {
                self.window.request_redraw();
            }
        }
    }

    fn update_clock(&mut self) {
        let (hm, date) = native_ui::local_clock_strings();
        if let Some(native) = &mut self.native {
            native.refresh_clock(&hm, &date);
            if native.state.open_menu.is_some() {
                self.window.request_redraw();
            }
        }
        self.clock_deadline = next_minute_deadline();
    }

    fn on_resize(&mut self) {
        if let Some(native) = &mut self.native {
            let size = self.window.inner_size();
            let scale = self.window.scale_factor();
            let old_scale = native.scale_factor();
            if native.resize(size.width, size.height, scale) {
                let bounds = native.content_bounds();
                self.model.tabs.set_layout(bounds);
                native.refresh_panel_scroll();
                native.invalidate_full();
                if (old_scale - scale).abs() > 0.01 {
                    let px = (32.0 * scale).round().clamp(16.0, 256.0) as u32;
                    self.window.set_window_icon(app_icon(px));
                }
                self.window.request_redraw();
            }
        }
        if self.native.is_some() {
            self.sync_native();
        }
        if self.ext_popup.is_some() {
            self.ext_popup = None;
        }
        if let Some(ui) = &self.ui {
            let _ = ui.set_bounds(full_rect(&self.window));
        }
        self.lower_ui();
        self.push_window_state();
    }
}

/// Finishes a "clear on close" a previous run left unfinished, before any tab exists. Returns
/// whether the last session may be restored: false only when the clear did not finish in time
/// (the marker stays, and the next start tries again), so no old page loads with data that was
/// meant to be gone.
fn clear_left_over(ui: Option<&wry::WebView>) -> bool {
    use clear_on_close::{at_start_in, engine_kinds, erase_files, mark_done_in, marker_path, StartAction, WAIT_AT_START};
    let Some(marker) = marker_path() else { return true };
    match at_start_in(&marker, instance::is_first()) {
        StartAction::Normal | StartAction::Wait => true,
        StartAction::ClearFirst(plan) => {
            if (engine_kinds(&plan) != 0 || plan.extensions) && !ui.is_some_and(|u| clear_run::clear_engine_blocking(u, &plan, WAIT_AT_START)) {
                return false;
            }
            if !erase_files(&plan) {
                return false;
            }
            mark_done_in(&marker);
            true
        }
    }
}

/// Builds Servo, the tab list and the saved data; restores the last session
/// and opens the tabs named on the command line.
fn build_model(
    window: &Rc<Window>,
    proxy: EventLoopProxy<UserEvent>,
    agent: Option<Arc<agent::Gateway>>,
    restore: bool,
    env: Option<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Environment>,
    settings: settings::Settings,
) -> Model {
    let model_proxy = proxy.clone();
    let blocker = Arc::new(blocker::Blocker::default());
    let bounds = window_bounds(window);
    let sites = Rc::new(RefCell::new(site_prefs::load()));
    let permissions: permissions::Shared = Rc::new(RefCell::new(permissions::Hub::open()));
    sites.borrow_mut().set_default_zoom(settings.default_zoom());
    startup_trace::mark("build_model: start");
    let https_only = Rc::new(Cell::new(settings.https_only()));
    let servo = factory::ServoSlot::new(window.clone(), proxy.clone(), blocker.clone(), sites.clone(), https_only.clone());
    let downloads = Rc::new(RefCell::new(Downloads::default()));
    let factory = EngineFactory {
        window: window.clone(),
        servo,
        proxy,
        bounds: Cell::new(bounds),
        gestures: Cell::new(settings.gestures()),
        rocker: Cell::new(settings.rocker()),
        passwords: Cell::new(settings.passwords()),
        https_only,
        downloads: downloads.clone(),
        blocker: blocker.clone(),
        sites: sites.clone(),
        permissions: permissions.clone(),
        env: RefCell::new(env),
        warm: RefCell::new(None),
        prewarm_queued: Cell::new(false),
    };
    let mut tabs = Tabs::new(factory);
    startup_trace::mark("tabs created");
    let launch = jumplist::parse_cli_launch(std::env::args().skip(1));
    if restore && settings.restore_session() && !launch.private && !launch.new_window {
        tabs.restore_lazy(&session::load());
    }
    startup_trace::mark("session restored");
    // CLI URLs are created hibernated: no engine is built before the first frame. The active
    // tab is revived after `first paint done`; the others stay hibernated until selected.
    for arg in &launch.urls {
        if launch.private {
            tabs.open_private_lazy(arg, &settings);
        } else {
            tabs.open_lazy(arg, &settings);
        }
    }
    if launch.new_tab && launch.urls.is_empty() {
        tabs.open(tabs::START_PAGE, &settings);
    }
    if tabs.is_empty() {
        if launch.private {
            tabs.open_private(tabs::START_PAGE, &settings);
        } else {
            tabs.open(tabs::START_PAGE, &settings);
        }
    }
    Model::new(model::ModelParts {
        tabs,
        library: library::load(),
        settings,
        sessions: saved_sessions::load(),
        webpanels: webpanels::load(),
        tile_layouts: tile_layouts::load(),
        downloads,
        sites,
        permissions,
        agent,
        blocker,
        proxy: model_proxy,
    })
}

enum App {
    Initial { proxy: EventLoopProxy<UserEvent>, settings: settings::Settings },
    Running(Box<Browser>),
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        let _scope = event_scope::Scope::enter(event_loop);
        let init = match self {
            Self::Initial { proxy, settings } => Some((proxy.clone(), settings.clone())),
            Self::Running(_) => None,
        };
        if let Some((proxy, settings)) = init {
            *self = Self::Running(Box::new(Browser::new(event_loop, proxy, settings)));
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        let _scope = event_scope::Scope::enter(event_loop);
        metrics::wakeup();
        let Self::Running(b) = self else { return };
        if b.exiting {
            return;
        }
        match event {
            UserEvent::ServoWake => {
                if let Some(host) = b.model.tabs.servo_host() {
                    host.spin();
                }
            }
            UserEvent::ServoFrame => {
                if let Some(host) = b.model.tabs.servo_host() {
                    host.window.request_redraw();
                }
            }
            UserEvent::PageChanged => {
                if b.model.refresh(unix_now()) {
                    b.push_state();
                }
            }
            UserEvent::ServoMemoryReport(report) => {
                if b.model.tabs.apply_servo_memory_report(&report) {
                    b.push_state_only();
                }
            }
            UserEvent::StateChanged => b.push_state_only(),
            UserEvent::SaveFailed(message) => b.toast(&message),
            UserEvent::ServoFailed(id, reason) => {
                if let Some(message) = b.model.tabs.on_servo_failed(id, reason) {
                    b.push_state();
                    b.toast(&message);
                }
            }
            UserEvent::Ui(UiBody(mut body, from_ui)) => {
                let exit = ipc_gate::admit(&body, from_ui) && b.on_ui(&body);
                if body.contains("ai_key_set") {
                    crate::secret_store::zero_string(&mut body);
                }
                if exit {
                    b.request_close(event_loop);
                }
            }
            UserEvent::PopupPress => b.popup_press(),
            UserEvent::Hover(url) => b.push_hover(&url),
            UserEvent::FindResult(json) => b.find_result(&json),
            UserEvent::PictureInPicture(tab, attempt, json) => b.picture_in_picture_result(tab, attempt, &json),
            UserEvent::PictureInPicturePoll(tab, attempt) => b.picture_in_picture_poll(tab, attempt),
            UserEvent::PwaPage(json) => b.pwa_page(&json),
            UserEvent::Suggestions(seq, list) => b.suggestions(seq, &list),
            UserEvent::SemanticIndexed(id, vector) => {
                if b.model.settings.semantic_history() {
                    if let Some(entry) = b.model.library.history.iter().find(|h| h.id == id).cloned() {
                        let ctx = crate::embed_index::PageContext::default();
                        if let Some((title, host)) = crate::embed_index::index_fields(&entry.url, &entry.title, ctx) {
                            if b.model.library.semantic.insert(id, &title, &host, vector) {
                                crate::embed_index::save(&b.model.library.semantic);
                            }
                        }
                    }
                }
            }
            UserEvent::OmniboxVector(seq, vector) => {
                let pending = b.model.pending_omnibox.clone();
                if let Some((expected, text)) = pending.filter(|(expected, _)| *expected == seq) {
                    b.model.pending_omnibox = None;
                    if let Some(ui) = &b.ui {
                        let script = b.model.omnibox_script_semantic(&text, expected, unix_now(), vector.as_deref());
                        let _ = ui.evaluate_script(&script);
                    }
                }
            }
            UserEvent::Thumb(id, jpeg) => b.thumb(id, &jpeg),
            UserEvent::Reader(id, url, json) => b.reader_ready(id, &url, &json),
            UserEvent::AssistantPage(req, id, url, json) => b.assistant_page(req, id, &url, &json),
            UserEvent::AssistantAnswer(req, json) => b.assistant_answer(req, &json),
            UserEvent::ObscuraDone(req, json) => b.obscura_done(req, &json),
            UserEvent::TranslatePage(req, id, url, json) => b.translate_page(req, id, &url, &json),
            UserEvent::TranslateDone(req, json) => b.translate_done(req, &json),
            UserEvent::AiTestDone(json) => b.ai_test_done(&json),
            UserEvent::McpTestDone(json) => b.mcp_test_done(&json),
            UserEvent::FeedsFetched(results) => b.feeds_fetched(results),
            UserEvent::FeedCandidates(url, json) => b.feed_candidates(&url, &json),
            UserEvent::Shot(delivery, png) => b.shot_ready(delivery, png),
            UserEvent::Key(press) => b.page_key(&press),
            UserEvent::TileFocus(id) => {
                if b.model.tabs.focus_tile(id, &b.model.settings) {
                    b.push_state();
                }
            }
            UserEvent::Gesture(sender, strokes) => b.page_gesture(sender, &strokes),
            UserEvent::Rocker(sender, gesture) => b.page_rocker(sender, gesture),
            UserEvent::ServoMenu { seq, selection } => b.show_servo_menu(seq, selection),
            UserEvent::PageMenuOpen(view_id, placement, goal) => b.page_menu_open(view_id, placement, &goal),
            UserEvent::PageNote(view_id, text) => b.page_note(view_id, &text),
            UserEvent::NewWindowOpen(view_id, url) => b.page_menu_open(view_id, page_menu::Placement::Foreground, &page_menu::Goal::Address(url)),
            UserEvent::AgentPopupBlocked(view_id, url) => b.agent_popup_blocked(view_id, &url),
            UserEvent::PageMenuProbe(json) => b.page_menu_probe(&json),
            UserEvent::HttpsUpgrade(view_id, url) => {
                if b.model.tabs.upgrade_view(view_id, &url) {
                    b.push_state();
                    b.toast("Aberto com HTTPS. Para usar HTTP, digite o endereço de novo.");
                }
            }
            UserEvent::HttpsUpgraded => b.toast("Aberto com HTTPS. Para usar HTTP, digite o endereço de novo."),
            UserEvent::HttpsBounced => b.toast("Este site redireciona do HTTPS para o HTTP, então não foi aberto. Para abrir mesmo assim, digite o endereço http:// de novo."),
            UserEvent::DownloadRefused => b.toast("Download cancelado: não há nome livre na pasta Downloads."),
            UserEvent::DownloadDirPicked(path) => {
                let message = b.model.use_picked_downloads_dir(&path);
                b.push_state();
                b.toast(&message);
            }
            UserEvent::ExtPrepared(result) => {
                if let Some(ui) = &b.ui {
                    extensions::prepared(result, ui, &b.proxy);
                }
            }
            UserEvent::ExtFolderPicked(folder) => {
                if let Some(ui) = &b.ui {
                    extensions::folder_picked(&folder, ui, &b.proxy);
                }
            }
            UserEvent::ExtList(list) => {
                if let Some(ui) = &b.ui {
                    let _ = ui.evaluate_script(&extensions::list_script(&list));
                }
            }
            UserEvent::ExtRefresh => {
                b.close_ext_popup();
                if let Some(ui) = &b.ui {
                    extensions::refresh(ui, &b.proxy);
                }
            }
            UserEvent::ExtMessage(message) => b.toast(&message),
            UserEvent::PrewarmWebView => b.model.tabs.prewarm_chromium(),
            UserEvent::PrewarmServo => {
                b.model.tabs.prewarm_servo();
            }
            UserEvent::LoadActiveTab => {
                if b.model.tabs.load_active(&b.model.settings) {
                    b.push_state();
                }
            }
            UserEvent::AiKeyHints(hints) => {
                b.model.ai_key_hints = hints;
                b.push_state();
            }
            UserEvent::MeasureStep => b.run_measure_step(event_loop),
            UserEvent::PdfSaved(path) => b.toast(&path.map_or_else(|| "Não foi possível salvar o PDF.".to_string(), |p| print::saved_message(&p))),
            UserEvent::Agent(job) => {
                let effects = agent::execute(&mut b.model.tabs, &mut b.model.settings, job, unix_now());
                if effects.changed {
                    b.push_state();
                }
                if let Some(message) = effects.toast {
                    b.toast(message);
                }
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let _scope = event_scope::Scope::enter(event_loop);
        metrics::wakeup();
        let Self::Running(b) = self else { return };
        if b.exiting {
            return;
        }
        if let Some(host) = b.model.tabs.servo_host() {
            host.spin();
            if id == host.window_id() {
                host.handle_event(&event);
                return;
            }
        }
        match event {
            WindowEvent::CloseRequested => {
                b.request_close(event_loop);
            }
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => b.on_resize(),
            WindowEvent::RedrawRequested => {
                if let Some(native) = &mut b.native {
                    native.paint();
                }
                b.on_first_paint();
                if b.measure_await_paint {
                    b.finish_measure_paint();
                }
            }
            WindowEvent::ModifiersChanged(m) => {
                if let Some(native) = &mut b.native {
                    native.modifiers = m.state();
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                if let Some(native) = &mut b.native {
                    if native.set_cursor(position.x, position.y) {
                        b.window.request_redraw();
                    }
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let mut ime_focus = None;
                if let Some(native) = &mut b.native {
                    let was = native.state.omnibox.focused;
                    let act = native.mouse_button(button, state);
                    let now = native.state.omnibox.focused;
                    if was != now {
                        ime_focus = Some(now);
                    }
                    if b.handle_native_action(act) {
                        b.request_close(event_loop);
                    }
                }
                if let Some(focused) = ime_focus {
                    b.window.set_ime_allowed(focused);
                }
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == winit::event::ElementState::Pressed => {
                let mut query: Option<(u64, String)> = None;
                let mut redraw = false;
                let mut ime_focus = None;
                let act = if let Some(native) = &mut b.native {
                    let had_menu = native.state.open_menu.is_some();
                    let was_focused = native.state.omnibox.focused;
                    let before_text = native.state.omnibox.text.clone();
                    let act = native.state.on_winit_key(
                        &event.logical_key,
                        event.physical_key,
                        event.text.as_deref(),
                        native.modifiers,
                    );
                    native.refresh_omnibox_scroll();
                    let changed = native.state.omnibox.focused && native.state.omnibox.text != before_text;
                    if changed {
                        if !native.state.suggestions.is_empty() {
                            native.invalidate_suggestions();
                        }
                        native.state.suggest_seq += 1;
                        let seq = native.state.suggest_seq;
                        let text = native.state.omnibox.text.trim().to_string();
                        native.state.suggestions.clear();
                        if !text.is_empty() {
                            query = Some((seq, text));
                        }
                        redraw = true;
                    }
                    let blurred = was_focused && !native.state.omnibox.focused;
                    if was_focused != native.state.omnibox.focused {
                        ime_focus = Some(native.state.omnibox.focused);
                    }
                    let closed_menu = had_menu && native.state.open_menu.is_none();
                    let menu_redraw = had_menu && act == native_ui::NativeAction::Redraw;
                    if act == native_ui::NativeAction::Redraw || changed || blurred || closed_menu || menu_redraw {
                        if blurred || closed_menu || menu_redraw || !native.state.omnibox.focused {
                            native.invalidate_full();
                        } else {
                            native.invalidate_omnibox();
                        }
                    }
                    act
                } else {
                    native_ui::NativeAction::None
                };
                if let Some(focused) = ime_focus {
                    b.window.set_ime_allowed(focused);
                }
                if redraw {
                    b.window.request_redraw();
                }
                if let Some((seq, text)) = query {
                    b.model.suggest(&text, seq);
                }
                if b.handle_native_action(act) {
                    b.request_close(event_loop);
                }
            }
            WindowEvent::Ime(ime) => {
                let mut query: Option<(u64, String)> = None;
                let mut redraw = false;
                let act = if let Some(native) = &mut b.native {
                    match ime {
                        winit::event::Ime::Commit(text) => {
                            let before = if native.state.omnibox.focused {
                                Some(native.state.omnibox.text.clone())
                            } else {
                                None
                            };
                            let act = native.state.on_ime_commit(&text);
                            native.refresh_omnibox_scroll();
                            let changed = native.state.omnibox.focused
                                && before.as_deref() != Some(native.state.omnibox.text.as_str());
                            if changed {
                                if !native.state.suggestions.is_empty() {
                                    native.invalidate_suggestions();
                                }
                                native.state.suggest_seq += 1;
                                let seq = native.state.suggest_seq;
                                let trimmed = native.state.omnibox.text.trim().to_string();
                                native.state.suggestions.clear();
                                if !trimmed.is_empty() {
                                    query = Some((seq, trimmed));
                                }
                                redraw = true;
                            }
                            if act == native_ui::NativeAction::Redraw {
                                if native.state.omnibox.focused {
                                    native.invalidate_omnibox();
                                } else {
                                    native.invalidate_full();
                                }
                            }
                            act
                        }
                        winit::event::Ime::Preedit(text, _) => {
                            let act = native.state.on_ime_preedit(&text);
                            native.refresh_omnibox_scroll();
                            if act == native_ui::NativeAction::Redraw {
                                redraw = true;
                            }
                            act
                        }
                        winit::event::Ime::Disabled => {
                            let act = native.state.on_ime_disabled();
                            if act == native_ui::NativeAction::Redraw {
                                redraw = true;
                            }
                            act
                        }
                        winit::event::Ime::Enabled => native_ui::NativeAction::None,
                    }
                } else {
                    native_ui::NativeAction::None
                };
                if redraw {
                    b.window.request_redraw();
                }
                if let Some((seq, text)) = query {
                    b.model.suggest(&text, seq);
                }
                if b.handle_native_action(act) {
                    b.request_close(event_loop);
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let (lines, pixels) = match delta {
                    winit::event::MouseScrollDelta::LineDelta(_, y) => (y as f64, 0.0),
                    winit::event::MouseScrollDelta::PixelDelta(pos) => (0.0, pos.y),
                };
                if let Some(native) = &mut b.native {
                    if native.on_wheel(lines, pixels) {
                        b.window.request_redraw();
                    }
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let _scope = event_scope::Scope::enter(event_loop);
        let Self::Running(b) = self else {
            event_loop.set_control_flow(ControlFlow::Wait);
            return;
        };
        if b.exiting {
            event_loop.set_control_flow(ControlFlow::Wait);
            return;
        }
        let mut ran = false;
        loop {
            let now = Instant::now();
            if b.native.is_some() && now >= b.clock_deadline {
                b.update_clock();
            }
            if b.native.is_some() && now >= b.koi_deadline {
                b.update_koi();
            }
            b.model.tabs.fire_thumb_due(now);
            let mut measure_next: Option<Instant> = None;
            if metrics::cli_driver() {
                if let Some(due) = b.measure_wait_until {
                    if now >= due {
                        b.measure_wait_until = None;
                        metrics::action_end();
                        b.schedule_measure_next();
                    } else {
                        measure_next = Some(due);
                    }
                }
                if let Some(due) = b.measure_paint_deadline {
                    if now >= due {
                        if b.measure_await_paint {
                            b.finish_measure_paint();
                        } else {
                            b.measure_paint_deadline = None;
                        }
                    } else if measure_next.is_none_or(|n| due < n) {
                        measure_next = Some(due);
                    }
                }
            }
            match b.next_wake(now) {
                Some(at) if at <= now && !ran => {
                    b.run_periodic();
                    ran = true;
                }
                Some(at) => {
                    // Safety net: a deadline that survived its tick waits briefly, never spins.
                    let mut target = if at <= now { now + Duration::from_secs(1) } else { at };
                    if let Some(m) = measure_next {
                        target = target.min(m);
                    }
                    event_loop.set_control_flow(ControlFlow::WaitUntil(target));
                    break;
                }
                None => {
                    if let Some(m) = measure_next {
                        event_loop.set_control_flow(ControlFlow::WaitUntil(m));
                    } else {
                        event_loop.set_control_flow(ControlFlow::Wait);
                    }
                    break;
                }
            }
        }
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    let startup = profiles::parse_startup_args(&raw).map_err(|e| -> Box<dyn Error> { e.into() })?;
    let args = startup.rest;
    if startup.list_profiles {
        agent::winsec::attach_parent_console();
        for line in profiles::list_lines() {
            println!("{line}");
        }
        return Ok(());
    }
    // The profile (data root, WebView2 folder and active profile) is decided before anything
    // else: migrations, settings, proxy, agent CLI or any WebView2 view.
    profiles::activate(startup.profile.as_deref()).map_err(|e| -> Box<dyn Error> { e.into() })?;
    if args.first().map(String::as_str) == Some("agent") {
        agent::winsec::attach_parent_console();
        std::process::exit(agent::cli::run(&args[1..]));
    }
    let measure_cli = args.iter().any(|a| a == "--measure" || a == "--measure-actions" || a.starts_with("--measure-actions="));
    if measure_cli {
        agent::winsec::attach_parent_console();
    }
    if let Err(error) = metrics::configure(&args) {
        eprintln!("{error}");
        std::process::exit(2);
    }
    startup_trace::begin();
    metrics::action_begin("startup");
    // A previous instance may still be saving: reading now would load stale data.
    if !instance::wait_for_closing(Duration::from_secs(20)) {
        eprintln!("previous instance is still saving");
    }
    migrate::run_at_startup();
    rustls::crypto::aws_lc_rs::default_provider()
        .install_default()
        .map_err(|_| "crypto provider already installed")?;
    let boot_settings = settings::load();
    net_proxy::init(boot_settings.net_proxy());
    let event_loop = EventLoop::<UserEvent>::with_user_event().build()?;
    startup_trace::mark("event loop built");
    let notices = event_loop.create_proxy();
    closing::start_writer(move |message| {
        let _ = notices.send_event(UserEvent::SaveFailed(message));
    });
    let mut app = App::Initial { proxy: event_loop.create_proxy(), settings: boot_settings };
    let result = event_loop.run_app(&mut app);
    metrics::finish();
    result?;
    Ok(())
}

/// A command that only reports a refusal message: no state changed, so no state push is needed.
#[cfg(test)]
fn message_only(cmd: &UiCommand, toast: Option<&str>) -> bool {
    matches!(cmd, UiCommand::Print) && toast.is_some()
}

/// An `onObscura` error for a task that never started.
fn obscura_error(req: u64, message: &str) -> String {
    serde_json::json!({"req": req, "status": "error", "message": message}).to_string()
}

#[cfg(test)]
mod regressions;

#[cfg(test)]
mod idle_tests {
    use super::*;

    #[test]
    fn ai_key_hints_are_read_only_for_the_settings_page() {
        assert!(wants_ai_key_hints(Some("godri://settings")));
        assert!(wants_ai_key_hints(Some("godri://settings#modelo-ia")));
        assert!(!wants_ai_key_hints(Some("godri://start")));
        assert!(!wants_ai_key_hints(Some("https://example.com")));
        assert!(!wants_ai_key_hints(None));
    }

    #[test]
    fn print_refusal_only_needs_the_toast() {
        assert!(message_only(&UiCommand::Print, Some("nao suportado")));
        assert!(!message_only(&UiCommand::Print, None));
        assert!(!message_only(&UiCommand::Reload, Some("erro")));
    }

    #[test]
    fn clock_deadline_aligns_to_the_next_minute() {
        assert_eq!(millis_to_next_minute(0), 60_000);
        assert_eq!(millis_to_next_minute(59_999), 1);
        assert_eq!(millis_to_next_minute(60_001), 59_999);
        assert!(next_minute_deadline() > Instant::now());
    }

    #[test]
    fn hidden_window_is_revealed_once_on_first_frame() {
        // The main window starts hidden; the first ready frame (native paint or legacy
        // `Ready`) shows it once. Extra RedrawRequested / repeated Ready must not show it
        // again or repeat the first-paint side effects.
        let mut startup = StartupReveal::default();
        assert!(!startup.first_paint_done);
        assert!(startup.first_frame_ready());
        assert!(startup.first_paint_done);
        assert!(!startup.first_frame_ready());
        assert!(!startup.first_frame_ready());
    }
}
