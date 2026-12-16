//! The full snapshot pushed to the UI as `window.godri.onState(state)`.
//! Field names follow docs/IPC.md.

use serde::Serialize;
use serde_json::Value;

use crate::downloads::Download;
use crate::library::{Bookmark, HistoryEntry, Note, ReadingItem};
use crate::saved_sessions::SessionSummary;
use crate::tile_layouts::TileLayoutView;
use crate::webpanels::WebPanel;

#[derive(Serialize)]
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn site_view_uses_the_documented_names() {
        let view = SiteView { host: "a.com".into(), zoom: Some(1.25), images: false, scripts: true, scripts_supported: false };
        let json = serde_json::to_value(view).unwrap();
        assert_eq!(json["host"], "a.com");
        assert_eq!(json["zoom"], 1.25);
        assert_eq!((json["images"].as_bool(), json["scripts"].as_bool(), json["scriptsSupported"].as_bool()), (Some(false), Some(true), Some(false)));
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
}
