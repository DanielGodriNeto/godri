//! The full snapshot pushed to the UI as `window.godri.onState(state)`.
//! Field names follow docs/IPC.md.

use serde::Serialize;
use serde_json::Value;

use crate::downloads::Download;
use crate::library::{Bookmark, HistoryEntry, Note, ReadingItem};
use crate::saved_sessions::SessionSummary;
use crate::tile_layouts::TileLayoutView;
use crate::webpanels::WebPanel;

#[derive(Clone, Serialize)]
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
#[derive(Serialize)]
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
#[derive(Serialize)]
pub struct TileView {
    pub ids: Vec<u32>,
    /// One share per column; they add up to 1.
    pub cols: Vec<f64>,
    /// Share of the top row when there are two rows.
    pub row: f64,
}

#[derive(Serialize)]
pub struct GroupView {
    pub name: String,
    pub color: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Memory {
    #[serde(rename = "appMB")]
    pub app_mb: u64,
    pub live_tabs: usize,
    pub hibernated_tabs: usize,
}

/// Agent mode as the UI shows it.
#[derive(Serialize)]
pub struct AgentView {
    /// Agent mode is turned on in Settings.
    pub enabled: bool,
    /// False after "Parar IA".
    pub active: bool,
}

/// The ad and tracker blocker as the UI shows it.
#[derive(Serialize)]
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

/// Script for the light hover update: only the link under the mouse (or `null` when none),
/// sent through `onHover` without building or serializing a `State` snapshot.
pub fn hover_script(url: Option<&str>) -> String {
    let json = serde_json::to_string(&url).unwrap_or_else(|_| "null".into());
    format!("window.godri && window.godri.onHover && window.godri.onHover({json})")
}

/// Caches the serialized JSON of each top-level `State` section and each `TabView` so
/// routine updates (`PageChanged`, `Tick`, tab switch/close) send only changed slices.
#[derive(Default)]
pub struct StateCache {
    initialized: bool,
    tabs: Vec<(u32, String)>,
    sections: Vec<(&'static str, String)>,
}

impl StateCache {
    /// Forces the next `diff` to emit a full snapshot (e.g. when the UI sends `ready`).
    pub fn reset(&mut self) {
        self.initialized = false;
        self.tabs.clear();
        self.sections.clear();
    }

    /// Serializes `state` and returns `Full` on first push, `Patch` with only changed keys on
    /// subsequent pushes, or `None` when nothing changed.
    pub fn diff(&mut self, state: &State<'_>) -> Option<StatePush> {
        let next_tabs: Vec<(u32, String)> = state
            .tabs
            .iter()
            .map(|t| (t.id, serde_json::to_string(t).unwrap_or_else(|_| "{}".into())))
            .collect();
        let next_sections = serialize_sections(state);

        if !self.initialized {
            self.initialized = true;
            self.tabs = next_tabs;
            self.sections = next_sections;
            return Some(StatePush::Full(assemble_full(&self.tabs, &self.sections)));
        }

        let mut out = String::from("{");
        let mut first = true;

        let same_ids = self.tabs.len() == next_tabs.len()
            && self.tabs.iter().zip(&next_tabs).all(|(a, b)| a.0 == b.0);
        if same_ids {
            let changed: Vec<&str> = self
                .tabs
                .iter()
                .zip(&next_tabs)
                .filter_map(|(a, b)| (a.1 != b.1).then_some(b.1.as_str()))
                .collect();
            if !changed.is_empty() {
                if changed.len() * 2 <= next_tabs.len() && changed.len() <= 8 {
                    push_raw_array(&mut out, &mut first, "tabUpdates", changed.into_iter());
                } else {
                    push_raw_array(&mut out, &mut first, "tabs", next_tabs.iter().map(|(_, s)| s.as_str()));
                }
            }
        } else {
            push_raw_array(&mut out, &mut first, "tabs", next_tabs.iter().map(|(_, s)| s.as_str()));
        }

        for ((key, next_val), (_, prev_val)) in next_sections.iter().zip(&self.sections) {
            if next_val != prev_val {
                push_raw_field(&mut out, &mut first, key, next_val);
            }
        }

        self.tabs = next_tabs;
        self.sections = next_sections;

        if first {
            return None;
        }
        out.push('}');
        Some(StatePush::Patch(out))
    }
}

fn json_of<T: Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "null".into())
}

fn serialize_sections(s: &State<'_>) -> Vec<(&'static str, String)> {
    vec![
        ("permissionPrompt", json_of(&s.permission_prompt)),
        ("permissions", json_of(&s.permissions)),
        ("closedCount", json_of(&s.closed_count)),
        ("workspaces", json_of(&s.workspaces)),
        ("groups", json_of(&s.groups)),
        ("bookmarks", json_of(&s.bookmarks)),
        ("history", json_of(&s.history)),
        ("notes", json_of(&s.notes)),
        ("reading", json_of(&s.reading)),
        ("downloads", json_of(&s.downloads)),
        ("sessions", json_of(&s.sessions)),
        ("memory", json_of(&s.memory)),
        ("settings", json_of(&s.settings)),
        ("agent", json_of(&s.agent)),
        ("ai", json_of(&s.ai)),
        ("obscura", json_of(&s.obscura)),
        ("blocker", json_of(&s.blocker)),
        ("webPanels", json_of(&s.web_panels)),
        ("webPanel", json_of(&s.web_panel)),
        ("panelUnread", json_of(&s.panel_unread)),
        ("tile", json_of(&s.tile)),
        ("tileLayouts", json_of(&s.tile_layouts)),
        ("site", json_of(&s.site)),
        ("profile", json_of(&s.profile)),
        ("profiles", json_of(&s.profiles)),
    ]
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
    fn hover_script_updates_only_the_hover_channel() {
        let some = hover_script(Some("https://a.example/\"x\""));
        assert!(some.contains("window.godri.onHover("), "uses the light hover callback: {some}");
        assert!(!some.contains("onState"), "never goes through onState/onStatePatch: {some}");
        let parsed: String = some
            .split_once("onHover(")
            .and_then(|(_, rest)| rest.strip_suffix(')'))
            .map(|v| serde_json::from_str(v).unwrap())
            .unwrap();
        assert_eq!(parsed, "https://a.example/\"x\"");
        let none = hover_script(None);
        assert!(none.ends_with("onHover(null)"), "None clears the link: {none}");
        assert!(!none.contains("onState"));
    }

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
}
