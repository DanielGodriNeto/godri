//! Builds a rendering engine for a tab.

use std::cell::{Cell, RefCell};
#[cfg(feature = "servo")]
use std::cell::OnceCell;
use std::rc::Rc;
use std::sync::Arc;

use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Environment;
use winit::event_loop::EventLoopProxy;
use winit::window::Window;

use crate::blocker::Blocker;
use crate::chromium_engine::{allows_warm, ChromiumEngine, WarmView};
use crate::downloads::Downloads;
#[cfg(feature = "servo")]
use crate::event_scope;
use crate::engine::{Bounds, Engine, EngineKind};
use crate::gesture::ViewRole;
#[cfg(feature = "servo")]
use crate::servo_engine::{ServoEngine, ServoHost};
use crate::site_prefs::SitePrefs;
use crate::UserEvent;

/// The Servo host, built the first time a Servo tab needs it (about 330 ms the app does not
/// pay at start when the first page is a Chromium or internal one).
#[cfg(feature = "servo")]
pub struct ServoSlot {
    host: OnceCell<Rc<ServoHost>>,
    window: Rc<Window>,
    proxy: EventLoopProxy<UserEvent>,
    blocker: Arc<Blocker>,
    sites: Rc<RefCell<SitePrefs>>,
    https_only: Rc<Cell<bool>>,
}

#[cfg(not(feature = "servo"))]
pub struct ServoSlot;

#[cfg(feature = "servo")]
impl ServoSlot {
    pub fn new(
        window: Rc<Window>,
        proxy: EventLoopProxy<UserEvent>,
        blocker: Arc<Blocker>,
        sites: Rc<RefCell<SitePrefs>>,
        https_only: Rc<Cell<bool>>,
    ) -> Self {
        Self { host: OnceCell::new(), window, proxy, blocker, sites, https_only }
    }

    /// The host if it was already built.
    pub fn get(&self) -> Option<&Rc<ServoHost>> {
        self.host.get()
    }

    /// True once the Servo host has been initialized.
    pub fn is_warm(&self) -> bool {
        self.host.get().is_some()
    }

    /// Pre-warms the hidden Servo host on idle without stealing focus or delaying startup.
    /// Returns `true` if a new host was initialized, `false` if already warm or outside an event callback.
    pub fn prewarm(&self, bounds: Bounds) -> bool {
        if let Some(host) = self.host.get() {
            host.prewarm_blank();
            return false;
        }
        let Some(host) = self.ensure(bounds) else { return false };
        host.prewarm_blank();
        true
    }

    /// The host, built now if needed. `None` when it must be built outside an event callback.
    pub fn ensure(&self, bounds: Bounds) -> Option<Rc<ServoHost>> {
        if let Some(host) = self.host.get() {
            return Some(host.clone());
        }
        let _span = crate::startup_trace::span("ServoSlot::ensure(new)");
        let host = event_scope::with(|el| ServoHost::new(el, &self.window, bounds, self.proxy.clone(), self.blocker.clone(), self.sites.clone(), self.https_only.clone()))?;
        host.window.set_visible(false);
        let _ = self.host.set(host.clone());
        Some(host)
    }
}

#[cfg(not(feature = "servo"))]
impl ServoSlot {
    pub fn new(
        _window: Rc<Window>,
        _proxy: EventLoopProxy<UserEvent>,
        _blocker: Arc<Blocker>,
        _sites: Rc<RefCell<SitePrefs>>,
        _https_only: Rc<Cell<bool>>,
    ) -> Self {
        Self
    }

    /// No Servo engine in this build: nothing to prewarm and nothing to get.
    pub fn prewarm(&self, _bounds: Bounds) -> bool {
        false
    }

    /// True once the Servo host has been initialized.
    pub fn is_warm(&self) -> bool {
        false
    }
}

pub struct EngineFactory {
    pub window: Rc<Window>,
    pub servo: ServoSlot,
    pub proxy: EventLoopProxy<UserEvent>,
    /// Where new Chromium views are placed until the UI reports a layout.
    pub bounds: Cell<Bounds>,
    /// The user's gesture setting. Kept in Rust only; pages cannot reach it.
    pub gestures: Cell<bool>,
    /// The user's two-button (rocker) gesture setting, kept in Rust only like `gestures`.
    pub rocker: Cell<bool>,
    /// The user's "save and fill passwords" setting; only user tabs ever get it.
    pub passwords: Cell<bool>,
    /// The user's "only HTTPS" setting; shared with the navigation handlers of normal tabs.
    pub https_only: Rc<Cell<bool>>,
    pub downloads: Rc<RefCell<Downloads>>,
    /// Drops ad and tracker requests in normal Chromium tabs.
    pub blocker: Arc<Blocker>,
    /// Per-site preferences (zoom, images, scripts); the model changes them, the tabs read them.
    pub sites: Rc<RefCell<SitePrefs>>,
    /// Remembered site permissions and the prompts waiting for the user.
    pub permissions: crate::permissions::Shared,
    /// Shared WebView2 environment (skips re-creating the environment per tab).
    pub env: RefCell<Option<ICoreWebView2Environment>>,
    /// Strictly isolated warm view for `ViewRole::Tab` only; Private and Agent tabs never touch it.
    pub warm: RefCell<Option<WarmView>>,
    /// Deduplicates queued `UserEvent::PrewarmWebView` requests while one is already in flight.
    pub prewarm_queued: Cell<bool>,
}

