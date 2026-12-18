//! Godri (codename Tandem): browser chrome in a WebView2 UI layer, page content in Servo
//! or Chromium depending on the site.

#![windows_subsystem = "windows"]

mod agent;
mod blocker;
mod capture;
mod chromium_engine;
mod clipboard;
mod closed;
mod commands;
mod crx;
mod crx_sig;
mod cookie_transfer;
mod cosmetic;
mod download_dir;
mod downloads;
mod devtools;
mod engine;
mod ext_install;
mod ext_manifest;
mod ext_profile;
mod extensions;
mod factory;
mod filter_lists;
mod find;
mod folder_picker;
mod gesture;
mod grouping;
mod hover;
mod http_get;
mod hibernate;
mod library;
mod list_rules;
mod memory;
mod omnibox;
mod model;
mod page_menu;
mod popup_layer;
mod print;
mod protocol;
mod reader;
mod risky_download;
mod router;
mod rules;
mod saved_sessions;
#[cfg(test)]
mod scriptlet_browser;
mod servo_engine;
mod servo_menu;
mod scriptlets;
mod session;
mod site_actions;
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
mod tile;
mod tile_layouts;
mod webpanels;
mod webview2_ext;
mod winhttp;
mod zip_check;

use std::cell::{Cell, RefCell};
use std::error::Error;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::platform::windows::WindowAttributesExtWindows;
use winit::window::{Window, WindowId};

use commands::{UiCommand, WindowCommand};
use downloads::Downloads;
use engine::Bounds;
use factory::EngineFactory;
use model::Model;
use servo_engine::ServoHost;
use tabs::Tabs;

