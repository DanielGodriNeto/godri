//! The full snapshot pushed to the UI as `window.godri.onState(state)`.
//! Field names follow docs/IPC.md.

use serde::Serialize;
use serde_json::Value;

use crate::downloads::Download;
use crate::library::{Bookmark, HistoryEntry, Note, ReadingItem};
use crate::saved_sessions::SessionSummary;
use crate::tile_layouts::TileLayoutView;
use crate::webpanels::WebPanel;

#[derive(Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TabView {
    pub id: u32,
    pub url: String,
    pub title: String,
    /// `servo`, `chromium` or `internal`.
    pub engine: &'static str,
    pub active: bool,
    pub pinned: bool,
    pub hibernated: bool,
    pub loading: bool,
    pub group: Option<String>,
    pub group_suggested: bool,
    /// The words that made the model suggest the group (empty unless `group_suggested`).
    pub group_why: Vec<String>,
    pub workspace: String,
    pub zoom: f64,
    /// Created for an AI agent (workspace "Agentes").
    pub agent: bool,
    /// A private tab: it saves nothing and teaches nothing.
    pub private: bool,
    /// Shown as an article (reader view); the text arrives with `onReader`.
    pub reader: bool,
    /// Shown side by side with other tabs (tiling).
    pub tiled: bool,
    /// The link under the mouse; only the active tab has one.
    pub hover_url: Option<String>,
    /// There is a page to go back to (always true while the tab has no engine).
    pub can_back: bool,
    /// There is a page to go forward to (always true while the tab has no engine).
    pub can_forward: bool,
    /// The page is making sound (a muted page still counts).
    pub audible: bool,
    /// The tab is muted.
    pub muted: bool,
    /// Ad and tracker requests the blocker dropped on the current page.
    pub blocked: u32,
    /// Why the agent is waiting for the human, when it is.
    pub agent_waiting: Option<String>,
    /// Who wrote that reason: `ai` (the agent, unverified) or `godri` (detected by the browser).
    pub agent_waiting_by: Option<&'static str>,
}

/// The page actions menu of the active tab: what its site is set to.
#[derive(Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteView {
    pub host: String,
    /// The zoom the site remembers; null when it remembers none.
    pub zoom: Option<f64>,
    /// The site may load images.
    pub images: bool,
    /// The site may run scripts.
    pub scripts: bool,
    /// The site is on the user's "never hibernate" list.
    pub never_hibernate: bool,
    /// The active tab's engine can run a page without scripts (Chromium only).
    pub scripts_supported: bool,
}

/// Tabs shown side by side, in screen order, and how they share the content area.
#[derive(Clone, PartialEq, Serialize)]
pub struct TileView {
    pub ids: Vec<u32>,
    /// One share per column; they add up to 1.
    pub cols: Vec<f64>,
    /// Share of the top row when there are two rows.
    pub row: f64,
}

#[derive(Clone, PartialEq, Serialize)]
pub struct GroupView {
    pub name: String,
    pub color: &'static str,
}

#[derive(Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Memory {
    #[serde(rename = "appMB")]
    pub app_mb: u64,
    pub live_tabs: usize,
    pub hibernated_tabs: usize,
}

/// Agent mode as the UI shows it.
#[derive(Clone, PartialEq, Serialize)]
pub struct AgentView {
    /// Agent mode is turned on in Settings.
    pub enabled: bool,
    /// False after "Parar IA".
    pub active: bool,
}

