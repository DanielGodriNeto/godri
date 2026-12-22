//! Browser extensions (WebView2): the switch, and the commands the Extensions settings page
//! sends. Every view shares one WebView2 environment, and the environment takes its options
//! once: all views must ask for the same ones, so `enable` is applied to the UI view and to
//! every page view, like the `devtools` arguments.
//!
//! Installing never happens without the user's yes: the package is checked and unpacked first
//! (`ext_install`), a native box lists what the extension may do, and only then does WebView2
//! get it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use winit::event_loop::EventLoopProxy;

use crate::engine::Bounds;
use crate::ext_install::{self, Prepared};
use crate::ext_profile::{self, Installed};
use crate::UserEvent;

/// Turns extension support on in a view's environment options.
pub fn enable(builder: wry::WebViewBuilder) -> wry::WebViewBuilder {
    use wry::WebViewBuilderExtWindows;
    builder.with_browser_extensions_enabled(true)
}

/// Messages from the Extensions settings page.
#[derive(Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum ExtCommand {
    ExtList,
    /// An extension id or a Chrome Web Store address.
    ExtInstall { text: String },
    /// Opens the folder picker for an unpacked extension.
    ExtInstallFolder,
    ExtSet { id: String, enabled: bool },
    ExtRemove { id: String },
    /// Opens the extension popup anchored at its toolbar icon rect.
    ExtPopup { id: String, x: f64, y: f64, width: f64, height: f64 },
    ExtPopupClose,
}

impl ExtCommand {
    pub fn parse(body: &str) -> Option<Self> {
        serde_json::from_str(body).ok()
    }
}

const EXT_DIRS_FILE: &str = "extension-dirs.json";
const MAX_MANIFEST: u64 = 1024 * 1024;
const MAX_ICON: u64 = 256 * 1024;
const POPUP_WIDTH: f64 = 360.0;
const POPUP_HEIGHT: f64 = 480.0;
const POPUP_GAP: f64 = 4.0;

/// What the UI shows for an installed extension beyond the WebView2 list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Presentation {
    /// Icon bytes as a data URI, when the manifest names a usable icon.
    pub icon: Option<String>,
    /// `chrome-extension://<id>/<path>` of `default_popup`, when there is one.
    pub popup: Option<String>,
}

#[derive(Default)]
struct Action {
    popup: Option<String>,
    icon: Option<String>,
}

fn base64(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        out.push(TABLE[(b[0] >> 2) as usize] as char);
        out.push(TABLE[(((b[0] & 3) << 4) | (b[1] >> 4)) as usize] as char);
        out.push(if chunk.len() > 1 { TABLE[(((b[1] & 15) << 2) | (b[2] >> 6)) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[(b[2] & 63) as usize] as char } else { '=' });
    }
    out
}

/// A relative path inside the extension folder: plain segments only, never absolute or `..`.
fn safe_relative(raw: &str) -> Option<String> {
    if raw.is_empty() || raw.len() > 512 || raw.contains('\\') {
        return None;
    }
    let mut parts = Vec::new();
    for segment in raw.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return None;
        }
        if !segment.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.')) {
            return None;
        }
        parts.push(segment);
    }
    Some(parts.join("/"))
}

fn pick_icon(icons: &serde_json::Map<String, serde_json::Value>) -> Option<String> {
    let mut best: Option<(u32, String)> = None;
    for (size, value) in icons {
        let Some(path) = value.as_str() else { continue };
        let Ok(size) = size.parse::<u32>() else { continue };
        // Smallest size at or above 32, otherwise the largest below it.
        let rank = if size >= 32 { size } else { 1000 + (32 - size) };
        if best.as_ref().is_none_or(|(current, _)| rank < *current) {
            best = Some((rank, path.to_string()));
        }
    }
    best.map(|(_, path)| path).or_else(|| icons.values().find_map(|v| v.as_str()).map(str::to_string))
}

