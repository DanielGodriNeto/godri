//! Per-site permissions (camera, microphone, location, notifications, clipboard): the pure rules
//! and the remembered decisions. The default is to ask, and nothing is ever granted without the
//! user's answer. The WebView2 event handler lives in `webview2_ext`; the prompt in the UI.
//!
//! Decisions are kept per origin (scheme + host + port) in `permissions.json` in the Godri data
//! folder, written atomically. A corrupt file counts as empty (and is set aside, not deleted).
//! `file:` pages, extension pages and anything that is not plain http(s) get the strictest rule:
//! refused without a prompt and never remembered.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::store;

pub(crate) const FILE: &str = "permissions.json";
/// Most origins with a remembered decision; a new origin is refused above this.
pub const MAX_ORIGINS: usize = 1000;
/// A prompt nobody answered within this time is denied.
pub const ASK_TTL: Duration = Duration::from_secs(45);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Camera,
    Microphone,
    Geolocation,
    Notifications,
    Clipboard,
}

impl Kind {
    pub fn key(self) -> &'static str {
        match self {
            Self::Camera => "camera",
            Self::Microphone => "microphone",
            Self::Geolocation => "geolocation",
            Self::Notifications => "notifications",
            Self::Clipboard => "clipboard",
        }
    }

    pub fn parse(key: &str) -> Option<Self> {
        [Self::Camera, Self::Microphone, Self::Geolocation, Self::Notifications, Self::Clipboard].into_iter().find(|k| k.key() == key)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Decision {
    Allow,
    Block,
}

impl Decision {
    fn key(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::Block => "block",
        }
    }

    fn parse(key: &str) -> Option<Self> {
        match key {
            "allow" => Some(Self::Allow),
            "block" => Some(Self::Block),
            _ => None,
        }
    }
}

/// The origin of `url` as the key for a decision: `scheme://host[:port]`, host lowercase, the
/// scheme's default port left out. `None` for anything that is not an http(s) origin with a host.
pub fn origin_key(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    let host = parsed.host_str()?.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    Some(match parsed.port() {
        Some(port) => format!("{}://{host}:{port}", parsed.scheme()),
        None => format!("{}://{host}", parsed.scheme()),
    })
}

/// What to do with one permission request.
#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    Allow,
    Block,
    /// Ask the user (and offer "remember").
    Ask,
    /// Deny with no prompt and nothing remembered: `file:`, extensions, opaque origins.
    Refuse,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Permissions {
    sites: BTreeMap<String, BTreeMap<Kind, Decision>>,
}

/// One remembered decision, as the settings page lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Entry {
    pub origin: String,
    pub kind: Kind,
    pub decision: Decision,
}

impl Permissions {
    /// Parses the file text; anything unreadable is empty, and invalid entries are dropped.
    pub fn parse(text: &str) -> Self {
        let Ok(raw) = serde_json::from_str::<BTreeMap<String, BTreeMap<String, String>>>(text) else { return Self::default() };
        let mut sites = BTreeMap::new();
        for (origin, kinds) in raw.into_iter().take(MAX_ORIGINS) {
            // A stored key must already be a canonical origin, or it could never match a request.
            if origin_key(&origin).as_deref() != Some(origin.as_str()) {
                continue;
            }
            let kept: BTreeMap<Kind, Decision> = kinds.iter().filter_map(|(k, d)| Some((Kind::parse(k)?, Decision::parse(d)?))).collect();
            if !kept.is_empty() {
                sites.insert(origin, kept);
            }
        }
        Self { sites }
    }

    fn to_text(&self) -> String {
        let raw: BTreeMap<&str, BTreeMap<&str, &str>> = self.sites.iter().map(|(o, ks)| (o.as_str(), ks.iter().map(|(k, d)| (k.key(), d.key())).collect())).collect();
        serde_json::to_string(&raw).unwrap_or_else(|_| "{}".into())
    }

    /// What to do when the page at `page_url` asks for `kind`.
    pub fn decide(&self, page_url: &str, kind: Kind) -> Verdict {
        let Some(origin) = origin_key(page_url) else { return Verdict::Refuse };
        match self.sites.get(&origin).and_then(|kinds| kinds.get(&kind)) {
            Some(Decision::Allow) => Verdict::Allow,
            Some(Decision::Block) => Verdict::Block,
            None => Verdict::Ask,
        }
    }

    /// Remembers a decision. False when the origin is not storable or the list is full.
    pub fn remember(&mut self, origin: &str, kind: Kind, decision: Decision) -> bool {
        if origin_key(origin).as_deref() != Some(origin) {
            return false;
        }
        if !self.sites.contains_key(origin) && self.sites.len() >= MAX_ORIGINS {
            return false;
        }
        self.sites.entry(origin.to_string()).or_default().insert(kind, decision);
        true
    }

