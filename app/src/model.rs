//! Everything the browser remembers and shows, apart from the windows:
//! tabs, library, settings and downloads.

use std::cell::{OnceCell, RefCell};
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use crate::agent::Gateway;
use crate::blocker::{self, Blocker};
use crate::filter_lists;
use crate::downloads::Downloads;
use crate::history_log::{Journal, Op};
use crate::library::Library;
use crate::memory;
use crate::saved_sessions::SavedSessions;
use crate::settings::Settings;
use crate::suggest;
use crate::winhttp;
use crate::state::{AgentView, BlockerView, Memory, State, StateCache, StatePush};
use crate::tabs::{PageEvent, Tabs};
use crate::tile_layouts::TileLayouts;
use crate::site_prefs::SitePrefs;
use crate::webpanels::WebPanels;
use crate::UserEvent;
use winit::event_loop::EventLoopProxy;

/// What `Model::new` needs; the blocker's rules are loaded as part of building it.
pub struct ModelParts {
    pub tabs: Tabs,
    pub library: Library,
    pub settings: Settings,
    pub sessions: SavedSessions,
    pub webpanels: WebPanels,
    pub tile_layouts: TileLayouts,
    pub downloads: Rc<RefCell<Downloads>>,
    pub sites: Rc<RefCell<SitePrefs>>,
    pub permissions: crate::permissions::Shared,
    pub agent: Option<Arc<Gateway>>,
    pub blocker: Arc<Blocker>,
    pub proxy: EventLoopProxy<UserEvent>,
}

pub struct Model {
    pub tabs: Tabs,
    pub library: Library,
    pub settings: Settings,
    /// Sessions the user saved by name.
    pub sessions: SavedSessions,
    /// Sites pinned to the side panel.
    pub webpanels: WebPanels,
    /// Tile layouts the user saved, per workspace.
    pub tile_layouts: TileLayouts,
    pub downloads: Rc<RefCell<Downloads>>,
    /// Per-site preferences, shared with the tabs.
    pub sites: Rc<RefCell<SitePrefs>>,
    /// Remembered site permissions and the prompts waiting for the user.
    pub permissions: crate::permissions::Shared,
    /// `None` when the pipe could not start (for example another Godri owns it).
    /// The pipe exists from launch but refuses everything until agent mode is on.
    pub agent: Option<Arc<Gateway>>,
    /// Decides which page requests are dropped; shared with the engines.
    pub blocker: Arc<Blocker>,
    /// Wakes the UI loop when the blocker's rules finish loading.
    pub proxy: EventLoopProxy<UserEvent>,
    /// When the filter lists were last checked for a newer download.
    blocker_checked: Option<Instant>,
    /// Append-only history journal written off the event loop (`None` without a data folder).
    history_log: Option<Journal>,
    /// Masked API keys ("••••1234") by provider kind; the keys themselves stay in the
    /// Credential Manager.
    pub ai_key_hints: std::collections::BTreeMap<&'static str, String>,
    /// Active profile of this process and the known profiles (registry snapshot).
    pub profile: crate::profiles::ProfileView,
    pub profiles: Vec<crate::profiles::ProfileView>,
    /// Latest omnibox request waiting for its semantic query vector (sequence, text).
    pub pending_omnibox: Option<(u64, String)>,
    /// The one thread that asks for remote suggestions, started by the first request.
    suggester: OnceCell<SuggestWorker>,
}

impl Model {
    /// Pulls page changes from the engines into tabs and history.
    /// True when the UI needs a new snapshot.
    pub fn refresh(&mut self, now: i64) -> bool {
        let refresh = self.tabs.refresh(self.settings.engine_policy());
        let mut to_embed: Vec<(u64, String, String)> = Vec::new();
        for event in refresh.events {
            let url = match &event {
                PageEvent::Committed { url, .. } | PageEvent::Retitled { url, .. } => url.clone(),
            };
            if let Some(op) = apply_page_event_logged(&mut self.library, event, now) {
                self.log_history(op);
                if self.settings.semantic_history() && self.settings.ai_provider().is_some() {
                    let entry = self.library.history.iter().find(|h| h.url == url).cloned();
                    if let Some(entry) = entry {
                        let ctx = crate::embed_index::PageContext::default();
                        if !self.library.semantic.contains(entry.id) && crate::embed_index::embedding_text(&entry.url, &entry.title, ctx).is_some() {
                            to_embed.push((entry.id, entry.url, entry.title));
                        }
                    }
                }
            }
        }
        for (id, url, title) in to_embed {
            self.spawn_semantic_visit(id, &url, &title);
        }
        let grouped = self.settings.auto_group() && self.tabs.suggest_groups();
        let automated = self.apply_automations(&refresh.loaded);
        refresh.changed || grouped || automated
    }