fn action_of(json: &str) -> Action {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(json) else { return Action::default() };
    let Some(action) = ["action", "browser_action", "page_action"].iter().find_map(|k| value.get(*k).filter(|v| v.is_object())) else {
        return Action::default();
    };
    let popup = action.get("default_popup").and_then(serde_json::Value::as_str).map(str::to_string);
    let icon = match action.get("default_icon") {
        Some(serde_json::Value::String(path)) => Some(path.clone()),
        Some(serde_json::Value::Object(icons)) => pick_icon(icons),
        _ => None,
    };
    Action { popup, icon }
}

fn read_manifest_json(dir: &Path) -> Option<String> {
    let path = dir.join("manifest.json");
    let meta = std::fs::symlink_metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > MAX_MANIFEST {
        return None;
    }
    let text = std::fs::read_to_string(&path).ok()?;
    Some(text.strip_prefix('\u{feff}').unwrap_or(&text).to_string())
}

fn icon_mime(rel: &str) -> Option<&'static str> {
    let (_, ext) = rel.rsplit_once('.')?;
    match ext.to_ascii_lowercase().as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "svg" => Some("image/svg+xml"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "ico" => Some("image/x-icon"),
        _ => None,
    }
}

fn icon_uri_from(dir: &Path, raw: &str) -> Option<String> {
    let rel = safe_relative(raw)?;
    let mime = icon_mime(&rel)?;
    let mut path = dir.to_path_buf();
    for segment in rel.split('/') {
        path.push(segment);
    }
    let meta = std::fs::symlink_metadata(&path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_ICON {
        return None;
    }
    let bytes = std::fs::read(&path).ok()?;
    Some(format!("data:{mime};base64,{}", base64(&bytes)))
}

/// `chrome-extension://<id>/<path>` for a relative popup path, or `None` when unsafe.
fn popup_url_from(id: &str, raw: &str) -> Option<String> {
    if !crate::crx::is_extension_id(id) {
        return None;
    }
    let rel = safe_relative(raw)?;
    Some(format!("chrome-extension://{id}/{rel}"))
}

/// Top-level navigation allowed in a popup: only pages of its own extension.
pub fn popup_navigation_ok(id: &str, url: &str) -> bool {
    if !crate::crx::is_extension_id(id) {
        return false;
    }
    let prefix = format!("chrome-extension://{id}/");
    url.strip_prefix(&prefix).is_some_and(|rest| !rest.is_empty() && !rest.starts_with('/'))
}

/// Icon and popup URL read from the manifest of the extension unpacked in `dir`.
pub fn presentation_in(dir: &Path, id: &str) -> Presentation {
    if !crate::crx::is_extension_id(id) {
        return Presentation::default();
    }
    let Some(json) = read_manifest_json(dir) else { return Presentation::default() };
    let action = action_of(&json);
    let popup = action.popup.as_deref().and_then(|p| popup_url_from(id, p));
    let icon = action.icon.as_deref().and_then(|p| icon_uri_from(dir, p));
    Presentation { icon, popup }
}

fn version_key(name: &str) -> Vec<u64> {
    name.split('.').map(|part| part.parse::<u64>().unwrap_or(0)).collect()
}

/// The extension folder itself, or its newest version subfolder with a manifest.
fn latest_version_dir(base: &Path) -> Option<PathBuf> {
    if base.join("manifest.json").is_file() {
        return Some(base.to_path_buf());
    }
    let mut dirs: Vec<(Vec<u64>, String, PathBuf)> = std::fs::read_dir(base)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if !path.is_dir() || !path.join("manifest.json").is_file() {
                return None;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            Some((version_key(&name), name, path))
        })
        .collect();
    dirs.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    dirs.into_iter().next().map(|(_, _, path)| path)
}

fn load_dirs() -> BTreeMap<String, String> {
    crate::store::load(EXT_DIRS_FILE).unwrap_or_default()
}

/// Remembers where an extension installed from a user's folder lives, so its manifest is found.
pub fn remember_folder(id: &str, folder: &Path) {
    if !crate::crx::is_extension_id(id) || !folder.join("manifest.json").is_file() {
        return;
    }
    let mut map = load_dirs();
    let value = folder.to_string_lossy().into_owned();
    if map.get(id).is_none_or(|current| current != &value) {
        map.insert(id.to_string(), value);
        crate::store::save(EXT_DIRS_FILE, &map);
    }
}