    /// Forgets one decision (back to asking). True when there was one.
    pub fn revoke(&mut self, origin: &str, kind: Kind) -> bool {
        let Some(kinds) = self.sites.get_mut(origin) else { return false };
        let removed = kinds.remove(&kind).is_some();
        if kinds.is_empty() {
            self.sites.remove(origin);
        }
        removed
    }

    /// Forgets everything about one origin.
    pub fn revoke_origin(&mut self, origin: &str) -> bool {
        self.sites.remove(origin).is_some()
    }

    pub fn clear(&mut self) {
        self.sites.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.sites.is_empty()
    }

    pub fn entries(&self) -> Vec<Entry> {
        self.sites.iter().flat_map(|(origin, kinds)| kinds.iter().map(|(kind, decision)| Entry { origin: origin.clone(), kind: *kind, decision: *decision })).collect()
    }
}

// ---- the file edge ----

pub fn load_from(file: &Path) -> Permissions {
    let Ok(text) = std::fs::read_to_string(file) else { return Permissions::default() };
    let parsed = Permissions::parse(&text);
    if parsed.is_empty() && !text.trim().is_empty() && serde_json::from_str::<BTreeMap<String, BTreeMap<String, String>>>(&text).is_err() {
        store::set_aside(file);
    }
    parsed
}

pub fn save_to(file: &Path, permissions: &Permissions) {
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = store::write_atomic(file, permissions.to_text().as_bytes());
}

pub fn file_path() -> Option<PathBuf> {
    store::path(FILE)
}

// ---- prompts waiting for an answer ----

/// A question shown to the user: which site wants what.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Prompt {
    pub id: u64,
    pub origin: String,
    pub kind: Kind,
    /// Whether "remember" is offered: only for http(s) origins.
    pub can_remember: bool,
}

/// The user's reply. The default, with no reply, is a refusal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Answer {
    pub allow: bool,
    pub remember: bool,
}

impl Default for Answer {
    fn default() -> Self {
        Self { allow: false, remember: false }
    }
}

/// A site (or proxy) asking for HTTP credentials: which origin, and whether it is the proxy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthPrompt {
    pub id: u64,
    pub origin: String,
    pub for_proxy: bool,
}

/// Finishes one deferred HTTP authentication request. `None` cancels it (no credentials).
pub type AuthResolve = Box<dyn FnOnce(Option<(String, String)>)>;

/// Prompts waiting for an answer, each with the engine's handle `T` (the deferred request).
#[derive(Debug)]
pub struct Pending<T> {
    next: u64,
    items: Vec<(Prompt, T, Instant)>,
}

impl<T> Default for Pending<T> {
    fn default() -> Self {
        Self { next: 1, items: Vec::new() }
    }
}

impl<T> Pending<T> {
    pub fn add(&mut self, origin: &str, kind: Kind, handle: T, now: Instant) -> Prompt {
        self.add_with(origin, kind, handle, now, true)
    }

    /// Like `add`; `can_remember` false offers no "remember" and never stores the answer.
    pub fn add_with(&mut self, origin: &str, kind: Kind, handle: T, now: Instant, can_remember: bool) -> Prompt {
        let prompt = Prompt { id: self.next, origin: origin.to_string(), kind, can_remember };
        self.next += 1;
        self.items.push((prompt.clone(), handle, now));
        prompt
    }

    /// Takes the prompt `id` out; `None` for an unknown or already answered one.
    pub fn take(&mut self, id: u64) -> Option<(Prompt, T)> {
        let at = self.items.iter().position(|(p, _, _)| p.id == id)?;
        let (prompt, handle, _) = self.items.remove(at);
        Some((prompt, handle))
    }

    /// Takes out every prompt whose handle matches `pred`.
    pub fn take_where(&mut self, pred: impl Fn(&T) -> bool) -> Vec<(Prompt, T)> {
        let (hit, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.items).into_iter().partition(|(_, h, _)| pred(h));
        self.items = rest;
        hit.into_iter().map(|(p, h, _)| (p, h)).collect()
    }

    /// Earliest prompt expiry (the caller denies those handles).
    pub fn next_expire(&self) -> Option<Instant> {
        self.items.iter().map(|(_, _, at)| *at + ASK_TTL).min()
    }

    /// Takes out every prompt older than `ttl`; the caller denies them.
    pub fn expire(&mut self, now: Instant, ttl: Duration) -> Vec<(Prompt, T)> {
        let (old, fresh): (Vec<_>, Vec<_>) = std::mem::take(&mut self.items).into_iter().partition(|(_, _, at)| now.duration_since(*at) >= ttl);
        self.items = fresh;
        old.into_iter().map(|(p, h, _)| (p, h)).collect()
    }