    /// Applies the per-site automations of tabs that just finished loading (once per load).
    /// Agent, private and non-Chromium tabs are skipped by `actions_for_load`.
    fn apply_automations(&mut self, loaded: &[u32]) -> bool {
        let rules = self.settings.automations();
        if rules.is_empty() {
            return false;
        }
        let mut changed = false;
        for &id in loaded {
            let Some((url, tab)) = self.tabs.automation_load(id) else { continue };
            for action in crate::ai_automations::actions_for_load(&rules, &url, tab) {
                match action {
                    crate::ai_automations::Action::Reader => {
                        if self.tabs.start_reader_on(id) {
                            changed = true;
                        }
                    }
                    crate::ai_automations::Action::Mute => {
                        if self.tabs.set_muted(id, true) {
                            changed = true;
                        }
                    }
                }
            }
        }
        changed
    }

    /// Writes the current history snapshot (compaction) and clears the journal.
    pub fn flush_history(&mut self) {
        let Self { library, history_log, .. } = self;
        if let Some(log) = history_log {
            if log.pending() {
                log.compact(&library.history);
            }
        }
    }

    /// Queues one history mutation to the background writer.
    pub fn log_history(&mut self, op: Op) {
        if let Some(log) = &mut self.history_log {
            log.record(op);
        }
    }

    /// `HistoryClear`: erases memory, snapshot and journal right away.
    pub fn clear_history(&mut self) {
        clear_history(&mut self.library, &mut self.history_log);
    }

    /// Stops the writer without saving (the exit clear erases the files).
    pub fn discard_history(&mut self) {
        if let Some(mut log) = self.history_log.take() {
            log.discard();
        }
    }

    /// Final compaction and writer shutdown (normal exit).
    /// False: not everything reached the disk within `limit`.
    pub fn finish_history(&mut self, limit: std::time::Duration) -> bool {
        self.flush_history();
        let Some(mut log) = self.history_log.take() else { return true };
        let saved = log.close_within(limit);
        if !saved {
            // Dropping it would wait for the stuck disk a second time.
            std::mem::forget(log);
        }
        saved
    }

    /// Flushes the history journal for a caller that cannot borrow the model.
    pub fn history_flusher(&self) -> Option<Box<dyn Fn(crate::writer::Done)>> {
        self.history_log.as_ref().map(Journal::flusher)
    }

    /// Periodic compaction in the background when the journal grew or aged.
    fn maybe_compact_history(&mut self) {
        let now = Instant::now();
        let Self { library, history_log, .. } = self;
        if let Some(log) = history_log {
            log.tick(&library.history, now);
        }
    }

    pub fn new(parts: ModelParts) -> Self {
        let ModelParts { tabs, library, settings, sessions, webpanels, tile_layouts, downloads, sites, permissions, agent, blocker, proxy } = parts;
        // Key hints come from the Credential Manager on a worker thread only when the settings
        // page asks for them (`UserEvent::AiKeyHints`), never on the startup path.
        let ai_key_hints = std::collections::BTreeMap::new();
        let profile = crate::profiles::current_profile();
        let profiles = crate::profiles::all_profiles();
        let history_log = crate::store::data_dir().map(Journal::open);
        let mut model = Self { tabs, library, settings, sessions, webpanels, tile_layouts, downloads, sites, permissions, agent, blocker, proxy, blocker_checked: None, history_log, ai_key_hints, profile, profiles, pending_omnibox: None, suggester: OnceCell::new() };
        model.sync_blocker();
        model.sync_download_dir();
        model
    }