/// The ad and tracker blocker as the UI shows it.
#[derive(Clone, PartialEq, Serialize)]
pub struct BlockerView {
    /// `off`, `trackers` or `ads`.
    pub mode: &'static str,
    /// The rules for that mode are loaded (false while the lists load).
    pub ready: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct State<'a> {
    /// The site permission question waiting for the user, if any.
    pub permission_prompt: Option<&'a crate::permissions::Prompt>,
    /// Remembered site permissions, for the settings page.
    pub permissions: Vec<crate::permissions::Entry>,
    pub tabs: Vec<TabView>,
    pub closed_count: usize,
    pub workspaces: &'a [String],
    pub groups: Vec<GroupView>,
    pub bookmarks: &'a [Bookmark],
    pub history: Vec<&'a HistoryEntry>,
    pub notes: &'a [Note],
    pub reading: &'a [ReadingItem],
    pub downloads: &'a [Download],
    /// Named sessions, newest first.
    pub sessions: Vec<SessionSummary>,
    pub memory: Memory,
    pub settings: &'a Value,
    pub agent: AgentView,
    /// The AI model choice; never holds a key, only masks like "••••1234".
    pub ai: crate::ai_service::AiView,
    pub obscura: crate::obscura::ObscuraView,
    pub blocker: BlockerView,
    pub web_panels: &'a [WebPanel],
    /// Id of the web panel open in the side panel.
    pub web_panel: Option<u32>,
    /// Panel id to unread count, for panels whose page title starts with a count.
    pub panel_unread: std::collections::BTreeMap<u32, u32>,
    /// The tiles on screen; null when the active tab is not in a tile set.
    pub tile: Option<TileView>,
    /// Saved tile layouts, all workspaces.
    pub tile_layouts: Vec<TileLayoutView>,
    /// Page actions of the active tab's site; null for pages that have none.
    pub site: Option<SiteView>,
    /// The profile this process runs on (default or named).
    pub profile: crate::profiles::ProfileView,
    /// All known profiles, default first, for the selector.
    pub profiles: Vec<crate::profiles::ProfileView>,
}

/// Result of diffing a `State` against the last snapshot sent to the UI.
#[derive(Debug, PartialEq, Eq)]
pub enum StatePush {
    Full(String),
    Patch(String),
}

/// The last `State` pushed to the UI, kept in owned form and diffed with `PartialEq`
/// before serializing so only changed tabs/sections become JSON on each push.
struct Previous {
    tabs: Vec<TabView>,
    tab_json: Vec<String>,
    permission_prompt: Option<crate::permissions::Prompt>,
    permissions: Vec<crate::permissions::Entry>,
    closed_count: usize,
    workspaces: Vec<String>,
    groups: Vec<GroupView>,
    bookmarks: Vec<Bookmark>,
    history: Vec<HistoryEntry>,
    notes: Vec<Note>,
    reading: Vec<ReadingItem>,
    downloads: Vec<Download>,
    sessions: Vec<SessionSummary>,
    memory: Memory,
    settings: Value,
    agent: AgentView,
    ai: crate::ai_service::AiView,
    obscura: crate::obscura::ObscuraView,
    blocker: BlockerView,
    web_panels: Vec<WebPanel>,
    web_panel: Option<u32>,
    panel_unread: std::collections::BTreeMap<u32, u32>,
    tile: Option<TileView>,
    tile_layouts: Vec<TileLayoutView>,
    site: Option<SiteView>,
    profile: crate::profiles::ProfileView,
    profiles: Vec<crate::profiles::ProfileView>,
}

impl Previous {
    fn from_state(state: &State<'_>) -> Self {
        Self {
            tabs: state.tabs.clone(),
            tab_json: state.tabs.iter().map(json_of).collect(),
            permission_prompt: state.permission_prompt.cloned(),
            permissions: state.permissions.clone(),
            closed_count: state.closed_count,
            workspaces: state.workspaces.to_vec(),
            groups: state.groups.clone(),
            bookmarks: state.bookmarks.to_vec(),
            history: state.history.iter().map(|e| (*e).clone()).collect(),
            notes: state.notes.to_vec(),
            reading: state.reading.to_vec(),
            downloads: state.downloads.to_vec(),
            sessions: state.sessions.clone(),
            memory: state.memory.clone(),
            settings: state.settings.clone(),
            agent: state.agent.clone(),
            ai: state.ai.clone(),
            obscura: state.obscura.clone(),
            blocker: state.blocker.clone(),
            web_panels: state.web_panels.to_vec(),
            web_panel: state.web_panel,
            panel_unread: state.panel_unread.clone(),
            tile: state.tile.clone(),
            tile_layouts: state.tile_layouts.clone(),
            site: state.site.clone(),
            profile: state.profile.clone(),
            profiles: state.profiles.clone(),
        }
    }

