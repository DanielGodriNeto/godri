//! Tab list: lifecycle, organization, hibernation and which engine view is
//! visible. Internal pages (`godri://…`) and hibernated tabs have no engine.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::agent::rules as scope;
use crate::closed::{ClosedStack, ClosedTab};
use crate::engine::{Bounds, Engine, EngineKind};
use crate::factory::EngineFactory;
use crate::gesture::ViewRole;
use crate::hibernate::{self, Candidate};
use crate::reuse::{self, Reuse};
use crate::page_menu::{self, Goal, Placement};
use crate::reader::{self, Article};
use crate::router::{pick_engine, to_url};
use crate::rules::{self, Rules};
use crate::servo_engine::ServoHost;
use crate::session::{Session, SessionTab};
use crate::settings::{EnginePolicy, Settings};
use crate::state::{GroupView, TabView, TileView};
use crate::tile::{self, Tile};
use crate::grouping::{self, GroupModel, Source};
use crate::tab_policy::{self, Remaining};
use crate::tab_meta::{group_color, initial_title, is_internal};

mod agent;
#[cfg(test)]
mod invariants;
mod private;

pub use agent::{AgentInfo, AgentTab};

/// Outcome of attempting to start a find-in-page step on the active tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FindStart {
    NoPage,
    Unsupported,
    Started,
}

fn classify_find(has_engine: bool, started: bool) -> FindStart {
    if !has_engine {
        FindStart::NoPage
    } else if started {
        FindStart::Started
    } else {
        FindStart::Unsupported
    }
}

#[cfg(test)]
mod find_start_tests {
    use super::{classify_find, FindStart};

    #[test]
    fn classifies_no_page_unsupported_and_started() {
        assert_eq!(classify_find(false, false), FindStart::NoPage);
        assert_eq!(classify_find(false, true), FindStart::NoPage);
        assert_eq!(classify_find(true, false), FindStart::Unsupported);
        assert_eq!(classify_find(true, true), FindStart::Started);
    }
}

pub const START_PAGE: &str = "godri://start";
const DEFAULT_WORKSPACE: &str = "Geral";
const MIN_ZOOM: f64 = 0.25;
const MAX_ZOOM: f64 = 5.0;
/// Wait after a page finishes loading before the thumbnail, so it has painted.
const THUMB_DELAY: Duration = Duration::from_millis(1200);
/// Fewest time between two thumbnails of one tab.
const THUMB_GAP: Duration = Duration::from_secs(4);

/// One coalesced event-loop timer for the active tab's thumbnail instead of a thread
/// sleeping per activation or page load.
#[derive(Default)]
struct ThumbQueue {
    due: Option<(u32, Instant)>,
}

impl ThumbQueue {
    fn schedule(&mut self, id: u32, now: Instant) {
        self.due = Some((id, now + THUMB_DELAY));
    }

    fn deadline(&self) -> Option<Instant> {
        self.due.map(|(_, at)| at)
    }

    fn take_due(&mut self, now: Instant) -> Option<u32> {
        let (id, at) = self.due?;
        if now < at {
            return None;
        }
        self.due = None;
        Some(id)
    }

    fn cancel(&mut self, id: u32) {
        if self.due.is_some_and(|(cur, _)| cur == id) {
            self.due = None;
        }
    }
}

struct Tab {
    id: u32,
    url: String,
    title: String,
    /// `None` for internal pages and hibernated tabs.
    engine: Option<Box<dyn Engine>>,
    /// Engine used last, or to be used on revival.
    kind: EngineKind,
    pinned: bool,
    hibernated: bool,
    loading: bool,
    group: Option<String>,
    group_suggested: bool,
    /// The user decided this tab's group (or rejected a suggestion).
    group_locked: bool,
    workspace: String,
    zoom: f64,
    /// False until the tab's first page view got the zoom its site (or the default) asks for.
    zoom_known: bool,
    last_active: Instant,
    /// The engine was told to pause after this idle stretch; cleared when shown again.
    suspended: bool,
    /// When the user last made this tab the active one (for "close to the most recent").
    used_at: Option<Instant>,
    /// When the last thumbnail of this tab was requested.
    last_thumb: Option<Instant>,
    /// Last known page scroll offset (CSS px), kept across a discard/restore in memory only.
    scroll: (f64, f64),
    /// Set only on tabs the browser created for an AI agent.
    agent: Option<AgentTab>,
    /// The article shown in place of the page (reader view), if on.
    reader: Option<Article>,
    /// Opened as a private tab: nothing about it may reach the disk or a learning model
    /// (docs/issues/privacy.md). Every writer asks `persists()`.
    private: bool,
}

/// A tab as the assistant sees it before reading.
pub struct AssistantTab {
    pub id: u32,
    pub title: String,
    /// Opened by an AI agent (it may hold pages behind the user's logins).
    pub agent: bool,
    pub private: bool,
    /// A web page in a Chromium view that can run the extraction script.
    pub readable: bool,
}

impl AssistantTab {
    /// Whether this tab may ever join the assistant context. A private tab never
    /// enters; an agent tab still asks for the user's consent before reading.
    pub fn in_context(&self) -> bool {
        !self.private
    }
}

/// What a page did, for the history.
pub enum PageEvent {
    /// The tab committed a new URL.
    Committed { url: String, title: String },
    /// Same URL, new title.
    Retitled { url: String, title: String },
}

#[derive(Default)]
pub struct Refresh {
    /// Anything the UI shows changed.
    pub changed: bool,
    pub events: Vec<PageEvent>,
    /// Tabs whose page finished loading.
    pub loaded: Vec<u32>,
}

/// What a page view currently has applied, so `sync_views` only calls the engine
/// for real changes (hidden tabs are not toggled or resized on every tab switch).
#[derive(Clone, Copy, Debug, PartialEq)]
struct ViewApplied {
    visible: bool,
    bounds: Option<Bounds>,
}

impl ViewApplied {
    /// State of a tab the tracker has not seen spawn: Chromium views are assumed shown,
    /// Servo's host window hidden. Spawned tabs use `tab_spawned` with the real state.
    fn new(kind: EngineKind, bounds: Option<Bounds>) -> Self {
        match kind {
            EngineKind::Chromium => Self { visible: true, bounds },
            EngineKind::Servo => Self { visible: false, bounds: None },
        }
    }

    fn want_visible(&mut self, visible: bool) -> bool {
        if self.visible == visible {
            false
        } else {
            self.visible = visible;
            true
        }
    }

