//! Mouse gestures: hold the right button, drag, release.
//! In Chromium tabs a script injected into every page reduces the drag to a
//! string of directions (`L`, `R`, `U`, `D`) and posts it with a per-view
//! nonce. Servo has no page-to-browser message channel, so `ServoHost` tracks
//! the same right-button drag natively from winit's mouse events using
//! `Tracker`. This module builds the script/state machine and turns the
//! strokes into an action.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// What a finished drag asks the browser to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gesture {
    Back,
    Forward,
    NewTab,
    CloseTab,
    Reload,
    NextTab,
    PrevTab,
    ZoomIn,
    ZoomOut,
}

const MAX_STROKES: usize = 4;
const MESSAGE_PREFIX: &str = "tg";

impl Gesture {
    /// The name stored in `settings.json`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Back => "back",
            Self::Forward => "forward",
            Self::NewTab => "new-tab",
            Self::CloseTab => "close-tab",
            Self::Reload => "reload",
            Self::NextTab => "next-tab",
            Self::PrevTab => "prev-tab",
            Self::ZoomIn => "zoom-in",
            Self::ZoomOut => "zoom-out",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        [
            Self::Back,
            Self::Forward,
            Self::NewTab,
            Self::CloseTab,
            Self::Reload,
            Self::NextTab,
            Self::PrevTab,
            Self::ZoomIn,
            Self::ZoomOut,
        ]
        .into_iter()
        .find(|g| g.name() == name)
    }
}

/// What a pattern does when the user has not chosen: left = back, right = forward,
/// up = new tab, down then right = close tab. Trackpad three-finger left/right switch tabs,
/// up/down open/close a tab, pinch zooms, and the other patterns do nothing.
pub fn default_action(strokes: &str) -> Option<Gesture> {
    match strokes {
        "L" => Some(Gesture::Back),
        "R" => Some(Gesture::Forward),
        "U" => Some(Gesture::NewTab),
        "DR" => Some(Gesture::CloseTab),
        "2L" => Some(Gesture::Back),
        "2R" => Some(Gesture::Forward),
        "3L" => Some(Gesture::NextTab),
        "3R" => Some(Gesture::PrevTab),
        "3U" => Some(Gesture::NewTab),
        "3D" => Some(Gesture::CloseTab),
        "pinch-out" => Some(Gesture::ZoomIn),
        "pinch-in" => Some(Gesture::ZoomOut),
        _ => None,
    }
}

/// Reads a page message `tg:<nonce>:<strokes>`; `None` unless the nonce
/// matches and the strokes are one to four of `L`, `R`, `U`, `D`.
pub fn from_message<'a>(nonce: &str, body: &'a str) -> Option<&'a str> {
    let mut parts = body.splitn(3, ':');
    let (prefix, given, strokes) = (parts.next()?, parts.next()?, parts.next()?);
    let valid = prefix == MESSAGE_PREFIX
        && given == nonce
        && strokes.len() <= MAX_STROKES
        && !strokes.is_empty()
        && strokes.chars().all(|c| "LRUD".contains(c));
    valid.then_some(strokes)
}

const ROCKER_PREFIX: &str = "rk";

/// Reads a two-button (rocker) message `rk:<nonce>:<back|forward>`; `None` unless the nonce
/// matches and the action is one of the two fixed directions. Rocker gestures are not part of
/// `gestureMap`: holding one button and clicking the other always means back/forward.
pub fn from_rocker_message(nonce: &str, body: &str) -> Option<Gesture> {
    let mut parts = body.splitn(3, ':');
    let (prefix, given, action) = (parts.next()?, parts.next()?, parts.next()?);
    if prefix != ROCKER_PREFIX || given != nonce {
        return None;
    }
    match action {
        "back" => Some(Gesture::Back),
        "forward" => Some(Gesture::Forward),
        _ => None,
    }
}

/// Smallest movement, in logical pixels, that counts as a direction step (matches the page script).
const MIN_STEP: f64 = 30.0;

/// Reduces a drag path (screen pixels) to up to four direction changes, like the page script does:
/// a step is ignored while it stays under `MIN_STEP`; the dominant axis picks `L`/`R`/`U`/`D`.
pub fn strokes_from_points(points: &[(f64, f64)]) -> String {
    let mut out = String::new();
    let Some(&(ax0, ay0)) = points.first() else { return out };
    let (mut ax, mut ay) = (ax0, ay0);
    for &(x, y) in &points[1..] {
        let (dx, dy) = (x - ax, y - ay);
        if dx.abs().max(dy.abs()) < MIN_STEP {
            continue;
        }
        let d = if dx.abs() > dy.abs() {
            if dx > 0.0 { 'R' } else { 'L' }
        } else if dy > 0.0 {
            'D'
        } else {
            'U'
        };
        if out.chars().last() != Some(d) {
            out.push(d);
        }
        ax = x;
        ay = y;
    }
    out
}