pub fn forget_folder(id: &str) {
    if !crate::crx::is_extension_id(id) {
        return;
    }
    let mut map = load_dirs();
    if map.remove(id).is_some() {
        crate::store::save(EXT_DIRS_FILE, &map);
    }
}

/// Folder of extension `id`: the recorded unpacked folder, or the newest version under the
/// profile's extensions folder.
pub fn extension_dir_of(id: &str) -> Option<PathBuf> {
    if !crate::crx::is_extension_id(id) {
        return None;
    }
    if let Some(dir) = load_dirs().get(id).map(PathBuf::from) {
        if dir.join("manifest.json").is_file() {
            return Some(dir);
        }
    }
    let root = crate::profiles::extensions_dir()?;
    latest_version_dir(&root.join(id))
}

fn presentation(id: &str) -> Presentation {
    extension_dir_of(id).map(|dir| presentation_in(&dir, id)).unwrap_or_default()
}

/// Popup URL of installed extension `id`, when its manifest has a safe `default_popup`.
pub fn popup_url(id: &str) -> Option<String> {
    presentation(id).popup
}

/// Popup rect under its toolbar icon; flips above and clamps to stay inside the window.
pub fn popup_bounds(anchor: Bounds, window: Bounds) -> Bounds {
    let max_w = (window.width - 2.0 * POPUP_GAP).max(1.0);
    let max_h = (window.height - 2.0 * POPUP_GAP).max(1.0);
    let width = POPUP_WIDTH.min(max_w);
    let height = POPUP_HEIGHT.min(max_h);
    let right_max = (window.width - width - POPUP_GAP).max(POPUP_GAP);
    let x = anchor.x.clamp(POPUP_GAP, right_max);
    let bottom_max = (window.height - height - POPUP_GAP).max(POPUP_GAP);
    let below = anchor.y + anchor.height + POPUP_GAP;
    let above = anchor.y - height - POPUP_GAP;
    let y = if below <= bottom_max { below } else { above.clamp(POPUP_GAP, bottom_max) };
    Bounds { x, y, width, height }
}

/// An extension popup: its own WebView2 view, with no UI IPC handler and no injected scripts.
pub struct ExtensionPopup {
    pub view: wry::WebView,
    pub id: String,
    pub rect: Bounds,
}

fn popup_builder<'a>(id: &str, url: &str) -> wry::WebViewBuilder<'a> {
    use wry::WebViewBuilderExtWindows;
    let guard = id.to_string();
    wry::WebViewBuilder::new()
        .with_additional_browser_args(crate::chromium_engine::lean_browser_args())
        .with_browser_extensions_enabled(true)
        .with_url(url)
        .with_navigation_handler(move |next| popup_navigation_ok(&guard, &next))
        .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
}

/// Builds the popup view as a child of `window`, at `bounds`, loading only extension `id`.
pub fn build_popup<W: wry::raw_window_handle::HasWindowHandle>(
    window: &W,
    env: Option<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Environment>,
    id: &str,
    url: &str,
    bounds: Bounds,
) -> wry::Result<ExtensionPopup> {
    use wry::{WebViewBuilderExtWindows, WebViewExtWindows};
    if !popup_navigation_ok(id, url) {
        return Err(wry::Error::UnsupportedWindowHandle);
    }
    let mut builder = popup_builder(id, url)
        .with_bounds(crate::chromium_engine::to_rect(bounds))
        .with_visible(true);
    if let Some(env) = env {
        builder = builder.with_environment(env);
    }
    let view = builder.build_as_child(window)?;
    // An extension page is third-party code: it gets no permission.
    if !crate::webview2_permissions::deny_permissions(&view) {
        return Err(wry::Error::UnsupportedWindowHandle);
    }
    // SAFETY: hwnd belongs to the popup view and stays alive in the returned struct.
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowPos(
            view.hwnd(),
            Some(windows::Win32::UI::WindowsAndMessaging::HWND_TOP),
            0,
            0,
            0,
            0,
            windows::Win32::UI::WindowsAndMessaging::SET_WINDOW_POS_FLAGS(0x0001 | 0x0002 | 0x0010),
        );
    }
    Ok(ExtensionPopup { view, id: id.to_string(), rect: bounds })
}

