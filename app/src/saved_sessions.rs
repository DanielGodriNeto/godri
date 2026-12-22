//! Named sessions: sets of tabs and workspaces the user saved to open again
//! later. Pure data plus a thin load/save edge. Like `session.json` it holds
//! only URL, title and organization, never cookies or page content.

use serde::{Deserialize, Serialize};

use crate::session::{Session, SessionTab};
use crate::store;

const FILE: &str = "sessions.json";
const MAX_SESSIONS: usize = 50;
const MAX_TABS: usize = 300;
const MAX_NAME_CHARS: usize = 60;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NamedSession {
    pub id: u64,
    pub name: String,
    /// Unix seconds when it was saved.
    pub time: i64,
    pub session: Session,
}

/// What the UI lists for one saved session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SessionSummary {
    pub id: u64,
    pub name: String,
    pub time: i64,
    pub tabs: usize,
    pub workspaces: Vec<String>,
}

#[derive(Default)]
pub struct SavedSessions {
    items: Vec<NamedSession>,
}

impl SavedSessions {
    pub fn from_items(items: Vec<NamedSession>) -> Self {
        let items = items.into_iter().filter_map(|mut s| {
            s.session = clean(&s.session);
            (!s.session.tabs.is_empty()).then_some(s)
        });
        Self { items: items.take(MAX_SESSIONS).collect() }
    }

    /// Saves `session` under `name`, replacing a session of the same name
    /// (ignoring case). False when the name is empty, nothing is worth saving
    /// or the list is full.
    pub fn save(&mut self, name: &str, session: &Session, now: i64) -> bool {
        let name: String = name.trim().chars().take(MAX_NAME_CHARS).collect();
        let session = clean(session);
        if name.is_empty() || session.tabs.is_empty() {
            return false;
        }
        let same = |s: &NamedSession| s.name.to_lowercase() == name.to_lowercase();
        if let Some(old) = self.items.iter_mut().find(|s| same(s)) {
            *old = NamedSession { id: old.id, name, time: now, session };
            return true;
        }
        if self.items.len() >= MAX_SESSIONS {
            return false;
        }
        let id = self.items.iter().map(|s| s.id).max().unwrap_or(0) + 1;
        self.items.insert(0, NamedSession { id, name, time: now, session });
        true
    }

    pub fn remove(&mut self, id: u64) -> bool {
        let before = self.items.len();
        self.items.retain(|s| s.id != id);
        self.items.len() != before
    }

    pub fn get(&self, id: u64) -> Option<&Session> {
        self.items.iter().find(|s| s.id == id).map(|s| &s.session)
    }

    pub fn items(&self) -> &[NamedSession] {
        &self.items
    }

    pub fn summaries(&self) -> Vec<SessionSummary> {
        self.items
            .iter()
            .map(|s| SessionSummary { id: s.id, name: s.name.clone(), time: s.time, tabs: s.session.tabs.len(), workspaces: used_workspaces(&s.session) })
            .collect()
    }
}

/// Workspaces the tabs of `session` live in, in tab order.
fn used_workspaces(session: &Session) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    for tab in &session.tabs {
        if !seen.contains(&tab.workspace) {
            seen.push(tab.workspace.clone());
        }
    }
    seen
}

fn allowed(tab: &SessionTab) -> bool {
    ["https://", "http://", "godri://", "tandem://"].iter().any(|scheme| tab.url.starts_with(scheme))
}

/// Keeps only tabs a session may open (web and Godri pages; the old `tandem://` alias is
/// accepted and rewritten when the tab is restored), at most
/// `MAX_TABS`, and fixes the active index.
fn clean(session: &Session) -> Session {
    let active_url = session.tabs.get(session.active);
    let tabs: Vec<SessionTab> = session.tabs.iter().filter(|t| allowed(t)).take(MAX_TABS).cloned().collect();
    let active = active_url.and_then(|a| tabs.iter().position(|t| t == a)).unwrap_or(0);
    Session { tabs, active, workspaces: session.workspaces.clone() }
}

/// The part of `session` in `workspace`; everything when `None`.
pub fn scoped(session: &Session, workspace: Option<&str>) -> Session {
    let Some(name) = workspace else { return session.clone() };
    let active_tab = session.tabs.get(session.active);
    let tabs: Vec<SessionTab> = session.tabs.iter().filter(|t| t.workspace == name).cloned().collect();
    let active = active_tab.and_then(|a| tabs.iter().position(|t| t == a)).unwrap_or(0);
    Session { tabs, active, workspaces: session.workspaces.iter().filter(|w| *w == name).cloned().collect() }
}

pub fn load() -> SavedSessions {
    SavedSessions::from_items(store::load::<Vec<NamedSession>>(FILE).unwrap_or_default())
}