/// Native gesture state for one Servo host: right-button press, drag and release, plus the
/// two-button rocker (right held + left click = back, left held + right click = forward).
#[derive(Default)]
pub struct Tracker {
    points: Option<Vec<(f64, f64)>>,
    left_down: bool,
    right_down: bool,
}

impl Tracker {
    /// Right button went down at `pos`. When the left button is already held this is a rocker
    /// forward and any drag is cancelled. Returns the rocker action, if any.
    pub fn press_right(&mut self, pos: (f64, f64)) -> Option<Gesture> {
        self.right_down = true;
        if self.left_down {
            self.points = None;
            return Some(Gesture::Forward);
        }
        self.points = Some(vec![pos]);
        None
    }

    /// Left button went down. When the right button is already held this is a rocker back and
    /// the pending right drag is cancelled. Returns the rocker action, if any.
    pub fn press_left(&mut self) -> Option<Gesture> {
        self.left_down = true;
        if self.right_down {
            self.points = None;
            return Some(Gesture::Back);
        }
        None
    }

    pub fn release_left(&mut self) {
        self.left_down = false;
    }

    pub fn motion(&mut self, pos: (f64, f64)) {
        if let Some(points) = &mut self.points {
            points.push(pos);
        }
    }

    pub fn cancel(&mut self) {
        self.points = None;
    }

    /// Finishes the drag at `pos`: a valid pattern (one to four strokes), or `None` when the
    /// right button was not down, the click was a rocker, or the drag was too small / too long.
    pub fn release_right(&mut self, pos: (f64, f64)) -> Option<String> {
        self.right_down = false;
        let mut points = self.points.take()?;
        points.push(pos);
        let strokes = strokes_from_points(&points);
        (strokes.len() <= MAX_STROKES && !strokes.is_empty()).then_some(strokes)
    }
}

/// A new unguessable-enough value for one view; the page script holds it in a closure.
pub fn new_nonce() -> String {
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u32(std::process::id());
    format!("{:016x}", hasher.finish())
}

/// What a Chromium view is for. Only a normal tab runs the gesture script.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewRole {
    Tab,
    Agent,
    Panel,
    /// A private tab: a normal tab on an in-memory WebView2 profile, with no autofill.
    Private,
}

impl ViewRole {
    /// The user's own tab, normal or private: it gets gestures, the blocker, HTTPS-only and the
    /// page menu. Agent tabs and web panels get none of that.
    pub fn is_user_tab(self) -> bool {
        matches!(self, Self::Tab | Self::Private)
    }

    /// Agent tabs and web panels get no script and no IPC handler at all.
    pub fn has_gestures(self) -> bool {
        self.is_user_tab()
    }

    /// Password saving and autofill only in the user's normal tabs, and only when the user
    /// wants it. Agent tabs, web panels and private tabs never get it.
    pub fn autofill(self, wanted: bool) -> bool {
        self == Self::Tab && wanted
    }

    /// The view runs on a WebView2 InPrivate profile: cookies, cache, storage and downloads
    /// history live in memory and go away with the last private view.
    pub fn in_private_profile(self) -> bool {
        self == Self::Private
    }
}

/// A process-unique id for one view; the IPC handler reports it as the sender.
pub fn new_view_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Fewest time between two gesture-opened tabs.
pub const NEW_TAB_GAP: Duration = Duration::from_millis(500);

/// Rust-side checks on a gesture message that already passed the nonce.
#[derive(Default)]
pub struct Gate {
    last_new_tab: Option<Instant>,
}

impl Gate {
    /// True when the gesture may run: the setting is on, the sender is the
    /// active tab's view, and new tabs are not coming faster than `NEW_TAB_GAP`.
    pub fn admit(&mut self, on: bool, sender: u64, active: Option<u64>, gesture: Gesture, now: Instant) -> bool {
        if !on || active != Some(sender) {
            return false;
        }
        if gesture != Gesture::NewTab {
            return true;
        }
        if self.last_new_tab.is_some_and(|t| now.duration_since(t) < NEW_TAB_GAP) {
            return false;
        }
        self.last_new_tab = Some(now);
        true
    }
}