    fn full_json(&self) -> String {
        let sections = vec![
            ("permissionPrompt", json_of(&self.permission_prompt)),
            ("permissions", json_of(&self.permissions)),
            ("closedCount", json_of(&self.closed_count)),
            ("workspaces", json_of(&self.workspaces)),
            ("groups", json_of(&self.groups)),
            ("bookmarks", json_of(&self.bookmarks)),
            ("history", json_of(&self.history)),
            ("notes", json_of(&self.notes)),
            ("reading", json_of(&self.reading)),
            ("downloads", json_of(&self.downloads)),
            ("sessions", json_of(&self.sessions)),
            ("memory", json_of(&self.memory)),
            ("settings", json_of(&self.settings)),
            ("agent", json_of(&self.agent)),
            ("ai", json_of(&self.ai)),
            ("obscura", json_of(&self.obscura)),
            ("blocker", json_of(&self.blocker)),
            ("webPanels", json_of(&self.web_panels)),
            ("webPanel", json_of(&self.web_panel)),
            ("panelUnread", json_of(&self.panel_unread)),
            ("tile", json_of(&self.tile)),
            ("tileLayouts", json_of(&self.tile_layouts)),
            ("site", json_of(&self.site)),
            ("profile", json_of(&self.profile)),
            ("profiles", json_of(&self.profiles)),
        ];
        let tabs: Vec<(u32, String)> = self.tabs.iter().map(|t| t.id).zip(self.tab_json.iter().cloned()).collect();
        assemble_full(&tabs, &sections)
    }
}

/// Caches the last `State` sent to the UI so routine updates (`PageChanged`, hover URL,
/// `Tick`, tab switch/close) serialize and send only the tabs/sections that changed.
#[derive(Default)]
pub struct StateCache {
    previous: Option<Previous>,
}

impl StateCache {
    /// Forces the next `diff` to emit a full snapshot (e.g. when the UI sends `ready`).
    pub fn reset(&mut self) {
        self.previous = None;
    }

    /// Serializes only what changed and returns `Full` on first push, `Patch` with only
    /// changed keys on subsequent pushes, or `None` when nothing changed.
    pub fn diff(&mut self, state: &State<'_>) -> Option<StatePush> {
        if self.previous.is_none() {
            let prev = Previous::from_state(state);
            let full = prev.full_json();
            self.previous = Some(prev);
            return Some(StatePush::Full(full));
        }
        let prev = self.previous.as_mut().unwrap();

        let mut out = String::from("{");
        let mut first = true;

        let same_ids = prev.tabs.len() == state.tabs.len()
            && prev.tabs.iter().zip(&state.tabs).all(|(a, b)| a.id == b.id);
        if same_ids {
            let changed: Vec<usize> = prev
                .tabs
                .iter()
                .zip(&state.tabs)
                .enumerate()
                .filter_map(|(i, (a, b))| (a != b).then_some(i))
                .collect();
            if !changed.is_empty() {
                for &i in &changed {
                    prev.tab_json[i] = json_of(&state.tabs[i]);
                    prev.tabs[i] = state.tabs[i].clone();
                }
                if changed.len() * 2 <= state.tabs.len() && changed.len() <= 8 {
                    push_raw_array(&mut out, &mut first, "tabUpdates", changed.iter().map(|&i| prev.tab_json[i].as_str()));
                } else {
                    push_raw_array(&mut out, &mut first, "tabs", prev.tab_json.iter().map(String::as_str));
                }
            }
        } else {
            prev.tabs = state.tabs.clone();
            prev.tab_json = state.tabs.iter().map(json_of).collect();
            push_raw_array(&mut out, &mut first, "tabs", prev.tab_json.iter().map(String::as_str));
        }

        macro_rules! emit {
            ($key:literal, $val:expr) => {
                if let Some(val) = $val {
                    push_raw_field(&mut out, &mut first, $key, &val);
                }
            };
        }
        emit!("permissionPrompt", changed_prompt(&mut prev.permission_prompt, state.permission_prompt));
        emit!("permissions", changed_slice(&mut prev.permissions, &state.permissions));
        emit!("closedCount", changed_value(&mut prev.closed_count, &state.closed_count));
        emit!("workspaces", changed_slice(&mut prev.workspaces, state.workspaces));
        emit!("groups", changed_slice(&mut prev.groups, &state.groups));
        emit!("bookmarks", changed_slice(&mut prev.bookmarks, state.bookmarks));
        emit!("history", changed_history(&mut prev.history, &state.history));
        emit!("notes", changed_slice(&mut prev.notes, state.notes));
        emit!("reading", changed_slice(&mut prev.reading, state.reading));
        emit!("downloads", changed_slice(&mut prev.downloads, state.downloads));
        emit!("sessions", changed_slice(&mut prev.sessions, &state.sessions));
        emit!("memory", changed_value(&mut prev.memory, &state.memory));
        emit!("settings", changed_value(&mut prev.settings, state.settings));
        emit!("agent", changed_value(&mut prev.agent, &state.agent));
        emit!("ai", changed_value(&mut prev.ai, &state.ai));
        emit!("obscura", changed_value(&mut prev.obscura, &state.obscura));
        emit!("blocker", changed_value(&mut prev.blocker, &state.blocker));
        emit!("webPanels", changed_slice(&mut prev.web_panels, state.web_panels));
        emit!("webPanel", changed_value(&mut prev.web_panel, &state.web_panel));
        emit!("panelUnread", changed_value(&mut prev.panel_unread, &state.panel_unread));
        emit!("tile", changed_value(&mut prev.tile, &state.tile));
        emit!("tileLayouts", changed_slice(&mut prev.tile_layouts, &state.tile_layouts));
        emit!("site", changed_value(&mut prev.site, &state.site));
        emit!("profile", changed_value(&mut prev.profile, &state.profile));
        emit!("profiles", changed_slice(&mut prev.profiles, &state.profiles));

        if first {
            return None;
        }
        out.push('}');
        Some(StatePush::Patch(out))
    }
}

