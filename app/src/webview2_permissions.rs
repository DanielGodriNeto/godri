//! WebView2 permission requests (camera, location, clipboard and so on), from the page and from
//! its frames. What to do with each one is decided in `permissions.rs`.

use std::{cell::Cell, rc::Rc};

use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2PermissionRequestedEventArgs, ICoreWebView2PermissionRequestedEventArgs2, ICoreWebView2PermissionRequestedEventArgs3, ICoreWebView2_4, ICoreWebView2Frame3, COREWEBVIEW2_PERMISSION_KIND, COREWEBVIEW2_PERMISSION_STATE_ALLOW,
    COREWEBVIEW2_PERMISSION_STATE_DENY,
};
use webview2_com::{take_pwstr, FrameCreatedEventHandler, FramePermissionRequestedEventHandler, PermissionRequestedEventHandler};
use windows::core::{Interface, PWSTR};
use wry::WebViewExtWindows;

use crate::permissions::{classify, engine_may_save, may_be_a_frame, rule, Action, Asker, Decision, EngineRequest, Kind, Resolve};

/// A request that was denied and that the user should hear about.
pub enum Refused {
    Unknown,
    Frame,
}

/// Turns off saving in the engine profile. False when that failed, so the request must be denied.
fn unsaved(args: &ICoreWebView2PermissionRequestedEventArgs) -> bool {
    // SAFETY: the args belong to the running event.
    args.cast::<ICoreWebView2PermissionRequestedEventArgs3>().is_ok_and(|a| unsafe { a.SetSavesInProfile(false) }.is_ok())
}

fn deny(args: &ICoreWebView2PermissionRequestedEventArgs) {
    // SAFETY: the args belong to the running event.
    let _ = unsafe { args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY) };
    unsaved(args);
}

fn kind_of(args: &ICoreWebView2PermissionRequestedEventArgs) -> Option<i32> {
    let mut kind = COREWEBVIEW2_PERMISSION_KIND::default();
    // SAFETY: out-parameter read on the event args.
    unsafe { args.PermissionKind(&mut kind) }.ok().map(|()| kind.0)
}

fn text(read: impl FnOnce(*mut PWSTR) -> windows::core::Result<()>) -> Option<String> {
    let mut raw = PWSTR::null();
    read(&mut raw).ok()?;
    Some(take_pwstr(raw))
}

/// Answers a frame's request and keeps it from reaching the page's handler. If that cannot be
/// done the view goes blind: the page's handler then denies it too. True when it was denied.
fn frame_request(who: Asker, args: &ICoreWebView2PermissionRequestedEventArgs2, blind: &Cell<bool>) -> bool {
    // SAFETY: the args belong to the running event.
    if unsafe { args.SetHandled(true) }.is_err() {
        blind.set(true);
    }
    let Ok(args) = args.cast::<ICoreWebView2PermissionRequestedEventArgs>() else {
        blind.set(true);
        return true;
    };
    let follow = kind_of(&args).is_some_and(|raw| rule(who, classify(raw), true) == Action::FollowEngine);
    if !follow || (!engine_may_save(who, Action::FollowEngine) && !unsaved(&args)) {
        deny(&args);
        return true;
    }
    false
}

/// Denies every request of a view that has no business asking.
pub fn deny_permissions(view: &wry::WebView) -> bool {
    on_permission(view, Asker::Agent, |_, _, _, _| {}, |_| {})
}