pub fn save(sessions: &SavedSessions) {
    store::save(FILE, &sessions.items());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_session_with_the_old_internal_scheme_is_kept() {
        let session = Session { tabs: vec![tab("tandem://start", "Geral"), tab("godri://settings", "Geral"), tab("javascript:1", "Geral")], active: 0, workspaces: vec![] };
        assert_eq!(clean(&session).tabs.len(), 2);
    }

    fn tab(url: &str, workspace: &str) -> SessionTab {
        SessionTab { url: url.into(), title: url.into(), pinned: false, group: None, group_suggested: false, group_locked: false, workspace: workspace.into() }
    }

    fn session(tabs: Vec<SessionTab>, active: usize) -> Session {
        let workspaces = vec!["Geral".into(), "Estudos".into()];
        Session { tabs, active, workspaces }
    }

    fn two_tabs() -> Session {
        session(vec![tab("https://a.com/", "Geral"), tab("https://b.com/", "Estudos")], 1)
    }

    #[test]
    fn saves_lists_and_removes() {
        let mut list = SavedSessions::default();
        assert!(list.save("  Trabalho ", &two_tabs(), 10));
        let summary = &list.summaries()[0];
        assert_eq!((summary.name.as_str(), summary.tabs, summary.time), ("Trabalho", 2, 10));
        assert_eq!(summary.workspaces, ["Geral", "Estudos"]);
        let id = summary.id;
        assert_eq!(list.get(id).unwrap().active, 1);
        assert!(list.remove(id));
        assert!(!list.remove(id));
        assert!(list.get(id).is_none());
    }

    #[test]
    fn same_name_replaces_and_keeps_the_id() {
        let mut list = SavedSessions::default();
        list.save("Dia", &two_tabs(), 1);
        let id = list.items()[0].id;
        assert!(list.save("dia", &session(vec![tab("https://c.com/", "Geral")], 0), 2));
        assert_eq!(list.items().len(), 1);
        assert_eq!((list.items()[0].id, list.items()[0].time, list.items()[0].session.tabs.len()), (id, 2, 1));
    }

    #[test]
    fn refuses_empty_names_empty_sessions_and_a_full_list() {
        let mut list = SavedSessions::default();
        assert!(!list.save("   ", &two_tabs(), 1));
        assert!(!list.save("x", &session(vec![], 0), 1));
        for i in 0..MAX_SESSIONS {
            assert!(list.save(&format!("s{i}"), &two_tabs(), 1));
        }
        assert!(!list.save("one more", &two_tabs(), 1));
        assert!(list.save("S0", &two_tabs(), 2), "replacing still works when full");
    }

    #[test]
    fn long_names_are_cut() {
        let mut list = SavedSessions::default();
        list.save(&"n".repeat(500), &two_tabs(), 1);
        assert_eq!(list.items()[0].name.chars().count(), MAX_NAME_CHARS);
    }

    #[test]
    fn only_web_and_godri_pages_survive() {
        let tabs = vec![
            tab("file:///C:/secret.txt", "Geral"),
            tab("javascript:alert(1)", "Geral"),
            tab("https://ok.com/", "Geral"),
            tab("godri://start", "Geral"),
        ];
        let mut list = SavedSessions::default();
        list.save("x", &session(tabs, 2), 1);
        let saved = &list.items()[0].session;
        assert_eq!(saved.tabs.len(), 2);
        assert_eq!(saved.tabs[saved.active].url, "https://ok.com/");
    }

    #[test]
    fn a_file_edited_by_hand_is_cleaned_on_load() {
        let bad = NamedSession { id: 1, name: "bad".into(), time: 0, session: session(vec![tab("file:///x", "Geral")], 0) };
        let good = NamedSession { id: 2, name: "good".into(), time: 0, session: session(vec![tab("https://a.com/", "Geral")], 5) };
        let list = SavedSessions::from_items(vec![bad, good]);
        assert_eq!(list.items().len(), 1);
        assert_eq!(list.items()[0].session.active, 0);
    }

    #[test]
    fn caps_tabs_per_session() {
        let many = (0..MAX_TABS + 40).map(|i| tab(&format!("https://a.com/{i}"), "Geral")).collect();
        let mut list = SavedSessions::default();
        list.save("big", &session(many, 0), 1);
        assert_eq!(list.items()[0].session.tabs.len(), MAX_TABS);
    }

    #[test]
    fn scoped_keeps_one_workspace_and_follows_the_active_tab() {
        let all = session(vec![tab("https://a.com/", "Geral"), tab("https://b.com/", "Estudos"), tab("https://c.com/", "Estudos")], 2);
        let part = scoped(&all, Some("Estudos"));
        assert_eq!(part.tabs.len(), 2);
        assert_eq!(part.active, 1);
        assert_eq!(part.workspaces, ["Estudos"]);
        assert_eq!(scoped(&all, None), all);
        assert!(scoped(&all, Some("Nada")).tabs.is_empty());
    }

    #[test]
    fn scoped_active_falls_back_to_the_first_tab() {
        let all = session(vec![tab("https://a.com/", "Geral"), tab("https://b.com/", "Estudos")], 0);
        assert_eq!(scoped(&all, Some("Estudos")).active, 0);
    }
}