#[derive(Debug)]
pub enum UserEvent {
    ServoWake,
    ServoFrame,
    PageChanged,
    /// Something outside a page changed (a download); the UI needs a snapshot.
    StateChanged,
    /// Periodic check for idle tabs to hibernate.
    Tick,
    /// Servo crashed or showed nothing; the reason is user-facing text.
    ServoFailed(servo::WebViewId, &'static str),
    Ui(String),
    /// A mouse button went down while popups are open over the page.
    PopupPress,
    /// A page answered a find-in-page search (JSON text from `find::parse_result`).
    FindResult(String),
    /// Time to take a thumbnail of tab `id`.
    CaptureDue(u32),
    /// A page thumbnail (JPEG bytes) for tab `id`.
    Thumb(u32, Vec<u8>),
    /// A page's answer to the reader-view script: tab id, the page URL asked, JSON text.
    Reader(u32, String, String),
    /// A command from an AI agent on the pipe (docs/AI-MODE.md).
    Agent(agent::AgentJob),
    /// A PNG of the active page (`None` when the capture failed); `true` when the UI will crop it.
    Shot(capture::Delivery, Option<Vec<u8>>),
    /// A Godri shortcut pressed while a Chromium page had the keyboard.
    Key(shortcut_keys::KeyPress),
    /// A gesture message: the sending view's id and the gesture.
    Gesture(u64, gesture::Gesture),
    /// The view of tab `id` took the keyboard focus (a click inside a tile).
    TileFocus(u32),
    /// The page menu of the Chromium view `u64` asks to open a page.
    PageMenuOpen(u64, page_menu::Placement, page_menu::Goal),
    /// A Servo page menu is waiting for the UI to draw it.
    /// Servo wants a page menu: `seq` numbers it, `selection` is what the page has selected.
    ServoMenu { seq: u64, selection: Option<String> },
    /// Search suggestions for the numbered request `seq` (the engine's phrases, maybe none).
    Suggestions(u64, Vec<String>),
    /// A PDF save finished: the file, or `None` when it failed.
    PdfSaved(Option<std::path::PathBuf>),
    /// A download was cancelled because no free file name was left in Downloads.
    DownloadRefused,
    /// The folder picker returned a folder for downloads; it still has to be validated.
    DownloadDirPicked(std::path::PathBuf),
    /// An extension package was downloaded, checked and unpacked (or failed); it waits for the user's yes.
    ExtPrepared(Result<ext_install::Prepared, ext_install::InstallError>),
    /// The user picked an unpacked extension folder.
    ExtFolderPicked(std::path::PathBuf),
    /// The installed extensions, for the settings page.
    ExtList(Vec<ext_profile::Installed>),
    /// Something changed in the extensions; ask WebView2 for the list again.
    ExtRefresh,
    /// A line about an extension action, for a toast.
    ExtMessage(String),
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

struct Browser {
    window: Rc<Window>,
    ui: wry::WebView,
    ui_hwnd: Option<isize>,
    /// Popup rects (physical pixels) the raised UI layer is clipped to; empty when it sits below.
    popup_px: Vec<popup_layer::PxRect>,
    model: Model,
    /// Last session JSON written, to skip identical writes.
    saved_session: String,
    /// Rate limit for gesture-opened tabs.
    gestures: gesture::Gate,
    proxy: EventLoopProxy<UserEvent>,
}

/// The Godri tile, 64x64 RGBA, drawn by `scripts/make-icon.py`.
fn app_icon() -> Option<winit::window::Icon> {
    const RGBA: &[u8] = include_bytes!("../assets/godri-64.rgba");
    winit::window::Icon::from_rgba(RGBA.to_vec(), 64, 64).ok()
}

impl Browser {
    fn new(event_loop: &ActiveEventLoop, proxy: EventLoopProxy<UserEvent>) -> Self {
        let attrs = Window::default_attributes()
            .with_title("Godri")
            .with_decorations(false)
            .with_undecorated_shadow(true)
            .with_window_icon(app_icon())
            .with_inner_size(LogicalSize::new(1400.0, 880.0));
        startup_trace::mark("resumed: creating main window");
        let window = Rc::new(event_loop.create_window(attrs).expect("main window"));
        startup_trace::mark("main window created");
        let ui_proxy = proxy.clone();
        let ui = extensions::enable(devtools::apply(wry::WebViewBuilder::new()))
            .with_custom_protocol(protocol::SCHEME.into(), protocol::handle)
            .with_url(protocol::INDEX_URL)
            .with_bounds(full_rect(&window))
            .with_ipc_handler(move |req| {
                let _ = ui_proxy.send_event(UserEvent::Ui(req.body().clone()));
            })
            .build_as_child(&*window)
            .expect("ui webview");
        startup_trace::mark("ui webview built");
        let ui_hwnd = zorder::first_webview(&window);
        let model = build_model(event_loop, &window, proxy.clone(), agent::start(proxy.clone(), settings::load().agent_mode()));
        startup_trace::mark("model built");
        hibernate::spawn_ticker(proxy.clone());
        let poll_proxy = proxy.clone();
        popup_layer::spawn_press_poller(move || {
            let _ = poll_proxy.send_event(UserEvent::PopupPress);
        });
        let mut browser = Self { window, ui, ui_hwnd, popup_px: Vec::new(), model, saved_session: String::new(), gestures: gesture::Gate::default(), proxy };
        browser.lower_ui();
        startup_trace::mark("browser ready");
        browser
    }

    /// UI layer below the pages, or raised and clipped to the open popups so they show above the page.
    fn lower_ui(&mut self) {
        let Some(hwnd) = self.ui_hwnd else { return };
        let scale = self.window.scale_factor();
        let rects = popup_layer::to_physical(self.model.tabs.raised_popups(), scale);
        popup_layer::ACTIVE.store(!rects.is_empty(), std::sync::atomic::Ordering::Relaxed);
        if rects.is_empty() {
            if !self.popup_px.is_empty() {
                popup_layer::lower_full(hwnd);
            } else {
                zorder::send_to_bottom(hwnd);
            }
        } else {
            let size = self.window.inner_size();
            let cover = popup_layer::Cover {
                window: (size.width as i32, size.height as i32),
                cutouts: popup_layer::to_physical(&self.model.tabs.page_cutouts(), scale),
                popups: rects.clone(),
            };
            popup_layer::raise_clipped(hwnd, &cover);
        }
        self.popup_px = rects;
    }

    /// A press while popups are open: when it landed outside them, ask the UI to close them.
    fn popup_press(&self) {
        let (Some((x, y)), Ok(origin)) = (popup_layer::cursor(), self.window.inner_position()) else { return };
        if popup_layer::contains(&self.popup_px, x - origin.x, y - origin.y) {
            return;
        }
        let _ = self.ui.evaluate_script("window.tandem && window.tandem.onPopupDismiss && window.tandem.onPopupDismiss()");
    }

    /// Writes the open tabs to disk when they differ from the last write.
    fn save_session(&mut self) {
        let session = self.model.tabs.session();
        let Ok(json) = serde_json::to_string(&session) else { return };
        if json != self.saved_session {
            session::save(&session);
            self.saved_session = json;
        }
    }

    fn push_state(&mut self) {
        self.lower_ui();
        self.save_session();
        let json = self.model.state_json();
        let script = format!("window.tandem && window.tandem.onState && window.tandem.onState({json})");
        let _ = self.ui.evaluate_script(&script);
    }

    fn toast(&self, message: &str) {
        let json = serde_json::to_string(message).unwrap_or_else(|_| "\"\"".into());
        let script = format!("window.tandem && window.tandem.onToast && window.tandem.onToast({json})");
        let _ = self.ui.evaluate_script(&script);
    }

    fn thumb(&self, id: u32, jpeg: &[u8]) {
        let url = serde_json::to_string(&capture::data_url("image/jpeg", jpeg)).unwrap_or_else(|_| "\"\"".into());
        let script = format!("window.tandem && window.tandem.onThumb && window.tandem.onThumb({id},{url})");
        let _ = self.ui.evaluate_script(&script);
    }

    /// An article arrived for tab `id`: show it, or say there is none.
    fn reader_ready(&mut self, id: u32, url: &str, json: &str) {
        let Some(article) = self.model.tabs.open_reader(id, url, json) else {
            self.toast("Não encontrei um artigo nesta página.");
            return;
        };
        self.push_state();
        let script = format!("window.tandem && window.tandem.onReader && window.tandem.onReader({id},{article})");
        let _ = self.ui.evaluate_script(&script);
    }

    /// A capture arrived: save it whole, or give it to the UI to crop or copy.
    fn shot_ready(&self, delivery: capture::Delivery, png: Option<Vec<u8>>) {
        let Some(png) = png else { return self.toast("Não foi possível capturar a página.") };
        if delivery == capture::Delivery::Save {
            return self.toast(&commands::saved_capture_message(capture::save_page_capture(&png)));
        }
        let url = serde_json::to_string(&capture::data_url("image/png", &png)).unwrap_or_else(|_| "\"\"".into());
        let mode = delivery.ui_mode();
        if delivery == capture::Delivery::Copy {
            // The clipboard API only works in a focused document.
            let _ = self.ui.focus();
        }
        let script = format!("window.tandem && window.tandem.onCapture && window.tandem.onCapture({url},\"{mode}\")");
        let _ = self.ui.evaluate_script(&script);
    }

    /// Hands the keyboard to the UI and replays the shortcut there.
    fn page_key(&self, press: &shortcut_keys::KeyPress) {
        let _ = self.ui.focus();
        let _ = self.ui.evaluate_script(&shortcut_keys::replay_script(press));
    }

    /// Runs what a mouse gesture on the active page asks for.
    fn page_gesture(&mut self, sender: u64, gesture: gesture::Gesture) {
        let (on, active) = (self.model.tabs.gestures_on(), self.model.tabs.active_view_id());
        if !self.gestures.admit(on, sender, active, gesture, Instant::now()) {
            return;
        }
        let command = match gesture {
            gesture::Gesture::Back => UiCommand::Back,
            gesture::Gesture::Forward => UiCommand::Forward,
            gesture::Gesture::NewTab => UiCommand::NewTab { url: None },
            gesture::Gesture::CloseTab => match self.model.tabs.active_id() {
                Some(id) => UiCommand::Close { id },
                None => return,
            },
        };
        let _ = self.model.dispatch(command, unix_now());
        self.push_state();
    }

    fn page_menu_open(&mut self, view_id: u64, placement: page_menu::Placement, goal: &page_menu::Goal) {
        if self.model.open_from_view(view_id, goal, placement) {
            self.push_state();
        }
    }

    /// Hands the waiting Servo page menu to the UI, which draws it.
    fn show_servo_menu(&self, seq: u64, selection: Option<String>) {
        if !self.model.tabs.servo_host().menu_ready(seq, selection) {
            return;
        }
        let Some(json) = self.model.tabs.servo_host().menu_json() else { return };
        let _ = self.ui.evaluate_script(&format!("window.tandem && window.tandem.onPageMenu && window.tandem.onPageMenu({json})"));
    }

    fn suggestions(&self, seq: u64, list: &[String]) {
        let json = serde_json::to_string(list).unwrap_or_else(|_| "[]".into());
        let script = format!("window.tandem && window.tandem.onSuggest && window.tandem.onSuggest({seq},{json})");
        let _ = self.ui.evaluate_script(&script);
    }

    fn find_result(&self, json: &str) {
        let script = format!("window.tandem && window.tandem.onFind && window.tandem.onFind({json})");
        let _ = self.ui.evaluate_script(&script);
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
    fn push_window_state(&self) {
        let maximized = self.window.is_maximized();
        let script = format!("window.tandem && window.tandem.onWindowState && window.tandem.onWindowState({{maximized:{maximized}}})");
        let _ = self.ui.evaluate_script(&script);
    }

    /// Handles one UI message. Returns `true` when the app must quit.
    fn on_ui(&mut self, body: &str) -> bool {
        if let Some(cmd) = WindowCommand::parse(body) {
            return self.on_window(cmd);
        }
        if let Some(cmd) = extensions::ExtCommand::parse(body) {
            extensions::handle(cmd, &self.ui, &self.proxy);
            return false;
        }
        self.on_model_command(body);
        false
    }

    fn on_model_command(&mut self, body: &str) {
        let Some(cmd) = UiCommand::parse(body) else { return };
        if let UiCommand::OmniboxQuery { text, seq } = &cmd {
            let _ = self.ui.evaluate_script(&self.model.omnibox_script(text, *seq, unix_now()));
            return;
        }
        if let UiCommand::SuggestQuery { text, seq } = &cmd {
            self.model.suggest(text, *seq);
            return;
        }
        let silent = cmd.is_silent();
        let toast = self.model.dispatch(cmd, unix_now());
        self.lower_ui();
        if silent {
            return;
        }
        self.push_state();
        if let Some(message) = toast {
            self.toast(&message);
        }
    }

    fn on_resize(&mut self) {
        let _ = self.ui.set_bounds(full_rect(&self.window));
        self.model.tabs.reapply_layout();
        self.lower_ui();
        self.push_window_state();
    }
}

/// Builds Servo, the tab list and the saved data; restores the last session
/// and opens the tabs named on the command line.
fn build_model(
    event_loop: &ActiveEventLoop,
    window: &Rc<Window>,
    proxy: EventLoopProxy<UserEvent>,
    agent: Option<Arc<agent::Gateway>>,
) -> Model {
    let settings = settings::load();
    let model_proxy = proxy.clone();
    let blocker = Arc::new(blocker::Blocker::default());
    let bounds = window_bounds(window);
    let sites = Rc::new(RefCell::new(site_prefs::load()));
    startup_trace::mark("build_model: start");
    let servo = ServoHost::new(event_loop, window, bounds, proxy.clone(), blocker.clone(), sites.clone());
    servo.window.set_visible(false);
    startup_trace::mark("servo host built");
    let downloads = Rc::new(RefCell::new(Downloads::default()));
    let factory = EngineFactory {
        window: window.clone(),
        servo,
        proxy,
        bounds: Cell::new(bounds),
        gestures: Cell::new(settings.gestures()),
        passwords: Cell::new(settings.passwords()),
        downloads: downloads.clone(),
        blocker: blocker.clone(),
        sites: sites.clone(),
    };
    let mut tabs = Tabs::new(factory);
    startup_trace::mark("tabs created");
    if settings.restore_session() {
        tabs.restore(&session::load(), &settings);
    }
    startup_trace::mark("session restored");
    for arg in std::env::args().skip(1) {
        tabs.open(&arg, &settings);
    }
    if tabs.is_empty() {
        tabs.open(tabs::START_PAGE, &settings);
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
        agent,
        blocker,
        proxy: model_proxy,
    })
}

enum App {
    Initial(EventLoopProxy<UserEvent>),
    Running(Box<Browser>),
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if let Self::Initial(proxy) = self {
            *self = Self::Running(Box::new(Browser::new(event_loop, proxy.clone())));
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        let Self::Running(b) = self else { return };
        match event {
            UserEvent::ServoWake => b.model.tabs.servo_host().spin(),
            UserEvent::ServoFrame => b.model.tabs.servo_host().window.request_redraw(),
            UserEvent::PageChanged => {
                if b.model.refresh(unix_now()) {
                    b.push_state();
                }
            }
            UserEvent::StateChanged => b.push_state(),
            UserEvent::Tick => {
                b.model.tick();
                b.push_state();
            }
            UserEvent::ServoFailed(id, reason) => {
                if let Some(message) = b.model.tabs.on_servo_failed(id, reason) {
                    b.push_state();
                    b.toast(&message);
                }
            }
            UserEvent::Ui(body) => {
                if b.on_ui(&body) {
                    event_loop.exit();
                }
            }
            UserEvent::PopupPress => b.popup_press(),
            UserEvent::FindResult(json) => b.find_result(&json),
            UserEvent::Suggestions(seq, list) => b.suggestions(seq, &list),
            UserEvent::CaptureDue(id) => b.model.tabs.capture_thumb(id),
            UserEvent::Thumb(id, jpeg) => b.thumb(id, &jpeg),
            UserEvent::Reader(id, url, json) => b.reader_ready(id, &url, &json),
            UserEvent::Shot(delivery, png) => b.shot_ready(delivery, png),
            UserEvent::Key(press) => b.page_key(&press),
            UserEvent::TileFocus(id) => {
                if b.model.tabs.focus_tile(id, &b.model.settings) {
                    b.push_state();
                }
            }
            UserEvent::Gesture(sender, gesture) => b.page_gesture(sender, gesture),
            UserEvent::ServoMenu { seq, selection } => b.show_servo_menu(seq, selection),
            UserEvent::PageMenuOpen(view_id, placement, goal) => b.page_menu_open(view_id, placement, &goal),
            UserEvent::DownloadRefused => b.toast("Download cancelado: não há nome livre na pasta Downloads."),
            UserEvent::DownloadDirPicked(path) => {
                let message = b.model.use_picked_downloads_dir(&path);
                b.push_state();
                b.toast(&message);
            }
            UserEvent::ExtPrepared(result) => extensions::prepared(result, &b.ui, &b.proxy),
            UserEvent::ExtFolderPicked(folder) => extensions::folder_picked(&folder, &b.ui, &b.proxy),
            UserEvent::ExtList(list) => {
                let _ = b.ui.evaluate_script(&extensions::list_script(&list));
            }
            UserEvent::ExtRefresh => extensions::refresh(&b.ui, &b.proxy),
            UserEvent::ExtMessage(message) => b.toast(&message),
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
        let Self::Running(b) = self else { return };
        b.model.tabs.servo_host().spin();
        if id == b.model.tabs.servo_host().window_id() {
            b.model.tabs.servo_host().handle_event(&event);
            return;
        }
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => b.on_resize(),
            _ => {}
        }
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    startup_trace::begin();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("agent") {
        agent::winsec::attach_parent_console();
        std::process::exit(agent::cli::run(&args[1..]));
    }
    rustls::crypto::aws_lc_rs::default_provider()
        .install_default()
        .map_err(|_| "crypto provider already installed")?;
    let event_loop = EventLoop::<UserEvent>::with_user_event().build()?;
    startup_trace::mark("event loop built");
    let mut app = App::Initial(event_loop.create_proxy());
    Ok(event_loop.run_app(&mut app)?)
}