    fn want_bounds(&mut self, bounds: Bounds) -> bool {
        if self.bounds == Some(bounds) {
            false
        } else {
            self.bounds = Some(bounds);
            true
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct ViewChange {
    bounds: bool,
    visible: bool,
    /// Desired visibility when `visible` is true.
    show: bool,
}

#[derive(Default)]
struct ViewStates {
    tabs: HashMap<u32, ViewApplied>,
    panels: HashMap<u32, ViewApplied>,
    servo_shown: bool,
}

impl ViewStates {
    fn tab_spawned(&mut self, id: u32, kind: EngineKind, bounds: Bounds) {
        self.tabs.insert(id, ViewApplied::new(kind, Some(bounds)));
    }

    /// The engine was claimed hidden (a prewarmed view): the tracker must not assume shown.
    fn tab_started_hidden(&mut self, id: u32) {
        if let Some(applied) = self.tabs.get_mut(&id) {
            applied.visible = false;
        }
    }

    /// Records a new tab engine. Its real shown state comes from the engine, not from the kind.
    fn engine_spawned(&mut self, id: u32, kind: EngineKind, bounds: Bounds, engine: &dyn Engine) {
        self.tab_spawned(id, kind, bounds);
        if !engine.is_visible() {
            self.tab_started_hidden(id);
        }
    }

    fn panel_spawned(&mut self, id: u32, bounds: Bounds) {
        self.panels.insert(id, ViewApplied { visible: false, bounds: Some(bounds) });
    }

    fn tab_change(&mut self, id: u32, kind: EngineKind, shown: Option<Bounds>) -> ViewChange {
        let applied = self.tabs.entry(id).or_insert_with(|| ViewApplied::new(kind, None));
        let mut change = ViewChange::default();
        match shown {
            Some(bounds) => {
                change.bounds = applied.want_bounds(bounds);
                change.visible = applied.want_visible(true);
                change.show = true;
            }
            None => change.visible = applied.want_visible(false),
        }
        change
    }

    fn panel_change(&mut self, id: u32, rect: Option<Bounds>) -> ViewChange {
        let applied = self.panels.entry(id).or_insert(ViewApplied { visible: false, bounds: None });
        let mut change = ViewChange::default();
        match rect {
            Some(bounds) => {
                change.bounds = applied.want_bounds(bounds);
                change.visible = applied.want_visible(true);
                change.show = true;
            }
            None => change.visible = applied.want_visible(false),
        }
        change
    }
}

pub struct Tabs {
    factory: EngineFactory,
    rules: Rules,
    tabs: Vec<Tab>,
    active: usize,
    next_id: u32,
    layout: Option<Bounds>,
    closed: ClosedStack,
    workspaces: Vec<String>,
    model: GroupModel,
    /// Tabs shown side by side while one of them is active.
    tile: Tile,
    /// Web panel views opened this session; they stay alive in the background so
    /// their titles (unread counts) keep updating.
    panels: Vec<PanelView>,
    /// The panel shown in the side panel.
    panel_open: Option<u32>,
    /// Where the UI put the panel body; `None` until it reports.
    panel_rect: Option<Bounds>,
    /// A UI overlay (menu, dropdown, dialog) covers the page area: every page view is hidden.
    overlay: bool,
    /// Small popups (menus, dropdowns, cards) over the page: the UI layer is raised and clipped to
    /// them, so the page stays visible. Servo tabs cannot be covered this way and hide instead.
    popups: Vec<Bounds>,
    /// How likely the user is to come back to each site's tabs (local, counters only).
    reuse: Reuse,
    /// Last visibility/bounds given to each live view, so sync only sends changes.
    views: ViewStates,
    /// Last background working-set trim, for the trim cooldown.
    last_trim: Option<Instant>,
    /// Pending thumbnail capture timer for the active Chromium tab.
    thumb_due: ThumbQueue,
    /// The manual swap held back because the page had unsent text; a repeat confirms it.
    swap_confirm: Option<SwapConfirm>,
}

/// A manual engine swap held back because the page had unsent text.
#[derive(Debug, PartialEq, Eq)]
struct SwapConfirm {
    index: usize,
    url: String,
    /// The engine's edit count when the swap was held back; new typing changes it.
    edits: u64,
}

/// Shown on the first swap request while the page holds unsent text.
const UNSENT_TEXT_WARNING: &str = "Há texto não enviado nesta aba. Troque de novo para continuar e descartar o texto.";

/// True when `now` repeats the held-back swap: same tab, same address, no text typed since.
fn swap_confirmed(earlier: Option<&SwapConfirm>, now: &SwapConfirm) -> bool {
    earlier == Some(now)
}

/// One open web panel: its list id and its Chromium view.
struct PanelView {
    id: u32,
    engine: Box<dyn Engine>,
}

impl Tabs {
    pub fn new(factory: EngineFactory) -> Self {
        Self {
            factory,
            rules: rules::load(),
            tabs: Vec::new(),
            active: 0,
            swap_confirm: None,
            next_id: 1,
            layout: None,
            closed: ClosedStack::default(),
            workspaces: vec![DEFAULT_WORKSPACE.to_string()],
            model: grouping::load(),
            tile: Tile::default(),
            panels: Vec::new(),
            panel_open: None,
            panel_rect: None,
            overlay: false,
            popups: Vec::new(),
            reuse: reuse::load(),
            views: ViewStates::default(),
            last_trim: None,
            thumb_due: ThumbQueue::default(),
        }
    }

    /// The Servo host; `None` until the first Servo tab builds it.
    pub fn servo_host(&self) -> Option<&ServoHost> {
        self.factory.servo.get().map(|h| &**h)
    }

    pub fn prewarm_chromium(&self) {
        self.factory.prewarm();
    }

    pub fn request_chromium_prewarm(&self) {
        self.factory.request_prewarm();
    }

    pub fn prewarm_servo(&self) -> bool {
        self.factory.prewarm_servo()
    }

    pub fn needs_prewarm(&self) -> bool {
        !self.factory.has_warm()
    }

    pub fn needs_servo_prewarm(&self) -> bool {
        !self.factory.has_servo()
    }

    /// Which idle prewarms the current tabs call for under `policy`: `(chromium, servo)`.
    pub fn prewarm_plan(&self, policy: EnginePolicy) -> (bool, bool) {
        prewarm_plan_for(&self.tabs, &self.rules, policy)
    }

    /// Earliest pending thumbnail capture, for the event loop deadline.
    pub fn thumb_deadline(&self) -> Option<Instant> {
        self.thumb_due.deadline()
    }

    /// Takes the pending thumbnail if its delay has passed.
    pub fn fire_thumb_due(&mut self, now: Instant) {
        if let Some(id) = self.thumb_due.take_due(now) {
            self.capture_thumb(id);
        }
    }
    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    /// Id of the active tab, if there is one.
    pub fn active_id(&self) -> Option<u32> {
        self.tabs.get(self.active).map(|t| t.id)
    }

    /// Turns mouse gestures on or off. The flag is checked in Rust on every message.
    pub fn set_gestures(&self, on: bool) {
        self.factory.gestures.set(on);
    }

    /// Turns two-button (rocker) gestures on or off. Checked in Rust on every message.
    pub fn set_rocker(&self, on: bool) {
        self.factory.rocker.set(on);
    }

    /// Turns "only HTTPS" on or off for the open user tabs and the new ones.
    pub fn set_https_only(&self, on: bool) {
        self.factory.https_only.set(on);
    }

    /// Opens `url` in the user tab that owns Chromium view `view_id`. False when none does.
    pub fn upgrade_view(&mut self, view_id: u64, url: &str) -> bool {
        let owner = self.tabs.iter().find(|t| t.agent.is_none() && t.engine.as_ref().and_then(|e| e.view_id()) == Some(view_id));
        let Some(engine) = owner.and_then(|t| t.engine.as_ref()) else { return false };
        engine.load(url);
        true
    }

    /// Turns password saving and autofill on or off, in the open user tabs and the new ones.
    pub fn set_passwords(&self, on: bool) {
        self.factory.passwords.set(on);
        for tab in self.tabs.iter().filter(|t| t.agent.is_none()) {
            if let Some(engine) = &tab.engine {
                engine.set_password_autofill(on);
            }
        }
    }

    /// Re-evaluates each view's network request filter after a blocker or site preference change.
    pub fn sync_request_filters(&self) {
        for tab in &self.tabs {
            if let Some(engine) = &tab.engine {
                engine.sync_request_filter();
            }
        }
    }

    pub fn gestures_on(&self) -> bool {
        self.factory.gestures.get()
    }

    pub fn rocker_on(&self) -> bool {
        self.factory.rocker.get()
    }

    /// The gesture sender id of the active tab's view, if it has one.
    pub fn active_view_id(&self) -> Option<u64> {
        self.tabs.get(self.active)?.engine.as_ref()?.view_id()
    }

    pub fn is_active(&self, id: u32) -> bool {
        self.tabs.get(self.active).is_some_and(|t| t.id == id)
    }

    // ---- lifecycle ----

    /// Opens `text` (URL or search) in a new active tab of the current workspace.
    pub fn open(&mut self, text: &str, settings: &Settings) {
        self.open_as(text, settings, false);
    }

    /// Like `open`, but the tab is private: it saves nothing and teaches nothing (`Tab::persists`).
    pub fn open_private(&mut self, text: &str, settings: &Settings) {
        self.open_as(text, settings, true);
    }

    /// Like `open`, but the tab is created hibernated (no engine yet) and becomes the active
    /// tab; the engine is built later by `load_active` (CLI URLs wait for the first frame).
    pub fn open_lazy(&mut self, text: &str, settings: &Settings) {
        self.open_with(text, settings, false, true);
    }

    /// Like `open_lazy`, for a private tab (never uses the warm pool; does not persist).
    pub fn open_private_lazy(&mut self, text: &str, settings: &Settings) {
        self.open_with(text, settings, true, true);
    }

    fn open_as(&mut self, text: &str, settings: &Settings, private: bool) {
        self.open_with(text, settings, private, false);
    }

    fn open_with(&mut self, text: &str, settings: &Settings, private: bool, lazy: bool) {
        let url = to_url(text, settings.search_engine());
        let workspace = self.active_workspace();
        let beside = self.tabs.get(self.active).map(|t| (self.active, t.pinned));
        let hibernated = lazy && lazy_tab_flags(&url, private).0;
        self.push_tab(url.clone(), initial_title(&url), workspace, hibernated);
        if let Some(tab) = self.tabs.last_mut() {
            tab.private = private;
        }
        let at = tab_policy::insert_index(settings.new_tab_at(), beside, self.tabs.len() - 1);
        if let Some(tab) = self.tabs.pop() {
            self.tabs.insert(at, tab);
        }
        if lazy {
            let now = Instant::now();
            self.touch_shown_at(now);
            self.active = at;
            if let Some(tab) = self.tabs.get_mut(at) {
                tab.last_active = now;
                tab.used_at = Some(now);
            }
        } else {
            self.activate(at, settings);
        }
    }

    /// Builds the engine of the active tab if it is a web tab still hibernated (lazy CLI open).
    pub fn load_active(&mut self, settings: &Settings) -> bool {
        let Some(tab) = self.tabs.get(self.active) else { return false };
        if !needs_engine(tab) {
            return false;
        }
        self.activate(self.active, settings);
        true
    }

    /// Opens a page from the page menu of the tab whose view has
    /// `view_id`. The new tab sits next to its source; `Stack` joins the source's stack, made
    /// from the source's site when it has none. False when no tab of the user owns that view.
    pub fn open_from_view(&mut self, view_id: u64, goal: &Goal, placement: Placement, settings: &Settings) -> bool {
        let owner = |t: &Tab| t.agent.is_none() && t.engine.as_ref().and_then(|e| e.view_id()) == Some(view_id);
        self.open_next_to(owner, goal, placement, settings)
    }

    /// Like `open_from_view`, for the page menu of a Servo tab.
    pub fn open_from_servo(&mut self, id: servo::WebViewId, goal: &Goal, placement: Placement, settings: &Settings) -> bool {
        let owner = |t: &Tab| t.agent.is_none() && t.engine.as_ref().and_then(|e| e.servo_id()) == Some(id);
        self.open_next_to(owner, goal, placement, settings)
    }

    /// Page address of the user tab that owns Chromium view `view_id`, for notes from the page
    /// menu. Private and agent tabs give `None`: nothing chosen in them may be kept.
    pub fn url_of_view(&self, view_id: u64) -> Option<String> {
        let tab = self.tabs.iter().find(|t| !t.private && t.agent.is_none() && t.engine.as_ref().and_then(|e| e.view_id()) == Some(view_id))?;
        self.kept_page_url(tab)
    }

    /// Like `url_of_view`, for the Servo view `id`.
    pub fn url_of_servo(&self, id: servo::WebViewId) -> Option<String> {
        let tab = self.tabs.iter().find(|t| !t.private && t.agent.is_none() && t.engine.as_ref().and_then(|e| e.servo_id()) == Some(id))?;
        self.kept_page_url(tab)
    }

    fn kept_page_url(&self, tab: &Tab) -> Option<String> {
        let url = tab.url.clone();
        (!url.is_empty() && !crate::tab_meta::is_internal(&url)).then_some(url)
    }

    fn open_next_to(&mut self, owner: impl Fn(&Tab) -> bool, goal: &Goal, placement: Placement, settings: &Settings) -> bool {
        let Some(source) = self.tabs.iter().position(owner) else { return false };
        let Some(url) = page_menu::goal_url(goal, settings.search_engine()) else { return false };
        let (workspace, pinned, source_id) = (self.tabs[source].workspace.clone(), self.tabs[source].pinned, self.tabs[source].id);
        let private = child_is_private(&self.tabs[source]);
        let stack = (placement == Placement::Stack).then(|| self.tabs[source].group.clone().unwrap_or_else(|| page_menu::stack_name(&self.tabs[source].url)));
        let active_id = self.tabs.get(self.active).map(|t| t.id);
        self.push_tab(url.clone(), initial_title(&url), workspace, false);
        let new_id = self.tabs.pop().map(|mut tab| {
            tab.private = private;
            let id = tab.id;
            self.tabs.insert(page_menu::insert_at(source, pinned, self.tabs.len()), tab);
            id
        });
        let Some(new_id) = new_id else { return false };
        if let Some(name) = stack {
            if self.tabs[source].group.is_none() {
                self.set_group(source_id, Some(name.clone()));
            }
            self.set_group(new_id, Some(name));
        }
        let new_index = self.position(new_id).unwrap_or(0);
        if placement == Placement::Foreground {
            self.activate(new_index, settings);
        } else {
            self.active = active_id.and_then(|id| self.position(id)).unwrap_or(self.active);
            self.ensure_engine(new_index, settings);
            self.sync_views();
        }
        true
    }

    pub fn select(&mut self, id: u32, settings: &Settings) {
        if self.is_active(id) {
            return;
        }
        if let Some(i) = self.position(id) {
            self.note_switch(i);
            self.activate(i, settings);
        }
    }

    /// Teaches the reuse chances that the front tab was left and tab `to` came back.
    /// Agent tabs and private tabs write nothing.
    fn note_switch(&mut self, to: usize) {
        if to == self.active {
            return;
        }
        note_switch_between(&mut self.reuse, self.tabs.get(self.active), self.tabs.get(to), reuse::today());
    }

    /// Saves the reuse chances if they changed.
    pub fn save_reuse(&mut self) {
        if !self.reuse.take_dirty() {
            return;
        }
        if self.reuse.len() == 0 {
            reuse::erase();
        } else {
            reuse::save(&self.reuse);
        }
    }

    /// A history entry for `url` was deleted: forget its site too (the next save writes it).
    /// The whole site goes even if other entries of it remain; that is the safer side.
    pub fn forget_reuse(&mut self, url: &str) {
        self.reuse.forget(url);
    }

    /// Forgets what was learned about sites, in memory and on disk ("clear history").
    pub fn clear_reuse(&mut self) {
        self.reuse.clear();
        self.reuse.take_dirty();
        reuse::erase();
    }

    pub fn close(&mut self, id: u32, settings: &Settings) {
        self.close_tab(id, settings, true);
    }

    /// Removes a tab; `remember` puts it on the reopen stack.
    fn close_tab(&mut self, id: u32, settings: &Settings, remember: bool) {
        let Some(i) = self.position(id) else { return };
        let tab = self.tabs.remove(i);
        self.thumb_due.cancel(tab.id);
        self.views.tabs.remove(&tab.id);
        self.tile.remove(id);
        if let Some(entry) = closed_entry(&tab, remember) {
            self.closed.push(entry);
        }
        if self.tabs.is_empty() {
            self.open(START_PAGE, settings);
            return;
        }
        let remaining: Vec<Remaining> = self.tabs.iter().map(|t| Remaining { used_at: t.used_at, same_workspace: t.workspace == tab.workspace }).collect();
        let active = tab_policy::active_after_close(i, self.active, &remaining, settings.close_to());
        self.activate(active, settings);
    }

    pub fn reopen_closed(&mut self, settings: &Settings) {
        let Some(closed) = self.closed.pop() else { return };
        let workspace = self.active_workspace();
        self.push_tab(closed.url, closed.title, workspace, false);
        self.activate(self.tabs.len() - 1, settings);
    }

    pub fn closed_count(&self) -> usize {
        self.closed.len()
    }

    fn active_workspace(&self) -> String {
        let active = self.tabs.get(self.active).filter(|t| t.workspace != scope::WORKSPACE);
        active.map_or_else(|| DEFAULT_WORKSPACE.to_string(), |t| t.workspace.clone())
    }

    fn position(&self, id: u32) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    fn push_tab(&mut self, url: String, title: String, workspace: String, hibernated: bool) {
        let url = crate::tab_meta::canonical_internal(&url).into_owned();
        self.ensure_workspace(&workspace);
        let tab = Tab {
            id: self.next_id,
            url,
            title,
            engine: None,
            kind: EngineKind::Servo,
            pinned: false,
            hibernated,
            loading: false,
            group: None,
            group_suggested: false,
            group_locked: false,
            workspace,
            zoom: 1.0,
            zoom_known: false,
            last_active: Instant::now(),
            suspended: false,
            used_at: None,
            last_thumb: None,
            scroll: (0.0, 0.0),
            agent: None,
            reader: None,
            private: false,
        };
        self.next_id += 1;
        self.tabs.push(tab);
    }

    fn ensure_workspace(&mut self, name: &str) {
        if !self.workspaces.iter().any(|w| w == name) {
            self.workspaces.push(name.to_string());
        }
    }

    // ---- engines ----

    /// Makes `index` the active tab, reviving it if needed.
    /// Switching between already-live tabs is pure-Rust and only toggles the two changing views.
    fn activate(&mut self, index: usize, settings: &Settings) {
        if index >= self.tabs.len() {
            return;
        }
        let now = Instant::now();
        self.touch_shown_at(now);
        self.active = index;
        self.swap_confirm = None;
        if let Some(tab) = self.tabs.get_mut(index) {
            tab.last_active = now;
            tab.suspended = false;
            tab.used_at = Some(now);
        }
        self.ensure_engine(index, settings);
        self.sync_views();
        let thumb_id = self.tabs.get(index).filter(|t| {
            t.engine.as_ref().is_some_and(|e| e.kind() == EngineKind::Chromium) && may_thumbnail(t)
        }).map(|t| t.id);
        if let Some(id) = thumb_id {
            self.schedule_thumb(id);
        }
    }

    /// Coalesces a thumbnail timer for `id` into the event loop instead of spawning a
    /// sleeping thread per activation or page load.
    fn schedule_thumb(&mut self, id: u32) {
        if !self.is_active(id) {
            return;
        }
        let Some(tab) = self.tabs.iter().find(|t| t.id == id) else { return };
        if !may_thumbnail(tab) || !tab.engine.as_ref().is_some_and(|e| e.kind() == EngineKind::Chromium) {
            return;
        }
        if tab.last_thumb.is_some_and(|t| t.elapsed() < THUMB_GAP) {
            return;
        }
        self.thumb_due.schedule(id, Instant::now());
    }

    /// Takes a thumbnail of the active tab for the hover card and the cycler.
    /// Only Chromium tabs of the user, at most one every few seconds.
    pub fn capture_thumb(&mut self, id: u32) {
        let Some(index) = self.position(id).filter(|&i| i == self.active) else { return };
        let proxy = self.factory.proxy.clone();
        let tab = &mut self.tabs[index];
        let recent = tab.last_thumb.is_some_and(|t| t.elapsed() < THUMB_GAP);
        let Some(engine) = tab.engine.as_ref().filter(|_| may_thumbnail(tab) && !recent) else { return };
        let sent = engine.capture(
            false,
            Box::new(move |bytes| {
                if let Some(bytes) = bytes {
                    let _ = proxy.send_event(crate::UserEvent::Thumb(id, bytes));
                }
            }),
        );
        if sent {
            tab.last_thumb = Some(Instant::now());
        }
    }

    /// Gives a web tab without an engine one (new or hibernated tab).
    fn ensure_engine(&mut self, index: usize, settings: &Settings) {
        let Some(tab) = self.tabs.get(index) else { return };
        if !needs_engine(tab) {
            return;
        }
        // Agent tabs always run on Chromium: Servo views get no agent role, so no agent guards.
        let kind = if tab.agent.is_some() {
            EngineKind::Chromium
        } else {
            engine_for(tab, pick_engine(&tab.url, &self.rules, settings.engine_policy()))
        };
        self.spawn_engine(index, kind, &[]);
    }

    /// Replaces the engine of tab `index` with a new one of `kind` on its URL.
    /// False when the view could not be created; the tab then keeps what it had.
    fn spawn_engine(&mut self, index: usize, kind: EngineKind, cookies: &[String]) -> bool {
        let _span = crate::startup_trace::span("tabs::spawn_engine");
        let spawn_bounds = self.factory.bounds.get();
        let Some(tab) = self.tabs.get_mut(index) else { return false };
        let kind = engine_for(tab, kind);
        let cookies = carried_cookies(tab, cookies);
        let Ok(engine) = self.factory.create(kind, &tab.url, cookies, role_of(tab)) else { return false };
        if !tab.zoom_known && tab.agent.is_none() {
            tab.zoom = self.factory.sites.borrow().zoom_for_url(&tab.url);
            tab.zoom_known = true;
        }
        if tab.zoom != 1.0 {
            engine.set_zoom(tab.zoom);
        }
        let (proxy, id) = (self.factory.proxy.clone(), tab.id);
        engine.on_focus(Box::new(move || {
            let _ = proxy.send_event(crate::UserEvent::TileFocus(id));
        }));
        let restore_scroll = tab.scroll;
        engine.scroll_to(restore_scroll.0, restore_scroll.1);
        self.views.engine_spawned(id, kind, spawn_bounds, engine.as_ref());
        tab.engine = Some(engine);
        tab.kind = kind;
        tab.hibernated = false;
        tab.suspended = false;
        true
    }

    /// Positions of the tiled tabs that can still be shown side by side, in
    /// screen order; empty when fewer than two qualify.
    fn tile_members(&self) -> Vec<usize> {
        let members: Vec<usize> = self
            .tile
            .ids()
            .iter()
            .filter_map(|id| self.position(*id))
            .filter(|i| self.tile_ready(&self.tabs[*i]))
            .collect();
        if members.len() < tile::MIN_TILES {
            return Vec::new();
        }
        members
    }

    /// A tab can sit in a tile when a Chromium view shows its page.
    fn tile_ready(&self, tab: &Tab) -> bool {
        tab.agent.is_none() && tab.reader.is_none() && tab.engine.as_ref().is_some_and(|e| e.kind() == EngineKind::Chromium)
    }

    /// Marks every tab on screen as used now, so idle time counts from when it leaves the screen.
    fn touch_shown(&mut self) {
        self.touch_shown_at(Instant::now());
    }

    fn touch_shown_at(&mut self, now: Instant) {
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.last_active = now;
        }
        if self.tile.ids().is_empty() {
            return;
        }
        let members = self.tile_members();
        if members.contains(&self.active) {
            for i in members {
                self.tabs[i].last_active = now;
            }
        }
    }

    fn single_shown(&self) -> Option<(usize, Bounds)> {
        let area = self.layout.filter(|_| !self.page_hidden())?;
        self.tabs
            .get(self.active)
            .filter(|t| t.reader.is_none() && t.engine.is_some())
            .map(|_| (self.active, area))
    }

    /// Tabs on screen now with the rect each one fills.
    fn shown_views(&self) -> Vec<(usize, Bounds)> {
        if self.tile.ids().is_empty() {
            return self.single_shown().into_iter().collect();
        }
        let Some(area) = self.layout.filter(|_| !self.page_hidden()) else { return Vec::new() };
        let members = self.tile_members();
        if members.contains(&self.active) {
            let rects = tile::layout(area, members.len(), &self.tile.split_for(members.len()));
            return members.into_iter().zip(rects).collect();
        }
        self.single_shown().into_iter().collect()
    }

    /// Shows the engines of the tabs on screen inside the UI's layout rect and
    /// hides everything else, including the Servo window. Only changed views are touched.
    fn sync_views(&mut self) {
        self.sync_panel();
        let tiled = if self.tile.ids().is_empty() { Vec::new() } else { self.shown_views() };
        let single = if self.tile.ids().is_empty() { self.single_shown() } else { None };
        let mut servo_shown = false;
        let mut hidden_any = false;
        let mut shown_now = Vec::new();
        for (i, tab) in self.tabs.iter().enumerate() {
            let Some(engine) = &tab.engine else { continue };
            let kind = engine.kind();
            let bounds = if let Some((active, area)) = single {
                (i == active).then_some(area)
            } else {
                tiled.iter().find(|(j, _)| *j == i).map(|(_, b)| *b)
            };
            let change = self.views.tab_change(tab.id, kind, bounds);
            if change.bounds {
                if let Some(bounds) = bounds {
                    engine.set_bounds(bounds);
                }
            }
            if change.visible {
                engine.set_visible(change.show);
                if change.show {
                    shown_now.push(i);
                } else {
                    hidden_any = true;
                }
            }
            if bounds.is_some() && kind == EngineKind::Servo {
                servo_shown = true;
            }
        }
        for i in shown_now {
            self.tabs[i].suspended = false;
        }
        if hidden_any {
            self.trim_background_memory(false);
        }
        if servo_shown {
            self.views.servo_shown = true;
        } else if self.views.servo_shown {
            if let Some(host) = self.servo_host() {
                host.window.set_visible(false);
            }
            self.views.servo_shown = false;
        }
    }

    /// Shows the web panel view in the rect the UI reported, or hides it.
    fn sync_panel(&mut self) {
        let rect = self.panel_rect.filter(|r| !self.page_hidden() && r.width >= 1.0 && r.height >= 1.0);
        for panel in &self.panels {
            let wanted = rect.filter(|_| self.panel_open == Some(panel.id));
            let change = self.views.panel_change(panel.id, wanted);
            if change.bounds {
                if let Some(rect) = wanted {
                    panel.engine.set_bounds(rect);
                }
            }
            if change.visible {
                panel.engine.set_visible(change.show);
            }
        }
    }

    /// Shows web panel `id` in the side panel, creating its view the first time
    /// (on `url`, with its saved zoom and phone layout). False when the view
    /// could not be created.
    pub fn open_panel(&mut self, id: u32, url: &str, zoom: f64, mobile: bool) -> bool {
        let bounds = self.factory.bounds.get();
        if !self.panels.iter().any(|p| p.id == id) {
            let Ok(engine) = self.factory.create(EngineKind::Chromium, url, &[], ViewRole::Panel) else { return false };
            engine.set_visible(false);
            Self::style_panel(engine.as_ref(), zoom, mobile);
            self.panels.push(PanelView { id, engine });
            self.views.panel_spawned(id, bounds);
        }
        self.panel_open = Some(id);
        self.sync_panel();
        true
    }

    /// Applies a panel's saved zoom and phone layout to a fresh view.
    fn style_panel(engine: &dyn Engine, zoom: f64, mobile: bool) {
        if zoom != 1.0 {
            engine.set_zoom(zoom);
        }
        if mobile && engine.set_mobile(true) {
            engine.reload();
        }
    }

    /// Hides the side panel's page; its view keeps running in the background.
    pub fn close_panel(&mut self) {
        self.panel_open = None;
        self.panel_rect = None;
        self.sync_panel();
    }

    /// Destroys every page view: tab engines, web panels and agent tabs. The tab list stays (the
    /// session was saved before). True only when every engine confirmed it ended its page.
    pub fn destroy_views(&mut self) -> bool {
        self.factory.clear_warm();
        self.panel_open = None;
        self.panel_rect = None;
        let mut all = true;
        for panel in self.panels.drain(..) {
            all &= panel.engine.destroy();
        }
        self.views.panels.clear();
        for tab in &mut self.tabs {
            if let Some(engine) = tab.engine.take() {
                all &= engine.destroy();
            }
            tab.hibernated = true;
            tab.loading = false;
        }
        self.views.tabs.clear();
        all
    }

    /// Ends panel `id`'s view for good (the panel was removed).
    pub fn drop_panel(&mut self, id: u32) {
        self.panels.retain(|p| p.id != id);
        self.views.panels.remove(&id);
        if self.panel_open == Some(id) {
            self.close_panel();
        }
    }

    /// Id of the web panel shown in the side panel.
    pub fn panel_id(&self) -> Option<u32> {
        self.panel_open
    }

    /// Changes the zoom of panel `id`'s live view, if it has one.
    pub fn set_panel_zoom(&self, id: u32, level: f64) {
        if let Some(panel) = self.panels.iter().find(|p| p.id == id) {
            panel.engine.set_zoom(level);
        }
    }

    /// Switches panel `id`'s live view to the phone (or desktop) layout and reloads it.
    pub fn set_panel_mobile(&self, id: u32, mobile: bool) {
        if let Some(panel) = self.panels.iter().find(|p| p.id == id) {
            if panel.engine.set_mobile(mobile) {
                panel.engine.reload();
            }
        }
    }

    /// Unread count of each live panel that has one, from its page title.
    pub fn panel_unread(&self) -> Vec<(u32, u32)> {
        self.panels
            .iter()
            .filter_map(|p| p.engine.snapshot().1.map(|title| (p.id, crate::webpanels::unread_count(&title))))
            .filter(|(_, n)| *n > 0)
            .collect()
    }

    /// The UI reports where the panel body is (height 0 while overlays are open).
    pub fn set_panel_rect(&mut self, rect: Bounds) {
        if self.panel_rect == Some(rect) {
            return;
        }
        self.panel_rect = Some(rect);
        self.sync_panel();
    }

    /// Ids of the tabs shown side by side (empty when not tiled).
    pub fn tiled_ids(&self) -> Vec<u32> {
        self.tile_members().into_iter().map(|i| self.tabs[i].id).collect()
    }

    /// Shows `ids` side by side (2 to 4 Chromium tabs); the first becomes
    /// active unless the active tab is one of them.
    pub fn tile_tabs(&mut self, ids: &[u32], settings: &Settings) -> Result<(), &'static str> {
        let ready = ids.iter().all(|id| self.position(*id).is_some_and(|i| self.tile_ready(&self.tabs[i])));
        if !ready {
            return Err("Só abas Chromium abertas podem ficar lado a lado.");
        }
        if !self.tile.set(ids) {
            return Err("Escolha de 2 a 4 abas diferentes para o lado a lado.");
        }
        if !self.tile.contains(self.tabs[self.active].id) {
            if let Some(i) = self.position(ids[0]) {
                self.activate(i, settings);
            }
        }
        self.sync_views();
        Ok(())
    }

    /// A click gave tab `id`'s view the keyboard: when it is in the tile set on
    /// screen, it becomes the active tab so the address bar follows it. True when
    /// the active tab changed.
    pub fn focus_tile(&mut self, id: u32, settings: &Settings) -> bool {
        let members = self.tile_members();
        let Some(index) = self.position(id).filter(|i| members.contains(i) && members.contains(&self.active)) else { return false };
        if index == self.active {
            return false;
        }
        self.activate(index, settings);
        true
    }

    /// Sets the column and row shares of the tiles on screen (the UI's dividers).
    /// False when the shares do not fit the tiles.
    pub fn tile_resize(&mut self, cols: &[f64], row: f64) -> bool {
        if !self.tile.set_split(cols, row) {
            return false;
        }
        self.sync_views();
        true
    }

    /// The tiles on screen and how they share the area; `None` unless the
    /// active tab is in a visible set.
    pub fn tile_view(&self) -> Option<TileView> {
        let members = self.tile_members();
        if !members.contains(&self.active) {
            return None;
        }
        let split = self.tile.split_for(members.len());
        let ids = members.into_iter().map(|i| self.tabs[i].id).collect();
        Some(TileView { ids, cols: split.cols, row: split.row })
    }

    /// Workspace, addresses and shares of the tiles on screen, for saving a layout.
    pub fn tile_snapshot(&self) -> Option<(String, Vec<String>, tile::Split)> {
        let view = self.tile_view()?;
        let urls = layout_urls(&self.tabs, &view.ids);
        let workspace = self.tabs[self.active].workspace.clone();
        Some((workspace, urls, tile::Split { cols: view.cols, row: view.row }))
    }

    /// Brings a saved layout back: each address uses the tab already open for it in
    /// `workspace` (or a new tab there), on a Chromium view, then they are tiled.
    pub fn apply_tile(&mut self, workspace: &str, urls: &[String], split: &tile::Split, settings: &Settings) -> Result<(), &'static str> {
        let mut ids: Vec<u32> = Vec::new();
        for url in urls {
            let reuse = self.tabs.iter().position(|t| t.workspace == workspace && t.url == *url && t.agent.is_none() && t.persists() && !ids.contains(&t.id));
            let index = reuse.unwrap_or_else(|| {
                self.push_tab(url.clone(), initial_title(url), workspace.to_string(), false);
                self.tabs.len() - 1
            });
            if !self.ensure_chromium(index) {
                return Err("Não foi possível abrir uma das páginas do layout.");
            }
            ids.push(self.tabs[index].id);
        }
        self.tile_tabs(&ids, settings)?;
        self.tile.set_split(&split.cols, split.row);
        self.sync_views();
        Ok(())
    }

