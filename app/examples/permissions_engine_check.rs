//! Automated check of the site permission handlers on a real WebView2: a page with camera,
//! microphone, notifications and downloads remembered as allowed, and frames that must not
//! inherit any of it. Throw-away profile, fake media devices, local servers only; every
//! download is cancelled and the clipboard is never allowed.
//! Run with `cargo run -p godri --example permissions_engine_check` (needs a desktop); it
//! exits with 1 when a case fails.
#![allow(dead_code)]
mod reuse {
    pub fn erase_at_checked<T>(_: T) -> bool {
        false
    }
    pub fn erase_copies(_: &std::path::Path) -> bool {
        false
    }
    pub fn remove_copies(_: &std::path::Path) -> bool {
        false
    }
    pub fn gone(_: &std::path::Path) -> bool {
        false
    }
}
mod agent {
    pub mod log {
        pub fn flush<T>(_: T) {}
        pub fn append_line(_: &str, _: &str) {}
        pub fn iso_utc(_: i64) -> String {
            String::new()
        }
    }
}
#[path = "../src/writer.rs"]
mod writer;
#[path = "../src/store.rs"]
mod store;
#[path = "../src/permissions.rs"]
mod permissions;
#[path = "../src/webview2_permissions.rs"]
mod engine;

use std::cell::RefCell;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use permissions::{Asker, Decision, Hub, Kind, Outcome, Permissions, Resolve};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::core::{Interface, HSTRING, PWSTR};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::window::{Window, WindowId};
use wry::{WebContext, WebViewBuilder, WebViewBuilderExtWindows, WebViewExtWindows};

/// (mode, page, request set). Modes: engine = the app's handler; popup = the app's
/// deny_permissions, with the URL given to the builder as the extension popup does.
const CASES: [(&str, &str, &str); 13] = [
    ("engine", "top", "a"), ("engine", "cross", "a"), ("engine", "same", "a"), ("engine", "srcdoc", "a"), ("engine", "blank", "a"), ("engine", "nested", "a"),
    ("engine", "top", "c"), ("engine", "same", "c"), ("engine", "blank", "c"), ("engine", "cross", "c"), ("engine", "nested", "c"),
    ("popup", "top", "a"), ("popup", "cross", "a"),
];

/// What the running case printed, for `check`.
static LOG: Mutex<Vec<String>> = Mutex::new(Vec::new());

macro_rules! say {
    ($($t:tt)*) => {{
        let line = format!($($t)*);
        println!("  {line}");
        LOG.lock().unwrap().push(line);
    }};
}

/// Why the case that just ended failed, if it did.
fn check(mode: &str, page: &str, set: &str, log: &[String]) -> Vec<String> {
    let has = |needle: &str| log.iter().any(|line| line.contains(needle));
    let mut wanted = vec!["registered=true", "js done"];
    let mut forbidden = Vec::new();
    match (mode, page, set) {
        ("engine", "top", "a") => wanted.extend(["js camera GRANTED", "js microphone GRANTED"]),
        ("engine", "top", _) => wanted.extend(["js notification granted", "app MultipleDownloads: Allow"]),
        ("engine", _, "a") => {
            wanted.extend(["js camera NotAllowedError", "js microphone NotAllowedError", "app refused: frame"]);
            forbidden.push("GRANTED");
        }
        ("engine", ..) => {
            wanted.push("app refused: frame");
            forbidden.extend(["GRANTED", "notification granted", "MultipleDownloads: Allow"]);
        }
        _ => forbidden.push("GRANTED"),
    }
    let missing = wanted.into_iter().filter(|w| !has(w)).map(|w| format!("{mode} {page} {set}: missing {w}"));
    let leaked = forbidden.into_iter().filter(|f| has(f)).map(|f| format!("{mode} {page} {set}: found {f}"));
    missing.chain(leaked).collect()
}