/// The script to inject into every frame of a normal tab. It ignores
/// events the page made up (`isTrusted`); the on/off setting lives in Rust.
/// WebView2 runs it in iframes too, but only the top frame's postMessage reaches the host
/// IPC. A frame sends a nonce-hashed message to the top frame, whose listener verifies it,
/// stops page listeners from seeing it and forwards the usual `tg:`/`rk:` message.
pub fn script(nonce: &str) -> String {
    r#"(function(){
if(!window.ipc)return;
var S="__NONCE__",top=window.top===window,post=window.ipc.postMessage.bind(window.ipc),tp=null,MIN=30,pts=null,eat=false,L=false,R=false;
if(!top){var t=window.top,f=t.postMessage;if(typeof f==="function")tp=function(m){try{f.call(t,m,"*");}catch(e){}};}
function hx(x){var a=2166136261,b=2654435769;for(var i=0;i<x.length;i++){var c=x.charCodeAt(i);a=Math.imul(a^c,16777619)>>>0;b=Math.imul(b^c,2246822519)>>>0;}return("00000000"+a.toString(16)).slice(-8)+("00000000"+b.toString(16)).slice(-8);}
function send(kind,body){if(top){post(kind+":"+S+":"+body);}else if(tp){tp("x"+kind+":"+body+":"+hx(S+":"+kind+":"+body));}}
if(top){window.addEventListener("message",function(e){if(!e.source||e.source===window)return;var d=e.data;if(typeof d!=="string"||d.length>64)return;var p=d.split(":");if(p.length!==3)return;var k=null;if(p[0]==="xtg"&&/^[LRUD]{1,4}$/.test(p[1]))k="tg";else if(p[0]==="xrk"&&(p[1]==="back"||p[1]==="forward"))k="rk";else return;if(p[2]!==hx(S+":"+k+":"+p[1]))return;e.stopImmediatePropagation();post(k+":"+S+":"+p[1]);},true);}
function strokes(p){var out="",ax=p[0][0],ay=p[0][1];
for(var i=1;i<p.length;i++){var dx=p[i][0]-ax,dy=p[i][1]-ay;
if(Math.max(Math.abs(dx),Math.abs(dy))<MIN)continue;
var d=Math.abs(dx)>Math.abs(dy)?(dx>0?"R":"L"):(dy>0?"D":"U");
if(out.charAt(out.length-1)!==d)out+=d;ax=p[i][0];ay=p[i][1];}
return out;}
function rocker(back){eat=true;pts=null;send("rk",back?"back":"forward");}
window.addEventListener("mousedown",function(e){if(!e.isTrusted)return;eat=false;
if(e.button===0){L=true;if(R){rocker(true);return;}pts=null;return;}
if(e.button===2){R=true;if(L){rocker(false);return;}pts=[[e.clientX,e.clientY]];return;}
pts=null;},true);
window.addEventListener("mousemove",function(e){if(!e.isTrusted||!pts)return;if(!(e.buttons&2)){pts=null;return;}pts.push([e.clientX,e.clientY]);},true);
window.addEventListener("mouseup",function(e){if(!e.isTrusted)return;
if(e.button===0){L=false;return;}
if(e.button!==2)return;R=false;if(!pts)return;var s=strokes(pts);pts=null;
if(s&&s.length<=4){eat=true;send("tg",s);}},true);
window.addEventListener("contextmenu",function(e){if(eat){eat=false;e.preventDefault();e.stopPropagation();}},true);
window.addEventListener("blur",function(){pts=null;L=false;R=false;});
})();"#
        .replace("__NONCE__", nonce)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_patterns_keep_the_original_actions() {
        assert_eq!(default_action("L"), Some(Gesture::Back));
        assert_eq!(default_action("R"), Some(Gesture::Forward));
        assert_eq!(default_action("U"), Some(Gesture::NewTab));
        assert_eq!(default_action("DR"), Some(Gesture::CloseTab));
        for other in ["", "D", "RL", "DL", "UD", "DRD"] {
            assert_eq!(default_action(other), None, "{other}");
        }
    }

    #[test]
    fn names_round_trip() {
        for g in [Gesture::Back, Gesture::Forward, Gesture::NewTab, Gesture::CloseTab, Gesture::Reload] {
            assert_eq!(Gesture::from_name(g.name()), Some(g));
        }
        assert_eq!(Gesture::from_name("none"), None);
        assert_eq!(Gesture::from_name(""), None);
    }

    #[test]
    fn a_drag_path_becomes_direction_strokes() {
        assert_eq!(strokes_from_points(&[]), "");
        assert_eq!(strokes_from_points(&[(0.0, 0.0)]), "");
        assert_eq!(strokes_from_points(&[(0.0, 0.0), (10.0, 0.0)]), "", "under 30 px is ignored");
        assert_eq!(strokes_from_points(&[(0.0, 0.0), (50.0, 5.0)]), "R");
        assert_eq!(strokes_from_points(&[(0.0, 0.0), (-50.0, 5.0)]), "L");
        assert_eq!(strokes_from_points(&[(0.0, 0.0), (0.0, -50.0)]), "U");
        assert_eq!(strokes_from_points(&[(0.0, 0.0), (0.0, 50.0)]), "D");
        assert_eq!(strokes_from_points(&[(0.0, 0.0), (10.0, 40.0)]), "D", "vertical wins the tie");
        assert_eq!(strokes_from_points(&[(0.0, 0.0), (50.0, 0.0), (500.0, 2.0)]), "R", "same direction merges");
        assert_eq!(strokes_from_points(&[(0.0, 0.0), (0.0, 60.0), (60.0, 60.0)]), "DR");
        assert_eq!(strokes_from_points(&[(0.0, 0.0), (-60.0, 0.0), (-60.0, -60.0), (0.0, -60.0)]), "LUR");
    }

    #[test]
    fn the_tracker_needs_the_right_button_and_admits_one_to_four_strokes() {
        let mut t = Tracker::default();
        assert_eq!(t.release_right((100.0, 100.0)), None, "not pressed");
        t.motion((50.0, 0.0));
        t.press_right((100.0, 100.0));
        t.motion((150.0, 100.0));
        assert_eq!(t.release_right((160.0, 100.0)).as_deref(), Some("R"));
        assert_eq!(t.release_right((200.0, 100.0)), None, "release twice");
        t.press_right((0.0, 0.0));
        assert_eq!(t.release_right((5.0, 0.0)), None, "too small");
        t.press_right((0.0, 0.0));
        for (x, y) in [(50.0, 0.0), (50.0, 50.0), (0.0, 50.0), (0.0, 0.0), (50.0, 0.0)] {
            t.motion((x, y));
        }
        assert_eq!(t.release_right((50.0, 0.0)), None, "more than four strokes");
        t.press_right((0.0, 0.0));
        t.motion((50.0, 0.0));
        t.cancel();
        assert_eq!(t.release_right((100.0, 0.0)), None, "cancelled");
    }

    #[test]
    fn the_rocker_fires_on_the_second_button_and_cancels_the_drag() {
        let mut t = Tracker::default();
        // right held then left click = back, and the right drag is dropped
        assert_eq!(t.press_right((0.0, 0.0)), None);
        t.motion((100.0, 0.0));
        assert_eq!(t.press_left(), Some(Gesture::Back));
        assert_eq!(t.release_right((100.0, 0.0)), None, "rocker cancels the right drag");
        t.release_left();
        // left held then right click = forward
        assert_eq!(t.press_left(), None);
        assert_eq!(t.press_right((10.0, 0.0)), Some(Gesture::Forward));
        t.release_left();
        assert_eq!(t.release_right((10.0, 0.0)), None, "rocker release is not a drag");
        // plain left click and plain right drag still work
        assert_eq!(t.press_left(), None);
        t.release_left();
        assert_eq!(t.press_right((0.0, 0.0)), None);
        t.motion((80.0, 0.0));
        assert_eq!(t.release_right((80.0, 0.0)).as_deref(), Some("R"));
    }

    #[test]
    fn a_rocker_message_needs_the_nonce_and_a_known_direction() {
        assert_eq!(from_rocker_message("abc", "rk:abc:back"), Some(Gesture::Back));
        assert_eq!(from_rocker_message("abc", "rk:abc:forward"), Some(Gesture::Forward));
        assert_eq!(from_rocker_message("abc", "rk:xyz:back"), None);
        assert_eq!(from_rocker_message("abc", "tg:abc:L"), None);
        assert_eq!(from_rocker_message("abc", "rk::back"), None);
        assert_eq!(from_rocker_message("abc", "rk:abc:reload"), None);
        assert_eq!(from_rocker_message("abc", "rk:abc:back:extra"), None);
        assert_eq!(from_rocker_message("abc", "rk:abc"), None);
    }

    #[test]
    fn a_message_needs_the_nonce() {
        assert_eq!(from_message("abc", "tg:abc:L"), Some("L"));
        assert_eq!(from_message("abc", "tg:abc:DR"), Some("DR"));
        assert_eq!(from_message("abc", "tg:xyz:L"), None);
        assert_eq!(from_message("abc", "tg::L"), None);
        assert_eq!(from_message("abc", "other:abc:L"), None);
        assert_eq!(from_message("abc", "tg:abc"), None);
        assert_eq!(from_message("abc", "tg:abc:LRUDL"), None);
        assert_eq!(from_message("abc", "tg:abc:l"), None);
        assert_eq!(from_message("abc", "tg:abc:"), None);
    }

    #[test]
    fn nonces_differ_per_view() {
        let (a, b) = (new_nonce(), new_nonce());
        assert_eq!(a.len(), 16);
        assert_ne!(a, b);
    }

    #[test]
    fn the_script_carries_the_nonce_and_checks_trust() {
        let s = script("deadbeef");
        assert!(s.contains("\"deadbeef\""));
        assert!(!s.contains("__NONCE__"));
        assert!(!s.contains("__tgOn"));
        for event in ["mousedown", "mousemove", "mouseup"] {
            let line = s.lines().find(|l| l.contains(&format!("addEventListener(\"{event}\""))).unwrap();
            assert!(line.contains("!e.isTrusted"), "{event}");
        }
    }

    #[test]
    fn the_script_runs_in_iframes_and_sends_rocker_messages() {
        let s = script("deadbeef");
        assert!(!s.contains("window.top!==window"), "frames must not bail out");
        assert!(s.contains("if(!window.ipc)return;"), "still needs the IPC channel");
        assert!(s.contains("function send(kind,body)"));
        assert!(s.contains("\"xtg\"") && s.contains("\"xrk\""), "relay tags for framed messages");
        assert!(s.contains("e.source===window"), "top relay only accepts child frames");
        assert!(s.contains("stopImmediatePropagation()"), "page listeners never see a valid relay");
        assert!(s.contains("p[2]!==hx(S+\":\"+k+\":\"+p[1])"), "relay checks the nonce hash");
        assert!(!s.contains("tp(\"tg:\"") && !s.contains("tp(\"rk:\""), "the nonce never crosses postMessage");
        assert!(s.contains("rocker(true)") && s.contains("rocker(false)"));
        assert_eq!(s.matches("!e.isTrusted").count(), 3, "mousedown, mousemove and mouseup");
        assert!(s.contains("addEventListener(\"blur\""));
    }

    #[test]
    fn only_normal_tabs_get_a_handler() {
        assert!(ViewRole::Tab.has_gestures());
        assert!(!ViewRole::Agent.has_gestures());
        assert!(!ViewRole::Panel.has_gestures());
        assert!(ViewRole::Private.has_gestures(), "a private tab is still the user's tab");
    }

    #[test]
    fn only_the_private_role_gets_the_in_memory_profile_and_no_autofill() {
        assert!(ViewRole::Private.in_private_profile());
        for role in [ViewRole::Tab, ViewRole::Agent, ViewRole::Panel] {
            assert!(!role.in_private_profile());
        }
        assert!(!ViewRole::Private.autofill(true));
    }

    #[test]
    fn autofill_is_for_user_tabs_that_want_it() {
        assert!(ViewRole::Tab.autofill(true));
        assert!(!ViewRole::Tab.autofill(false));
        assert!(!ViewRole::Agent.autofill(true));
        assert!(!ViewRole::Panel.autofill(true));
    }

    #[test]
    fn view_ids_differ() {
        assert_ne!(new_view_id(), new_view_id());
    }

    #[test]
    fn the_active_tabs_view_may_gesture() {
        let mut gate = Gate::default();
        let now = Instant::now();
        assert!(gate.admit(true, 7, Some(7), Gesture::Back, now));
        assert!(gate.admit(true, 7, Some(7), Gesture::CloseTab, now));
    }

    #[test]
    fn other_senders_are_dropped() {
        let mut gate = Gate::default();
        let now = Instant::now();
        assert!(!gate.admit(true, 8, Some(7), Gesture::CloseTab, now));
        assert!(!gate.admit(true, 8, None, Gesture::Back, now));
    }

    #[test]
    fn a_disabled_setting_drops_everything() {
        let mut gate = Gate::default();
        let now = Instant::now();
        for g in [Gesture::Back, Gesture::Forward, Gesture::NewTab, Gesture::CloseTab, Gesture::Reload] {
            assert!(!gate.admit(false, 7, Some(7), g, now));
        }
    }

    #[test]
    fn new_tabs_are_rate_limited() {
        let mut gate = Gate::default();
        let t0 = Instant::now();
        assert!(gate.admit(true, 7, Some(7), Gesture::NewTab, t0));
        assert!(!gate.admit(true, 7, Some(7), Gesture::NewTab, t0 + Duration::from_millis(100)));
        assert!(gate.admit(true, 7, Some(7), Gesture::Back, t0 + Duration::from_millis(100)));
        assert!(gate.admit(true, 7, Some(7), Gesture::NewTab, t0 + NEW_TAB_GAP));
    }
}