    /// Makes tab `index` show its page in a Chromium view (reviving or rebuilding it).
    /// The site is not remembered as a Chromium site.
    fn ensure_chromium(&mut self, index: usize) -> bool {
        let Some(tab) = self.tabs.get(index) else { return false };
        let cookies = match tab.engine.as_ref() {
            Some(e) if e.kind() == EngineKind::Chromium => return true,
            Some(e) => crate::cookie_transfer::scoped_for(&tab.url, &e.cookies(&tab.url)),
            None => Vec::new(),
        };
        self.spawn_engine(index, EngineKind::Chromium, &cookies)
    }

    pub fn untile(&mut self) {
        self.touch_shown();
        self.tile.clear();
        self.sync_views();
    }

    /// Stores the content rect the UI reported. No-op when unchanged.
    pub fn set_layout(&mut self, bounds: Bounds) {
        if self.layout == Some(bounds) {
            return;
        }
        self.layout = Some(bounds);
        self.factory.bounds.set(bounds);
        self.sync_views();
    }

    /// The UI opened or closed an overlay over the page area: hide or restore the page views.
    pub fn set_overlay(&mut self, open: bool) {
        if self.overlay == open {
            return;
        }
        self.overlay = open;
        self.sync_views();
    }

    /// The UI reports the rects of the popups open over the page (empty when none).
    pub fn set_popups(&mut self, rects: Vec<Bounds>) {
        if self.popups == rects {
            return;
        }
        let was_hidden = self.page_hidden();
        self.popups = rects;
        if was_hidden != self.page_hidden() {
            self.sync_views();
        }
    }

