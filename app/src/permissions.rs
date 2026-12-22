//! Per-site permissions (camera, microphone, location, notifications, clipboard, multiple
//! downloads): the pure rules and the remembered decisions. The default is to ask, and nothing is ever granted without the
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
/// Most prompts one view may have waiting; the next request is denied.
pub const MAX_PENDING_PER_VIEW: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Camera,
    Microphone,
    Geolocation,
    Notifications,
    Clipboard,
    /// Several automatic downloads from one page.
    #[serde(rename = "multiple_downloads")]
    MultipleDownloads,
}

impl Kind {
    /// What the site may or may not do, as told to the user.
    fn action(self) -> &'static str {
        match self {
            Self::Camera => "usar a câmera",
            Self::Microphone => "usar o microfone",
            Self::Geolocation => "saber sua localização",
            Self::Notifications => "enviar notificações",
            Self::Clipboard => "ler a área de transferência",
            Self::MultipleDownloads => "baixar vários arquivos",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Camera => "camera",
            Self::Microphone => "microphone",
            Self::Geolocation => "geolocation",
            Self::Notifications => "notifications",
            Self::Clipboard => "clipboard",
            Self::MultipleDownloads => "multiple_downloads",
        }
    }

    pub fn parse(key: &str) -> Option<Self> {
        [Self::Camera, Self::Microphone, Self::Geolocation, Self::Notifications, Self::Clipboard, Self::MultipleDownloads].into_iter().find(|k| k.key() == key)
    }
}

/// What to do with a permission type the engine reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineRequest {
    Ask(Kind),
    /// Autoplay reaches no data and no device, so iframes follow the engine too.
    Autoplay,
    /// A known type Godri leaves to the engine: set no state (sensors, files, fonts, MIDI,
    /// window management). Not for agent tabs, where every access request is denied; the
    /// caller decides that.
    EngineDefault,
    /// Deny, and tell the user (`Hub::note_unknown`).
    Unknown,
}

/// Classifies a raw `COREWEBVIEW2_PERMISSION_KIND` value.
pub fn classify(raw: i32) -> EngineRequest {
    match raw {
        1 => EngineRequest::Ask(Kind::Microphone),
        2 => EngineRequest::Ask(Kind::Camera),
        3 => EngineRequest::Ask(Kind::Geolocation),
        4 => EngineRequest::Ask(Kind::Notifications),
        6 => EngineRequest::Ask(Kind::Clipboard),
        7 => EngineRequest::Ask(Kind::MultipleDownloads),
        9 => EngineRequest::Autoplay,
        5 | 8 | 10..=12 => EngineRequest::EngineDefault,
        _ => EngineRequest::Unknown,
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
    let Some(text) = store::read_text(file) else { return Permissions::default() };
    let parsed = Permissions::parse(&text);
    if parsed.is_empty() && !text.trim().is_empty() && serde_json::from_str::<BTreeMap<String, BTreeMap<String, String>>>(&text).is_err() {
        store::set_aside(file);
    }
    parsed
}

pub fn save_to(file: &Path, permissions: &Permissions) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    store::write_atomic(file, permissions.to_text().as_bytes())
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
    /// The page's origin when `origin` is a frame of another origin inside it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub top_origin: Option<String>,
}

impl Prompt {
    /// The question, as the web bar words it.
    pub(crate) fn message(&self) -> String {
        let frame = self.top_origin.as_ref().map(|top| format!(" (quadro dentro de {top})")).unwrap_or_default();
        format!("{}{frame} quer {}", self.origin, self.kind.action())
    }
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
        self.push(origin, kind, handle, now, can_remember, None)
    }

    fn push(&mut self, origin: &str, kind: Kind, handle: T, now: Instant, can_remember: bool, top_origin: Option<String>) -> Prompt {
        let prompt = Prompt { id: self.next, origin: origin.to_string(), kind, can_remember, top_origin };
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

/// What the engine layer does with a request, before the hub is consulted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Take it to the hub.
    Ask(Kind),
    /// Set no state: the engine decides.
    FollowEngine,
    Deny,
}

/// An agent tab is denied everything; nobody gets a type Godri does not know.
///
/// `from_frame`: the request came from any iframe. WebView2 then reports the top page's URL, not
/// the frame's, so what is remembered for the page would reach the frame: it is denied instead,
/// except autoplay.
pub fn rule(who: Asker, request: EngineRequest, from_frame: bool) -> Action {
    match (who, request) {
        (Asker::Agent, _) | (_, EngineRequest::Unknown) => Action::Deny,
        (_, EngineRequest::Autoplay) => Action::FollowEngine,
        _ if from_frame => Action::Deny,
        (_, EngineRequest::Ask(kind)) => Action::Ask(kind),
        (_, EngineRequest::EngineDefault) => Action::FollowEngine,
    }
}

/// Multiple downloads asked by a frame reach only the page's handler, with nothing that tells
/// them from the page's own: on a page that has had a frame they count as the frame's.
pub fn may_be_a_frame(request: EngineRequest, page_had_frame: bool) -> bool {
    page_had_frame && request == EngineRequest::Ask(Kind::MultipleDownloads)
}