    /// Takes out all of them (a tab closed, the app is quitting); the caller denies them.
    pub fn drain(&mut self) -> Vec<(Prompt, T)> {
        std::mem::take(&mut self.items).into_iter().map(|(p, h, _)| (p, h)).collect()
    }

    pub fn first(&self) -> Option<&Prompt> {
        self.items.first().map(|(p, _, _)| p)
    }
}

/// HTTP authentication prompts waiting for the user; credentials are never stored.
struct AuthPending {
    next: u64,
    items: Vec<(AuthPrompt, u64, AuthResolve, Instant)>,
}

impl Default for AuthPending {
    fn default() -> Self {
        Self { next: 1, items: Vec::new() }
    }
}

impl AuthPending {
    fn add(&mut self, origin: &str, view_id: u64, for_proxy: bool, resolve: AuthResolve, now: Instant) -> AuthPrompt {
        let prompt = AuthPrompt { id: self.next, origin: origin.to_string(), for_proxy };
        self.next += 1;
        self.items.push((prompt.clone(), view_id, resolve, now));
        prompt
    }

    fn take(&mut self, id: u64) -> Option<AuthResolve> {
        let at = self.items.iter().position(|(p, _, _, _)| p.id == id)?;
        Some(self.items.remove(at).2)
    }

    fn take_view(&mut self, view_id: u64) -> Vec<AuthResolve> {
        let (hit, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.items).into_iter().partition(|(_, id, _, _)| *id == view_id);
        self.items = rest;
        hit.into_iter().map(|(_, _, resolve, _)| resolve).collect()
    }

    fn next_expire(&self) -> Option<Instant> {
        self.items.iter().map(|(_, _, _, at)| *at + ASK_TTL).min()
    }

    fn expire(&mut self, now: Instant) -> Vec<AuthResolve> {
        let (old, fresh): (Vec<_>, Vec<_>) = std::mem::take(&mut self.items).into_iter().partition(|(_, _, _, at)| now.duration_since(*at) >= ASK_TTL);
        self.items = fresh;
        old.into_iter().map(|(_, _, resolve, _)| resolve).collect()
    }

    fn drain(&mut self) -> Vec<AuthResolve> {
        std::mem::take(&mut self.items).into_iter().map(|(_, _, resolve, _)| resolve).collect()
    }

    fn first(&self) -> Option<&AuthPrompt> {
        self.items.first().map(|(p, _, _, _)| p)
    }
}

/// Applies the user's answer for `prompt`: remembers it when asked to, and returns the decision
/// for this one request.
pub fn apply_answer(store: &mut Permissions, prompt: &Prompt, answer: Answer) -> Decision {
    let decision = if answer.allow { Decision::Allow } else { Decision::Block };
    if answer.remember && prompt.can_remember {
        store.remember(&prompt.origin, prompt.kind, decision);
    }
    decision
}

// ---- the hub: store + waiting prompts ----

/// Who is asking. Only a user's own tab may raise a prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asker {
    Tab,
    /// A pinned web panel: honours remembered choices, never prompts (nothing to anchor a prompt to).
    Panel,
    /// An AI-agent tab: always refused, whatever is remembered.
    Agent,
    /// A private tab: asks every time, ignores what the normal profile remembered and
    /// remembers nothing.
    Private,
}

/// What `Hub::request` decided.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome<T> {
    /// Answer the request now; the handle comes back so the caller can finish it.
    Now(Decision, T),
    /// A prompt was queued and the handle is kept until the user answers.
    Asked(Prompt),
}

/// The remembered decisions and the prompts waiting for the user. `T` is the engine's handle on
/// the deferred request.
pub struct Hub<T> {
    store: Permissions,
    pending: Pending<(u64, T)>,
    auth: AuthPending,
    file: Option<PathBuf>,
}

impl<T> Hub<T> {
    pub fn new(store: Permissions, file: Option<PathBuf>) -> Self {
        Self { store, pending: Pending::default(), auth: AuthPending::default(), file }
    }

    /// Loads the store from the Godri data folder.
    pub fn open() -> Self {
        let file = file_path();
        let store = file.as_deref().map(load_from).unwrap_or_default();
        Self::new(store, file)
    }

    fn persist(&self) {
        if let Some(file) = &self.file {
            save_to(file, &self.store);
        }
    }