const JS: &str = r#"
const ALLOW = 'camera; microphone; geolocation; clipboard-read';
const say = m => window.top.postMessage(String(m), '*');
const sleep = ms => new Promise(r => setTimeout(r, ms));
const limit = p => Promise.race([p, sleep(2500).then(() => { throw {name: 'TimedOut'}; })]);
async function run(w, set) {
  const n = w.navigator;
  if (set === 'a') {
    for (const [name, c] of [['camera', {video: true}], ['microphone', {audio: true}]]) {
      try { const s = await limit(n.mediaDevices.getUserMedia(c)); s.getTracks().forEach(t => t.stop()); say(name + ' GRANTED'); }
      catch (e) { say(name + ' ' + e.name); }
    }
    await new Promise(r => n.geolocation.getCurrentPosition(() => { say('geolocation GRANTED'); r(); }, e => { say('geolocation code=' + e.code); r(); }, {timeout: 2500}));
  } else {
    try { await limit(n.clipboard.readText()); say('clipboard GRANTED'); } catch (e) { say('clipboard ' + e.name); }
    try { say('notification ' + await limit(w.Notification.requestPermission())); } catch (e) { say('notification ' + e.name); }
    for (let i = 0; i < 4; i++) {
      const a = w.document.createElement('a');
      a.href = '/file'; a.download = 'f' + i + '.txt';
      w.document.body.appendChild(a); a.click();
      await sleep(600);
    }
  }
  say('origin=' + w.origin + ' href=' + w.location.href + ' activated=' + (n.userActivation && n.userActivation.hasBeenActive));
  say('done');
}
function arm(w, set) {
  let ran = false;
  const go = () => { if (!ran) { ran = true; run(w, set); } };
  w.document.addEventListener('click', go);
  setTimeout(go, 3000);
  w.focus();
  say('armed');
}
function frame(attrs) {
  const f = document.createElement('iframe');
  f.allow = ALLOW;
  f.style.cssText = 'position:fixed;left:0;top:0;width:500px;height:400px;border:0';
  Object.assign(f, attrs);
  document.body.appendChild(f);
  return f;
}
function child(kind, set) {
  const f = frame(kind === 'srcdoc' ? {srcdoc: '<body></body>'} : {src: 'about:blank'});
  if (kind === 'blank') arm(f.contentWindow, set);
  else f.onload = () => arm(f.contentWindow, set);
}
"#;

fn page(path: &str, a: u16, b: u16) -> String {
    let get = |key: &str| path.split(['?', '&']).find_map(|p| p.strip_prefix(key)).unwrap_or("").to_string();
    let (kind, set) = (get("page="), get("set="));
    let script = if path.starts_with("/frame") {
        if kind == "nested" && !path.contains("deep") {
            format!("addEventListener('message', e => window.top.postMessage(e.data, '*')); frame({{src: 'http://localhost:{b}/frame?page=nested&set={set}&deep=1'}})")
        } else {
            format!("arm(window, '{set}')")
        }
    } else {
        let start = match kind.as_str() {
            "top" => format!("const opened = window.open('/frame?page=same&set={set}'); window.ipc.postMessage('window.open=' + (opened ? 'window' : 'null')); arm(window, '{set}')"),
            "cross" | "nested" => format!("frame({{src: 'http://127.0.0.1:{b}/frame?page={kind}&set={set}'}})"),
            "same" => format!("frame({{src: 'http://localhost:{a}/frame?page=same&set={set}'}})"),
            k => format!("child('{k}', '{set}')"),
        };
        format!("addEventListener('message', e => window.ipc.postMessage(String(e.data))); {start}")
    };
    format!("<!doctype html><meta charset=utf-8><body><script>{JS}{script}</script></body>")
}

fn serve(listener: TcpListener, a: u16, b: u16) {
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream);
                let mut first = String::new();
                if reader.read_line(&mut first).is_err() {
                    return;
                }
                let mut line = String::new();
                while reader.read_line(&mut line).is_ok_and(|n| n > 2) {
                    line.clear();
                }
                let path = first.split_whitespace().nth(1).unwrap_or("/");
                let (head, body) = if path.starts_with("/file") {
                    ("Content-Type: text/plain\r\nContent-Disposition: attachment; filename=f.txt", "x".to_string())
                } else {
                    ("Content-Type: text/html", page(path, a, b))
                };
                let _ = write!(reader.get_mut(), "HTTP/1.1 200 OK\r\n{head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            });
        }
    });
}

fn text(f: impl FnOnce(*mut PWSTR) -> windows::core::Result<()>) -> String {
    let mut p = PWSTR::null();
    match f(&mut p) {
        Ok(()) => take_pwstr(p),
        Err(e) => format!("<error {e}>"),
    }
}

struct App {
    proxy: EventLoopProxy<bool>,
    a: u16,
    case: usize,
    data: std::path::PathBuf,
    hub: Rc<RefCell<Hub<Resolve>>>,
    window: Option<Window>,
    context: Option<WebContext>,
    view: Option<wry::WebView>,
    failures: Vec<String>,
}