/// Whether the engine may save this answer in its profile. If not, the caller turns saving off,
/// and denies the request when that fails. What is asked is remembered by the hub only.
pub fn engine_may_save(who: Asker, action: Action) -> bool {
    matches!(who, Asker::Tab | Asker::Panel) && action == Action::FollowEngine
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
    file: Option<PathBuf>,
    /// Views that had a request of an unknown type denied; true until the UI reads it. The
    /// entry stays until the view leaves the document, so a page asking in a loop warns once.
    unknown: BTreeMap<u64, bool>,
    /// The same, for requests made by a frame (always denied).
    blocked_frames: BTreeMap<u64, bool>,
}

/// What a change to the saved permissions does to the accesses on disk.
enum Change {
    Grant,
    TakesAway,
    RevokesAll,
}

impl<T> Hub<T> {
    pub fn new(store: Permissions, file: Option<PathBuf>) -> Self {
        Self { store, pending: Pending::default(), file, unknown: BTreeMap::new(), blocked_frames: BTreeMap::new() }
    }

    /// Loads the store from the Godri data folder.
    pub fn open() -> Self {
        let file = file_path();
        let store = file.as_deref().map(load_from).unwrap_or_default();
        Self::new(store, file)
    }

    fn persist(&self, change: Change) {
        let Some(file) = &self.file else { return };
        if save_to(file, &self.store).is_ok() {
            return;
        }
        // The old file must not bring an access back. It is kept aside for the other sites'
        // decisions, unless all of them were revoked.
        match change {
            Change::Grant => {}
            Change::TakesAway => {
                crate::store::set_aside(file);
                // Still there: it could not be moved, and the access must not come back.
                crate::reuse::gone(file);
            }
            Change::RevokesAll => {
                crate::reuse::gone(file);
            }
        }
        crate::writer::report_lost(file, false);
    }

    /// The file cannot be written, so it may hold accesses that are not in memory.
    fn sealed(&self) -> bool {
        self.file.as_deref().is_some_and(crate::writer::is_sealed)
    }

    /// `requesting_url` asks for `kind` inside the page at `top_url`. Nothing is granted without a
    /// remembered "allow" or the user's yes. A frame of another origin is never remembered: only a
    /// remembered "block" (of either origin) applies to it.
    #[allow(clippy::too_many_arguments)]
    pub fn request_from(&mut self, who: Asker, view_id: u64, requesting_url: &str, top_url: &str, kind: Kind, handle: T, now: Instant) -> Outcome<T> {
        if who == Asker::Agent {
            return Outcome::Now(Decision::Block, handle);
        }
        let (Some(origin), Some(top)) = (origin_key(requesting_url), origin_key(top_url)) else { return Outcome::Now(Decision::Block, handle) };
        let framed = origin != top;
        // A private tab never reads what the normal profile remembered.
        if who != Asker::Private {
            let verdict = self.store.decide(&origin, kind);
            if verdict == Verdict::Block || (framed && self.store.decide(&top, kind) == Verdict::Block) {
                return Outcome::Now(Decision::Block, handle);
            }
            if verdict == Verdict::Allow && !framed {
                return Outcome::Now(Decision::Allow, handle);
            }
            if who == Asker::Panel {
                return Outcome::Now(Decision::Block, handle);
            }
        }
        if self.pending.items.iter().filter(|(_, (id, _), _)| *id == view_id).count() >= MAX_PENDING_PER_VIEW {
            return Outcome::Now(Decision::Block, handle);
        }
        let can_remember = who != Asker::Private && !framed;
        let top_origin = framed.then_some(top);
        Outcome::Asked(self.pending.push(&origin, kind, (view_id, handle), now, can_remember, top_origin))
    }

    /// The user answered prompt `id`. `None` for an unknown or already answered prompt.
    pub fn answer(&mut self, id: u64, answer: Answer) -> Option<(Decision, T)> {
        let (prompt, (_, handle)) = self.pending.take(id)?;
        let before = self.store.clone();
        let decision = apply_answer(&mut self.store, &prompt, answer);
        if self.store != before {
            self.persist(if answer.remember && !answer.allow { Change::TakesAway } else { Change::Grant });
        }
        Some((decision, handle))
    }

    /// Like `answer`, but only for a prompt of the active view; another view's stays waiting.
    /// A reply that arrives after `ASK_TTL` is a refusal and is not remembered.
    pub fn answer_from(&mut self, active_view: u64, id: u64, answer: Answer, now: Instant) -> Option<(Decision, T)> {
        let (_, _, asked) = self.pending.items.iter().find(|(p, (view, _), _)| p.id == id && *view == active_view)?;
        let answer = if now.duration_since(*asked) >= ASK_TTL { Answer::default() } else { answer };
        self.answer(id, answer)
    }

    /// The prompt to show while `view_id` is the active view.
    pub fn current_prompt_for(&self, view_id: u64) -> Option<&Prompt> {
        self.pending.items.iter().find(|(_, (id, _), _)| *id == view_id).map(|(p, _, _)| p)
    }