    /// A page asks for `kind`. Nothing is granted without a remembered "allow" or the user's yes.
    pub fn request(&mut self, who: Asker, view_id: u64, requesting_url: &str, kind: Kind, handle: T, now: Instant) -> Outcome<T> {
        if who == Asker::Agent {
            return Outcome::Now(Decision::Block, handle);
        }
        if who == Asker::Private {
            return self.request_private(view_id, requesting_url, kind, handle, now);
        }
        match self.store.decide(requesting_url, kind) {
            Verdict::Allow => Outcome::Now(Decision::Allow, handle),
            Verdict::Block | Verdict::Refuse => Outcome::Now(Decision::Block, handle),
            Verdict::Ask if who == Asker::Panel => Outcome::Now(Decision::Block, handle),
            Verdict::Ask => {
                let origin = origin_key(requesting_url).unwrap_or_default();
                Outcome::Asked(self.pending.add(&origin, kind, (view_id, handle), now))
            }
        }
    }

    fn request_private(&mut self, view_id: u64, requesting_url: &str, kind: Kind, handle: T, now: Instant) -> Outcome<T> {
        if self.store.decide(requesting_url, kind) == Verdict::Refuse {
            return Outcome::Now(Decision::Block, handle);
        }
        let origin = origin_key(requesting_url).unwrap_or_default();
        Outcome::Asked(self.pending.add_with(&origin, kind, (view_id, handle), now, false))
    }

    /// The user answered prompt `id`. `None` for an unknown or already answered prompt.
    pub fn answer(&mut self, id: u64, answer: Answer) -> Option<(Decision, T)> {
        let (prompt, (_, handle)) = self.pending.take(id)?;
        let before = self.store.clone();
        let decision = apply_answer(&mut self.store, &prompt, answer);
        if self.store != before {
            self.persist();
        }
        Some((decision, handle))
    }

    /// When the oldest waiting prompt expires.
    pub fn next_expire(&self) -> Option<Instant> {
        self.pending.next_expire()
    }

    /// Prompts nobody answered in time: the handles to deny.
    pub fn expire(&mut self, now: Instant) -> Vec<T> {
        self.pending.expire(now, ASK_TTL).into_iter().map(|(_, (_, h))| h).collect()
    }

    /// A view went away or left the page: the handles of its prompts, to deny.
    pub fn drop_view(&mut self, view_id: u64) -> Vec<T> {
        self.pending.take_where(|(id, _)| *id == view_id).into_iter().map(|(_, (_, h))| h).collect()
    }

    /// Everything still waiting (the app is quitting): the handles to deny.
    pub fn drain(&mut self) -> Vec<T> {
        self.pending.drain().into_iter().map(|(_, (_, h))| h).collect()
    }

    pub fn current_prompt(&self) -> Option<&Prompt> {
        self.pending.first()
    }

    /// A page asks for HTTP credentials. Non-http(s) origins are refused without a prompt.
    pub fn auth_request(&mut self, view_id: u64, url: &str, for_proxy: bool, resolve: AuthResolve, now: Instant) -> Option<AuthPrompt> {
        let Some(origin) = origin_key(url) else {
            resolve(None);
            return None;
        };
        Some(self.auth.add(&origin, view_id, for_proxy, resolve, now))
    }

    /// The user submitted credentials for auth prompt `id`. False for an unknown or already
    /// answered prompt; the caller's resolver runs with `Some((username, password))`.
    pub fn auth_answer(&mut self, id: u64, username: String, password: String) -> bool {
        match self.auth.take(id) {
            Some(resolve) => {
                resolve(Some((username, password)));
                true
            }
            None => false,
        }
    }

    /// The user dismissed auth prompt `id`; the caller's resolver runs with `None`.
    pub fn auth_cancel(&mut self, id: u64) -> bool {
        match self.auth.take(id) {
            Some(resolve) => {
                resolve(None);
                true
            }
            None => false,
        }
    }

    pub fn auth_next_expire(&self) -> Option<Instant> {
        self.auth.next_expire()
    }

    /// Unanswered auth prompts older than `ASK_TTL` are cancelled. Returns how many.
    pub fn auth_expire(&mut self, now: Instant) -> usize {
        let expired = self.auth.expire(now);
        let count = expired.len();
        for resolve in expired {
            resolve(None);
        }
        count
    }

    /// A view went away or left the page: cancels its auth prompts. Returns how many.
    pub fn auth_drop_view(&mut self, view_id: u64) -> usize {
        let dropped = self.auth.take_view(view_id);
        let count = dropped.len();
        for resolve in dropped {
            resolve(None);
        }
        count
    }

    /// Everything still waiting (the app is quitting): cancels them. Returns how many.
    pub fn auth_drain(&mut self) -> usize {
        let dropped = self.auth.drain();
        let count = dropped.len();
        for resolve in dropped {
            resolve(None);
        }
        count
    }

    pub fn auth_current_prompt(&self) -> Option<&AuthPrompt> {
        self.auth.first()
    }

    pub fn entries(&self) -> Vec<Entry> {
        self.store.entries()
    }