    /// Popup rects the UI layer must show above the page now; empty when the page is hidden instead.
    pub fn raised_popups(&self) -> &[Bounds] {
        if self.overlay || self.active_engine() == Some(EngineKind::Servo) {
            return &[];
        }
        &self.popups
    }

    /// Where page views show now. The raised UI layer must not cover these, except under a popup.
    pub fn page_cutouts(&self) -> Vec<Bounds> {
        let mut rects: Vec<Bounds> = self.shown_views().into_iter().map(|(_, b)| b).collect();
        let panel = self.panel_rect.filter(|r| self.panel_open.is_some() && r.width >= 1.0 && r.height >= 1.0);
        rects.extend(panel);
        rects
    }

    /// Page views are hidden by a full overlay, or by a popup the UI layer cannot be raised over (Servo).
    fn page_hidden(&self) -> bool {
        self.overlay || (!self.popups.is_empty() && self.active_engine() == Some(EngineKind::Servo))
    }

    /// Manual swap of the active tab; the choice is remembered for the site. When the page holds
    /// unsent text, the first request is held back with a warning; a repeat on the same tab and
    /// address, with no new text, swaps and discards the text. Returns the warning, if any.
    pub fn swap_engine(&mut self) -> Option<String> {
        let active = self.active;
        let (kind, dirty, now) = {
            let current = self.tabs.get(active).filter(|t| t.agent.is_none() && t.persists()).and_then(|t| t.engine.as_ref());
            let engine = current?;
            let now = SwapConfirm { index: active, url: self.tabs[active].url.clone(), edits: engine.form_edits() };
            (engine.kind().other(), engine.form_dirty(), now)
        };
        // A swap rebuilds the page, so unsent form text would be lost.
        if dirty {
            let earlier = self.swap_confirm.take();
            if !swap_confirmed(earlier.as_ref(), &now) {
                self.swap_confirm = Some(now);
                return Some(UNSENT_TEXT_WARNING.to_string());
            }
        }
        self.swap_confirm = None;
        self.rebuild_on(active, kind);
        None
    }

    /// Servo could not show a page: move that tab to Chromium for good.
    /// Returns a message for the user when a tab was moved.
    pub fn on_servo_failed(&mut self, id: servo::WebViewId, reason: &str) -> Option<String> {
        let index = self
            .tabs
            .iter()
            .position(|t| t.engine.as_ref().and_then(|e| e.servo_id()) == Some(id))?;
        let host = rules::host_of(&self.tabs[index].url).unwrap_or_default();
        self.rebuild_on(index, EngineKind::Chromium);
        Some(format!("O Servo {reason} em {host}; a aba foi para o Chromium."))
    }

    /// Rebuilds a tab on `kind`, carrying the URL and the site's cookies.
    fn rebuild_on(&mut self, index: usize, kind: EngineKind) {
        let Some(tab) = self.tabs.get(index) else { return };
        let Some(engine) = &tab.engine else { return };
        let url = tab.url.clone();
        let persists = tab.persists();
        let cookies = if persists { crate::cookie_transfer::scoped_for(&url, &engine.cookies(&url)) } else { Vec::new() };
        self.spawn_engine(index, kind, &cookies);
        if remembers_engine_choice(persists) && self.rules.remember(&url, kind) {
            rules::save(&self.rules);
        }
        self.sync_views();
    }

    pub fn navigate(&mut self, text: &str, settings: &Settings) {
        self.swap_confirm = None;
        let url = to_url(text, settings.search_engine());
        let Some(tab) = self.tabs.get_mut(self.active) else { return };
        let from = std::mem::replace(&mut tab.url, url.clone());
        tab.zoom_known = false;
        if is_internal(&url) {
            tab.title = initial_title(&url);
            tab.engine = None;
            tab.hibernated = false;
            self.sync_views();
            return;
        }
        let wanted = if tab.agent.is_some() {
            EngineKind::Chromium
        } else {
            engine_for(tab, pick_engine(&url, &self.rules, settings.engine_policy()))
        };
        if tab.engine.as_ref().is_some_and(|e| e.kind() == wanted) {
            apply_site_zoom(tab, &from, &self.factory.sites.borrow());
            tab.zoom_known = true;
            if let Some(engine) = &tab.engine {
                engine.load(&url);
            }
            return;
        }
        tab.title = url.clone();
        self.spawn_engine(self.active, wanted, &[]);
        self.sync_views();
    }

    pub fn with_active(&self, f: impl FnOnce(&dyn Engine)) {
        let engine = self.tabs.get(self.active).and_then(|t| t.engine.as_ref());
        if let Some(engine) = engine {
            f(engine.as_ref());
        }
    }

    /// What the active tab is, for the Picture-in-Picture gate (`None` without tabs).
    pub fn pip_facts(&self) -> Option<crate::pip::TabFacts> {
        let tab = self.tabs.get(self.active)?;
        Some(crate::pip::TabFacts {
            internal: is_internal(&tab.url),
            agent: tab.agent.is_some(),
            hibernated: tab.hibernated,
            engine: tab.engine.as_ref().map(|e| e.kind()),
        })
    }

    /// Starts the Picture-in-Picture toggle on the active tab. False when it cannot run.
    /// The page's answer reaches the event loop later as `UserEvent::PictureInPicture`.
    pub fn start_picture_in_picture(&self) -> bool {
        let Some(tab) = self.tabs.get(self.active).filter(|t| t.agent.is_none() && !t.hibernated) else { return false };
        let Some(engine) = tab.engine.as_ref() else { return false };
        let (proxy, id) = (self.factory.proxy.clone(), tab.id);
        engine.eval(
            crate::pip::SCRIPT,
            Box::new(move |json| {
                let _ = proxy.send_event(crate::UserEvent::PictureInPicture(id, 0, json));
            }),
        )
    }

    /// What the active tab is, for the install-as-app gate (`None` without tabs).
    pub fn pwa_facts(&self) -> Option<crate::pwa::TabFacts> {
        let tab = self.tabs.get(self.active)?;
        Some(crate::pwa::TabFacts {
            internal: is_internal(&tab.url),
            agent: tab.agent.is_some(),
            private: tab.private,
            hibernated: tab.hibernated,
            has_engine: tab.engine.is_some(),
            web: tab.url.starts_with("https://") || tab.url.starts_with("http://"),
        })
    }

    /// Asks the active tab for its manifest link and manifest text. The answer reaches the
    /// event loop later as `UserEvent::PwaPage`. False when the tab cannot be asked.
    pub fn collect_pwa(&self) -> bool {
        let Some(tab) = self.tabs.get(self.active).filter(|t| t.agent.is_none() && !t.private && !t.hibernated && !is_internal(&t.url)) else { return false };
        let Some(engine) = tab.engine.as_ref() else { return false };
        let proxy = self.factory.proxy.clone();
        engine.eval(
            crate::pwa::SCRIPT,
            Box::new(move |json| {
                let _ = proxy.send_event(crate::UserEvent::PwaPage(json));
            }),
        )
    }

    /// Reads the settled answer of the Picture-in-Picture script from tab `id`.
    pub fn poll_picture_in_picture(&self, id: u32, attempt: u32) -> bool {
        let Some(tab) = self.tabs.iter().find(|t| t.id == id) else { return false };
        let Some(engine) = tab.engine.as_ref() else { return false };
        let proxy = self.factory.proxy.clone();
        engine.eval(
            crate::pip::POLL,
            Box::new(move |json| {
                let _ = proxy.send_event(crate::UserEvent::PictureInPicture(id, attempt, json));
            }),
        )
    }

    /// Outcome of starting a find-in-page step on the active tab.
    pub fn find_step(&self, text: &str, backwards: bool, clear: bool) -> FindStart {
        let proxy = self.factory.proxy.clone();
        let mut has_engine = false;
        let mut started = false;
        self.with_active(|engine| {
            has_engine = true;
            started = engine.find(
                text,
                backwards,
                clear,
                Box::new(move |json| {
                    if let Some(result) = crate::find::parse_result(&json) {
                        let _ = proxy.send_event(crate::UserEvent::FindResult(result));
                    }
                }),
            );
        });
        classify_find(has_engine, started)
    }

    /// Starts a find-in-page step on the active tab. False when its engine
    /// cannot run a search (hibernated or internal tabs). The page's
    /// answer reaches the UI later as `UserEvent::FindResult`.
    pub fn find(&self, text: &str, backwards: bool, clear: bool) -> bool {
        matches!(self.find_step(text, backwards, clear), FindStart::Started)
    }

    /// Gives the keyboard focus back to the active tab's page.
    pub fn focus_page(&self) {
        self.with_active(|engine| engine.focus_page());
    }

    /// Starts reading the active tab's page for the reader view. False when
    /// it cannot (hibernated, internal or agent tabs). The article
    /// reaches the event loop later as `UserEvent::Reader`.
    pub fn start_reader(&self) -> bool {
        let Some(id) = self.tabs.get(self.active).map(|t| t.id) else { return false };
        self.start_reader_on(id)
    }

    /// Like `start_reader`, for tab `id` (an automation can open the reader of a tab that
    /// just finished loading, active or not). Same refusals.
    pub fn start_reader_on(&self, id: u32) -> bool {
        let Some(tab) = self.tabs.iter().find(|t| t.id == id).filter(|t| t.agent.is_none() && t.reader.is_none()) else { return false };
        let Some(engine) = tab.engine.as_ref() else { return false };
        let (proxy, id, url) = (self.factory.proxy.clone(), tab.id, tab.url.clone());
        engine.eval(
            reader::SCRIPT,
            Box::new(move |json| {
                let _ = proxy.send_event(crate::UserEvent::Reader(id, url.clone(), json));
            }),
        )
    }

    /// What the automation hook needs about tab `id`: its address and load flags. `None` for
    /// an unknown tab.
    pub fn automation_load(&self, id: u32) -> Option<(String, crate::ai_automations::TabLoad)> {
        let tab = self.tabs.iter().find(|t| t.id == id)?;
        let web = tab.url.starts_with("https://") || tab.url.starts_with("http://");
        let chromium = tab.engine.as_ref().is_some_and(|e| e.kind() == EngineKind::Chromium);
        Some((tab.url.clone(), crate::ai_automations::TabLoad { agent: tab.agent.is_some(), private: tab.private, readable: web && chromium, reader_on: tab.reader.is_some() }))
    }

    /// Asks the active web page which feeds it announces. The answer reaches the event loop later
    /// as `UserEvent::FeedCandidates`. False when the tab cannot be asked (agent, internal, no script engine).
    pub fn detect_feeds(&self) -> bool {
        let Some(tab) = self.tabs.get(self.active).filter(|t| t.agent.is_none() && t.reader.is_none()) else { return false };
        if !tab.url.starts_with("https://") && !tab.url.starts_with("http://") {
            return false;
        }
        let Some(engine) = tab.engine.as_ref() else { return false };
        let (proxy, url) = (self.factory.proxy.clone(), tab.url.clone());
        engine.eval(
            crate::feeds::DETECT_SCRIPT,
            Box::new(move |json| {
                let _ = proxy.send_event(crate::UserEvent::FeedCandidates(url.clone(), json));
            }),
        )
    }

    /// What the assistant needs to know about tab `id` before it may read it. `None` for an
    /// unknown tab.
    pub fn assistant_tab(&self, id: u32) -> Option<AssistantTab> {
        let tab = self.tabs.iter().find(|t| t.id == id)?;
        let readable = readable_page(&tab.url, tab.engine.as_ref().map(|e| e.kind()));
        Some(AssistantTab { id, title: tab.title.clone(), agent: tab.agent.is_some(), private: tab.private, readable })
    }