#[cfg(test)]
thread_local! {
    static JSON_CALLS: std::cell::Cell<usize> = std::cell::Cell::new(0);
}

#[cfg(test)]
fn json_calls() -> usize {
    JSON_CALLS.with(|c| c.get())
}

#[cfg(test)]
fn reset_json_calls() {
    JSON_CALLS.with(|c| c.set(0));
}

fn json_of<T: Serialize>(value: &T) -> String {
    #[cfg(test)]
    JSON_CALLS.with(|c| c.set(c.get() + 1));
    serde_json::to_string(value).unwrap_or_else(|_| "null".into())
}

fn changed_slice<T: PartialEq + Clone>(prev: &mut Vec<T>, cur: &[T]) -> Option<String> {
    if prev.as_slice() == cur {
        return None;
    }
    let json = json_of(&cur);
    *prev = cur.to_vec();
    Some(json)
}

fn changed_value<T: PartialEq + Clone>(prev: &mut T, cur: &T) -> Option<String> {
    if prev == cur {
        return None;
    }
    let json = json_of(cur);
    *prev = cur.clone();
    Some(json)
}

fn changed_prompt(prev: &mut Option<crate::permissions::Prompt>, cur: Option<&crate::permissions::Prompt>) -> Option<String> {
    if prev.as_ref() == cur {
        return None;
    }
    let json = json_of(&cur);
    *prev = cur.cloned();
    Some(json)
}

fn changed_history(prev: &mut Vec<HistoryEntry>, cur: &[&HistoryEntry]) -> Option<String> {
    let same = prev.len() == cur.len() && prev.iter().zip(cur).all(|(a, b)| a == *b);
    if same {
        return None;
    }
    let json = json_of(&cur);
    *prev = cur.iter().map(|e| (*e).clone()).collect();
    Some(json)
}

fn push_raw_field(out: &mut String, first: &mut bool, key: &str, raw: &str) {
    if !*first {
        out.push(',');
    }
    *first = false;
    out.push('"');
    out.push_str(key);
    out.push_str("\":");
    out.push_str(raw);
}

fn push_raw_array<'a>(out: &mut String, first: &mut bool, key: &str, items: impl Iterator<Item = &'a str>) {
    if !*first {
        out.push(',');
    }
    *first = false;
    out.push('"');
    out.push_str(key);
    out.push_str("\":[");
    let mut item_first = true;
    for raw in items {
        if !item_first {
            out.push(',');
        }
        item_first = false;
        out.push_str(raw);
    }
    out.push(']');
}