    /// A request of an unknown type was denied in `view_id`.
    pub fn note_unknown(&mut self, view_id: u64) {
        self.unknown.entry(view_id).or_insert(true);
    }

    /// A frame's request was denied in `view_id`.
    pub fn note_frame_blocked(&mut self, view_id: u64) {
        self.blocked_frames.entry(view_id).or_insert(true);
    }

    /// True once per document after `note_frame_blocked`: the UI shows the block.
    pub fn take_frame_blocked(&mut self, view_id: u64) -> bool {
        self.blocked_frames.get_mut(&view_id).is_some_and(std::mem::take)
    }

    /// True once per document after `note_unknown`: the UI warns the user.
    pub fn take_unknown(&mut self, view_id: u64) -> bool {
        self.unknown.get_mut(&view_id).is_some_and(std::mem::take)
    }

    /// `answer_from`, plus the line telling the user what was decided and how to undo it.
    pub fn answer_with_notice(&mut self, active_view: u64, id: u64, answer: Answer, now: Instant) -> Option<(Decision, T, String)> {
        let (prompt, _, asked) = self.pending.items.iter().find(|(p, (view, _), _)| p.id == id && *view == active_view)?;
        let (prompt, expired) = (prompt.clone(), now.duration_since(*asked) >= ASK_TTL);
        let (decision, handle) = self.answer_from(active_view, id, answer, now)?;
        let who = match &prompt.top_origin {
            Some(top) => format!("{} (quadro dentro de {top})", prompt.origin),
            None => prompt.origin.clone(),
        };
        let done = match decision {
            Decision::Allow => format!("Permitido: {who} pode {}.", prompt.kind.action()),
            Decision::Block => format!("Bloqueado: {who} não pode {}.", prompt.kind.action()),
        };
        let late = if expired { "O pedido expirou. " } else { "" };
        let undo = if !expired && answer.remember && prompt.can_remember {
            "Para desfazer: Configurações > Permissões dos sites."
        } else {
            "Vale só para este pedido."
        };
        Some((decision, handle, format!("{late}{done} {undo}")))
    }