    /// Asks tab `id` for its text for the assistant. The answer reaches the event loop later as
    /// `UserEvent::AssistantPage`. False when the tab cannot be read now.
    pub fn read_for_assistant(&self, req: u64, id: u32) -> bool {
        let Some(tab) = self.tabs.iter().find(|t| t.id == id) else { return false };
        if tab.private || !readable_page(&tab.url, tab.engine.as_ref().map(|e| e.kind())) {
            return false;
        }
        let Some(engine) = tab.engine.as_ref() else { return false };
        let (proxy, url) = (self.factory.proxy.clone(), tab.url.clone());
        engine.eval(
            reader::SCRIPT,
            Box::new(move |json| {
                let _ = proxy.send_event(crate::UserEvent::AssistantPage(req, id, url.clone(), json));
            }),
        )
    }

    /// Asks tab `id` for its text to translate. The answer reaches the event loop later as
    /// `UserEvent::TranslatePage`. False when the tab cannot be read now: only web pages in a
    /// Chromium view can run the extraction script, so a Servo tab never waits on a callback.
    pub fn read_for_translation(&self, req: u64, id: u32) -> bool {
        let Some(tab) = self.tabs.iter().find(|t| t.id == id) else { return false };
        if !may_translate(tab) {
            return false;
        }
        let Some(engine) = tab.engine.as_ref() else { return false };
        let (proxy, url) = (self.factory.proxy.clone(), tab.url.clone());
        engine.eval(
            reader::SCRIPT,
            Box::new(move |json| {
                let _ = proxy.send_event(crate::UserEvent::TranslatePage(req, id, url.clone(), json));
            }),
        )
    }

    /// Starts a PNG capture of the active tab's page for the user. False when
    /// it cannot (hibernated, internal, reader or agent tabs, or the whole page in Servo). The
    /// picture reaches the event loop later as `UserEvent::Shot`.
    pub fn capture_active(&self, full: bool, delivery: crate::capture::Delivery) -> bool {
        let Some(tab) = self.tabs.get(self.active).filter(|t| t.agent.is_none() && t.reader.is_none()) else { return false };
        let Some(engine) = tab.engine.as_ref() else { return false };
        let proxy = self.factory.proxy.clone();
        let done = Box::new(move |bytes| {
            let _ = proxy.send_event(crate::UserEvent::Shot(delivery, bytes));
        });
        if full {
            return engine.capture_full(done);
        }
        engine.capture(true, done)
    }

    /// Opens the print dialog of the active tab. False when it cannot print (not Chromium,
    /// hibernated, an agent tab, or showing the reader view).
    pub fn print_active(&self) -> bool {
        self.tabs.get(self.active).filter(|t| t.agent.is_none() && t.reader.is_none()).and_then(|t| t.engine.as_ref()).is_some_and(|e| e.print())
    }

    /// Saves the active tab as a PDF in `dir`, under a name made from its title that no
    /// existing file has. The result arrives later as `UserEvent::PdfSaved`. `Err` says why
    /// it could not start; nothing is left behind then.
    pub fn save_pdf_active(&self, dir: &std::path::Path, options: crate::print::PdfOptions) -> Result<(), crate::print::Refusal> {
        use crate::print::Refusal;
        let tab = self.tabs.get(self.active).filter(|t| t.agent.is_none() && t.reader.is_none()).ok_or(Refusal::Engine)?;
        let engine = tab.engine.as_ref().ok_or(Refusal::Engine)?;
        let path = crate::print::reserve_pdf(dir, &tab.title).ok_or(Refusal::Folder)?;
        let (proxy, saved_path) = (self.factory.proxy.clone(), path.clone());
        let started = engine.save_pdf(&path, options, Box::new(move |ok| {
            if !ok {
                let _ = std::fs::remove_file(&saved_path);
            }
            let _ = proxy.send_event(crate::UserEvent::PdfSaved(ok.then_some(saved_path)));
        }));
        if started {
            return Ok(());
        }
        let _ = std::fs::remove_file(&path);
        Err(Refusal::Engine)
    }

    /// Puts the article the page returned in place of tab `id`'s page and
    /// returns its JSON for the UI. `None` when there is no article, or the
    /// tab moved on to another page meanwhile.
    pub fn open_reader(&mut self, id: u32, url: &str, json: &str) -> Option<String> {
        let article = reader::parse(json)?;
        let text = serde_json::to_string(&article).ok()?;
        let tab = self.tabs.iter_mut().find(|t| t.id == id && t.url == url && t.agent.is_none())?;
        tab.reader = Some(article);
        self.sync_views();
        Some(text)
    }

    /// Leaves the reader view of the active tab. False when it was not on.
    pub fn close_reader(&mut self) -> bool {
        let Some(tab) = self.tabs.get_mut(self.active).filter(|t| t.reader.is_some()) else { return false };
        tab.reader = None;
        self.sync_views();
        true
    }

    /// True while the active tab is in reader view.
    pub fn reader_active(&self) -> bool {
        self.tabs.get(self.active).is_some_and(|t| t.reader.is_some())
    }

    /// Sets the page zoom of the active tab, clamped to 25%–500%, and returns the address of
    /// the page it applies to.
    pub fn set_zoom(&mut self, level: f64) -> Option<(String, f64)> {
        if !level.is_finite() {
            return None;
        }
        let tab = self.tabs.get_mut(self.active)?;
        tab.zoom = level.clamp(MIN_ZOOM, MAX_ZOOM);
        tab.zoom_known = true;
        if let Some(engine) = &tab.engine {
            engine.set_zoom(tab.zoom);
        }
        may_remember_site(tab).then(|| (tab.url.clone(), tab.zoom))
    }

    /// False when the active tab is private or an agent's: nothing chosen in it may be kept.
    pub fn active_persists(&self) -> bool {
        private::active_tab_persists(self.tabs.get(self.active))
    }

    /// Address of the active tab.
    pub fn active_url(&self) -> Option<&str> {
        self.tabs.get(self.active).map(|t| t.url.as_str())
    }

    /// Engine of the active tab; `None` for internal pages and hibernated tabs.
    pub fn active_engine(&self) -> Option<EngineKind> {
        self.tabs.get(self.active)?.engine.as_ref().map(|e| e.kind())
    }

    /// Requests the blocker dropped on the active tab's current page.
    pub fn active_blocked(&self) -> u32 {
        self.tabs.get(self.active).and_then(|t| t.engine.as_ref()).map_or(0, |e| e.blocked())
    }

    // ---- hibernation ----

    /// Unloads a tab's engine now. The active tab is never hibernated, and tab protections
    /// (site on "never hibernate", sound/media, call, download) still apply.
    pub fn hibernate(&mut self, id: u32) -> bool {
        match self.position(id) {
            Some(i) if i != self.active && !self.tile.contains(id) => {
                let allowed = {
                    let sites = self.factory.sites.borrow();
                    let candidate = candidate_of(&self.tabs[i], false, false, crate::reuse::NEUTRAL, &sites);
                    hibernate::can_hibernate(&candidate, &candidate.signals(false))
                };
                allowed && self.unload(i)
            }
            _ => false,
        }
    }

    fn unload(&mut self, index: usize) -> bool {
        let Some(tab) = self.tabs.get_mut(index) else { return false };
        if !may_unload(tab) {
            return false;
        }
        remember_page(tab);
        // Close the WebView2 controller now so its renderer exits before the next tick.
        if let Some(engine) = tab.engine.take() {
            let _ = engine.destroy();
        }
        tab.hibernated = true;
        tab.loading = false;
        let id = tab.id;
        self.views.tabs.remove(&id);
        true
    }

    fn candidates(&self) -> Vec<Candidate> {
        let sites = self.factory.sites.borrow();
        self.tabs
            .iter()
            .enumerate()
            .map(|(i, t)| candidate_of(t, i == self.active, self.tile.contains(t.id), self.reuse.probability(&t.url), &sites))
            .collect()
    }

    /// Unloads every background tab that may be unloaded (not active, pinned, tiled, playing
    /// sound, in a call, on "never hibernate", or holding unsent form text); nothing while a
    /// download runs. Returns how many.
    pub fn free_memory(&mut self, downloading: bool) -> usize {
        if downloading {
            return 0;
        }
        let ids: Vec<u32> = self
            .candidates()
            .iter()
            .filter(|c| hibernate::can_hibernate(c, &c.signals(false)))
            .map(|c| c.id)
            .collect();
        let unloaded = ids.into_iter().filter(|&id| self.hibernate(id)).count();
        if unloaded > 0 {
            self.trim_background_memory(false);
        }
        unloaded
    }

    /// Unloads background tabs idle for at least `max_idle` while respecting all protections
    /// (active, pinned, tiled, private, agent, audible, dirty forms, never hibernate, call,
    /// active downloads).
    pub fn drop_inactive(&mut self, max_idle: Duration, downloading: bool) -> usize {
        if downloading {
            return 0;
        }
        let candidates = self.candidates();
        let ids = hibernate::inactive_due(&candidates, Instant::now(), max_idle);
        let unloaded = ids.into_iter().filter(|&id| self.hibernate(id)).count();
        if unloaded > 0 {
            self.trim_background_memory(false);
        }
        unloaded
    }

    /// Candidates for scheduling checks (no reuse-model lookup).
    fn scheduling_candidates(&self) -> Vec<Candidate> {
        let sites = self.factory.sites.borrow();
        self.tabs
            .iter()
            .enumerate()
            .map(|(i, t)| candidate_of(t, i == self.active, self.tile.contains(t.id), crate::reuse::NEUTRAL, &sites))
            .collect()
    }

    /// Earliest instant the idle policy has new work for the current tabs.
    pub fn idle_deadline(&self, now: Instant, minutes: u64, downloading: bool) -> Option<Instant> {
        hibernate::next_deadline(&self.scheduling_candidates(), now, minutes, downloading)
    }

    /// Pauses hidden tabs and unloads the ones `hibernate::plan` picks: idle longer than
    /// `minutes`, over `SOFT_LIVE_TAB_CAP`, or under memory pressure (`used_mb` vs `ceiling_mb`).
    /// Tabs with sound or unsent form text stay, and so does everything while a download runs.
    /// True when any engine was unloaded.
    pub fn hibernate_idle(&mut self, minutes: u64, used_mb: u64, ceiling_mb: u64, downloading: bool) -> bool {
        // Idle time counts from when a tab left the screen, not from when it was opened.
        let now = Instant::now();
        self.touch_shown_at(now);
        let candidates = self.candidates();
        let plan = hibernate::plan(&candidates, now, minutes, used_mb, ceiling_mb, downloading);
        let suspended_any = !plan.suspend.is_empty();
        for id in plan.suspend {
            if let Some(i) = self.position(id) {
                let tab = &mut self.tabs[i];
                if let Some(engine) = tab.engine.as_ref() {
                    engine.suspend();
                    tab.suspended = true;
                }
            }
        }
        let mut any = false;
        for id in plan.unload {
            any |= self.hibernate(id);
        }
        let over_ceiling = ceiling_mb > 0 && used_mb > ceiling_mb;
        if over_ceiling {
            self.factory.clear_warm();
        }
        if hibernate::should_trim(&candidates, used_mb, ceiling_mb, suspended_any, any) {
            self.trim_background_memory(over_ceiling);
        }
        any
    }

    /// Trims background process working sets after reclamation or memory pressure, at most once
    /// per cooldown. Clears Servo's HTTP cache only under real pressure (above the ceiling).
    fn trim_background_memory(&mut self, clear_http_cache: bool) {
        let now = Instant::now();
        if !hibernate::trim_due(self.last_trim, now) {
            return;
        }
        self.last_trim = Some(now);
        if let Some(host) = self.factory.servo.get() {
            host.trim_memory(clear_http_cache);
        }
        let _ = crate::memory::trim_tree_working_set();
    }

    /// (tabs with a live engine, hibernated tabs).
    pub fn counts(&self) -> (usize, usize) {
        let live = self.tabs.iter().filter(|t| t.engine.is_some()).count();
        (live, self.tabs.iter().filter(|t| t.hibernated).count())
    }

    // ---- organization ----

    pub fn reorder(&mut self, id: u32, index: usize) {
        let Some(from) = self.position(id) else { return };
        let active_id = self.tabs.get(self.active).map(|t| t.id);
        let tab = self.tabs.remove(from);
        self.tabs.insert(index.min(self.tabs.len()), tab);
        self.active = active_id.and_then(|a| self.position(a)).unwrap_or(0);
    }

    pub fn set_pinned(&mut self, id: u32, pinned: bool) {
        if let Some(tab) = self.tab_mut(id) {
            tab.pinned = pinned;
        }
    }

    /// Mutes or unmutes tab `id`. False when it has no engine that can.
    pub fn set_muted(&mut self, id: u32, muted: bool) -> bool {
        let Some(engine) = self.tab_mut(id).and_then(|t| t.engine.as_ref()) else { return false };
        engine.set_muted(muted);
        true
    }