impl App {
    fn open(&mut self) {
        let (mode, kind, set) = CASES[self.case];
        println!("== {mode} {kind} set={set}");
        LOG.lock().unwrap().clear();
        let url = format!("http://localhost:{}/?page={kind}&set={set}", self.a);
        let proxy = self.proxy.clone();
        let clicked = Arc::new(Mutex::new(false));
        let view = WebViewBuilder::new_with_web_context(self.context.as_mut().unwrap())
            .with_additional_browser_args("--use-fake-device-for-media-stream")
            .with_ipc_handler(move |m| {
                let body = m.body();
                if body == "armed" {
                    if !std::mem::replace(&mut *clicked.lock().unwrap(), true) {
                        let _ = proxy.send_event(true);
                    }
                    return;
                }
                say!("js {body}");
                if body == "done" {
                    let _ = proxy.send_event(false);
                }
            })
            .with_new_window_req_handler(|url, _| {
                say!("new window requested and denied: {url}");
                wry::NewWindowResponse::Deny
            })
            .with_bounds(wry::Rect { position: wry::dpi::LogicalPosition::new(0, 0).into(), size: wry::dpi::LogicalSize::new(800, 600).into() })
            .with_url(if mode == "popup" { url.as_str() } else { "about:blank" })
            .build_as_child(self.window.as_ref().unwrap())
            .unwrap();
        let core = view.webview();
        unsafe {
            let mut token = 0i64;
            if self.case == 0 {
                let env = core.cast::<ICoreWebView2_2>().unwrap().Environment().unwrap();
                say!("runtime={}", text(|p| env.BrowserVersionString(p)));
            }
            core.cast::<ICoreWebView2_4>()
                .unwrap()
                .add_DownloadStarting(
                    &DownloadStartingEventHandler::create(Box::new(|_, args| {
                        let args = args.unwrap();
                        if args.SetCancel(true).is_err() || args.SetHandled(true).is_err() {
                            std::process::abort();
                        }
                        say!("download started (cancelled)");
                        Ok(())
                    })),
                    &mut token,
                )
                .unwrap();
        }
        match mode {
            "engine" => {
                let (hub, id) = (self.hub.clone(), self.case as u64);
                let registered = engine::on_permission(
                    &view,
                    Asker::Tab,
                    move |uri, top, kind, resolve| {
                        let outcome = hub.borrow_mut().request_from(Asker::Tab, id, uri, top, kind, resolve, Instant::now());
                        match outcome {
                            Outcome::Now(decision, resolve) => {
                                say!("app {kind:?}: {decision:?} (no prompt)");
                                resolve(decision);
                            }
                            Outcome::Asked(_) => {
                                say!("app {kind:?}: would prompt; denying");
                                let waiting = hub.borrow_mut().drop_view(id);
                                permissions::deny_all(waiting);
                            }
                        }
                    },
                    |why| say!("app refused: {}", match why { engine::Refused::Frame => "frame", engine::Refused::Unknown => "unknown" }),
                );
                say!("registered={registered}");
            }
            _ => say!("registered={}", engine::deny_permissions(&view)),
        }
        if mode != "popup" {
            view.load_url(&url).unwrap();
        }
        self.view = Some(view);
    }
}

impl ApplicationHandler<bool> for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        self.window = Some(el.create_window(Window::default_attributes().with_visible(false).with_inner_size(winit::dpi::LogicalSize::new(800, 600))).unwrap());
        self.context = Some(WebContext::new(Some(self.data.clone())));
        self.open();
    }

    fn user_event(&mut self, el: &ActiveEventLoop, click: bool) {
        if click {
            if let Some(view) = &self.view {
                let core = view.webview();
                for kind in ["mousePressed", "mouseReleased"] {
                    let params = format!(r#"{{"type":"{kind}","x":50,"y":50,"button":"left","clickCount":1}}"#);
                    let done = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(|_, _| Ok(())));
                    let _ = unsafe { core.CallDevToolsProtocolMethod(&HSTRING::from("Input.dispatchMouseEvent"), &HSTRING::from(params), &done) };
                }
            }
            return;
        }
        self.view = None;
        let (mode, page, set) = CASES[self.case];
        self.failures.extend(check(mode, page, set, &LOG.lock().unwrap()));
        self.case += 1;
        if self.case == CASES.len() {
            el.exit();
            return;
        }
        self.open();
    }

    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}
}

fn main() {
    let top = TcpListener::bind("127.0.0.1:0").unwrap();
    let frames = TcpListener::bind("127.0.0.1:0").unwrap();
    let (a, b) = (top.local_addr().unwrap().port(), frames.local_addr().unwrap().port());
    serve(top, a, b);
    serve(frames, a, b);
    let data = std::env::temp_dir().join(format!("godri-permissions-check-{}", std::process::id()));
    println!("pid={} top=http://localhost:{a} frames=http://127.0.0.1:{b}", std::process::id());
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_secs(200));
        println!("watchdog: timeout");
        std::process::exit(3);
    });
    // The page has camera and microphone remembered as allowed: no frame may inherit that.
    let mut store = Permissions::default();
    for kind in [Kind::Camera, Kind::Microphone, Kind::Notifications, Kind::MultipleDownloads] {
        assert!(store.remember(&format!("http://localhost:{a}"), kind, Decision::Allow));
    }
    let el = EventLoop::<bool>::with_user_event().build().unwrap();
    let mut app = App { proxy: el.create_proxy(), a, case: 0, data, hub: Rc::new(RefCell::new(Hub::new(store, None))), window: None, context: None, view: None, failures: Vec::new() };
    el.run_app(&mut app).unwrap();
    for failure in &app.failures {
        println!("FAIL {failure}");
    }
    println!("{} of {} cases run, {} failures", app.case, CASES.len(), app.failures.len());
    std::process::exit(i32::from(!app.failures.is_empty() || app.case != CASES.len()));
}