fn say(proxy: &EventLoopProxy<UserEvent>, message: &str) {
    let _ = proxy.send_event(UserEvent::ExtMessage(message.to_string()));
}

/// Asks WebView2 for the installed list; it comes back as `UserEvent::ExtList`.
pub fn refresh(ui: &wry::WebView, proxy: &EventLoopProxy<UserEvent>) {
    let proxy = proxy.clone();
    ext_profile::list(ui, move |list| {
        let _ = proxy.send_event(UserEvent::ExtList(list));
    });
}

#[derive(serde::Serialize)]
struct Shown<'a> {
    id: &'a str,
    name: &'a str,
    enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    icon: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    popup: Option<String>,
}

/// The script that hands the list to the settings page and the toolbar.
pub fn list_script(list: &[Installed]) -> String {
    let shown: Vec<Shown> = list
        .iter()
        .map(|ext| {
            let p = presentation(&ext.id);
            Shown { id: &ext.id, name: &ext.name, enabled: ext.enabled, icon: p.icon, popup: p.popup }
        })
        .collect();
    let json = serde_json::to_string(&shown).unwrap_or_else(|_| "[]".into());
    format!("window.godri && window.godri.onExtensions && window.godri.onExtensions({json})")
}

fn install_from_store(text: &str, proxy: &EventLoopProxy<UserEvent>) {
    let Some(id) = ext_install::parse_input(text) else { return say(proxy, ext_install::InstallError::BadId.message()) };
    say(proxy, "Baixando e conferindo a extensão...");
    let proxy = proxy.clone();
    std::thread::spawn(move || {
        let _ = proxy.send_event(UserEvent::ExtPrepared(ext_install::prepare_store(&id)));
    });
}

fn pick_folder(proxy: &EventLoopProxy<UserEvent>) {
    let proxy = proxy.clone();
    crate::folder_picker::pick(move |folder| {
        if let Some(folder) = folder {
            let _ = proxy.send_event(UserEvent::ExtFolderPicked(folder));
        }
    });
}

fn after(proxy: &EventLoopProxy<UserEvent>, ok: bool, done: &'static str, failed: &'static str) {
    say(proxy, if ok { done } else { failed });
    let _ = proxy.send_event(UserEvent::ExtRefresh);
}

fn set_enabled(ui: &wry::WebView, proxy: &EventLoopProxy<UserEvent>, id: &str, enabled: bool) {
    let again = proxy.clone();
    if !ext_profile::set_enabled(ui, id, enabled, move |ok| after(&again, ok, "Extensão atualizada.", "Não consegui mudar a extensão.")) {
        say(proxy, "Não consegui mudar a extensão.");
    }
}

fn remove(ui: &wry::WebView, proxy: &EventLoopProxy<UserEvent>, id: &str) {
    let (again, id_owned) = (proxy.clone(), id.to_string());
    let started = ext_profile::remove(ui, id, move |ok| {
        if ok {
            ext_install::delete_files(&id_owned);
        }
        after(&again, ok, "Extensão removida.", "Não consegui remover a extensão.");
    });
    if !started {
        say(proxy, "Não consegui remover a extensão.");
    }
}

/// Runs a command from the settings page. Ids are checked before they go anywhere.
pub fn handle(command: ExtCommand, ui: &wry::WebView, proxy: &EventLoopProxy<UserEvent>) {
    match command {
        ExtCommand::ExtList => refresh(ui, proxy),
        ExtCommand::ExtInstall { text } => install_from_store(&text, proxy),
        ExtCommand::ExtInstallFolder => pick_folder(proxy),
        ExtCommand::ExtSet { id, enabled } if crate::crx::is_extension_id(&id) => set_enabled(ui, proxy, &id, enabled),
        ExtCommand::ExtRemove { id } if crate::crx::is_extension_id(&id) => remove(ui, proxy, &id),
        // Popup commands are handled by the browser shell (it owns the window and the popup view).
        ExtCommand::ExtPopup { .. } | ExtCommand::ExtPopupClose => {}
        ExtCommand::ExtSet { .. } | ExtCommand::ExtRemove { .. } => {}
    }
}