    /// User-chosen group (`None` = ungrouped); teaches the grouping model.
    pub fn set_group(&mut self, id: u32, group: Option<String>) {
        let group = group.filter(|g| !g.trim().is_empty());
        let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) else { return };
        let teaches = teaches_grouping(tab);
        if teaches {
            let from = tab.group.as_deref().filter(|_| tab.group_suggested);
            let source = grouping_source(tab.group_suggested, from, group.as_deref());
            self.model.relocate_from(&tab.url, &tab.title, from, group.as_deref(), source);
        }
        tab.group = group;
        tab.group_suggested = false;
        tab.group_locked = true;
        if teaches {
            grouping::save(&self.model);
        }
    }

    /// Puts ungrouped, undecided web tabs into the group the model predicts.
    /// True when any tab changed.
    pub fn suggest_groups(&mut self) -> bool {
        let mut changed = false;
        for tab in self.tabs.iter_mut() {
            if tab.group.is_some() || tab.group_locked || !teaches_grouping(tab) {
                continue;
            }
            if let Some((group, _)) = self.model.predict(&tab.url, &tab.title) {
                tab.group = Some(group);
                tab.group_suggested = true;
                changed = true;
            }
        }
        changed
    }

    pub fn set_workspace(&mut self, id: u32, workspace: &str) {
        let agent_tab = self.tabs.iter().any(|t| t.id == id && t.agent.is_some());
        if workspace.trim().is_empty() || self.position(id).is_none() || agent_tab || workspace == scope::WORKSPACE {
            return;
        }
        self.ensure_workspace(workspace);
        if let Some(tab) = self.tab_mut(id) {
            tab.workspace = workspace.to_string();
        }
    }

    /// Renames a group on every tab that has it.
    pub fn rename_group(&mut self, from: &str, to: &str) {
        if to.trim().is_empty() {
            return;
        }
        for tab in self.tabs.iter_mut().filter(|t| t.group.as_deref() == Some(from)) {
            tab.group = Some(to.to_string());
            tab.group_suggested = false;
        }
        self.model.rename_group(from, to);
        grouping::save(&self.model);
    }

    fn tab_mut(&mut self, id: u32) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    // ---- page changes ----

    /// Pulls URL, title and loading state from every engine. If a Servo tab navigates or
    /// redirects to a site routed to Chromium under `policy`, moves it immediately instead
    /// of waiting for Servo to finish failing.
    pub fn refresh(&mut self, policy: EnginePolicy) -> Refresh {
        let mut out = Refresh::default();
        let in_reader = self.tabs.iter().filter(|t| t.reader.is_some()).count();
        let sites = self.factory.sites.borrow();
        let mut handoffs: Vec<usize> = Vec::new();
        for (i, tab) in self.tabs.iter_mut().enumerate() {
            let from = tab.url.clone();
            refresh_tab(tab, &mut out);
            apply_site_zoom(tab, &from, &sites);
            if tab.url != from
                && tab.kind == EngineKind::Servo
                && tab.agent.is_none()
                && tab.persists()
                && pick_engine(&tab.url, &self.rules, policy) == EngineKind::Chromium
            {
                handoffs.push(i);
            }
        }
        drop(sites);
        let handed_off = !handoffs.is_empty();
        for i in handoffs {
            if let Some(tab) = self.tabs.get(i) {
                let cookies = tab.engine.as_ref().map(|e| crate::cookie_transfer::scoped_for(&tab.url, &e.cookies(&tab.url))).unwrap_or_default();
                self.spawn_engine(i, EngineKind::Chromium, &cookies);
            }
            out.changed = true;
        }
        if self.tabs.iter().filter(|t| t.reader.is_some()).count() != in_reader || handed_off {
            self.sync_views();
        }
        for id in out.loaded.clone() {
            if self.is_active(id) {
                self.schedule_thumb(id);
            }
        }
        out
    }

    // ---- snapshots ----

    pub fn view(&self) -> Vec<TabView> {
        let tiled = self.tiled_ids();
        self.tabs
            .iter()
            .enumerate()
            .map(|(i, t)| TabView {
                id: t.id,
                url: t.url.clone(),
                title: t.title.clone(),
                engine: engine_label(t),
                active: i == self.active,
                pinned: t.pinned,
                hibernated: t.hibernated,
                loading: t.loading,
                group: t.group.clone(),
                group_suggested: t.group_suggested,
                group_why: self.suggestion_reason(t),
                workspace: t.workspace.clone(),
                zoom: t.zoom,
                agent: t.agent.is_some(),
                private: t.private,
                reader: t.reader.is_some(),
                tiled: tiled.contains(&t.id),
                // No per-tab measurement; the UI shows it as unavailable.
                tab_mb: None,
                hover_url: (i == self.active).then(|| t.engine.as_ref().and_then(|e| e.hover_url())).flatten(),
                can_back: i != self.active || t.engine.as_ref().is_none_or(|e| e.can_go_back()),
                can_forward: i != self.active || t.engine.as_ref().is_none_or(|e| e.can_go_forward()),
                audible: t.engine.as_ref().is_some_and(|e| e.audible()),
                muted: t.engine.as_ref().is_some_and(|e| e.muted()),
                blocked: t.engine.as_ref().map_or(0, |e| e.blocked()),
                agent_waiting: t.agent.as_ref().and_then(|a| a.waiting.as_ref()).map(|w| w.text.clone()),
                agent_waiting_by: t.agent.as_ref().and_then(|a| a.waiting.as_ref()).map(|w| if w.by_agent { "ai" } else { "godri" }),
            })
            .collect()
    }

    /// The words behind a suggested group; empty for tabs the user grouped themselves.
    fn suggestion_reason(&self, tab: &Tab) -> Vec<String> {
        match tab.group.as_deref() {
            Some(group) if tab.group_suggested => self.model.why(&tab.url, &tab.title, group),
            _ => Vec::new(),
        }
    }

    pub fn workspaces(&self) -> &[String] {
        &self.workspaces
    }

    /// Distinct groups in use, in tab order.
    pub fn groups(&self) -> Vec<GroupView> {
        let mut seen: Vec<&str> = Vec::new();
        for name in self.tabs.iter().filter_map(|t| t.group.as_deref()) {
            if !seen.contains(&name) {
                seen.push(name);
            }
        }
        seen.into_iter().map(|n| GroupView { name: n.into(), color: group_color(n) }).collect()
    }

    // ---- session ----

    pub fn session(&self) -> Session {
        session_of(&self.tabs, self.active, &self.workspaces)
    }

    /// Cheap fingerprint of the fields `session()` serializes, to skip serialization when
    /// nothing about the saved session changed.
    pub fn session_hash(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        let active_id = self.tabs.get(self.active).map(|t| t.id);
        let mut saved_active = 0usize;
        let mut idx = 0usize;
        for t in self.tabs.iter().filter(|t| t.agent.is_none() && t.persists()) {
            if Some(t.id) == active_id {
                saved_active = idx;
            }
            t.url.hash(&mut h);
            t.title.hash(&mut h);
            t.pinned.hash(&mut h);
            t.group.hash(&mut h);
            t.group_suggested.hash(&mut h);
            t.group_locked.hash(&mut h);
            t.workspace.hash(&mut h);
            idx += 1;
        }
        saved_active.hash(&mut h);
        for w in self.workspaces.iter().filter(|w| **w != scope::WORKSPACE) {
            w.hash(&mut h);
        }
        h.finish()
    }

    /// Recreates saved tabs; all but the active one start hibernated.
    /// False when the session had no tabs.
    pub fn restore(&mut self, session: &Session, settings: &Settings) -> bool {
        self.append_session(session, settings)
    }

    /// Like `restore`, but the active web tab also starts hibernated and is only built
    /// after the first frame (`load_active`), so restoring a session does not delay
    /// startup paint. False when the session had no tabs.
    pub fn restore_lazy(&mut self, session: &Session) -> bool {
        if session.tabs.is_empty() {
            return false;
        }
        for name in session.workspaces.iter().filter(|w| *w != scope::WORKSPACE) {
            self.ensure_workspace(name);
        }
        let first = self.tabs.len();
        for saved in &session.tabs {
            self.push_restored(saved);
        }
        let at = first + session.active.min(session.tabs.len() - 1);
        let now = Instant::now();
        self.touch_shown_at(now);
        self.active = at;
        if let Some(tab) = self.tabs.get_mut(at) {
            tab.last_active = now;
            tab.used_at = Some(now);
        }
        true
    }

    /// Adds the tabs of `session` after the open ones and shows its active
    /// tab; the others start hibernated. False when it had no tabs.
    pub fn append_session(&mut self, session: &Session, settings: &Settings) -> bool {
        if session.tabs.is_empty() {
            return false;
        }
        for name in session.workspaces.iter().filter(|w| *w != scope::WORKSPACE) {
            self.ensure_workspace(name);
        }
        let first = self.tabs.len();
        for saved in &session.tabs {
            self.push_restored(saved);
        }
        self.activate(first + session.active.min(session.tabs.len() - 1), settings);
        true
    }

    fn push_restored(&mut self, saved: &SessionTab) {
        let hibernated = !is_internal(&saved.url);
        let workspace = match saved.workspace.as_str() {
            scope::WORKSPACE => DEFAULT_WORKSPACE.to_string(),
            other => other.to_string(),
        };
        self.push_tab(saved.url.clone(), saved.title.clone(), workspace, hibernated);
        if let Some(tab) = self.tabs.last_mut() {
            tab.pinned = saved.pinned;
            tab.group = saved.group.clone();
            tab.group_suggested = saved.group_suggested;
            tab.group_locked = saved.group_locked;
        }
    }
}

/// True while a tab still waits for its first engine (web tab opened hibernated).
fn needs_engine(tab: &Tab) -> bool {
    tab.engine.is_none() && !is_internal(&tab.url)
}

/// Whether a lazily opened tab starts hibernated (web pages) or already live (internal pages).
/// The second value is the requested privacy, kept here so the rule is testable on its own.
fn lazy_tab_flags(url: &str, private: bool) -> (bool, bool) {
    (!is_internal(url), private)
}

fn may_unload(tab: &Tab) -> bool {
    tab.engine.is_some() && tab.persists() && tab.agent.is_none()
}

/// Saves what a live page still knows (latest URL/title and scroll offset) into the tab
/// before its engine is discarded. Scroll stays in memory only.
fn remember_page(tab: &mut Tab) {
    let Some(engine) = tab.engine.as_ref() else { return };
    let (url, title) = engine.snapshot();
    let scroll = engine.scroll();
    if let Some(url) = url.filter(|u| !u.is_empty() && u != "about:blank") {
        tab.url = url;
    }
    if let Some(title) = title.filter(|t| !t.is_empty()) {
        tab.title = title;
    }
    if crate::scroll_memory::valid(scroll.0, scroll.1) {
        tab.scroll = scroll;
    }
}

/// How the hibernation plan sees a tab. A private tab is never unloaded: its page would have to
/// come back from a normal profile (and its address would sit in a hibernated tab).
fn candidate_of(t: &Tab, active: bool, tiled: bool, reuse: u32, sites: &crate::site_prefs::SitePrefs) -> Candidate {
    Candidate {
        id: t.id,
        active,
        pinned: t.pinned || t.agent.is_some() || tiled || !t.persists(),
        live_web: t.engine.is_some(),
        last_active: t.last_active,
        audible: t.engine.as_ref().is_some_and(|e| e.audible()),
        dirty: t.engine.as_ref().is_some_and(|e| e.form_dirty()),
        never_hibernate: sites.never_hibernate(&t.url),
        in_call: t.engine.as_ref().is_some_and(|e| e.in_call()),
        reuse,
        suspended: t.suspended,
    }
}

/// Where a `set_group` call's label came from: keeping a suggested group accepts it.
fn grouping_source(was_suggested: bool, from: Option<&str>, to: Option<&str>) -> Source {
    if was_suggested && to.is_some() && from == to { Source::Accepted } else { Source::Manual }
}

/// True when the grouping model may learn from, and suggest groups for, this tab: a web tab
/// that is not private.
fn teaches_grouping(tab: &Tab) -> bool {
    tab.persists() && !is_internal(&tab.url)
}

/// The engine a tab really runs on: a private tab is always Chromium (InPrivate), because
/// Servo shares its in-memory cookies between tabs.
fn engine_for(tab: &Tab, picked: EngineKind) -> EngineKind {
    if tab.persists() { picked } else { EngineKind::Chromium }
}

/// The view role of a tab's engine.
fn role_of(tab: &Tab) -> ViewRole {
    if tab.agent.is_some() {
        ViewRole::Agent
    } else if tab.persists() {
        ViewRole::Tab
    } else {
        ViewRole::Private
    }
}

/// Cookies carried into a new engine: none for a private tab, in either direction.
fn carried_cookies<'a>(tab: &Tab, cookies: &'a [String]) -> &'a [String] {
    if tab.persists() { cookies } else { &[] }
}

/// A new tab opened from `parent` (popup, link in a new tab, page menu) keeps its privacy.
fn child_is_private(parent: &Tab) -> bool {
    parent.private
}

/// True when moving a tab to another engine may be remembered as the site's engine.
fn remembers_engine_choice(persists: bool) -> bool {
    persists
}

/// True when a choice made in this tab (its page zoom) may be kept for its site: a user's tab
/// that is not private.
fn may_remember_site(tab: &Tab) -> bool {
    tab.agent.is_none() && tab.persists()
}

/// The addresses of the tiled tabs `ids` that a saved layout may hold: never a private tab's.
fn layout_urls(tabs: &[Tab], ids: &[u32]) -> Vec<String> {
    ids.iter().filter_map(|id| tabs.iter().find(|t| t.id == *id)).filter(|t| t.persists()).map(|t| t.url.clone()).collect()
}

/// True when a thumbnail of this tab may be taken and kept: a user's tab that is not private.
fn may_thumbnail(tab: &Tab) -> bool {
    may_remember_site(tab)
}

/// A page the assistant/translation extractor may read: an http(s) URL in a Chromium view.
/// Servo has no message channel back from `eval`, so it is never asked.
/// Whether the text of `tab` may be read to send it to a translation model.
fn may_translate(tab: &Tab) -> bool {
    !tab.private && readable_page(&tab.url, tab.engine.as_ref().map(|e| e.kind()))
}