    /// Hands the downloads the folder from the settings; an invalid saved value is dropped.
    pub fn sync_download_dir(&mut self) {
        let chosen = self.settings.download_dir().map(str::to_owned);
        self.settings.set_download_dir(chosen.as_deref());
        let mut downloads = self.downloads.borrow_mut();
        downloads.set_folder(self.settings.download_dir());
        downloads.set_ask_location(self.settings.ask_download_location());
        downloads.set_reveal_when_done(self.settings.reveal_downloads());
    }

    /// Hibernates idle tabs and renews old filter lists; true when visible state changed
    /// (a prompt expired or any engine was unloaded).
    pub fn tick(&mut self) -> bool {
        self.maybe_compact_history();
        let expired = self.permissions.borrow_mut().expire(Instant::now());
        let prompted = !expired.is_empty();
        crate::permissions::deny_all(expired);
        if self.settings.adblock_mode() != blocker::Mode::Off && filter_lists::recheck_due(self.blocker_checked, Instant::now()) {
            self.load_blocker_rules();
        }
        let (live_tabs, _) = self.tabs.counts();
        let downloading = self.downloads.borrow().any_running();
        self.tabs.save_reuse();
        // No live page can be over a memory ceiling: skip the process-tree scan.
        let used_mb = if live_tabs == 0 { 0 } else { crate::memory::cached_tree_megabytes() };
        let unloaded = self.tabs.hibernate_idle(
            self.settings.hibernate_minutes(),
            used_mb,
            self.settings.memory_ceiling_mb(),
            downloading,
        );
        prompted || unloaded
    }

    /// When the oldest waiting permission prompt expires.
    pub fn next_permission_deadline(&self) -> Option<Instant> {
        self.permissions.borrow().next_expire()
    }

    /// When the filter-list renewal check is due, if blocking is on.
    pub fn next_blocker_deadline(&self, now: Instant) -> Option<Instant> {
        if self.settings.adblock_mode() == blocker::Mode::Off {
            return None;
        }
        Some(self.blocker_checked.map_or(now, |t| t + filter_lists::RECHECK))
    }

    /// Opens a page asked for by the page menu of the Chromium view `view_id`.
    pub fn open_from_view(&mut self, view_id: u64, goal: &crate::page_menu::Goal, placement: crate::page_menu::Placement) -> bool {
        self.tabs.open_from_view(view_id, goal, placement, &self.settings)
    }

    /// Hands the blocker the user's mode and exceptions; builds the rules when the mode needs new ones.
    pub fn sync_blocker(&mut self) {
        let mode = self.settings.adblock_mode();
        if self.blocker.configure(mode, self.settings.adblock_allow()) {
            self.load_blocker_rules();
        }
        self.tabs.sync_request_filters();
    }

    /// Compiles the rules for the current mode on a worker thread: first from the
    /// cached lists (or the bundled fallback) so blocking starts at once, then
    /// again after downloading any list that is missing or a week old.
    fn load_blocker_rules(&mut self) {
        let mode = self.settings.adblock_mode();
        self.blocker_checked = Some(Instant::now());
        let (blocker, proxy) = (self.blocker.clone(), self.proxy.clone());
        crate::blocker_lists::load_async(
            mode,
            move || filter_lists::refresh(mode),
            move |engine| {
                blocker.install(mode, engine);
                let _ = proxy.send_event(UserEvent::StateChanged);
            },
        );
    }

    /// Hands a search suggestion request for the numbered `seq` to the worker thread. It does
    /// nothing unless the user turned suggestions on and the text may leave the machine; a
    /// request still waiting is then dropped too.
    pub fn suggest(&self, text: &str, seq: u64) {
        let request = suggestion_request(&self.settings, self.tabs.active_persists(), text);
        // The answer of an older request that is already on the wire is not delivered.
        suggest::LATEST.store(seq, Ordering::Relaxed);
        let Some(request) = request else {
            if let Some(worker) = self.suggester.get() {
                worker.post(None);
            }
            return;
        };
        let worker = self.suggester.get_or_init(|| {
            let proxy = self.proxy.clone();
            SuggestWorker::spawn(move || {
                let mut client = winhttp::Client::default();
                move |job: SuggestJob| {
                    let body = client.get(job.request.host, &job.request.path);
                    if suggest::LATEST.load(Ordering::Relaxed) == job.seq {
                        let phrases = body.map(|b| suggest::parse(&String::from_utf8_lossy(&b))).unwrap_or_default();
                        let _ = proxy.send_event(UserEvent::Suggestions(job.seq, phrases));
                    }
                }
            })
        });
        worker.post(Some(SuggestJob { seq, request }));
    }