/// A package is ready (or failed): show what it may do, and install only on "yes".
pub fn prepared(result: Result<Prepared, ext_install::InstallError>, ui: &wry::WebView, proxy: &EventLoopProxy<UserEvent>) {
    let prepared = match result {
        Ok(prepared) => prepared,
        Err(error) => return say(proxy, error.message()),
    };
    if !crate::agent::winsec::confirm("Godri: instalar extensão", &ext_install::question(&prepared, crate::settings::load().agent_mode())) {
        ext_install::discard(&prepared);
        return say(proxy, "Instalação cancelada.");
    }
    let Ok(folder) = ext_install::commit(&prepared) else { return say(proxy, ext_install::InstallError::Disk.message()) };
    let (again, folder_in_cb) = (proxy.clone(), folder.clone());
    let started = ext_profile::add(ui, &folder, move |installed| {
        let Some(installed) = installed else {
            ext_install::discard(&prepared);
            after(&again, false, "Extensão instalada.", "O Chromium recusou a extensão.");
            return;
        };
        remember_folder(&installed.id, &folder_in_cb);
        after(&again, true, "Extensão instalada.", "O Chromium recusou a extensão.");
    });
    if !started {
        say(proxy, "Não consegui instalar a extensão.");
    }
}

/// The user picked an unpacked folder: read it and ask, like a downloaded package.
pub fn folder_picked(folder: &std::path::Path, ui: &wry::WebView, proxy: &EventLoopProxy<UserEvent>) {
    prepared(ext_install::prepare_folder(folder), ui, proxy);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_parse_and_unknown_ones_do_not() {
        assert!(matches!(ExtCommand::parse(r#"{"cmd":"ext_list"}"#), Some(ExtCommand::ExtList)));
        assert!(matches!(ExtCommand::parse(r#"{"cmd":"ext_set","id":"a","enabled":true}"#), Some(ExtCommand::ExtSet { enabled: true, .. })));
        assert!(ExtCommand::parse(r#"{"cmd":"navigate","text":"x"}"#).is_none());
        assert!(ExtCommand::parse("nope").is_none());
    }

    #[test]
    fn the_list_script_carries_json() {
        let script = list_script(&[Installed { id: "x".into(), name: "A\"B".into(), enabled: true }]);
        assert!(script.contains(r#"{"id":"x","name":"A\"B","enabled":true}"#));
    }

    #[test]
    fn base64_pads_like_rfc4648() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("godri-ext-{name}-{}-{}", std::process::id(), crate::gesture::new_view_id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0];

    #[test]
    fn presentation_reads_popup_and_icon_from_the_manifest() {
        let dir = scratch("presentation");
        std::fs::write(dir.join("manifest.json"), r#"{"manifest_version":3,"name":"T","version":"1.0","action":{"default_popup":"popup.html","default_icon":{"16":"i16.png","32":"i32.png"}}}"#).unwrap();
        std::fs::write(dir.join("popup.html"), "<p>x</p>").unwrap();
        std::fs::write(dir.join("i16.png"), PNG).unwrap();
        std::fs::write(dir.join("i32.png"), PNG).unwrap();
        let id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let shown = presentation_in(&dir, id);
        assert_eq!(shown.popup.as_deref(), Some(format!("chrome-extension://{id}/popup.html").as_str()));
        assert!(shown.icon.as_deref().is_some_and(|s| s.starts_with("data:image/png;base64,")));
        // browser_action and a plain string icon work too.
        std::fs::write(dir.join("manifest.json"), r#"{"manifest_version":2,"name":"T","version":"1.0","browser_action":{"default_popup":"popup.html","default_icon":"i32.png"}}"#).unwrap();
        let shown = presentation_in(&dir, id);
        assert!(shown.popup.is_some() && shown.icon.is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unsafe_paths_never_read_files_or_build_urls() {
        for bad in ["", "/abs.html", "../up.html", "a/../../b.html", "a\\b.html", "a//b.html", "a/./b.html", "file:///x", "a b.html%", "x.html:stream"] {
            assert_eq!(safe_relative(bad), None, "{bad}");
            assert_eq!(popup_url_from("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", bad), None, "{bad}");
        }
        assert_eq!(safe_relative("sub/popup.html").as_deref(), Some("sub/popup.html"));
        assert_eq!(safe_relative("icon-16.png").as_deref(), Some("icon-16.png"));
        let dir = scratch("bad-manifest");
        std::fs::write(dir.join("manifest.json"), r#"{"manifest_version":3,"name":"T","version":"1.0","action":{"default_popup":"../oops.html","default_icon":"/abs.png"}}"#).unwrap();
        let shown = presentation_in(&dir, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
        assert_eq!((shown.popup, shown.icon), (None, None));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn popup_origin_is_its_extension_and_navigation_stays_there() {
        let id = "ddkjiahejlhfcafbddmgiahcphecmpfh";
        let other = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        assert_eq!(popup_url_from(id, "popup.html"), Some(format!("chrome-extension://{id}/popup.html")));
        assert!(popup_navigation_ok(id, &format!("chrome-extension://{id}/popup.html")));
        assert!(popup_navigation_ok(id, &format!("chrome-extension://{id}/pages/inner.html?x=1#y")));
        for bad in [
            format!("chrome-extension://{other}/popup.html"),
            format!("chrome-extension://{id}.evil.test/popup.html"),
            format!("chrome-extension://{id}@evil.test/popup.html"),
            "http://tandem.localhost/".into(),
            "https://example.com/".into(),
            "file:///C:/x".into(),
            "javascript:alert(1)".into(),
            "about:blank".into(),
        ] {
            assert!(!popup_navigation_ok(id, &bad), "{bad}");
        }
        assert!(!popup_navigation_ok("not-an-id", "chrome-extension://not-an-id/x.html"));
    }

    #[test]
    fn popup_is_anchored_below_the_icon_and_clamped_to_the_window() {
        let win = Bounds { x: 0.0, y: 0.0, width: 1000.0, height: 800.0 };
        let mid = popup_bounds(Bounds { x: 100.0, y: 10.0, width: 24.0, height: 24.0 }, win);
        assert_eq!((mid.x, mid.y), (100.0, 38.0));
        assert!(mid.width >= 240.0 && mid.width <= 400.0 && mid.height >= 200.0 && mid.height <= 600.0);
        let right = popup_bounds(Bounds { x: 992.0, y: 10.0, width: 24.0, height: 24.0 }, win);
        assert!(right.x + right.width <= win.width - 4.0 && right.x >= 4.0);
        let bottom = popup_bounds(Bounds { x: 100.0, y: 770.0, width: 24.0, height: 24.0 }, win);
        assert!(bottom.y + bottom.height <= win.height - 4.0 && bottom.y >= 4.0, "{bottom:?}");
        assert!(bottom.y < 770.0, "above the icon when there is no room below");
    }

    /// Real WebView2: a local test extension, a hidden off-screen window and isolated data folders.
    /// Builds the popup exactly like the app (no IPC handler) next to a UI view that has one, and
    /// proves the popup runs at `chrome-extension://<id>` and never reaches the UI IPC channel.
    #[test]
    #[ignore]
    fn real_popup_keeps_extension_origin_and_cannot_reach_the_ui_ipc() {
        use std::ffi::c_void;
        use std::num::NonZeroIsize;
        use std::sync::mpsc;
        use std::sync::{Arc, Mutex};
        use std::time::{Duration, Instant};
        use wry::raw_window_handle::{HasWindowHandle, RawWindowHandle, WindowHandle, Win32WindowHandle};
        use wry::WebViewExtWindows;

        #[link(name = "kernel32")]
        extern "system" {
            fn GetModuleHandleW(name: *const u16) -> *mut c_void;
        }
        struct Host(isize);
        impl HasWindowHandle for Host {
            fn window_handle(&self) -> Result<WindowHandle<'_>, wry::raw_window_handle::HandleError> {
                let handle = Win32WindowHandle::new(NonZeroIsize::new(self.0).unwrap());
                Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Win32(handle)) })
            }
        }

        fn pump_for(ms: u64) {
            let deadline = Instant::now() + Duration::from_millis(ms);
            while Instant::now() < deadline {
                let mut msg = windows::Win32::UI::WindowsAndMessaging::MSG::default();
                unsafe {
                    while windows::Win32::UI::WindowsAndMessaging::PeekMessageW(&mut msg, None, 0, 0, windows::Win32::UI::WindowsAndMessaging::PM_REMOVE).as_bool() {
                        let _ = windows::Win32::UI::WindowsAndMessaging::TranslateMessage(&msg);
                        windows::Win32::UI::WindowsAndMessaging::DispatchMessageW(&msg);
                    }
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        fn recv<T>(rx: &mpsc::Receiver<T>, timeout: Duration) -> Option<T> {
            let deadline = Instant::now() + timeout;
            while Instant::now() < deadline {
                if let Ok(value) = rx.try_recv() {
                    return Some(value);
                }
                pump_for(10);
            }
            None
        }
        fn eval(view: &wry::WebView, js: &str) -> Option<String> {
            let (tx, rx) = mpsc::channel();
            view.evaluate_script_with_callback(js, move |value| { let _ = tx.send(value); }).ok()?;
            recv(&rx, Duration::from_secs(4)).map(|raw| serde_json::from_str::<String>(&raw).unwrap_or(raw))
        }

        let root = scratch("real-popup");
        let ext_dir = root.join("ext");
        let data = root.join("appdata");
        let wv2 = root.join("webview2");
        for dir in [&ext_dir, &data, &wv2] {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(root.join("icon.png"), PNG).unwrap();
        std::fs::copy(root.join("icon.png"), ext_dir.join("icon.png")).unwrap();
        std::fs::write(ext_dir.join("manifest.json"), r#"{"manifest_version":3,"name":"Popup Test","version":"1.0","action":{"default_popup":"popup.html","default_icon":{"32":"icon.png"}}}"#).unwrap();
        std::fs::write(ext_dir.join("popup.html"), r#"<!doctype html><meta charset="utf-8"><body>loading<script>
            const probe = () => {
              try { window.chrome.webview.postMessage('{"cmd":"window_close"}'); } catch (e) {}
              try { if (typeof window.ipc !== 'undefined') window.ipc.postMessage('{"cmd":"window_close"}'); } catch (e) {}
            };
            probe(); setInterval(probe, 120);
            document.body.textContent = 'EXT-POPUP-OK ipc=' + (typeof window.ipc);
        </script>"#).unwrap();

        let old_appdata = std::env::var_os("APPDATA");
        let old_wv2 = std::env::var_os("WEBVIEW2_USER_DATA_FOLDER");
        std::env::set_var("APPDATA", &data);
        std::env::set_var("WEBVIEW2_USER_DATA_FOLDER", &wv2);

        // Hidden off-screen parent window (no visible window, no focus stolen).
        let class: Vec<u16> = "GodriExtPopupTest\0".encode_utf16().collect();
        let host_hwnd = unsafe {
            let instance = windows::Win32::Foundation::HINSTANCE(GetModuleHandleW(std::ptr::null()));
            unsafe extern "system" fn test_wndproc(
                hwnd: windows::Win32::Foundation::HWND,
                msg: u32,
                wp: windows::Win32::Foundation::WPARAM,
                lp: windows::Win32::Foundation::LPARAM,
            ) -> windows::Win32::Foundation::LRESULT {
                windows::Win32::UI::WindowsAndMessaging::DefWindowProcW(hwnd, msg, wp, lp)
            }
            let wc = windows::Win32::UI::WindowsAndMessaging::WNDCLASSW {
                lpfnWndProc: Some(test_wndproc),
                hInstance: instance,
                lpszClassName: windows::core::PCWSTR(class.as_ptr()),
                ..Default::default()
            };
            let _ = windows::Win32::UI::WindowsAndMessaging::RegisterClassW(&wc);
            windows::Win32::UI::WindowsAndMessaging::CreateWindowExW(
                windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE(0),
                windows::core::PCWSTR(class.as_ptr()),
                windows::core::PCWSTR::null(),
                windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(0),
                -32000, -32000, 800, 600,
                None, None, Some(instance), None,
            )
        };
        let hwnd = host_hwnd.expect("test window");
        let host = Host(hwnd.0 as isize);

        let seen: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let ui_seen = seen.clone();
        use wry::WebViewBuilderExtWindows;
        let ui_view = enable(wry::WebViewBuilder::new())
            .with_additional_browser_args(crate::chromium_engine::lean_browser_args())
            .with_url("about:blank")
            .with_bounds(crate::chromium_engine::to_rect(Bounds { x: 0.0, y: 0.0, width: 400.0, height: 300.0 }))
            .with_ipc_handler(move |req| { ui_seen.lock().unwrap().push(req.body().clone()); })
            .build_as_child(&host)
            .expect("ui view");

        let id = {
            let (tx, rx) = mpsc::channel();
            let started = ext_profile::add(&ui_view, &ext_dir, move |installed| { let _ = tx.send(installed); });
            assert!(started, "AddBrowserExtension could not start");
            let installed = recv(&rx, Duration::from_secs(30)).expect("extension install callback").expect("extension accepted");
            (installed.name, installed.id)
        };
        let (installed_name, id) = id;
        assert_eq!(installed_name, "Popup Test");

        let shown = presentation_in(&ext_dir, &id);
        let url = shown.popup.expect("popup from manifest");
        assert_eq!(url, format!("chrome-extension://{id}/popup.html"));
        assert!(shown.icon.is_some(), "icon from manifest");
        let env = ui_view.environment();
        let popup = build_popup(&host, Some(env), &id, &url, Bounds { x: 0.0, y: 0.0, width: 360.0, height: 480.0 }).expect("popup webview");

        let mut state = None;
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline {
            if let Some(raw) = eval(&popup.view, "JSON.stringify({href:location.href, origin:location.origin, ipc:typeof window.ipc, body:document.body?document.body.textContent:''})") {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
                    if v["body"].as_str().is_some_and(|b| b.contains("EXT-POPUP-OK")) {
                        state = Some(v);
                        break;
                    }
                }
            }
            pump_for(100);
        }
        let state = state.expect("popup page did not load");
        assert_eq!(state["origin"], format!("chrome-extension://{id}"));
        assert!(state["href"].as_str().is_some_and(|h| h.starts_with(&format!("chrome-extension://{id}/"))));
        // wry only injects window.ipc when a handler is attached; the popup has none.
        assert_eq!(state["ipc"], "undefined");
        pump_for(500);
        assert!(seen.lock().unwrap().is_empty(), "popup reached the UI IPC: {:?}", seen.lock().unwrap());

        // The UI view's channel still works in the same process: the test detects real delivery.
        let _ = ui_view.evaluate_script("window.ipc.postMessage('ui-ping')");
        let ui_deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < ui_deadline && !seen.lock().unwrap().iter().any(|m| m == "ui-ping") {
            pump_for(50);
        }
        assert_eq!(*seen.lock().unwrap(), vec!["ui-ping".to_string()]);

        // Navigating the popup away from its extension origin is refused.
        let _ = popup.view.evaluate_script("location.href = 'https://example.com/'");
        pump_for(600);
        let after = eval(&popup.view, "location.href").expect("href after navigation attempt");
        assert!(after.starts_with(&format!("chrome-extension://{id}/")), "popup left its origin: {after}");

        drop(popup);
        drop(ui_view);
        unsafe { let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd); }
        match old_appdata { Some(v) => std::env::set_var("APPDATA", v), None => std::env::remove_var("APPDATA") }
        match old_wv2 { Some(v) => std::env::set_var("WEBVIEW2_USER_DATA_FOLDER", v), None => std::env::remove_var("WEBVIEW2_USER_DATA_FOLDER") }
        let _ = std::fs::remove_dir_all(&root);
    }
}