fn readable_page(url: &str, kind: Option<EngineKind>) -> bool {
    let web = url.starts_with("https://") || url.starts_with("http://");
    web && kind == Some(EngineKind::Chromium)
}

/// Explicit policies keep their engine warm even on the start page; Auto only warms
/// engines that a user's normal web tab (live or hibernated) will actually use.
fn prewarm_plan_for(tabs: &[Tab], rules: &Rules, policy: EnginePolicy) -> (bool, bool) {
    match policy {
        EnginePolicy::Chromium => (true, false),
        EnginePolicy::Servo => (false, true),
        EnginePolicy::Auto => {
            let (mut chromium, mut servo) = (false, false);
            for tab in tabs.iter().filter(|t| t.agent.is_none() && t.persists() && !is_internal(&t.url)) {
                match engine_for(tab, pick_engine(&tab.url, rules, policy)) {
                    EngineKind::Chromium => chromium = true,
                    EngineKind::Servo => servo = true,
                }
            }
            (chromium, servo)
        }
    }
}

/// What "reopen closed tab" keeps of a tab being closed; nothing for a close that must not be
/// undone or for a private tab. Internal pages (`godri://start`, `godri://settings`) come back
/// too, like any other tab.
fn closed_entry(tab: &Tab, remember: bool) -> Option<ClosedTab> {
    (remember && tab.persists()).then(|| ClosedTab { url: tab.url.clone(), title: tab.title.clone() })
}

/// Counts that `from` was left and `back` came to the front. Agent tabs and private tabs write
/// nothing.
fn note_switch_between(reuse: &mut Reuse, from: Option<&Tab>, back: Option<&Tab>, today: u32) {
    if let Some(from) = from {
        reuse.note_left(&from.url, today, from.agent.is_some() || !from.persists());
    }
    if let Some(back) = back {
        reuse.note_returned(&back.url, today, back.agent.is_some() || !back.persists());
    }
}

/// The tabs to save: agent tabs and private tabs never are. `active` is an index into `tabs`; if
/// that tab is not saved, the first saved tab is the active one.
fn session_of(tabs: &[Tab], active: usize, workspaces: &[String]) -> Session {
    let saved: Vec<&Tab> = tabs.iter().filter(|t| t.agent.is_none() && t.persists()).collect();
    let active_id = tabs.get(active).map(|t| t.id);
    let active = saved.iter().position(|t| Some(t.id) == active_id).unwrap_or(0);
    let tabs = saved
        .into_iter()
        .map(|t| SessionTab {
            url: t.url.clone(),
            title: t.title.clone(),
            pinned: t.pinned,
            group: t.group.clone(),
            group_suggested: t.group_suggested,
            group_locked: t.group_locked,
            workspace: t.workspace.clone(),
        })
        .collect();
    let workspaces = workspaces.iter().filter(|w| *w != scope::WORKSPACE).cloned().collect();
    Session { tabs, active, workspaces }
}

fn engine_label(tab: &Tab) -> &'static str {
    if is_internal(&tab.url) {
        return "internal";
    }
    match tab.kind {
        EngineKind::Servo => "servo",
        EngineKind::Chromium => "chromium",
    }
}

/// When the tab moved to another site, gives it that site's remembered zoom (or 100%).
fn apply_site_zoom(tab: &mut Tab, from: &str, sites: &crate::site_prefs::SitePrefs) {
    if tab.agent.is_some() || tab.url == from {
        return;
    }
    let Some(zoom) = sites.zoom_on_arrival(from, &tab.url, tab.zoom) else { return };
    tab.zoom = zoom;
    tab.zoom_known = true;
    if let Some(engine) = &tab.engine {
        engine.set_zoom(zoom);
    }
}