/// Handles the permission requests of `view`, for the page and its frames. Call before the real
/// URL is loaded. `ask(uri, top_url, kind, resolve)` gets what the hub decides: the request is
/// denied first and held with a deferral, so one that is never resolved stays denied.
///
/// False when no handler could be registered: the view must not be used. A failure to watch
/// frames instead makes the view deny everything, since a frame could then pass for the page.
pub fn on_permission(view: &wry::WebView, who: Asker, ask: impl Fn(&str, &str, Kind, Resolve) + 'static, refused: impl Fn(Refused) + 'static) -> bool {
    let core = view.webview();
    let blind = Rc::new(Cell::new(false));
    // See `may_be_a_frame`.
    // ponytail: never reset, so it lasts for the whole tab; resetting per document needs proof
    // that frames restored by back/forward are announced again.
    let framed = Rc::new(Cell::new(false));
    let refused = Rc::new(refused);
    let (page_blind, page_framed, page_refused) = (blind.clone(), framed.clone(), refused.clone());
    let page = PermissionRequestedEventHandler::create(Box::new(move |core, args| {
        let Some(args) = args else { return Ok(()) };
        if page_blind.get() {
            deny(&args);
            return Ok(());
        }
        // SAFETY: out-parameter reads on the event args and its sender.
        let uri = text(|p| unsafe { args.Uri(p) });
        let top = core.and_then(|c| text(|p| unsafe { c.Source(p) }));
        let (Some(uri), Some(top), Some(raw)) = (uri, top, kind_of(&args)) else {
            deny(&args);
            page_refused(Refused::Unknown);
            return Ok(());
        };
        let request = classify(raw);
        let from_frame = may_be_a_frame(request, page_framed.get());
        match rule(who, request, from_frame) {
            Action::FollowEngine => {
                if !engine_may_save(who, Action::FollowEngine) && !unsaved(&args) {
                    deny(&args);
                }
            }
            Action::Deny => {
                deny(&args);
                if request == EngineRequest::Unknown {
                    page_refused(Refused::Unknown);
                } else if from_frame {
                    page_refused(Refused::Frame);
                }
            }
            Action::Ask(kind) => {
                // Godri's hub is the only memory: if WebView2 could cache the answer in the
                // profile, the request stays denied.
                let saves_nothing = unsaved(&args);
                // SAFETY: the args belong to this event; denying first keeps any failure denied.
                let _ = unsafe { args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY) };
                if !saves_nothing {
                    return Ok(());
                }
                // SAFETY: as above.
                let Ok(deferral) = (unsafe { args.GetDeferral() }) else { return Ok(()) };
                let resolve: Resolve = Box::new(move |decision| {
                    let state = if decision == Decision::Allow { COREWEBVIEW2_PERMISSION_STATE_ALLOW } else { COREWEBVIEW2_PERMISSION_STATE_DENY };
                    // SAFETY: the args and the deferral stay alive until Complete.
                    unsafe {
                        let _ = args.SetState(state);
                        let _ = deferral.Complete();
                    }
                });
                ask(&uri, &top, kind, resolve);
            }
        }
        Ok(())
    }));
    let mut token = 0i64;
    // SAFETY: the handlers are reference counted by WebView2 for the life of the view.
    if unsafe { core.add_PermissionRequested(&page, &mut token) }.is_err() {
        return false;
    }

    let frame_blind = blind.clone();
    let frames = FrameCreatedEventHandler::create(Box::new(move |_, args| {
        framed.set(true);
        let (blind_here, refused) = (frame_blind.clone(), refused.clone());
        let asked = FramePermissionRequestedEventHandler::create(Box::new(move |_, args| {
            match args {
                Some(args) => {
                    if frame_request(who, &args, &blind_here) {
                        refused(Refused::Frame);
                    }
                }
                None => blind_here.set(true),
            }
            Ok(())
        }));
        let mut token = 0i64;
        // SAFETY: plain calls on the objects this event carries.
        let watched = args.ok_or_else(windows::core::Error::empty).and_then(|a| unsafe { a.Frame()?.cast::<ICoreWebView2Frame3>()?.add_PermissionRequested(&asked, &mut token) });
        if watched.is_err() {
            frame_blind.set(true);
        }
        Ok(())
    }));
    // SAFETY: as above.
    let watching = core.cast::<ICoreWebView2_4>().and_then(|c| unsafe { c.add_FrameCreated(&frames, &mut token) });
    if watching.is_err() {
        blind.set(true);
    }
    true
}