impl EngineFactory {
    /// Stores the shared WebView2 environment if none has been cached yet.
    pub fn set_shared_env(&self, env: Option<ICoreWebView2Environment>) {
        if let Some(env) = env {
            let mut slot = self.env.borrow_mut();
            if slot.is_none() {
                *slot = Some(env);
            }
        }
    }

    pub fn has_shared_env(&self) -> bool {
        self.env.borrow().is_some()
    }

    pub fn prewarm_servo(&self) -> bool {
        self.servo.prewarm(self.bounds.get())
    }

    pub fn has_servo(&self) -> bool {
        self.servo.is_warm()
    }

    /// Queues `UserEvent::PrewarmWebView` on idle unless a warm view is already
    /// waiting or a prewarm request is already queued.
    pub fn request_prewarm(&self) {
        if self.warm.borrow().is_some() || self.prewarm_queued.get() {
            return;
        }
        self.prewarm_queued.set(true);
        let _ = self.proxy.send_event(UserEvent::PrewarmWebView);
    }

    /// Pre-warms one hidden `ViewRole::Tab` WebView2 if none is waiting yet.
    pub fn prewarm(&self) {
        self.prewarm_queued.set(false);
        if self.warm.borrow().is_some() {
            return;
        }
        let env = self.env.borrow().clone();
        if let Ok(view) = ChromiumEngine::prewarm(
            &self.window,
            env.as_ref(),
            self.bounds.get(),
            self.proxy.clone(),
            self.downloads.clone(),
            self.blocker.clone(),
            self.sites.clone(),
            self.passwords.get(),
            self.https_only.clone(),
            self.permissions.clone(),
        ) {
            if self.env.borrow().is_none() {
                self.set_shared_env(crate::chromium_engine::shared_environment(None));
            }
            *self.warm.borrow_mut() = Some(view);
        }
    }

    pub fn has_warm(&self) -> bool {
        self.warm.borrow().is_some()
    }

    pub fn clear_warm(&self) {
        self.prewarm_queued.set(false);
        if let Some(warm) = self.warm.borrow_mut().take() {
            warm.destroy();
        }
    }

    /// New engine on `url`; `cookies` (Set-Cookie strings) are installed first.
    /// `role` decides the view's powers: agent views ask the human before
    /// downloads, and only normal tabs get mouse gestures.
    /// An error (WebView2 missing or out of resources) is returned, never a panic.
    pub fn create(&self, kind: EngineKind, url: &str, cookies: &[String], role: ViewRole) -> wry::Result<Box<dyn Engine>> {
        match kind {
            EngineKind::Servo => {
                #[cfg(feature = "servo")]
                {
                    match self.servo.ensure(self.bounds.get()) {
                        Some(host) => Ok(Box::new(ServoEngine::new(host, url, cookies, self.https_only.clone()))),
                        // No event callback to build Servo in: the page opens in Chromium instead.
                        None => self.create(EngineKind::Chromium, url, cookies, role),
                    }
                }
                #[cfg(not(feature = "servo"))]
                {
                    self.create(EngineKind::Chromium, url, cookies, role)
                }
            }
            EngineKind::Chromium => {
                if allows_warm(role) {
                    // Drop the RefCell guard before `request_prewarm` borrows `warm` again.
                    let warm = self.warm.borrow_mut().take();
                    if let Some(warm) = warm {
                        if let Ok(engine) = ChromiumEngine::claim_warm(warm, url, cookies, self.bounds.get(), self.passwords.get()) {
                            self.request_prewarm();
                            return Ok(Box::new(engine));
                        }
                    }
                }
                if self.env.borrow().is_none() {
                    self.set_shared_env(crate::chromium_engine::shared_environment(None));
                }
                let env = self.env.borrow().clone();
                let engine = ChromiumEngine::new(
                    &self.window,
                    env.as_ref(),
                    url,
                    cookies,
                    self.bounds.get(),
                    self.proxy.clone(),
                    self.downloads.clone(),
                    role,
                    self.blocker.clone(),
                    self.sites.clone(),
                    self.passwords.get(),
                    self.https_only.clone(),
                    self.permissions.clone(),
                )?;
                if allows_warm(role) {
                    self.request_prewarm();
                }
                Ok(Box::new(engine))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warm_pool_allows_only_normal_user_tabs() {
        assert!(allows_warm(ViewRole::Tab));
        assert!(!allows_warm(ViewRole::Private));
        assert!(!allows_warm(ViewRole::Agent));
        assert!(!allows_warm(ViewRole::Panel));
    }
}