    /// Forgets one decision, or all of an origin's when `kind` is `None`.
    pub fn revoke(&mut self, origin: &str, kind: Option<Kind>) -> bool {
        let changed = match kind {
            Some(kind) => self.store.revoke(origin, kind),
            None => self.store.revoke_origin(origin),
        };
        if changed {
            self.persist();
        }
        changed
    }

    /// Forgets every remembered decision (the settings page's "revoke all").
    pub fn revoke_all(&mut self) -> bool {
        if self.store.is_empty() {
            return false;
        }
        self.store.clear();
        self.persist();
        true
    }
}

/// Finishes one deferred engine request with the given decision.
pub type Resolve = Box<dyn FnOnce(Decision)>;

/// The hub the engines and the model share (UI thread only).
pub type Shared = std::rc::Rc<std::cell::RefCell<Hub<Resolve>>>;

/// Denies every handle: used for expired prompts, closed views and the app quitting.
pub fn deny_all(handles: Vec<Resolve>) {
    for resolve in handles {
        resolve(Decision::Block);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_file(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("godri-perm-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("permissions.json")
    }

    #[test]
    fn prompt_serializes_with_the_names_the_ui_reads() {
        let prompt = Prompt { id: 3, origin: "https://a.com".into(), kind: Kind::Camera, can_remember: true };
        let json = serde_json::to_string(&prompt).unwrap();
        assert_eq!(json, r#"{"id":3,"origin":"https://a.com","kind":"camera","canRemember":true}"#);
    }

    #[test]
    fn origin_key_is_scheme_host_port_and_a_different_port_is_another_origin() {
        assert_eq!(origin_key("https://Example.com/a?b#c").as_deref(), Some("https://example.com"));
        assert_eq!(origin_key("https://example.com:443/x").as_deref(), Some("https://example.com"));
        assert_eq!(origin_key("https://example.com:8443/").as_deref(), Some("https://example.com:8443"));
        assert_ne!(origin_key("https://example.com/"), origin_key("https://example.com:8443/"));
        assert_ne!(origin_key("http://example.com/"), origin_key("https://example.com/"));
        assert_ne!(origin_key("https://a.example.com/"), origin_key("https://example.com/"));
        assert_eq!(origin_key("http://localhost:3000/").as_deref(), Some("http://localhost:3000"));
        assert_eq!(origin_key("http://[::1]:80/").as_deref(), Some("http://[::1]"));
    }

    #[test]
    fn only_web_origins_have_a_key() {
        for url in ["file:///C:/a.html", "chrome-extension://abc/page.html", "edge://settings", "about:blank", "data:text/html,hi", "godri://app/index.html", "not a url", ""] {
            assert_eq!(origin_key(url), None, "{url}");
        }
    }

    #[test]
    fn the_default_is_to_ask_and_unsafe_origins_are_refused_without_a_prompt() {
        let p = Permissions::default();
        assert_eq!(p.decide("https://example.com/", Kind::Camera), Verdict::Ask);
        assert_eq!(p.decide("file:///C:/a.html", Kind::Camera), Verdict::Refuse);
        assert_eq!(p.decide("chrome-extension://abc/x.html", Kind::Geolocation), Verdict::Refuse);
    }

    #[test]
    fn a_decision_is_per_origin_and_per_kind() {
        let mut p = Permissions::default();
        assert!(p.remember("https://example.com", Kind::Camera, Decision::Allow));
        assert!(p.remember("https://example.com", Kind::Microphone, Decision::Block));
        assert_eq!(p.decide("https://example.com/page", Kind::Camera), Verdict::Allow);
        assert_eq!(p.decide("https://example.com/page", Kind::Microphone), Verdict::Block);
        assert_eq!(p.decide("https://example.com/", Kind::Geolocation), Verdict::Ask);
        assert_eq!(p.decide("https://example.com:8443/", Kind::Camera), Verdict::Ask);
        assert_eq!(p.decide("http://example.com/", Kind::Camera), Verdict::Ask);
        assert_eq!(p.decide("https://other.com/", Kind::Camera), Verdict::Ask);
    }

    #[test]
    fn only_canonical_web_origins_can_be_remembered() {
        let mut p = Permissions::default();
        assert!(!p.remember("file:///C:/a.html", Kind::Camera, Decision::Allow));
        assert!(!p.remember("https://Example.com/path", Kind::Camera, Decision::Allow));
        assert!(!p.remember("https://example.com:443", Kind::Camera, Decision::Allow));
        assert!(p.is_empty());
    }

    #[test]
    fn revoking_returns_to_asking_and_drops_empty_origins() {
        let mut p = Permissions::default();
        p.remember("https://a.com", Kind::Camera, Decision::Allow);
        assert!(p.revoke("https://a.com", Kind::Camera));
        assert!(!p.revoke("https://a.com", Kind::Camera));
        assert!(p.is_empty());
        assert_eq!(p.decide("https://a.com/", Kind::Camera), Verdict::Ask);
    }

    #[test]
    fn a_corrupt_file_is_empty_and_kept_aside() {
        let file = temp_file("corrupt");
        std::fs::write(&file, "{ this is not json").unwrap();
        assert!(load_from(&file).is_empty());
        assert!(!file.exists());
        assert!(file.with_extension("json.corrupt").exists());
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn wrong_shapes_and_bad_entries_are_dropped_not_granted() {
        assert!(Permissions::parse("[]").is_empty());
        assert!(Permissions::parse("null").is_empty());
        assert!(Permissions::parse(r#"{"https://a.com": "allow"}"#).is_empty());
        let p = Permissions::parse(r#"{"https://a.com":{"camera":"allow","camera2":"allow","microphone":"maybe"},"file:///x":{"camera":"allow"},"https://B.com":{"camera":"allow"}}"#);
        assert_eq!(p.entries(), vec![Entry { origin: "https://a.com".into(), kind: Kind::Camera, decision: Decision::Allow }]);
    }

    #[test]
    fn save_and_load_round_trip_atomically() {
        let file = temp_file("roundtrip");
        let mut p = Permissions::default();
        p.remember("https://a.com", Kind::Notifications, Decision::Block);
        p.remember("http://localhost:3000", Kind::Clipboard, Decision::Allow);
        save_to(&file, &p);
        assert_eq!(load_from(&file), p);
        assert!(!file.with_extension("json.tmp").exists());
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn no_answer_means_no() {
        assert_eq!(Answer::default(), Answer { allow: false, remember: false });
        let mut pending: Pending<&str> = Pending::default();
        let t0 = Instant::now();
        pending.add("https://a.com", Kind::Camera, "h1", t0);
        // Before the TTL nothing expires; after it, the prompt is handed back to be denied.
        assert!(pending.expire(t0 + Duration::from_secs(10), ASK_TTL).is_empty());
        let expired = pending.expire(t0 + ASK_TTL, ASK_TTL);
        assert_eq!(expired.len(), 1);
        assert!(pending.first().is_none());
        // An unknown id never resolves to anything that could be granted.
        assert!(pending.take(99).is_none());
    }

    #[test]
    fn a_reply_remembers_only_when_asked_and_a_deny_is_a_block() {
        let mut store = Permissions::default();
        let prompt = Prompt { id: 1, origin: "https://a.com".into(), kind: Kind::Geolocation, can_remember: true };
        assert_eq!(apply_answer(&mut store, &prompt, Answer { allow: true, remember: false }), Decision::Allow);
        assert!(store.is_empty());
        assert_eq!(apply_answer(&mut store, &prompt, Answer::default()), Decision::Block);
        assert!(store.is_empty());
        assert_eq!(apply_answer(&mut store, &prompt, Answer { allow: false, remember: true }), Decision::Block);
        assert_eq!(store.decide("https://a.com/", Kind::Geolocation), Verdict::Block);
    }

    #[test]
    fn a_prompt_is_answered_once() {
        let mut pending: Pending<u8> = Pending::default();
        let p = pending.add("https://a.com", Kind::Camera, 7, Instant::now());
        assert!(pending.take(p.id).is_some());
        assert!(pending.take(p.id).is_none());
    }

    fn hub(tag: &str) -> (Hub<&'static str>, PathBuf) {
        let file = temp_file(tag);
        (Hub::new(Permissions::default(), Some(file.clone())), file)
    }

    #[test]
    fn nothing_is_granted_without_an_answer() {
        let (mut hub, file) = hub("hub-ask");
        let t0 = Instant::now();
        // Default: ask. The request waits and no decision is made.
        let outcome = hub.request(Asker::Tab, 1, "https://a.com/x", Kind::Camera, "h", t0);
        let Outcome::Asked(prompt) = outcome else { panic!("must ask") };
        assert_eq!(prompt.origin, "https://a.com");
        assert_eq!(hub.current_prompt(), Some(&prompt));
        // No answer: the handle comes back to be denied, nothing is remembered.
        assert_eq!(hub.expire(t0 + ASK_TTL), vec!["h"]);
        assert!(hub.entries().is_empty());
        assert!(hub.current_prompt().is_none());
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_remembered_answer_is_saved_and_used_next_time() {
        let (mut hub, file) = hub("hub-remember");
        let t0 = Instant::now();
        let Outcome::Asked(prompt) = hub.request(Asker::Tab, 1, "https://a.com/", Kind::Microphone, "h", t0) else { panic!() };
        assert_eq!(hub.answer(prompt.id, Answer { allow: true, remember: true }), Some((Decision::Allow, "h")));
        assert_eq!(hub.answer(prompt.id, Answer { allow: true, remember: true }), None, "answered once");
        assert_eq!(hub.request(Asker::Tab, 1, "https://a.com/other", Kind::Microphone, "h2", t0), Outcome::Now(Decision::Allow, "h2"));
        // Another port is another origin: asks again.
        assert!(matches!(hub.request(Asker::Tab, 1, "https://a.com:8443/", Kind::Microphone, "h3", t0), Outcome::Asked(_)));
        // The decision survives a restart.
        assert_eq!(load_from(&file).decide("https://a.com/", Kind::Microphone), Verdict::Allow);
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn an_answer_without_remember_is_not_saved() {
        let (mut hub, file) = hub("hub-once");
        let Outcome::Asked(prompt) = hub.request(Asker::Tab, 1, "https://a.com/", Kind::Geolocation, "h", Instant::now()) else { panic!() };
        assert_eq!(hub.answer(prompt.id, Answer { allow: true, remember: false }), Some((Decision::Allow, "h")));
        assert!(hub.entries().is_empty());
        assert!(!file.exists());
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn agents_are_always_refused_and_panels_never_prompt() {
        let (mut hub, file) = hub("hub-roles");
        let t0 = Instant::now();
        hub.store.remember("https://a.com", Kind::Camera, Decision::Allow);
        assert_eq!(hub.request(Asker::Agent, 1, "https://a.com/", Kind::Camera, "h", t0), Outcome::Now(Decision::Block, "h"));
        assert_eq!(hub.request(Asker::Panel, 2, "https://a.com/", Kind::Camera, "h", t0), Outcome::Now(Decision::Allow, "h"));
        assert_eq!(hub.request(Asker::Panel, 2, "https://b.com/", Kind::Camera, "h", t0), Outcome::Now(Decision::Block, "h"));
        assert!(hub.current_prompt().is_none());
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn file_and_extension_origins_are_blocked_without_a_prompt() {
        let (mut hub, file) = hub("hub-strict");
        let t0 = Instant::now();
        for url in ["file:///C:/a.html", "chrome-extension://abc/p.html", "about:blank"] {
            assert_eq!(hub.request(Asker::Tab, 1, url, Kind::Notifications, "h", t0), Outcome::Now(Decision::Block, "h"), "{url}");
        }
        assert!(hub.current_prompt().is_none());
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_closed_view_and_a_quit_deny_what_was_waiting() {
        let (mut hub, file) = hub("hub-drop");
        let t0 = Instant::now();
        hub.request(Asker::Tab, 1, "https://a.com/", Kind::Camera, "one", t0);
        hub.request(Asker::Tab, 2, "https://b.com/", Kind::Camera, "two", t0);
        assert_eq!(hub.drop_view(1), vec!["one"]);
        assert_eq!(hub.drain(), vec!["two"]);
        assert!(hub.current_prompt().is_none());
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn revoking_from_the_hub_updates_the_file() {
        let (mut hub, file) = hub("hub-revoke");
        hub.store.remember("https://a.com", Kind::Camera, Decision::Allow);
        hub.store.remember("https://a.com", Kind::Microphone, Decision::Block);
        hub.store.remember("https://b.com", Kind::Camera, Decision::Allow);
        assert!(hub.revoke("https://a.com", Some(Kind::Camera)));
        assert!(hub.revoke("https://b.com", None));
        assert_eq!(load_from(&file).entries().len(), 1);
        assert!(hub.revoke_all());
        assert!(load_from(&file).is_empty());
        assert!(!hub.revoke_all());
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_private_tab_asks_even_where_the_profile_allows_and_remembers_nothing() {
        let mut hub: Hub<u8> = Hub::new(Permissions::default(), None);
        let now = Instant::now();
        let first = hub.request(Asker::Tab, 1, "https://a.com/", Kind::Camera, 0, now);
        let Outcome::Asked(prompt) = first else { panic!("a normal tab asks") };
        hub.answer(prompt.id, Answer { allow: true, remember: true });
        assert!(matches!(hub.request(Asker::Tab, 1, "https://a.com/", Kind::Camera, 0, now), Outcome::Now(Decision::Allow, _)));
        let Outcome::Asked(private) = hub.request(Asker::Private, 2, "https://a.com/", Kind::Camera, 0, now) else { panic!("a private tab asks") };
        assert!(!private.can_remember);
        let before = hub.entries().len();
        hub.answer(private.id, Answer { allow: true, remember: true });
        assert_eq!(hub.entries().len(), before, "nothing new was stored");
    }

    #[test]
    fn a_private_tab_never_stores_a_decision() {
        let mut hub: Hub<u8> = Hub::new(Permissions::default(), None);
        let Outcome::Asked(prompt) = hub.request(Asker::Private, 2, "https://b.com/", Kind::Geolocation, 0, Instant::now()) else { panic!() };
        assert!(matches!(hub.answer(prompt.id, Answer { allow: true, remember: true }), Some((Decision::Allow, _))));
        assert!(hub.entries().is_empty());
        assert!(matches!(hub.request(Asker::Tab, 1, "https://b.com/", Kind::Geolocation, 0, Instant::now()), Outcome::Asked(_)));
    }

    #[test]
    fn a_private_tab_is_still_refused_for_origins_nobody_may_ask_for() {
        let mut hub: Hub<u8> = Hub::new(Permissions::default(), None);
        assert!(matches!(hub.request(Asker::Private, 2, "file:///c:/a.html", Kind::Camera, 0, Instant::now()), Outcome::Now(Decision::Block, _)));
    }

    fn recording_auth() -> (AuthResolve, std::rc::Rc<RefCell<Option<Option<(String, String)>>>>) {
        let slot: std::rc::Rc<RefCell<Option<Option<(String, String)>>>> = std::rc::Rc::new(RefCell::new(None));
        let done = slot.clone();
        let resolve: AuthResolve = Box::new(move |creds| {
            *done.borrow_mut() = Some(creds);
        });
        (resolve, slot)
    }

    #[test]
    fn auth_prompt_serializes_for_the_ui_without_credentials() {
        let prompt = AuthPrompt { id: 5, origin: "https://a.com".into(), for_proxy: false };
        assert_eq!(
            serde_json::to_string(&prompt).unwrap(),
            r#"{"id":5,"origin":"https://a.com","forProxy":false}"#
        );
    }

    #[test]
    fn auth_defaults_to_asking_and_non_web_origins_are_dropped_without_a_prompt() {
        let mut hub: Hub<u8> = Hub::new(Permissions::default(), None);
        let t0 = Instant::now();
        let (resolve, got) = recording_auth();
        assert!(hub.auth_request(1, "file:///C:/a.html", false, resolve, t0).is_none());
        assert_eq!(*got.borrow(), Some(None), "no prompt and no credentials");
        assert!(hub.auth_current_prompt().is_none());

        let (resolve, got) = recording_auth();
        let prompt = hub.auth_request(1, "https://a.com:8443/login?x=1", false, resolve, t0).expect("asks");
        assert_eq!(prompt.origin, "https://a.com:8443");
        assert!(!prompt.for_proxy);
        assert_eq!(hub.auth_current_prompt(), Some(&prompt));
        assert_eq!(hub.auth_next_expire(), Some(t0 + ASK_TTL));
        // No answer within 45 s: the request ends with no credentials.
        assert_eq!(hub.auth_expire(t0 + Duration::from_secs(44)), 0);
        assert_eq!(hub.auth_expire(t0 + ASK_TTL), 1);
        assert_eq!(*got.borrow(), Some(None));
        assert!(hub.auth_current_prompt().is_none());
    }

    #[test]
    fn auth_answer_hands_credentials_once_and_cancel_drops_them() {
        let mut hub: Hub<u8> = Hub::new(Permissions::default(), None);
        let t0 = Instant::now();
        let (resolve, got) = recording_auth();
        let prompt = hub.auth_request(7, "https://a.com/login", false, resolve, t0).unwrap();
        assert!(hub.auth_answer(prompt.id, "ana".into(), "senha-teste".into()));
        assert_eq!(*got.borrow(), Some(Some(("ana".to_string(), "senha-teste".to_string()))));
        assert!(!hub.auth_answer(prompt.id, "x".into(), "y".into()), "answered once");

        let (resolve, got) = recording_auth();
        let prompt = hub.auth_request(7, "https://b.com/", true, resolve, t0).unwrap();
        assert!(prompt.for_proxy);
        assert!(hub.auth_cancel(prompt.id));
        assert_eq!(*got.borrow(), Some(None));
        assert!(!hub.auth_cancel(prompt.id));
    }

    #[test]
    fn closing_a_view_or_quitting_drops_its_auth_prompts() {
        let mut hub: Hub<u8> = Hub::new(Permissions::default(), None);
        let t0 = Instant::now();
        let (resolve, got1) = recording_auth();
        let p1 = hub.auth_request(1, "https://a.com/", false, resolve, t0).unwrap();
        let (resolve, got2) = recording_auth();
        let p2 = hub.auth_request(2, "https://b.com/", false, resolve, t0).unwrap();
        assert_eq!(hub.auth_drop_view(1), 1);
        assert_eq!(*got1.borrow(), Some(None));
        assert_eq!(hub.auth_current_prompt(), Some(&p2));
        assert_eq!(p1.id + 1, p2.id);
        assert_eq!(hub.auth_drain(), 1);
        assert_eq!(*got2.borrow(), Some(None));
        assert!(hub.auth_current_prompt().is_none());
    }
}