    /// Bookmark and history rows for what is typed, for the native address bar. Read only and
    /// in memory: nothing is recorded or sent, so private and agent tabs may ask too.
    #[allow(dead_code)] // The native omnibox calls it once it is wired (M05).
    pub fn local_suggestions(&self, text: &str, now: i64) -> crate::omnibox::Answer {
        history_suggestions(&self.library, text, now)
    }

    /// The `onOmnibox` call that answers an `omnibox_query`.
    pub fn omnibox_script(&self, text: &str, seq: u64, now: i64) -> String {
        self.omnibox_script_semantic(text, seq, now, None)
    }

    /// The `onOmnibox` call with an optional query vector (only used while semantic search is on).
    pub fn omnibox_script_semantic(&self, text: &str, seq: u64, now: i64, vector: Option<&[f32]>) -> String {
        let vector = vector.filter(|_| self.settings.semantic_history());
        let answer = crate::omnibox::query_with_semantic(&self.library, text, now, vector);
        let json = serde_json::to_string(&answer).unwrap_or_else(|_| "null".into());
        format!("window.godri && window.godri.onOmnibox && window.godri.onOmnibox({seq},{json})")
    }

    /// Embeds one visited page in the background when semantic search is on and a provider is
    /// chosen. The worker only receives the clean title and host (see `embedding_text`).
    fn spawn_semantic_visit(&self, id: u64, url: &str, title: &str) {
        if !self.settings.semantic_history() || self.settings.ai_provider().is_none() {
            return;
        }
        if crate::embed_index::embedding_text(url, title, crate::embed_index::PageContext::default()).is_none() {
            return;
        }
        let settings = self.settings.clone();
        let (url, title) = (url.to_string(), title.to_string());
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let ctx = crate::embed_index::PageContext::default();
            let result = crate::ai_service::embed_visit(&settings, &url, &title, ctx, &crate::secret_store::CredentialManager, &crate::ai_chat::WinHttp);
            if let Some(Ok((_, vector))) = result {
                let _ = proxy.send_event(crate::UserEvent::SemanticIndexed(id, vector));
            }
        });
    }

    /// Starts the query embedding for the address bar. True when a worker was started and the
    /// answer will arrive later with `UserEvent::OmniboxVector`; false answers immediately.
    pub fn start_semantic_query(&mut self, text: &str, seq: u64) -> bool {
        if self.library.semantic.is_empty() {
            return false;
        }
        let Some(config) = query_provider(&self.settings, self.tabs.active_persists()) else { return false };
        let query = crate::embed_index::clean_title(text);
        if query.is_empty() {
            return false;
        }
        self.pending_omnibox = Some((seq, text.to_string()));
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let transport = crate::ai_chat::WinHttpQuick(8_000);
            let vector = crate::ai_chat::embed_with(&config, &crate::secret_store::CredentialManager, &transport, std::slice::from_ref(&query))
                .ok()
                .and_then(|mut vectors| vectors.drain(..).next());
            let _ = proxy.send_event(crate::UserEvent::OmniboxVector(seq, vector));
        });
        true
    }

    /// The warning for a permission the active tab was denied without being asked.
    pub fn take_refusal_notice(&self) -> Option<&'static str> {
        let view = self.tabs.active_view_id()?;
        self.permissions.borrow_mut().take_refusal_notice(view)
    }

    /// Builds `State` once for either full snapshot serialization or delta diffing.
    fn with_state<R>(&self, f: impl FnOnce(&State<'_>) -> R) -> R {
        let downloads = self.downloads.borrow();
        let (live_tabs, hibernated_tabs) = self.tabs.counts();
        let hub = self.permissions.borrow();
        let state = State {
            permission_prompt: self.tabs.active_view_id().and_then(|view| hub.current_prompt_for(view)),
            permissions: hub.entries(),
            tabs: self.tabs.view(),
            closed_count: self.tabs.closed_count(),
            workspaces: self.tabs.workspaces(),
            groups: self.tabs.groups(),
            bookmarks: &self.library.bookmarks,
            history: self.library.recent_history(),
            history_stats: crate::history::stats(&self.library.history),
            notes: &self.library.notes,
            reading: &self.library.reading,
            downloads: downloads.items(),
            sessions: self.sessions.summaries(),
            memory: Memory { app_mb: memory::app_megabytes(), live_tabs, hibernated_tabs },
            settings: self.settings.value(),
            web_panels: self.webpanels.items(),
            web_panel: self.tabs.panel_id(),
            panel_unread: self.tabs.panel_unread().into_iter().collect(),
            tile: self.tabs.tile_view(),
            tile_layouts: self.tile_layouts.views(),
            site: self.site_view(),
            profile: self.profile.clone(),
            profiles: self.profiles.clone(),
            blocker: BlockerView { mode: self.settings.adblock_mode().name(), ready: self.blocker.ready() },
            ai: crate::ai_service::view(&self.settings, &self.ai_key_hints),
            obscura: crate::obscura::view(self.settings.obscura_path()),
            agent: AgentView { enabled: self.settings.agent_mode() && self.agent.is_some(), active: self.agent.as_ref().is_some_and(|a| a.active()) },
        };
        f(&state)
    }

    /// The full state as the JSON the UI expects.
    #[allow(dead_code)]
    pub fn state_json(&self) -> String {
        self.with_state(|state| serde_json::to_string(state).unwrap_or_else(|_| "{}".into()))
    }

    /// Diffs the current state against `cache`, returning only the changed sections (or `None` if identical).
    pub fn state_push(&self, cache: &mut StateCache) -> Option<StatePush> {
        self.with_state(|state| cache.diff(state))
    }
}

