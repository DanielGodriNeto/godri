//! Open tabs saved to `session.json` so they can come back next launch.
//! Holds only URL, title and organization; never cookies or page content.

use serde::{Deserialize, Serialize};

use crate::store;

pub(crate) const FILE: &str = "session.json";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionTab {
    pub url: String,
    pub title: String,
    pub pinned: bool,
    pub group: Option<String>,
    #[serde(default)]
    pub group_suggested: bool,
    /// The user chose this tab's group (or left it ungrouped), so suggestions skip it.
    #[serde(default)]
    pub group_locked: bool,
    pub workspace: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub tabs: Vec<SessionTab>,
    /// Index of the active tab in `tabs`.
    pub active: usize,
    /// Workspace names, so empty workspaces survive a restart.
    #[serde(default)]
    pub workspaces: Vec<String>,
}

pub fn load() -> Session {
    store::load(FILE).unwrap_or_default()
}

pub fn save(session: &Session) {
    store::save(FILE, session);
}

/// Writes an already-serialized snapshot (used by the background session writer).
pub fn save_json(json: &str) {
    store::save_bytes(FILE, json.as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_json() {
        let session = Session {
            tabs: vec![SessionTab {
                url: "https://a.com/".into(),
                title: "A".into(),
                pinned: true,
                group: Some("Trabalho".into()),
                group_suggested: true,
                group_locked: true,
                workspace: "Geral".into(),
            }],
            active: 0,
            workspaces: vec!["Geral".into()],
        };
        let json = serde_json::to_string(&session).unwrap();
        assert!(json.contains("groupSuggested") && json.contains("groupLocked"));
        assert_eq!(serde_json::from_str::<Session>(&json).unwrap(), session);
    }

    #[test]
    fn older_files_without_optional_fields_still_load() {
        let json = r#"{"tabs":[{"url":"u","title":"t","pinned":false,"group":null,"workspace":"Geral"}],"active":0}"#;
        let session: Session = serde_json::from_str(json).unwrap();
        assert!(!session.tabs[0].group_suggested);
        assert!(!session.tabs[0].group_locked);
        assert!(session.workspaces.is_empty());
    }
}