fn assemble_full(tabs: &[(u32, String)], sections: &[(&'static str, String)]) -> String {
    let mut out = String::from("{");
    let mut first = true;
    push_raw_array(&mut out, &mut first, "tabs", tabs.iter().map(|(_, s)| s.as_str()));
    for (key, val) in sections {
        push_raw_field(&mut out, &mut first, key, val);
    }
    out.push('}');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn site_view_uses_the_documented_names() {
        let view = SiteView { host: "a.com".into(), zoom: Some(1.25), images: false, scripts: true, never_hibernate: true, scripts_supported: false };
        let json = serde_json::to_value(view).unwrap();
        assert_eq!(json["host"], "a.com");
        assert_eq!(json["zoom"], 1.25);
        assert_eq!((json["images"].as_bool(), json["scripts"].as_bool(), json["scriptsSupported"].as_bool()), (Some(false), Some(true), Some(false)));
        assert_eq!(json["neverHibernate"], true);
    }

    #[test]
    fn blocker_view_uses_the_documented_names() {
        let json = serde_json::to_value(BlockerView { mode: "ads", ready: false }).unwrap();
        assert_eq!((json["mode"].as_str(), json["ready"].as_bool()), (Some("ads"), Some(false)));
    }

    #[test]
    fn serializes_with_the_documented_field_names() {
        let memory = Memory { app_mb: 480, live_tabs: 3, hibernated_tabs: 2 };
        let json = serde_json::to_value(memory).unwrap();
        assert_eq!(json["appMB"], 480);
        assert_eq!(json["liveTabs"], 3);
        assert_eq!(json["hibernatedTabs"], 2);

        let tab = TabView {
            id: 1,
            url: "u".into(),
            title: "t".into(),
            engine: "internal",
            active: true,
            pinned: false,
            hibernated: false,
            loading: false,
            group: None,
            group_suggested: true,
            group_why: vec!["github".into(), "rust".into()],
            workspace: "Geral".into(),
            zoom: 1.0,
            agent: false,
            private: false,
            reader: false,
            tiled: false,
            hover_url: Some("https://a.example/".into()),
            can_back: false,
            can_forward: true,
            audible: true,
            muted: false,
            blocked: 3,
            agent_waiting: None,
            agent_waiting_by: None,
        };
        let json = serde_json::to_value(tab).unwrap();
        assert_eq!(json["groupSuggested"], true);
        assert_eq!(json["groupWhy"], serde_json::json!(["github", "rust"]));
        assert!(json["group"].is_null());
        assert_eq!(json["engine"], "internal");
        assert_eq!(json["audible"], true);
        assert_eq!(json["hoverUrl"], "https://a.example/");
        assert_eq!(json["canBack"], false);
        assert_eq!(json["canForward"], true);
        assert_eq!(json["muted"], false);
        assert_eq!(json["blocked"], 3);
    }

    fn sample_tab(id: u32, title: &str, active: bool) -> TabView {
        TabView {
            id,
            url: format!("https://site{id}.example/"),
            title: title.into(),
            engine: "servo",
            active,
            pinned: false,
            hibernated: false,
            loading: false,
            group: None,
            group_suggested: false,
            group_why: Vec::new(),
            workspace: "Geral".into(),
            zoom: 1.0,
            agent: false,
            private: false,
            reader: false,
            tiled: false,
            hover_url: None,
            can_back: true,
            can_forward: false,
            audible: false,
            muted: false,
            blocked: 0,
            agent_waiting: None,
            agent_waiting_by: None,
        }
    }

    #[test]
    fn state_cache_emits_full_then_minimal_patches_and_noops_when_unchanged() {
        let history: Vec<HistoryEntry> = (0..50)
            .map(|i| HistoryEntry { id: i, url: format!("https://h{i}.example/"), title: format!("H{i}"), time: 1000 + i as i64, typed_count: 0 })
            .collect();
        let settings = serde_json::json!({"theme": "dark", "tabPosition": "top"});
        let workspaces = vec!["Geral".to_string()];
        let mut tabs: Vec<TabView> = (1..=20).map(|i| sample_tab(i, &format!("Tab {i}"), i == 1)).collect();

        let make_state = |tabs: Vec<TabView>| State {
            permission_prompt: None,
            permissions: Vec::new(),
            tabs,
            closed_count: 0,
            workspaces: &workspaces,
            groups: Vec::new(),
            bookmarks: &[],
            history: history.iter().collect(),
            notes: &[],
            reading: &[],
            downloads: &[],
            sessions: Vec::new(),
            memory: Memory { app_mb: 160, live_tabs: 1, hibernated_tabs: 0 },
            settings: &settings,
            agent: AgentView { enabled: false, active: true },
            ai: crate::ai_service::AiView { configured: false, ready: false, kind: None, base_url: None, model: None, needs_key: false, key_hints: std::collections::BTreeMap::new() },
            obscura: crate::obscura::ObscuraView { stealth: false, needs_notice: false, notice_version: 1, notice_text: "", binary: "missing" },
            blocker: BlockerView { mode: "off", ready: true },
            web_panels: &[],
            web_panel: None,
            panel_unread: std::collections::BTreeMap::new(),
            tile: None,
            tile_layouts: Vec::new(),
            site: None,
            profile: crate::profiles::default_view(true),
            profiles: vec![crate::profiles::default_view(true)],
        };

        let mut cache = StateCache::default();
        let first = cache.diff(&make_state(tabs.clone())).expect("first push");
        let StatePush::Full(full_json) = first else { panic!("expected Full") };
        let parsed_full: serde_json::Value = serde_json::from_str(&full_json).unwrap();
        assert_eq!(parsed_full["tabs"].as_array().unwrap().len(), 20);
        assert_eq!(parsed_full["history"].as_array().unwrap().len(), 50);
        assert_eq!(parsed_full["profile"]["slug"], "default");
        assert_eq!(parsed_full["profile"]["isDefault"], true);
        assert_eq!(parsed_full["profiles"].as_array().unwrap().len(), 1);

        // Unchanged state produces None (zero IPC)
        assert_eq!(cache.diff(&make_state(tabs.clone())), None);

        // Mutate one tab's title and hoverUrl: only tabUpdates with that 1 tab is sent
        tabs[4].title = "Updated 5".into();
        tabs[4].hover_url = Some("https://link.test/".into());
        let patch = cache.diff(&make_state(tabs.clone())).expect("single tab patch");
        let StatePush::Patch(patch_json) = patch else { panic!("expected Patch") };
        let parsed_patch: serde_json::Value = serde_json::from_str(&patch_json).unwrap();
        assert!(parsed_patch.get("history").is_none());
        assert!(parsed_patch.get("settings").is_none());
        assert!(parsed_patch.get("tabs").is_none());
        let updates = parsed_patch["tabUpdates"].as_array().unwrap();
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0]["id"], 5);
        assert_eq!(updates[0]["title"], "Updated 5");

        // Removing a tab sends tabs array, still omitting history/settings
        tabs.remove(4);
        let close_patch = cache.diff(&make_state(tabs.clone())).expect("close patch");
        let StatePush::Patch(close_json) = close_patch else { panic!("expected Patch") };
        let parsed_close: serde_json::Value = serde_json::from_str(&close_json).unwrap();
        assert_eq!(parsed_close["tabs"].as_array().unwrap().len(), 19);
        assert!(parsed_close.get("history").is_none());

        // Reset forces next push to be Full
        cache.reset();
        assert!(matches!(cache.diff(&make_state(tabs)), Some(StatePush::Full(_))));
    }

    fn make_test_state<'a>(tabs: &[TabView], history: &'a [HistoryEntry], settings: &'a Value, workspaces: &'a [String]) -> State<'a> {
        State {
            permission_prompt: None,
            permissions: Vec::new(),
            tabs: tabs.to_vec(),
            closed_count: 0,
            workspaces,
            groups: Vec::new(),
            bookmarks: &[],
            history: history.iter().collect(),
            notes: &[],
            reading: &[],
            downloads: &[],
            sessions: Vec::new(),
            memory: Memory { app_mb: 160, live_tabs: 1, hibernated_tabs: 0 },
            settings,
            agent: AgentView { enabled: false, active: true },
            ai: crate::ai_service::AiView { configured: false, ready: false, kind: None, base_url: None, model: None, needs_key: false, key_hints: std::collections::BTreeMap::new() },
            obscura: crate::obscura::ObscuraView { stealth: false, needs_notice: false, notice_version: 1, notice_text: "", binary: "missing" },
            blocker: BlockerView { mode: "off", ready: true },
            web_panels: &[],
            web_panel: None,
            panel_unread: std::collections::BTreeMap::new(),
            tile: None,
            tile_layouts: Vec::new(),
            site: None,
            profile: crate::profiles::default_view(true),
            profiles: vec![crate::profiles::default_view(true)],
        }
    }

    /// Counts JSON serializations per push: unchanged pushes must serialize nothing, and a
    /// single change must serialize only that tab or section.
    #[test]
    fn state_cache_serializes_only_changed_tabs_and_sections() {
        let mut history: Vec<HistoryEntry> = (0..50)
            .map(|i| HistoryEntry { id: i, url: format!("https://h{i}.example/"), title: format!("H{i}"), time: 1000 + i as i64, typed_count: 0 })
            .collect();
        let mut settings = serde_json::json!({"theme": "dark", "tabPosition": "top"});
        let workspaces = vec!["Geral".to_string()];
        let mut tabs: Vec<TabView> = (1..=20).map(|i| sample_tab(i, &format!("Tab {i}"), i == 1)).collect();
        let section_count = 25;

        let mut cache = StateCache::default();
        reset_json_calls();
        let StatePush::Full(full) = cache.diff(&make_test_state(&tabs, &history, &settings, &workspaces)).expect("first push") else { panic!("expected Full") };
        assert_eq!(json_calls(), tabs.len() + section_count, "first push serializes every tab and section");
        assert!(serde_json::from_str::<Value>(&full).is_ok());

        // Unchanged state: nothing serialized at all.
        reset_json_calls();
        assert_eq!(cache.diff(&make_test_state(&tabs, &history, &settings, &workspaces)), None);
        assert_eq!(json_calls(), 0, "unchanged push must not serialize anything");

        // One tab changed: only that tab is serialized, no section.
        tabs[4].hover_url = Some("https://link.test/".into());
        reset_json_calls();
        let StatePush::Patch(patch) = cache.diff(&make_test_state(&tabs, &history, &settings, &workspaces)).expect("tab patch") else { panic!("expected Patch") };
        assert_eq!(json_calls(), 1, "only the changed tab is serialized");
        let parsed: Value = serde_json::from_str(&patch).unwrap();
        assert_eq!(parsed["tabUpdates"].as_array().unwrap().len(), 1);
        assert_eq!(parsed["tabUpdates"][0]["id"], 5);
        assert!(parsed.get("history").is_none());

        // Many tabs changed: full tabs array emitted, but only changed tabs serialized.
        for tab in tabs.iter_mut().take(9) {
            tab.title.push_str("!");
        }
        reset_json_calls();
        let StatePush::Patch(patch) = cache.diff(&make_test_state(&tabs, &history, &settings, &workspaces)).expect("many tabs patch") else { panic!("expected Patch") };
        assert_eq!(json_calls(), 9, "unchanged tabs reuse their cached JSON");
        let parsed: Value = serde_json::from_str(&patch).unwrap();
        assert_eq!(parsed["tabs"].as_array().unwrap().len(), tabs.len());

        // One section changed: only that section is serialized, no tab.
        settings["theme"] = Value::from("light");
        reset_json_calls();
        let StatePush::Patch(patch) = cache.diff(&make_test_state(&tabs, &history, &settings, &workspaces)).expect("settings patch") else { panic!("expected Patch") };
        assert_eq!(json_calls(), 1, "only the changed section is serialized");
        let parsed: Value = serde_json::from_str(&patch).unwrap();
        assert_eq!(parsed["settings"]["theme"], "light");
        assert!(parsed.get("tabUpdates").is_none());
        assert!(parsed.get("tabs").is_none());

        // One history entry added: only history is serialized.
        history.insert(0, HistoryEntry { id: 999, url: "https://new.example/".into(), title: "New".into(), time: 2000, typed_count: 0 });
        reset_json_calls();
        let StatePush::Patch(patch) = cache.diff(&make_test_state(&tabs, &history, &settings, &workspaces)).expect("history patch") else { panic!("expected Patch") };
        assert_eq!(json_calls(), 1, "only the changed section is serialized");
        let parsed: Value = serde_json::from_str(&patch).unwrap();
        assert_eq!(parsed["history"].as_array().unwrap().len(), 51);
        assert_eq!(parsed["history"][0]["url"], "https://new.example/");
    }
}
