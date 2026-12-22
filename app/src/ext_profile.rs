//! The WebView2 profile's extension calls: list, add, turn on or off, remove. WebView2 does the
//! work asynchronously; each `done` runs later on the event-loop thread. All views share one
//! profile, so any view (the UI one) reaches every installed extension.

use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2BrowserExtension, ICoreWebView2BrowserExtensionList, ICoreWebView2Profile7, ICoreWebView2_13};
use webview2_com::{take_pwstr, BrowserExtensionEnableCompletedHandler, BrowserExtensionRemoveCompletedHandler, ProfileAddBrowserExtensionCompletedHandler, ProfileGetBrowserExtensionsCompletedHandler};
use windows::core::{Interface, BOOL, HSTRING, PWSTR};
use wry::WebViewExtWindows;

/// Components of the Edge runtime (clipboard and PDF viewer). They are not the user's, so they are
/// never listed and cannot be turned off or removed from here.
const BUILT_IN: &[&str] = &["dgiklkfkllikcanfonkcabmbdfmgleag", "mhjfbmdgcfjbbpaeojofohoefgiehjai"];

/// An installed extension as the UI shows it.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Installed {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    /// Engine that can run the extension (`chromium`; Servo does not load extensions).
    pub engine: &'static str,
}

fn profile(view: &wry::WebView) -> Option<ICoreWebView2Profile7> {
    // SAFETY: plain interface queries on the view's own WebView2 objects.
    unsafe { view.webview().cast::<ICoreWebView2_13>().ok()?.Profile().ok()?.cast().ok() }
}

fn text_of(read: impl FnOnce(*mut PWSTR) -> windows::core::Result<()>) -> Option<String> {
    let mut raw = PWSTR::null();
    read(&mut raw).ok()?;
    Some(take_pwstr(raw))
}

fn describe(extension: &ICoreWebView2BrowserExtension) -> Option<Installed> {
    let mut enabled = BOOL(0);
    // SAFETY: out-pointers to locals that live through each call.
    let (id, name, _) = unsafe { (text_of(|p| extension.Id(p)), text_of(|p| extension.Name(p)), extension.IsEnabled(&mut enabled)) };
    let id = id?;
    let engine = crate::extensions::engine_for(&id).label();
    Some(Installed { id, name: name.unwrap_or_default(), enabled: enabled.as_bool(), engine })
}

fn each(list: &ICoreWebView2BrowserExtensionList) -> Vec<ICoreWebView2BrowserExtension> {
    let mut count = 0u32;
    // SAFETY: `count` is a writable u32; indexes stay below it.
    unsafe {
        let _ = list.Count(&mut count);
        (0..count).filter_map(|i| list.GetValueAtIndex(i).ok()).collect()
    }
}

/// Gives `done` every extension object of the profile (empty when the call fails). False when
/// the request could not start.
fn all(view: &wry::WebView, done: impl FnOnce(Vec<ICoreWebView2BrowserExtension>) + 'static) -> bool {
    let Some(profile) = profile(view) else { return false };
    let handler = ProfileGetBrowserExtensionsCompletedHandler::create(Box::new(move |result, list| {
        done(list.filter(|_| result.is_ok()).map(|l| each(&l)).unwrap_or_default());
        Ok(())
    }));
    // SAFETY: WebView2 keeps its own reference to the handler.
    unsafe { profile.GetBrowserExtensions(&handler) }.is_ok()
}

/// The installed extensions, as the UI shows them.
pub fn list(view: &wry::WebView, done: impl FnOnce(Vec<Installed>) + 'static) -> bool {
    all(view, move |found| done(found.iter().filter_map(describe).filter(|e| !BUILT_IN.contains(&e.id.as_str())).collect()))
}

/// Installs the unpacked extension in `folder`. `done` gets whether it worked.
pub fn add(view: &wry::WebView, folder: &std::path::Path, done: impl FnOnce(bool) + 'static) -> bool {
    let Some(profile) = profile(view) else { return false };
    let handler = ProfileAddBrowserExtensionCompletedHandler::create(Box::new(move |result, extension| {
        done(result.is_ok() && extension.is_some());
        Ok(())
    }));
    let path = HSTRING::from(folder.as_os_str());
    // SAFETY: the path string and the handler outlive the call.
    unsafe { profile.AddBrowserExtension(&path, &handler) }.is_ok()
}

fn with_extension(view: &wry::WebView, id: &str, act: impl FnOnce(Option<ICoreWebView2BrowserExtension>) + 'static) -> bool {
    let wanted = id.to_string();
    all(view, move |found| act(found.into_iter().find(|e| describe(e).is_some_and(|i| i.id == wanted && !BUILT_IN.contains(&i.id.as_str())))))
}

/// Turns extension `id` on or off. `done` gets whether it worked.
pub fn set_enabled(view: &wry::WebView, id: &str, on: bool, done: impl FnOnce(bool) + 'static) -> bool {
    with_extension(view, id, move |found| {
        let Some(extension) = found else { return done(false) };
        let handler = BrowserExtensionEnableCompletedHandler::create(Box::new(move |result| {
            done(result.is_ok());
            Ok(())
        }));
        // SAFETY: the handler is reference counted by WebView2.
        unsafe { extension.Enable(on, &handler) }.ok();
    })
}

/// Removes extension `id` from the profile. `done` gets whether it worked.
pub fn remove(view: &wry::WebView, id: &str, done: impl FnOnce(bool) + 'static) -> bool {
    with_extension(view, id, move |found| {
        let Some(extension) = found else { return done(false) };
        let handler = BrowserExtensionRemoveCompletedHandler::create(Box::new(move |result| {
            done(result.is_ok());
            Ok(())
        }));
        // SAFETY: the handler is reference counted by WebView2.
        unsafe { extension.Remove(&handler) }.ok();
    })
}