    /// The warning for requests of `view_id` denied without asking; once per view and document.
    pub fn take_refusal_notice(&mut self, view_id: u64) -> Option<&'static str> {
        if self.take_frame_blocked(view_id) {
            return Some("Bloqueado: um quadro dentro da página pediu uma permissão. Quadros não recebem permissão; se confiar nele, abra o endereço dele em uma aba.");
        }
        self.take_unknown(view_id).then_some("Bloqueado: a página pediu uma permissão que o Godri não conhece.")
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
        self.unknown.remove(&view_id);
        self.blocked_frames.remove(&view_id);
        self.pending.take_where(|(id, _)| *id == view_id).into_iter().map(|(_, (_, h))| h).collect()
    }

    /// Everything still waiting (the app is quitting): the handles to deny.
    pub fn drain(&mut self) -> Vec<T> {
        self.pending.drain().into_iter().map(|(_, (_, h))| h).collect()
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
        let changed = changed || self.sealed();
        if changed {
            self.persist(Change::TakesAway);
        }
        changed
    }

    /// Forgets every remembered decision (the settings page's "revoke all").
    pub fn revoke_all(&mut self) -> bool {
        // Copies set aside earlier still name the sites.
        if let Some(file) = &self.file {
            if !crate::reuse::remove_copies(file) {
                crate::writer::report_lost(file, true);
            }
        }
        if self.store.is_empty() && !self.sealed() {
            return false;
        }
        self.store.clear();
        self.persist(Change::RevokesAll);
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

/// The main frame is leaving its page: denies what the view was still asking. True if something
/// was waiting, so the caller refreshes the UI.
pub fn leave_page(hub: &Shared, view_id: u64) -> bool {
    let Ok(mut hub_ref) = hub.try_borrow_mut() else {
        return false;
    };
    let waiting = hub_ref.drop_view(view_id);
    drop(hub_ref);
    let pending = !waiting.is_empty();
    deny_all(waiting);
    pending
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unreadable_permissions_are_never_overwritten() {
        let dir = std::env::temp_dir().join(format!("godri-permissions-held-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("permissions.json");
        std::fs::write(&file, "{}").unwrap();
        let held = crate::store::hold(&file, 0);
        let loaded = load_from(&file);
        drop(held);
        std::fs::write(&file, "kept").unwrap();
        assert!(save_to(&file, &loaded).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), b"kept");
        let _ = std::fs::remove_dir_all(&dir);
    }

    impl<T> Hub<T> {
        /// The oldest waiting prompt, of any view.
        fn current_prompt(&self) -> Option<&Prompt> {
            self.pending.first()
        }

        /// The page itself asking (no frame).
        fn request(&mut self, who: Asker, view_id: u64, url: &str, kind: Kind, handle: T, now: Instant) -> Outcome<T> {
            self.request_from(who, view_id, url, url, kind, handle, now)
        }
    }

    fn temp_file(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("godri-perm-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("permissions.json")
    }

    #[test]
    fn prompt_serializes_with_the_names_the_ui_reads() {
        let prompt = Prompt { id: 3, origin: "https://a.com".into(), kind: Kind::Camera, can_remember: true, top_origin: None };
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
        save_to(&file, &p).unwrap();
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
        let prompt = Prompt { id: 1, origin: "https://a.com".into(), kind: Kind::Geolocation, can_remember: true, top_origin: None };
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

    fn ask_from<T: std::fmt::Debug>(outcome: Outcome<T>) -> Prompt {
        match outcome {
            Outcome::Asked(prompt) => prompt,
            other => panic!("must ask, got {other:?}"),
        }
    }

    const YES: Answer = Answer { allow: true, remember: true };

    #[test]
    fn a_background_tab_prompt_is_not_shown() {
        let mut hub: Hub<u8> = Hub::new(Permissions::default(), None);
        let now = Instant::now();
        let back = ask_from(hub.request(Asker::Tab, 2, "https://b.com/", Kind::Camera, 0, now));
        assert_eq!(hub.current_prompt_for(1), None);
        let front = ask_from(hub.request(Asker::Tab, 1, "https://a.com/", Kind::Camera, 0, now));
        assert_eq!(hub.current_prompt_for(1), Some(&front));
        assert_eq!(hub.current_prompt_for(2), Some(&back));
    }

    #[test]
    fn only_the_active_view_can_answer_its_prompt() {
        let mut hub: Hub<u8> = Hub::new(Permissions::default(), None);
        let now = Instant::now();
        let prompt = ask_from(hub.request(Asker::Tab, 2, "https://b.com/", Kind::Camera, 7, now));
        assert_eq!(hub.answer_from(1, prompt.id, YES, now), None);
        assert!(hub.entries().is_empty());
        assert_eq!(hub.current_prompt_for(2), Some(&prompt), "still pending");
        assert_eq!(hub.answer_from(2, prompt.id, YES, now), Some((Decision::Allow, 7)));
    }

    #[test]
    fn a_late_answer_is_a_refusal_and_is_not_remembered() {
        let mut hub: Hub<u8> = Hub::new(Permissions::default(), None);
        let now = Instant::now();
        let prompt = ask_from(hub.request(Asker::Tab, 1, "https://a.com/", Kind::Camera, 7, now));
        assert_eq!(hub.answer_from(1, prompt.id, YES, now + ASK_TTL), Some((Decision::Block, 7)));
        assert!(hub.entries().is_empty());
        assert_eq!(hub.current_prompt_for(1), None);
    }

    #[test]
    fn the_fifth_waiting_prompt_of_a_view_is_denied() {
        let mut hub: Hub<u8> = Hub::new(Permissions::default(), None);
        let now = Instant::now();
        for i in 0..4 {
            ask_from(hub.request(Asker::Tab, 1, "https://a.com/", Kind::Camera, i, now));
        }
        assert_eq!(hub.request(Asker::Tab, 1, "https://a.com/", Kind::Camera, 4, now), Outcome::Now(Decision::Block, 4));
        assert_eq!(hub.request(Asker::Private, 1, "https://a.com/", Kind::Camera, 5, now), Outcome::Now(Decision::Block, 5));
        ask_from(hub.request(Asker::Tab, 2, "https://a.com/", Kind::Camera, 6, now));
    }

    #[test]
    fn an_answered_or_expired_prompt_frees_its_place() {
        let mut hub: Hub<u8> = Hub::new(Permissions::default(), None);
        let now = Instant::now();
        let ask = |hub: &mut Hub<u8>, i, at| hub.request(Asker::Tab, 1, "https://a.com/", Kind::Camera, i, at);
        let first = ask_from(ask(&mut hub, 0, now));
        for i in 1..4 {
            ask_from(ask(&mut hub, i, now));
        }
        assert_eq!(ask(&mut hub, 4, now), Outcome::Now(Decision::Block, 4));
        hub.answer_from(1, first.id, Answer::default(), now);
        ask_from(ask(&mut hub, 5, now));
        assert_eq!(ask(&mut hub, 6, now), Outcome::Now(Decision::Block, 6));
        assert_eq!(hub.expire(now + ASK_TTL).len(), 4);
        for i in 7..11 {
            ask_from(ask(&mut hub, i, now + ASK_TTL));
        }
    }

    #[test]
    fn a_frame_prompt_serializes_the_top_origin() {
        let mut hub: Hub<u8> = Hub::new(Permissions::default(), None);
        let prompt = ask_from(hub.request_from(Asker::Tab, 1, "https://frame.com/", "https://top.com/", Kind::MultipleDownloads, 0, Instant::now()));
        let json = serde_json::to_string(&prompt).unwrap();
        assert_eq!(json, r#"{"id":1,"origin":"https://frame.com","kind":"multiple_downloads","canRemember":false,"topOrigin":"https://top.com"}"#);
    }

    const FRAME: &str = "https://frame.com/x";
    const TOP: &str = "https://top.com/y";

    #[test]
    fn a_cross_origin_frame_asks_shows_both_origins_and_is_never_remembered() {
        let mut hub: Hub<u8> = Hub::new(Permissions::default(), None);
        hub.store.remember("https://top.com", Kind::Camera, Decision::Allow);
        hub.store.remember("https://frame.com", Kind::Camera, Decision::Allow);
        let now = Instant::now();
        let prompt = ask_from(hub.request_from(Asker::Tab, 1, FRAME, TOP, Kind::Camera, 0, now));
        assert_eq!(prompt.origin, "https://frame.com");
        assert_eq!(prompt.top_origin.as_deref(), Some("https://top.com"));
        assert!(!prompt.can_remember);
        let before = hub.entries();
        let block = Answer { allow: false, remember: true };
        assert_eq!(hub.answer_from(1, prompt.id, block, now), Some((Decision::Block, 0)));
        assert_eq!(hub.entries(), before);
        assert_eq!(hub.request_from(Asker::Panel, 9, FRAME, TOP, Kind::Camera, 0, now), Outcome::Now(Decision::Block, 0));
        assert_eq!(hub.request_from(Asker::Agent, 9, FRAME, TOP, Kind::Camera, 0, now), Outcome::Now(Decision::Block, 0));
    }

    #[test]
    fn a_remembered_block_of_either_origin_blocks_a_cross_origin_frame() {
        for blocked in ["https://top.com", "https://frame.com"] {
            let mut hub: Hub<u8> = Hub::new(Permissions::default(), None);
            hub.store.remember(blocked, Kind::Camera, Decision::Block);
            let outcome = hub.request_from(Asker::Tab, 1, FRAME, TOP, Kind::Camera, 0, Instant::now());
            assert_eq!(outcome, Outcome::Now(Decision::Block, 0), "{blocked}");
        }
    }

    #[test]
    fn a_frame_under_a_page_without_a_web_origin_is_refused() {
        let mut hub: Hub<u8> = Hub::new(Permissions::default(), None);
        for who in [Asker::Tab, Asker::Private] {
            assert_eq!(hub.request_from(who, 1, FRAME, "file:///c:/a.html", Kind::Camera, 0, Instant::now()), Outcome::Now(Decision::Block, 0));
        }
    }

    #[test]
    fn a_same_origin_frame_behaves_like_the_page() {
        let mut hub: Hub<u8> = Hub::new(Permissions::default(), None);
        let prompt = ask_from(hub.request_from(Asker::Tab, 1, "https://top.com/f", TOP, Kind::Camera, 0, Instant::now()));
        assert!(prompt.can_remember);
        assert_eq!(prompt.top_origin, None);
    }

    #[test]
    fn a_private_tab_ignores_remembered_choices_in_frames_too() {
        let mut hub: Hub<u8> = Hub::new(Permissions::default(), None);
        hub.store.remember("https://top.com", Kind::Camera, Decision::Block);
        let prompt = ask_from(hub.request_from(Asker::Private, 1, FRAME, TOP, Kind::Camera, 0, Instant::now()));
        assert!(!prompt.can_remember);
        assert_eq!(prompt.top_origin.as_deref(), Some("https://top.com"));
    }

    #[test]
    fn engine_types_ask_follow_the_engine_or_are_unknown() {
        use webview2_com::Microsoft::Web::WebView2::Win32::*;
        for (raw, kind) in [
            (COREWEBVIEW2_PERMISSION_KIND_MICROPHONE, Kind::Microphone),
            (COREWEBVIEW2_PERMISSION_KIND_CAMERA, Kind::Camera),
            (COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION, Kind::Geolocation),
            (COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS, Kind::Notifications),
            (COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ, Kind::Clipboard),
            (COREWEBVIEW2_PERMISSION_KIND_MULTIPLE_AUTOMATIC_DOWNLOADS, Kind::MultipleDownloads),
        ] {
            assert_eq!(classify(raw.0), EngineRequest::Ask(kind), "{raw:?}");
        }
        for raw in [
            COREWEBVIEW2_PERMISSION_KIND_OTHER_SENSORS,
            COREWEBVIEW2_PERMISSION_KIND_FILE_READ_WRITE,
            COREWEBVIEW2_PERMISSION_KIND_LOCAL_FONTS,
            COREWEBVIEW2_PERMISSION_KIND_MIDI_SYSTEM_EXCLUSIVE_MESSAGES,
            COREWEBVIEW2_PERMISSION_KIND_WINDOW_MANAGEMENT,
        ] {
            assert_eq!(classify(raw.0), EngineRequest::EngineDefault, "{raw:?}");
        }
        assert_eq!(classify(COREWEBVIEW2_PERMISSION_KIND_AUTOPLAY.0), EngineRequest::Autoplay);
        for raw in [COREWEBVIEW2_PERMISSION_KIND_UNKNOWN_PERMISSION.0, 13, 99, -1] {
            assert_eq!(classify(raw), EngineRequest::Unknown, "{raw}");
        }
        let json = serde_json::to_string(&Kind::MultipleDownloads).unwrap();
        assert_eq!(json, r#""multiple_downloads""#);
        assert_eq!(Kind::MultipleDownloads.key(), "multiple_downloads");
        assert_eq!(Kind::parse(json.trim_matches('"')), Some(Kind::MultipleDownloads));
        // Decisions saved before this kind existed stay readable, and the new one round-trips.
        let mut p = Permissions::parse(r#"{"https://a.com":{"camera":"allow"}}"#);
        assert_eq!(p.decide("https://a.com/", Kind::Camera), Verdict::Allow);
        assert!(p.remember("https://a.com", Kind::MultipleDownloads, Decision::Block));
        assert_eq!(Permissions::parse(&p.to_text()), p);
    }

    #[test]
    fn an_unknown_type_is_signalled_once_and_forgotten_with_the_view() {
        let mut hub: Hub<u8> = Hub::new(Permissions::default(), None);
        hub.note_unknown(1);
        assert!(!hub.take_unknown(2));
        assert!(hub.take_unknown(1));
        assert!(!hub.take_unknown(1));
        hub.note_unknown(1);
        hub.drop_view(1);
        assert!(!hub.take_unknown(1));
    }

    /// Every `COREWEBVIEW2_PERMISSION_KIND` (0..=12) and one value that does not exist yet.
    fn every_request() -> impl Iterator<Item = EngineRequest> {
        (0..=12).chain([99]).map(classify)
    }

    #[test]
    fn an_agent_is_denied_every_type() {
        for request in every_request() {
            assert_eq!(rule(Asker::Agent, request, false), Action::Deny, "{request:?}");
        }
        assert_eq!(rule(Asker::Agent, EngineRequest::EngineDefault, false), Action::Deny);
        assert_eq!(rule(Asker::Agent, EngineRequest::Unknown, false), Action::Deny);
    }

    #[test]
    fn people_are_asked_follow_the_engine_or_are_denied_the_unknown() {
        for who in [Asker::Tab, Asker::Panel, Asker::Private] {
            assert_eq!(rule(who, EngineRequest::Ask(Kind::Camera), false), Action::Ask(Kind::Camera));
            assert_eq!(rule(who, EngineRequest::EngineDefault, false), Action::FollowEngine);
            assert_eq!(rule(who, EngineRequest::Unknown, false), Action::Deny);
        }
    }

    #[test]
    fn a_private_or_agent_tab_never_saves_in_the_engine_profile() {
        for who in [Asker::Private, Asker::Agent] {
            for request in every_request() {
                assert!(!engine_may_save(who, rule(who, request, false)), "{who:?} {request:?}");
            }
            assert!(!engine_may_save(who, Action::FollowEngine));
        }
    }

    #[test]
    fn the_engine_profile_saves_only_what_godri_leaves_to_it() {
        for who in [Asker::Tab, Asker::Panel] {
            assert!(engine_may_save(who, Action::FollowEngine));
            assert!(!engine_may_save(who, Action::Ask(Kind::Camera)));
            assert!(!engine_may_save(who, Action::Deny));
        }
    }

    /// WebView2 reports the top page's URL for a frame's request, so the frame cannot be told apart
    /// by origin: it gets nothing, and nothing remembered for the page reaches it.
    #[test]
    fn a_request_from_a_frame_is_denied_and_never_saved() {
        for who in [Asker::Tab, Asker::Panel, Asker::Agent, Asker::Private] {
            for request in every_request().filter(|r| *r != EngineRequest::Autoplay) {
                let action = rule(who, request, true);
                assert_eq!(action, Action::Deny, "{who:?} {request:?}");
                assert!(!engine_may_save(who, action));
            }
        }
    }

    /// Autoplay gives no access to data or devices: a frame keeps the engine's default.
    #[test]
    fn multiple_downloads_on_a_page_with_frames_count_as_a_frame_request() {
        let downloads = EngineRequest::Ask(Kind::MultipleDownloads);
        assert!(may_be_a_frame(downloads, true));
        assert!(!may_be_a_frame(downloads, false), "a page without frames keeps its answer");
        for other in [EngineRequest::Ask(Kind::Camera), EngineRequest::Autoplay, EngineRequest::EngineDefault, EngineRequest::Unknown] {
            assert!(!may_be_a_frame(other, true), "{other:?} from a frame has its own event");
        }
        assert_eq!(rule(Asker::Tab, downloads, may_be_a_frame(downloads, true)), Action::Deny);
    }

    #[test]
    fn autoplay_follows_the_engine_even_in_a_frame_but_not_for_agents() {
        for from_frame in [false, true] {
            for who in [Asker::Tab, Asker::Panel, Asker::Private] {
                assert_eq!(rule(who, classify(9), from_frame), Action::FollowEngine);
            }
            assert_eq!(rule(Asker::Agent, classify(9), from_frame), Action::Deny);
        }
    }

    #[test]
    fn leaving_a_page_denies_what_that_view_asked_and_nothing_else() {
        use std::{cell::RefCell, rc::Rc};
        let hub: Shared = Rc::new(RefCell::new(Hub::new(Permissions::default(), None)));
        let seen = Rc::new(RefCell::new(Vec::new()));
        for view in [1, 2] {
            let log = seen.clone();
            let resolve: Resolve = Box::new(move |decision| log.borrow_mut().push((view, decision)));
            let outcome = hub.borrow_mut().request_from(Asker::Tab, view, TOP, TOP, Kind::Camera, resolve, Instant::now());
            assert!(matches!(outcome, Outcome::Asked(_)));
        }
        assert!(leave_page(&hub, 1));
        assert_eq!(*seen.borrow(), [(1, Decision::Block)]);
        assert!(hub.borrow().current_prompt_for(1).is_none());
        assert!(hub.borrow().current_prompt_for(2).is_some());
        assert!(!leave_page(&hub, 1));
    }

    #[test]
    fn a_blocked_frame_is_reported_once_and_forgotten_with_the_view() {
        let (mut hub, _) = hub("frame-note");
        hub.note_frame_blocked(1);
        assert!(!hub.take_frame_blocked(2));
        assert!(!hub.take_unknown(1));
        assert!(hub.take_frame_blocked(1));
        assert!(!hub.take_frame_blocked(1));
        hub.note_frame_blocked(1);
        hub.drop_view(1);
        assert!(!hub.take_frame_blocked(1));
    }

    fn saved_with(tag: &str, decision: Decision) -> PathBuf {
        let file = temp_file(tag);
        let mut permissions = Permissions::default();
        assert!(permissions.remember("https://a.com", Kind::Camera, decision));
        save_to(&file, &permissions).unwrap();
        file
    }

    #[test]
    fn a_revoked_permission_never_comes_back_from_a_sealed_file() {
        let cases: [(&str, fn(&mut Hub<&str>) -> bool); 3] = [
            ("sealed-revoke", |hub| hub.revoke("https://a.com", Some(Kind::Camera))),
            ("sealed-origin", |hub| hub.revoke("https://a.com", None)),
            ("sealed-all", |hub| hub.revoke_all()),
        ];
        for (tag, revoke) in cases {
            // Read fine and sealed afterwards, and never read at all (empty in memory).
            for unread in [false, true] {
                let file = saved_with(&format!("{tag}-{unread}"), Decision::Allow);
                let held = unread.then(|| crate::store::hold(&file, 0));
                let loaded = load_from(&file);
                drop(held);
                crate::writer::seal(&file);
                let mut hub: Hub<&str> = Hub::new(loaded, Some(file.clone()));
                assert!(revoke(&mut hub), "{tag} {unread}");
                assert!(load_from(&file).is_empty(), "{tag} {unread}");
                std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
            }
        }
    }

    #[test]
    fn a_remembered_block_on_a_sealed_file_drops_the_old_allow() {
        let file = saved_with("sealed-block", Decision::Allow);
        crate::writer::seal(&file);
        let mut hub: Hub<&str> = Hub::new(Permissions::default(), Some(file.clone()));
        let Outcome::Asked(prompt) = hub.request(Asker::Tab, 1, "https://a.com/x", Kind::Camera, "h", Instant::now()) else { panic!("no prompt") };
        hub.answer(prompt.id, Answer { allow: false, remember: true });
        assert!(load_from(&file).is_empty());
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_revocation_that_cannot_reach_the_disk_is_told() {
        let file = saved_with("stuck", Decision::Allow);
        let mut hub: Hub<&str> = Hub::new(load_from(&file), Some(file.clone()));
        let held = crate::store::hold(&file, 1);
        assert!(hub.revoke_all());
        drop(held);
        let told = crate::writer::TOLD.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        assert!(told.contains(&(file.clone(), false)));
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_revocation_that_cannot_be_saved_keeps_the_other_decisions_aside() {
        let file = saved_with("aside-others", Decision::Allow);
        let mut both = load_from(&file);
        assert!(both.remember("https://b.com", Kind::Camera, Decision::Allow));
        save_to(&file, &both).unwrap();
        crate::writer::seal(&file);
        let mut hub: Hub<&str> = Hub::new(load_from(&file), Some(file.clone()));
        assert!(hub.revoke("https://a.com", Some(Kind::Camera)));
        assert!(load_from(&file).is_empty());
        let mut copy = file.as_os_str().to_owned();
        copy.push(".corrupt");
        assert!(std::fs::read_to_string(copy).unwrap_or_default().contains("b.com"));
        assert!(crate::writer::TOLD.lock().unwrap().contains(&(file.clone(), false)));
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_revocation_drops_a_file_that_cannot_be_set_aside() {
        let file = saved_with("no-slot", Decision::Allow);
        // Every name a copy could take is taken, so the file cannot be moved.
        for n in 0..1000 {
            let mut aside = file.as_os_str().to_owned();
            aside.push(if n == 0 { ".corrupt".to_string() } else { format!(".corrupt.{n}") });
            std::fs::write(aside, b"").unwrap();
        }
        crate::writer::seal(&file);
        let mut hub: Hub<&str> = Hub::new(load_from(&file), Some(file.clone()));
        assert!(hub.revoke("https://a.com", Some(Kind::Camera)));
        assert!(!file.exists());
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn revoking_everything_takes_the_set_aside_copies_too() {
        for (tag, remembered) in [("all-copies", true), ("all-copies-empty", false)] {
            let file = saved_with(tag, Decision::Allow);
            let copies = [".corrupt", ".corrupt.1"].map(|suffix| {
                let mut copy = file.as_os_str().to_owned();
                copy.push(suffix);
                std::fs::copy(&file, &copy).unwrap();
                PathBuf::from(copy)
            });
            let store = if remembered { load_from(&file) } else { Permissions::default() };
            let mut hub: Hub<&str> = Hub::new(store, Some(file.clone()));
            assert_eq!(hub.revoke_all(), remembered);
            assert!(copies.iter().all(|copy| !copy.exists()), "{tag}");
            std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
        }
    }

    #[test]
    fn an_answer_says_what_was_decided_and_how_to_undo_it() {
        let mut hub: Hub<u8> = Hub::new(Permissions::default(), None);
        let now = Instant::now();
        let p = ask_from(hub.request(Asker::Tab, 1, "https://a.com/x", Kind::Camera, 0, now));
        assert_eq!(hub.answer_with_notice(2, p.id, YES, now), None, "another tab's prompt");
        let (_, _, text) = hub.answer_with_notice(1, p.id, YES, now).unwrap();
        assert_eq!(text, "Permitido: https://a.com pode usar a câmera. Para desfazer: Configurações > Permissões dos sites.");
        let p = ask_from(hub.request(Asker::Tab, 1, "https://a.com/", Kind::MultipleDownloads, 0, now));
        let (_, _, text) = hub.answer_with_notice(1, p.id, Answer { allow: false, remember: false }, now).unwrap();
        assert_eq!(text, "Bloqueado: https://a.com não pode baixar vários arquivos. Vale só para este pedido.");
    }

    #[test]
    fn a_frame_private_or_late_answer_never_claims_to_be_remembered() {
        let mut hub: Hub<u8> = Hub::new(Permissions::default(), None);
        let now = Instant::now();
        let p = ask_from(hub.request_from(Asker::Tab, 1, "https://f.com/", "https://a.com/", Kind::Microphone, 0, now));
        let (_, _, text) = hub.answer_with_notice(1, p.id, YES, now).unwrap();
        assert_eq!(text, "Permitido: https://f.com (quadro dentro de https://a.com) pode usar o microfone. Vale só para este pedido.");
        let p = ask_from(hub.request(Asker::Private, 1, "https://a.com/", Kind::Geolocation, 0, now));
        let (_, _, text) = hub.answer_with_notice(1, p.id, YES, now).unwrap();
        assert_eq!(text, "Permitido: https://a.com pode saber sua localização. Vale só para este pedido.");
        let p = ask_from(hub.request(Asker::Tab, 1, "https://a.com/", Kind::Camera, 0, now));
        let (_, _, text) = hub.answer_with_notice(1, p.id, YES, now + ASK_TTL).unwrap();
        assert_eq!(text, "O pedido expirou. Bloqueado: https://a.com não pode usar a câmera. Vale só para este pedido.");
    }

    #[test]
    fn a_silent_refusal_warns_once_and_only_in_its_view() {
        let mut hub: Hub<u8> = Hub::new(Permissions::default(), None);
        hub.note_frame_blocked(1);
        assert_eq!(hub.take_refusal_notice(2), None);
        assert_eq!(hub.take_refusal_notice(1), Some("Bloqueado: um quadro dentro da página pediu uma permissão. Quadros não recebem permissão; se confiar nele, abra o endereço dele em uma aba."));
        assert_eq!(hub.take_refusal_notice(1), None);
        hub.note_unknown(1);
        assert_eq!(hub.take_refusal_notice(1), Some("Bloqueado: a página pediu uma permissão que o Godri não conhece."));
        assert_eq!(hub.take_refusal_notice(1), None);
    }

    #[test]
    fn a_looping_frame_is_warned_once_per_view_and_document() {
        let (mut hub, _) = hub("frame-flood");
        for note in [Hub::note_frame_blocked, Hub::note_unknown] {
            note(&mut hub, 1);
            assert!(hub.take_refusal_notice(1).is_some());
            note(&mut hub, 1);
            assert_eq!(hub.take_refusal_notice(1), None, "same document");
            note(&mut hub, 2);
            assert!(hub.take_refusal_notice(2).is_some(), "another view");
            hub.drop_view(1);
            note(&mut hub, 1);
            assert!(hub.take_refusal_notice(1).is_some(), "new document");
            hub.drop_view(1);
            hub.drop_view(2);
        }
    }
}

#[cfg(test)]
mod message_tests {
    use super::*;

    #[test]
    fn the_question_matches_the_web_bar() {
        let mut p = Prompt { id: 1, origin: "https://a.example".into(), kind: Kind::Microphone, can_remember: true, top_origin: None };
        assert_eq!(p.message(), "https://a.example quer usar o microfone");
        p.top_origin = Some("https://b.example".into());
        assert_eq!(p.message(), "https://a.example (quadro dentro de https://b.example) quer usar o microfone");
    }
}
