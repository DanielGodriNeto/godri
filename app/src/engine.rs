//! The one interface every rendering engine implements.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EngineKind {
    Servo,
    Chromium,
}

impl EngineKind {
    pub fn other(self) -> Self {
        match self {
            Self::Servo => Self::Chromium,
            Self::Chromium => Self::Servo,
        }
    }
}

/// Content area in logical pixels, relative to the main window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

pub trait Engine {
    fn kind(&self) -> EngineKind;
    fn load(&self, url: &str);
    fn back(&self);
    fn forward(&self);
    fn reload(&self);
    /// Cancels the page load in progress, where the engine can.
    fn stop(&self);
    /// Asks sites for their phone layout (or the desktop one); the page must
    /// reload to notice. False when this engine cannot.
    fn set_mobile(&self, _mobile: bool) -> bool {
        false
    }
    /// Page zoom, 1.0 = 100%.
    fn set_zoom(&self, level: f64);
    /// True while the page is still loading.
    fn loading(&self) -> bool;
    fn set_visible(&self, visible: bool);
    /// True while the view is shown. Read once when the tab's engine is created, so
    /// the tab tracker starts from the real state (a prewarmed view starts hidden).
    fn is_visible(&self) -> bool {
        false
    }
    /// Pauses a page that is not on screen to save CPU and memory; showing it
    /// resumes it. A no-op where the engine cannot.
    fn suspend(&self) {}
    /// Last known page scroll offset in CSS pixels; `(0, 0)` when the engine does not track it.
    fn scroll(&self) -> (f64, f64) {
        (0.0, 0.0)
    }
    /// Restores a saved scroll offset once the page is laid out. A no-op where the engine cannot.
    fn scroll_to(&self, _x: f64, _y: f64) {}
    fn set_bounds(&self, bounds: Bounds);
    /// Ends the page for good, before the engine value is dropped. False when that could not be
    /// guaranteed. Engines that end with the value (Servo) need nothing here.
    fn destroy(&self) -> bool {
        true
    }
    /// Latest URL and title the engine knows, if it tracks them itself.
    fn snapshot(&self) -> (Option<String>, Option<String>);
    /// Cookies this engine holds for `url`, as Set-Cookie strings.
    /// Used only to carry a login across an engine swap; never logged.
    fn cookies(&self, url: &str) -> Vec<String>;
    /// Clears cookies and site storage for the origin of `url`. False when this engine
    /// cannot clear per-site data or rejected the request.
    fn clear_site_data(&self, _url: &str) -> bool {
        false
    }
    /// Runs `js` in the page and passes the JSON text of its value to `done`
    /// when finished. False when this engine cannot (Chromium runs it directly; Servo wraps the
    /// expression in `JSON.stringify`).
    fn eval(&self, _js: &str, _done: Box<dyn Fn(String) + Send>) -> bool {
        false
    }
    /// Runs one find-in-page step and passes the JSON text of `FindResult` to `done`.
    /// Engines that can run scripts do it by default; false when this one cannot.
    fn find(&self, text: &str, backwards: bool, clear: bool, done: Box<dyn Fn(String) + Send>) -> bool {
        self.eval(&crate::find::script(text, backwards, clear), done)
    }
    /// Takes a picture of the visible page (PNG or JPEG) and passes the bytes
    /// to `done` later, on the event-loop thread; `None` when it failed.
    /// False when this engine cannot capture (only Chromium can).
    fn capture(&self, _png: bool, _done: Box<dyn FnOnce(Option<Vec<u8>>)>) -> bool {
        false
    }
    /// Like `capture`, but of the whole page, below the fold included (PNG).
    fn capture_full(&self, _done: Box<dyn FnOnce(Option<Vec<u8>>)>) -> bool {
        false
    }
    /// Opens the page's print dialog. False when this engine cannot print (only Chromium can).
    fn print(&self) -> bool {
        false
    }
    /// Prints the page to a PDF at `path` (an empty file the caller reserved) laid out as
    /// `options` says; `done` gets whether it worked, later, on the event-loop thread. False
    /// when it could not start.
    fn save_pdf(&self, _path: &std::path::Path, _options: crate::print::PdfOptions, _done: Box<dyn FnOnce(bool)>) -> bool {
        false
    }
    /// Id that this view's gesture messages carry (user tabs of both engines).
    fn view_id(&self) -> Option<u64> {
        None
    }
    /// Ad and tracker requests dropped on the current page (Chromium tabs only).
    fn blocked(&self) -> u32 {
        0
    }
    /// The link under the mouse, cleaned (see `hover::clean`); `None` when there is none.
    fn hover_url(&self) -> Option<String> {
        None
    }
    /// True when there is a page to go back to. Engines that cannot tell say yes.
    fn can_go_back(&self) -> bool {
        true
    }
    /// True when there is a page to go forward to. Engines that cannot tell say yes.
    fn can_go_forward(&self) -> bool {
        true
    }
    /// True while the page makes sound (a muted page still counts).
    fn audible(&self) -> bool {
        false
    }
    /// True while the page is in a call (microphone or camera in use).
    fn in_call(&self) -> bool {
        false
    }
    /// True while the page holds text typed into a form that nothing has sent yet (Chromium only).
    fn form_dirty(&self) -> bool {
        false
    }
    /// Counts the edits the page has seen; it grows with every key or paste that may change text.
    fn form_edits(&self) -> u64 {
        0
    }
    /// True while the page is muted.
    fn muted(&self) -> bool {
        false
    }
    /// Turns password saving and autofill on or off (Chromium only).
    fn set_password_autofill(&self, _on: bool) {}
    /// Re-evaluates whether this view needs the network request filter attached (Chromium only).
    fn sync_request_filter(&self) {}
    /// Mutes or unmutes the page. Engines that cannot mute ignore it.
    fn set_muted(&self, _muted: bool) {}
    /// Calls `handler` each time this view takes the keyboard focus (Chromium only).
    fn on_focus(&self, _handler: Box<dyn Fn()>) {}
    /// Gives the keyboard focus back to the page (Chromium only).
    fn focus_page(&self) {}
    /// Servo's id for this tab's view, so Servo callbacks can find the tab.
    fn servo_id(&self) -> Option<servo::WebViewId> {
        None
    }
}
