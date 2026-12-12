//! Mouse gestures in Chromium tabs: hold the right button, drag, release.
//! A script injected into every page reduces the drag to a string of
//! directions (`L`, `R`, `U`, `D`) and posts it with a per-view nonce; this
//! module builds the script and turns the message into an action. Servo views
//! cannot run injected scripts, so gestures work in Chromium tabs only.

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
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Back, Self::Forward, Self::NewTab, Self::CloseTab, Self::Reload].into_iter().find(|g| g.name() == name)
    }
}

/// What a pattern does when the user has not chosen: left = back, right = forward,
/// up = new tab, down then right = close tab. The other patterns do nothing.
pub fn default_action(strokes: &str) -> Option<Gesture> {
    match strokes {
        "L" => Some(Gesture::Back),
        "R" => Some(Gesture::Forward),
        "U" => Some(Gesture::NewTab),
        "DR" => Some(Gesture::CloseTab),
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

/// The script to inject into every document of a normal tab. It ignores
/// events the page made up (`isTrusted`); the on/off setting lives in Rust.
pub fn script(nonce: &str) -> String {
    r#"(function(){
if(window.top!==window||!window.ipc)return;
var S="__NONCE__",post=window.ipc.postMessage.bind(window.ipc),MIN=30,pts=null,eat=false;
function strokes(p){var out="",ax=p[0][0],ay=p[0][1];
for(var i=1;i<p.length;i++){var dx=p[i][0]-ax,dy=p[i][1]-ay;
if(Math.max(Math.abs(dx),Math.abs(dy))<MIN)continue;
var d=Math.abs(dx)>Math.abs(dy)?(dx>0?"R":"L"):(dy>0?"D":"U");
if(out.charAt(out.length-1)!==d)out+=d;ax=p[i][0];ay=p[i][1];}
return out;}
window.addEventListener("mousedown",function(e){if(!e.isTrusted)return;eat=false;pts=e.button===2?[[e.clientX,e.clientY]]:null;},true);
window.addEventListener("mousemove",function(e){if(!e.isTrusted||!pts)return;if(!(e.buttons&2)){pts=null;return;}pts.push([e.clientX,e.clientY]);},true);
window.addEventListener("mouseup",function(e){if(!e.isTrusted||e.button!==2||!pts)return;var s=strokes(pts);pts=null;
if(s&&s.length<=4){eat=true;post("tg:"+S+":"+s);}},true);
window.addEventListener("contextmenu",function(e){if(eat){eat=false;e.preventDefault();e.stopPropagation();}},true);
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