impl Drop for Model {
    fn drop(&mut self) {
        let _ = self.finish_history(crate::closing::CLOSE_LIMIT);
    }
}

struct SuggestJob {
    seq: u64,
    request: suggest::Request,
}

#[derive(Default)]
struct SuggestSlot {
    /// The only waiting request: a newer one replaces it, so the queue never grows.
    job: Option<SuggestJob>,
    closed: bool,
    /// The worker is blocked with nothing to do.
    #[cfg(test)]
    idle: bool,
}

#[derive(Default)]
struct SuggestMailbox {
    slot: Mutex<SuggestSlot>,
    wake: Condvar,
}

impl SuggestMailbox {
    fn lock(&self) -> MutexGuard<'_, SuggestSlot> {
        self.slot.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Blocks, with no timer, until there is a request; `None` once closed.
    fn take(&self) -> Option<SuggestJob> {
        let mut slot = self.lock();
        loop {
            if slot.closed {
                return None;
            }
            if let Some(job) = slot.job.take() {
                return Some(job);
            }
            #[cfg(test)]
            {
                slot.idle = true;
            }
            slot = self.wake.wait(slot).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// One long-lived thread; dropping this tells it to end without waiting for it.
struct SuggestWorker(Arc<SuggestMailbox>);

impl SuggestWorker {
    /// `make` runs on the new thread and returns what handles each request there.
    fn spawn<F: FnMut(SuggestJob)>(make: impl FnOnce() -> F + Send + 'static) -> Self {
        let mailbox = Arc::new(SuggestMailbox::default());
        let inbox = mailbox.clone();
        std::thread::spawn(move || {
            let mut handle = make();
            while let Some(job) = inbox.take() {
                handle(job);
            }
        });
        Self(mailbox)
    }

    /// Replaces the waiting request (`None` only drops it). Never waits on the network.
    fn post(&self, job: Option<SuggestJob>) {
        self.0.lock().job = job;
        self.0.wake.notify_one();
    }
}

impl Drop for SuggestWorker {
    fn drop(&mut self) {
        self.0.lock().closed = true;
        self.0.wake.notify_one();
    }
}

/// Applies one engine page event to the history; true when history changed.
/// A title-only event for a URL not yet in history (the tab URL was set before
/// the engine reported) records the visit instead of being dropped.
fn apply_page_event(library: &mut Library, event: PageEvent, now: i64) -> bool {
    apply_page_event_logged(library, event, now).is_some()
}

/// The suggestion request for typed text, or `None` when it must not leave the machine (a
/// private or agent tab never sends it).
fn suggestion_request(settings: &Settings, active_persists: bool, text: &str) -> Option<suggest::Request> {
    if !active_persists || !settings.search_suggest() || !suggest::may_send(text) {
        return None;
    }
    suggest::request(settings.search_engine(), text)
}

/// Takes the library by shared reference only, so typing can never write to it or its journal.
fn history_suggestions(library: &Library, text: &str, now: i64) -> crate::omnibox::Answer {
    crate::omnibox::query(library, text, now)
}

/// The provider that may embed typed text for the semantic search, if any.
fn query_provider(settings: &Settings, active_persists: bool) -> Option<crate::ai_provider::ProviderConfig> {
    settings.ai_provider().filter(|_| active_persists && settings.semantic_history())
}

/// Like `apply_page_event`, also describing the mutation for the journal.
fn apply_page_event_logged(library: &mut Library, event: PageEvent, now: i64) -> Option<Op> {
    match event {
        PageEvent::Committed { url, title } => {
            let before = library.history.front().map(|h| h.id);
            if !library.record_visit(&url, &title, now) {
                return None;
            }
            let front = library.history.front()?;
            Some(if Some(front.id) == before {
                Op::Retitle { url: front.url.clone(), title: front.title.clone() }
            } else {
                Op::Visit { entry: front.clone() }
            })
        }
        PageEvent::Retitled { url, title } => {
            if library.retitle(&url, &title) {
                return Some(Op::Retitle { url, title });
            }
            let before = library.history.front().map(|h| h.id);
            if !library.record_visit(&url, &title, now) {
                return None;
            }
            let front = library.history.front()?;
            Some(if Some(front.id) == before {
                Op::Retitle { url: front.url.clone(), title: front.title.clone() }
            } else {
                Op::Visit { entry: front.clone() }
            })
        }
    }
}

/// The disk is erased even with nothing in memory: the files may not have loaded.
fn clear_history(library: &mut Library, log: &mut Option<Journal>) {
    library.clear_history();
    if let Some(log) = log {
        log.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retitled_for_unknown_url_records_the_visit() {
        let mut library = Library::default();
        let changed = apply_page_event(&mut library, PageEvent::Retitled { url: "https://a.com/".into(), title: "A".into() }, 1);
        assert!(changed);
        assert_eq!(library.history.len(), 1);
        assert_eq!(library.history[0].url, "https://a.com/");
        assert_eq!(library.history[0].title, "A");
    }

    #[test]
    fn retitled_for_existing_url_only_retitles() {
        let mut library = Library::default();
        assert!(library.record_visit("https://a.com/", "Old", 1));
        let changed = apply_page_event(&mut library, PageEvent::Retitled { url: "https://a.com/".into(), title: "New".into() }, 2);
        assert!(changed);
        assert_eq!(library.history.len(), 1);
        assert_eq!(library.history[0].title, "New");
    }

    #[test]
    fn typed_text_of_a_private_tab_never_leaves_the_machine() {
        let settings = Settings::from_value(serde_json::json!({
            "searchSuggest": true,
            "semanticHistory": true,
            "aiProvider": { "kind": "ollama", "model": "llama3" }
        }))
        .unwrap();
        assert!(suggestion_request(&settings, true, "rust").is_some());
        assert!(query_provider(&settings, true).is_some());
        assert_eq!(suggestion_request(&settings, false, "rust"), None);
        assert!(query_provider(&settings, false).is_none());
    }

    fn job(seq: u64) -> SuggestJob {
        SuggestJob { seq, request: suggest::Request { host: "example.invalid", path: format!("/{seq}") } }
    }

    /// A worker whose fetch reports each request and then holds until the test lets it go.
    fn held_worker() -> (SuggestWorker, std::sync::mpsc::Receiver<u64>, std::sync::mpsc::Sender<()>) {
        let (started, starts) = std::sync::mpsc::channel();
        let (release, held) = std::sync::mpsc::channel::<()>();
        let worker = SuggestWorker::spawn(move || {
            move |job: SuggestJob| {
                let _ = started.send(job.seq);
                let _ = held.recv();
            }
        });
        (worker, starts, release)
    }

    #[test]
    fn latest_request_wins() {
        let (worker, starts, release) = held_worker();
        worker.post(Some(job(1)));
        assert_eq!(starts.recv(), Ok(1));
        for seq in 2..=4 {
            worker.post(Some(job(seq)));
        }
        release.send(()).unwrap();
        assert_eq!(starts.recv(), Ok(4));
        drop(worker);
        release.send(()).unwrap();
        // The thread ends and drops its sender: nothing else was fetched.
        assert!(starts.recv().is_err());
    }

    #[test]
    fn the_suggestion_queue_holds_one_request_and_a_refused_one_empties_it() {
        let worker = SuggestWorker(Arc::default());
        for seq in 1..=1000 {
            worker.post(Some(job(seq)));
        }
        assert_eq!(worker.0.lock().job.as_ref().map(|j| j.seq), Some(1000));
        worker.post(None);
        assert!(worker.0.lock().job.is_none());
    }

    #[test]
    fn an_idle_suggestion_worker_blocks_until_closed() {
        let (worker, starts, _release) = held_worker();
        let mailbox = worker.0.clone();
        // `idle` is set under the lock right before the untimed wait that releases it.
        while !mailbox.lock().idle {
            std::thread::yield_now();
        }
        assert_eq!(starts.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty));
        drop(worker);
        assert!(starts.recv().is_err(), "closing wakes the thread and it ends");
    }

    #[test]
    fn native_keystroke_yields_history_suggestions() {
        let mut library = Library::default();
        assert!(library.record_visit("https://rust-lang.org/", "Rust", 1));
        let before = library.history.clone();
        let mut typed = String::new();
        for key in "rust".chars() {
            typed.push(key);
            let answer = history_suggestions(&library, &typed, 2);
            assert_eq!(answer.items.len(), 1, "{typed}");
            assert_eq!(answer.items[0].url, "https://rust-lang.org/");
            assert_eq!(answer.inline, Some(format!("{typed}{}", &"rust-lang.org"[typed.len()..])), "{typed}");
        }
        // Reading suggestions records nothing: no typed count, no new visit.
        assert_eq!(library.history, before);
    }

    #[test]
    fn committed_records_the_visit() {
        let mut library = Library::default();
        let changed = apply_page_event(&mut library, PageEvent::Committed { url: "https://a.com/".into(), title: "A".into() }, 1);
        assert!(changed);
        assert_eq!(library.history.len(), 1);
        assert_eq!(library.history[0].url, "https://a.com/");
        assert_eq!(library.history[0].title, "A");
    }

    #[test]
    fn journal_ops_match_the_history_changes() {
        let mut library = Library::default();
        let first = apply_page_event_logged(&mut library, PageEvent::Committed { url: "https://a.com/".into(), title: "A".into() }, 1).unwrap();
        assert_eq!(first, Op::Visit { entry: library.history[0].clone() });
        let repeat = apply_page_event_logged(&mut library, PageEvent::Committed { url: "https://a.com/".into(), title: "A".into() }, 2);
        assert_eq!(repeat, None, "no journal line when nothing changed");
        let retitle = apply_page_event_logged(&mut library, PageEvent::Retitled { url: "https://a.com/".into(), title: "B".into() }, 3).unwrap();
        assert_eq!(retitle, Op::Retitle { url: "https://a.com/".into(), title: "B".into() });
        let other = apply_page_event_logged(&mut library, PageEvent::Committed { url: "https://b.com/".into(), title: "C".into() }, 4).unwrap();
        assert!(matches!(other, Op::Visit { entry } if entry.url == "https://b.com/" && entry.title == "C"));
    }

    #[test]
    fn clearing_history_erases_the_disk_even_with_nothing_in_memory() {
        let dir = std::env::temp_dir().join(format!("godri-model-clear-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(crate::history_log::FILE), r#"[{"id":1,"url":"https://a.com/","title":"A","time":1}]"#).unwrap();
        let mut log = Some(Journal::open(dir.clone()));
        super::clear_history(&mut Library::default(), &mut log);
        log.as_mut().unwrap().sync();
        assert!(crate::history_log::load_from(&dir).is_empty());
        drop(log);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