/// Copies what the engine reports into the tab and notes what happened.
fn refresh_tab(tab: &mut Tab, out: &mut Refresh) {
    let Some(engine) = tab.engine.as_ref() else { return };
    let (url, title) = engine.snapshot();
    let loading = engine.loading();
    let new_url = url.filter(|u| *u != tab.url && u != "about:blank");
    let new_title = title.filter(|t| !t.is_empty() && *t != tab.title);
    if loading != tab.loading {
        if !loading {
            out.loaded.push(tab.id);
        }
        tab.loading = loading;
        out.changed = true;
    }
    if new_url.is_none() && new_title.is_none() {
        return;
    }
    let url_changed = new_url.is_some();
    if url_changed {
        tab.reader = None;
        tab.scroll = (0.0, 0.0);
    }
    tab.url = new_url.unwrap_or_else(|| tab.url.clone());
    tab.title = new_title.unwrap_or_else(|| tab.title.clone());
    out.changed = true;
    if tab.agent.is_some() || !tab.persists() {
        return;
    }
    let (url, title) = (tab.url.clone(), tab.title.clone());
    out.events.push(if url_changed {
        PageEvent::Committed { url, title }
    } else {
        PageEvent::Retitled { url, title }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(index: usize, url: &str, edits: u64) -> SwapConfirm {
        SwapConfirm { index, url: url.to_string(), edits }
    }

    /// An engine that only reports its kind and shown state; the tracker reads nothing else.
    struct StubEngine {
        kind: EngineKind,
        visible: bool,
    }

    impl Engine for StubEngine {
        fn kind(&self) -> EngineKind {
            self.kind
        }
        fn load(&self, _url: &str) {}
        fn back(&self) {}
        fn forward(&self) {}
        fn reload(&self) {}
        fn stop(&self) {}
        fn set_zoom(&self, _level: f64) {}
        fn loading(&self) -> bool {
            false
        }
        fn set_visible(&self, _visible: bool) {}
        fn is_visible(&self) -> bool {
            self.visible
        }
        fn set_bounds(&self, _bounds: Bounds) {}
        fn snapshot(&self) -> (Option<String>, Option<String>) {
            (None, None)
        }
        fn cookies(&self, _url: &str) -> Vec<String> {
            Vec::new()
        }
    }

    #[test]
    fn a_claimed_hidden_prewarmed_view_is_shown_when_its_tab_opens() {
        let area = bounds(0.0, 800.0);
        let mut views = ViewStates::default();
        let warm = StubEngine { kind: EngineKind::Chromium, visible: false };
        views.engine_spawned(1, EngineKind::Chromium, area, &warm);
        let opened = views.tab_change(1, EngineKind::Chromium, Some(area));
        assert!(opened.visible && opened.show, "a hidden prewarmed view must be shown when its tab opens");
    }

    #[test]
    fn a_cold_view_created_shown_is_hidden_in_the_background() {
        let area = bounds(0.0, 800.0);
        let mut views = ViewStates::default();
        let cold = StubEngine { kind: EngineKind::Chromium, visible: true };
        views.engine_spawned(1, EngineKind::Chromium, area, &cold);
        let background = views.tab_change(1, EngineKind::Chromium, None);
        assert!(background.visible && !background.show, "a visible cold view must be hidden in the background");
    }

    #[test]
    fn a_servo_view_gets_its_bounds_on_first_show() {
        let area = bounds(0.0, 800.0);
        let mut views = ViewStates::default();
        let servo = StubEngine { kind: EngineKind::Servo, visible: false };
        views.engine_spawned(1, EngineKind::Servo, area, &servo);
        let shown = views.tab_change(1, EngineKind::Servo, Some(area));
        assert!(shown.bounds && shown.visible && shown.show, "Servo must receive its size on its first show");
    }

    #[test]
    fn a_repeat_swap_confirms_only_on_same_tab_address_and_text() {
        let first = held(2, "https://example.com/", 5);
        assert!(!swap_confirmed(None, &first), "no earlier request: warn first");
        assert!(swap_confirmed(Some(&first), &held(2, "https://example.com/", 5)));
        assert!(!swap_confirmed(Some(&first), &held(3, "https://example.com/", 5)), "other tab");
        assert!(!swap_confirmed(Some(&first), &held(2, "https://example.com/x", 5)), "navigated");
        assert!(!swap_confirmed(Some(&first), &held(2, "https://example.com/", 6)), "typed again");
    }

    fn bounds(x: f64, width: f64) -> Bounds {
        Bounds { x, y: 0.0, width, height: 100.0 }
    }

    #[test]
    fn a_prewarmed_view_claimed_for_a_new_tab_is_shown_when_that_tab_opens() {
        // A prewarmed Chromium view is built hidden and claimed hidden for a link or
        // window.open tab. The tracker must send show for it; before the fix it assumed shown.
        let area = bounds(0.0, 800.0);
        let mut views = ViewStates::default();
        views.tab_spawned(1, EngineKind::Chromium, area);
        let _ = views.tab_change(1, EngineKind::Chromium, Some(area));
        views.tab_spawned(2, EngineKind::Chromium, area);
        views.tab_started_hidden(2);
        let left = views.tab_change(1, EngineKind::Chromium, None);
        assert!(left.visible && !left.show);
        let opened = views.tab_change(2, EngineKind::Chromium, Some(area));
        assert!(opened.visible && opened.show, "the new tab must be shown, not left hidden");
        assert!(!opened.bounds);
    }

    #[test]
    fn a_visible_engine_spawned_in_the_background_is_hidden_on_the_next_sync() {
        // A cold Chromium view is created shown; a background tab must still be hidden.
        let area = bounds(0.0, 800.0);
        let mut views = ViewStates::default();
        views.tab_spawned(1, EngineKind::Chromium, area);
        let _ = views.tab_change(1, EngineKind::Chromium, Some(area));
        views.tab_spawned(2, EngineKind::Chromium, area);
        let background = views.tab_change(2, EngineKind::Chromium, None);
        assert!(background.visible && !background.show);
    }

    #[test]
    fn switching_tabs_only_touches_the_two_views_that_change() {
        let area = bounds(0.0, 800.0);
        let mut views = ViewStates::default();
        for id in 1..=8 {
            views.tab_spawned(id, EngineKind::Chromium, area);
        }

        // First sync shows tab 1: the 7 background Chromium views are hidden once; tab 1
        // already matches its Chromium creation bounds/visibility.
        let mut visible_calls = 0;
        let mut bounds_calls = 0;
        for id in 1..=8 {
            let change = views.tab_change(id, EngineKind::Chromium, (id == 1).then_some(area));
            visible_calls += change.visible as usize;
            bounds_calls += change.bounds as usize;
            assert!(!(id == 1 && change.visible));
        }
        assert_eq!((visible_calls, bounds_calls), (7, 0));

        // Repeating the same sync sends nothing.
        let mut repeat = 0;
        for id in 1..=8 {
            let change = views.tab_change(id, EngineKind::Chromium, (id == 1).then_some(area));
            repeat += change.visible as usize + change.bounds as usize;
        }
        assert_eq!(repeat, 0);

        // Switching 1 -> 2 hides tab 1 and shows tab 2 once each; bounds are unchanged.
        let mut visible = 0;
        let mut bounds_changed = 0;
        let mut shown_bounds = None;
        for id in 1..=8 {
            let want = (id == 2).then_some(area);
            let change = views.tab_change(id, EngineKind::Chromium, want);
            visible += change.visible as usize;
            bounds_changed += change.bounds as usize;
            if let Some(b) = want.filter(|_| change.bounds) {
                shown_bounds = Some(b);
            }
        }
        assert_eq!((visible, bounds_changed, shown_bounds), (2, 0, None));

        // Resizing the content rect updates only the one view on screen.
        let resized = bounds(10.0, 900.0);
        let mut visible = 0;
        let mut bounds_changed = 0;
        let mut applied = Vec::new();
        for id in 1..=8 {
            let want = (id == 2).then_some(resized);
            let change = views.tab_change(id, EngineKind::Chromium, want);
            visible += change.visible as usize;
            bounds_changed += change.bounds as usize;
            if change.bounds {
                applied.push((id, want.unwrap()));
            }
        }
        assert_eq!((visible, bounds_changed), (0, 1));
        assert_eq!(applied, vec![(2, resized)]);

        // Switching back to tab 1 shows it at the new bounds (stale hidden bounds applied once),
        // hides tab 2, and does nothing to the 6 other hidden tabs.
        let mut visible = 0;
        let mut bounds_changed = 0;
        for id in 1..=8 {
            let want = (id == 1).then_some(resized);
            let change = views.tab_change(id, EngineKind::Chromium, want);
            visible += change.visible as usize;
            bounds_changed += change.bounds as usize;
        }
        assert_eq!((visible, bounds_changed), (2, 1));
    }

    #[test]
    fn fifty_tab_switch_and_resize_stay_constant_after_first_show() {
        let area = bounds(0.0, 800.0);
        let mut views = ViewStates::default();
        for id in 1..=50 {
            views.tab_spawned(id, EngineKind::Chromium, area);
        }
        // First sync: only the 49 background Chromium views need their first hide.
        let mut calls = 0usize;
        for id in 1..=50 {
            let c = views.tab_change(id, EngineKind::Chromium, (id == 1).then_some(area));
            calls += c.visible as usize + c.bounds as usize;
        }
        assert_eq!(calls, 49);

        // One tab switch with 50 open tabs: hide old + show new = 2 engine calls, no bounds.
        let mut visible = 0usize;
        let mut bounds_changed = 0usize;
        for id in 1..=50 {
            let c = views.tab_change(id, EngineKind::Chromium, (id == 2).then_some(area));
            visible += c.visible as usize;
            bounds_changed += c.bounds as usize;
        }
        assert_eq!((visible, bounds_changed), (2, 0));

        // A resize after the switch: only the visible view gets set_bounds; hidden views
        // are not hidden again and are not resized.
        let resized = bounds(0.0, 1000.0);
        let mut visible = 0usize;
        let mut bounds_changed = 0usize;
        for id in 1..=50 {
            let c = views.tab_change(id, EngineKind::Chromium, (id == 2).then_some(resized));
            visible += c.visible as usize;
            bounds_changed += c.bounds as usize;
        }
        assert_eq!((visible, bounds_changed), (0, 1));

        // A repeated sync (e.g. duplicate resize path) is a no-op.
        let mut repeat = 0usize;
        for id in 1..=50 {
            let c = views.tab_change(id, EngineKind::Chromium, (id == 2).then_some(resized));
            repeat += c.visible as usize + c.bounds as usize;
        }
        assert_eq!(repeat, 0);
    }

    #[test]
    fn servo_view_starts_hidden_and_is_shown_with_its_bounds() {
        let area = bounds(0.0, 800.0);
        let mut views = ViewStates::default();
        views.tab_spawned(1, EngineKind::Servo, area);

        let show = views.tab_change(1, EngineKind::Servo, Some(area));
        assert!(show.bounds && show.visible && show.show);
        let again = views.tab_change(1, EngineKind::Servo, Some(area));
        assert!(!again.bounds && !again.visible);
        let hide = views.tab_change(1, EngineKind::Servo, None);
        assert!(hide.visible && !hide.show);
        let hidden = views.tab_change(1, EngineKind::Servo, None);
        assert!(!hidden.visible);
    }

    #[test]
    fn panel_bounds_and_visibility_are_cached() {
        let content = bounds(0.0, 800.0);
        let panel = bounds(100.0, 300.0);
        let mut views = ViewStates::default();
        views.panel_spawned(5, content);

        let show = views.panel_change(5, Some(panel));
        assert!(show.bounds && show.visible && show.show);
        let again = views.panel_change(5, Some(panel));
        assert!(!again.bounds && !again.visible);
        let hide = views.panel_change(5, None);
        assert!(hide.visible && !hide.show);
        let hidden = views.panel_change(5, None);
        assert!(!hidden.visible);
        let reshow = views.panel_change(5, Some(panel));
        assert!(!reshow.bounds && reshow.visible && reshow.show);
    }

    #[test]
    fn switching_between_live_chromium_and_servo_tabs_only_touches_changing_views() {
        let area = bounds(0.0, 900.0);
        let mut views = ViewStates::default();
        views.tab_spawned(1, EngineKind::Chromium, area);
        views.tab_spawned(2, EngineKind::Servo, area);
        views.tab_spawned(3, EngineKind::Chromium, area);

        // Show tab 1 (Chromium) first; background Chromium tab 3 hides once.
        let _ = views.tab_change(1, EngineKind::Chromium, Some(area));
        let _ = views.tab_change(2, EngineKind::Servo, None);
        let _ = views.tab_change(3, EngineKind::Chromium, None);

        // Switch 1 -> 2 (Chromium -> Servo): tab 1 hides, tab 2 shows with bounds, tab 3 untouched.
        let c1 = views.tab_change(1, EngineKind::Chromium, None);
        let c2 = views.tab_change(2, EngineKind::Servo, Some(area));
        let c3 = views.tab_change(3, EngineKind::Chromium, None);
        assert!(c1.visible && !c1.show && !c1.bounds);
        assert!(c2.visible && c2.show && c2.bounds);
        assert!(!c3.visible && !c3.bounds);

        // Switch 2 -> 1 (Servo -> Chromium): tab 2 hides, tab 1 shows without re-applying bounds.
        let c1 = views.tab_change(1, EngineKind::Chromium, Some(area));
        let c2 = views.tab_change(2, EngineKind::Servo, None);
        assert!(c1.visible && c1.show && !c1.bounds);
        assert!(c2.visible && !c2.show && !c2.bounds);
    }

    #[test]
    fn inactive_reclaim_candidates_spare_protected_tabs_and_respect_idle_threshold() {
        let now = Instant::now();
        let make = |id: u32, idle_secs: u64, private: bool| {
            let mut t = crate::tabs::private::tests::blank(id, &format!("https://t{id}.example/"), private);
            t.last_active = now - Duration::from_secs(idle_secs);
            t.engine = Some(Box::new(crate::tabs::private::tests::Fake { url: "https://x.example/", title: "X" }));
            t
        };
        let active = make(1, 600, false);
        let mut pinned = make(2, 600, false);
        pinned.pinned = true;
        let private = make(3, 600, true);
        let recent = make(4, 30, false);
        let stale = make(5, 300, false);
        let sites = crate::site_prefs::SitePrefs::default();
        let cands = [
            candidate_of(&active, true, false, crate::reuse::NEUTRAL, &sites),
            candidate_of(&pinned, false, false, crate::reuse::NEUTRAL, &sites),
            candidate_of(&private, false, false, crate::reuse::NEUTRAL, &sites),
            candidate_of(&recent, false, false, crate::reuse::NEUTRAL, &sites),
            candidate_of(&stale, false, false, crate::reuse::NEUTRAL, &sites),
        ];
        assert_eq!(hibernate::inactive_due(&cands, now, Duration::from_secs(120)), vec![5]);
    }

    #[test]
    fn lazy_tabs_start_hibernated_without_engine_and_keep_privacy() {
        let (hibernated, private) = lazy_tab_flags("https://example.com/", true);
        assert!(hibernated && private);
        assert_eq!(lazy_tab_flags(crate::tabs::START_PAGE, false), (false, false));
        let mut tab = crate::tabs::private::tests::blank(1, "https://example.com/", true);
        tab.hibernated = true;
        assert!(tab.engine.is_none() && tab.hibernated);
        assert!(needs_engine(&tab), "a lazy web tab needs its engine when shown");
        assert!(!needs_engine(&crate::tabs::private::tests::blank(2, crate::tabs::START_PAGE, false)));
    }

    #[test]
    fn a_tab_with_engine_or_internal_page_is_not_revived_again() {
        let mut live = crate::tabs::private::tests::blank(1, "https://example.com/", false);
        live.engine = Some(Box::new(crate::tabs::private::tests::Fake { url: "https://example.com/", title: "Example" }));
        assert!(!needs_engine(&live));
        let mut private = crate::tabs::private::tests::blank(2, "https://secret.example/", true);
        private.hibernated = true;
        assert!(needs_engine(&private), "a lazy private web tab still needs its Chromium engine on click");
        private.engine = Some(Box::new(crate::tabs::private::tests::Fake { url: "https://secret.example/", title: "Secret" }));
        assert!(!needs_engine(&private));
    }

    struct Scrolled {
        url: &'static str,
        title: &'static str,
        pos: (f64, f64),
    }

    impl Engine for Scrolled {
        fn kind(&self) -> EngineKind {
            EngineKind::Chromium
        }
        fn load(&self, _: &str) {}
        fn back(&self) {}
        fn forward(&self) {}
        fn reload(&self) {}
        fn stop(&self) {}
        fn set_zoom(&self, _: f64) {}
        fn loading(&self) -> bool {
            false
        }
        fn set_visible(&self, _: bool) {}
        fn set_bounds(&self, _: Bounds) {}
        fn scroll(&self) -> (f64, f64) {
            self.pos
        }
        fn snapshot(&self) -> (Option<String>, Option<String>) {
            (Some(self.url.into()), Some(self.title.into()))
        }
        fn cookies(&self, _: &str) -> Vec<String> {
            Vec::new()
        }
    }

    #[test]
    fn thumbnail_timer_is_coalesced_and_keeps_one_deadline() {
        let t0 = Instant::now();
        let mut q = ThumbQueue::default();
        assert_eq!(q.deadline(), None);
        q.schedule(1, t0);
        assert_eq!(q.deadline(), Some(t0 + THUMB_DELAY));
        q.schedule(2, t0);
        assert_eq!(q.deadline(), Some(t0 + THUMB_DELAY), "a newer capture replaces the old one");
        assert_eq!(q.take_due(t0 + THUMB_DELAY - Duration::from_millis(1)), None);
        assert_eq!(q.take_due(t0 + THUMB_DELAY), Some(2));
        assert_eq!(q.take_due(t0 + THUMB_DELAY), None, "due fires once");
        q.schedule(3, t0);
        q.cancel(4);
        assert_eq!(q.deadline(), Some(t0 + THUMB_DELAY));
        q.cancel(3);
        assert_eq!(q.deadline(), None);
    }

    #[test]
    fn auto_prewarm_follows_the_engines_normal_web_tabs_use() {
        let mut rules = Rules::default();
        let servo = vec![crate::tabs::private::tests::blank(1, "https://servo.org/", false)];
        let chromium = vec![crate::tabs::private::tests::blank(2, "https://www.youtube.com/watch", false)];
        assert_eq!(prewarm_plan_for(&servo, &rules, EnginePolicy::Auto), (false, true));
        assert_eq!(prewarm_plan_for(&chromium, &rules, EnginePolicy::Auto), (true, false));
        let private = vec![crate::tabs::private::tests::blank(3, "https://youtube.com/", true)];
        assert_eq!(prewarm_plan_for(&private, &rules, EnginePolicy::Auto), (false, false));
        let internal = vec![crate::tabs::private::tests::blank(4, START_PAGE, false)];
        assert_eq!(prewarm_plan_for(&internal, &rules, EnginePolicy::Auto), (false, false));
        let mixed = vec![
            crate::tabs::private::tests::blank(5, "https://youtu.be/x", false),
            crate::tabs::private::tests::blank(6, "https://servo.org/", false),
        ];
        assert_eq!(prewarm_plan_for(&mixed, &rules, EnginePolicy::Auto), (true, true));
        rules.remember("https://servo.org/", EngineKind::Chromium);
        assert_eq!(prewarm_plan_for(&servo, &rules, EnginePolicy::Auto), (true, false));
        assert_eq!(prewarm_plan_for(&servo, &rules, EnginePolicy::Chromium), (true, false));
        assert_eq!(prewarm_plan_for(&chromium, &rules, EnginePolicy::Servo), (false, true));
    }

    #[test]
    fn discarding_remembers_url_title_and_scroll_and_a_new_url_resets_scroll() {
        let mut tab = crate::tabs::private::tests::blank(1, "https://old.test/", false);
        tab.engine = Some(Box::new(Scrolled { url: "https://site.test/page", title: "Page", pos: (12.0, 345.0) }));
        remember_page(&mut tab);
        assert_eq!(tab.url, "https://site.test/page");
        assert_eq!(tab.title, "Page");
        assert_eq!(tab.scroll, (12.0, 345.0));

        tab.engine = Some(Box::new(Scrolled { url: "https://site.test/next", title: "Next", pos: (0.0, 0.0) }));
        let mut out = Refresh::default();
        refresh_tab(&mut tab, &mut out);
        assert_eq!(tab.url, "https://site.test/next");
        assert_eq!(tab.scroll, (0.0, 0.0), "a navigation must not carry the old page's scroll");
    }

    #[test]
    fn only_web_pages_in_chromium_are_readable_for_ai_and_translation() {
        assert!(readable_page("https://site.test/a", Some(EngineKind::Chromium)));
        assert!(readable_page("http://127.0.0.1:8080/a", Some(EngineKind::Chromium)));
        assert!(!readable_page("https://site.test/a", Some(EngineKind::Servo)), "Servo has no eval callback");
        assert!(!readable_page("https://site.test/a", None));
        assert!(!readable_page("godri://settings", Some(EngineKind::Chromium)));
        assert!(!readable_page("about:blank", Some(EngineKind::Chromium)));
    }
}

#[cfg(test)]
mod grouping_source_tests {
    use super::*;

    #[test]
    fn the_text_of_a_private_tab_is_never_read_for_translation() {
        let tab = |private| {
            let mut t = crate::tabs::private::tests::blank(1, "https://x.example/", private);
            t.engine = Some(Box::new(crate::tabs::private::tests::Fake { url: "https://x.example/", title: "X" }));
            t
        };
        assert!(!may_translate(&tab(true)));
        assert!(may_translate(&tab(false)));
    }

    #[test]
    fn closing_an_internal_tab_can_be_undone_like_a_web_tab() {
        let internal = crate::tabs::private::tests::blank(1, "godri://settings", false);
        let entry = closed_entry(&internal, true).expect("internal tab remembered");
        assert_eq!(entry.url, "godri://settings");
        let web = crate::tabs::private::tests::blank(2, "https://example.com/", false);
        assert_eq!(closed_entry(&web, true).map(|e| e.url), Some("https://example.com/".into()));
        let private = crate::tabs::private::tests::blank(3, "godri://start", true);
        assert!(closed_entry(&private, true).is_none());
        assert!(closed_entry(&internal, false).is_none(), "a close that must not be undone");
    }

    #[test]
    fn moving_a_tab_teaches_manual_and_accepting_a_suggestion_teaches_accepted() {
        let (url, title) = ("https://www.youtube.com/watch?v=1", "Cool clip");
        let mut model = GroupModel::with_seeds();
        let moved = grouping_source(false, None, Some("Dev"));
        assert_eq!(moved, Source::Manual);
        model.relocate_from(url, title, None, Some("Dev"), moved);
        assert!(!model.to_json().contains("accepted_counts"), "manual move must not mark accepted");
        let accepted = grouping_source(true, Some("Lazer"), Some("Lazer"));
        assert_eq!(accepted, Source::Accepted);
        model.relocate_from(url, title, Some("Lazer"), Some("Lazer"), accepted);
        assert!(model.to_json().contains("accepted_counts"), "accepted suggestion must be marked");
    }
}
