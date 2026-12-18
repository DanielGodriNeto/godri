//! Archive of idle tabs: URL, title, workspace and group kept in `archive.json`
//! so a tab removed from the strip can be found and reopened later.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::store;

pub(crate) const FILE: &str = "archive.json";
pub const MAX_ITEMS: usize = 500;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchivedTab {
    pub url: String,
    pub title: String,
    pub workspace: String,
    pub group: Option<String>,
    pub archived_at: i64,
}

#[derive(Default)]
pub struct Archive {
    items: Vec<ArchivedTab>,
}

impl Archive {
    pub fn from_items(items: Vec<ArchivedTab>) -> Self {
        let mut items: Vec<ArchivedTab> = items.into_iter().filter_map(clean).collect();
        items.sort_by(|a, b| b.archived_at.cmp(&a.archived_at));
        items.truncate(MAX_ITEMS);
        Self { items }
    }

    /// Adds an archived tab as the newest one; the oldest leaves past 500. Unsafe schemes are refused.
    pub fn push(&mut self, tab: ArchivedTab) -> bool {
        let Some(tab) = clean(tab) else { return false };
        self.items.insert(0, tab);
        while self.items.len() > MAX_ITEMS {
            self.items.pop();
        }
        true
    }

    /// Removes and returns the entry at `index` (newest first).
    pub fn remove(&mut self, index: usize) -> Option<ArchivedTab> {
        (index < self.items.len()).then(|| self.items.remove(index))
    }

    pub fn clear(&mut self) -> bool {
        let had = !self.items.is_empty();
        self.items.clear();
        had
    }

    pub fn items(&self) -> &[ArchivedTab] {
        &self.items
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

/// Only pages a tab may open: web and Godri pages (the old `tandem://` alias is accepted).
pub(crate) fn allowed(url: &str) -> bool {
    ["https://", "http://", "godri://", "tandem://"].iter().any(|scheme| url.starts_with(scheme))
}

/// Normalizes a hand-edited entry and refuses unsafe schemes.
fn clean(mut tab: ArchivedTab) -> Option<ArchivedTab> {
    if !allowed(&tab.url) {
        return None;
    }
    let workspace = tab.workspace.trim();
    tab.workspace = if workspace.is_empty() { "Geral".into() } else { workspace.to_string() };
    tab.group = tab.group.take().map(|g| g.trim().to_string()).filter(|g| !g.is_empty());
    Some(tab)
}

pub fn load() -> Archive {
    store::data_dir().map(|dir| load_from(&dir)).unwrap_or_default()
}

pub(crate) fn load_from(dir: &Path) -> Archive {
    Archive::from_items(store::load_from(dir, FILE).unwrap_or_default())
}

pub fn save(archive: &Archive) {
    if let Some(dir) = store::data_dir() {
        save_to(&dir, archive);
    }
}

pub(crate) fn save_to(dir: &Path, archive: &Archive) {
    store::save_to(dir, FILE, &archive.items());
}

pub fn erase() {
    if let Some(file) = store::path(FILE) {
        erase_at(&file);
    }
}

pub(crate) fn erase_at(file: &Path) {
    crate::reuse::erase_at(file);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(url: &str, at: i64) -> ArchivedTab {
        ArchivedTab { url: url.into(), title: format!("Title {at}"), workspace: "Estudos".into(), group: Some("Dev".into()), archived_at: at }
    }

    #[test]
    fn keeps_fields_in_newest_first_order() {
        let mut a = Archive::default();
        assert!(a.push(tab("https://a.test/", 10)));
        assert!(a.push(tab("https://b.test/", 20)));
        assert_eq!(a.len(), 2);
        assert_eq!(a.items()[0].url, "https://b.test/");
        assert_eq!(a.items()[0].title, "Title 20");
        assert_eq!(a.items()[0].workspace, "Estudos");
        assert_eq!(a.items()[0].group.as_deref(), Some("Dev"));
        assert_eq!(a.items()[0].archived_at, 20);
        assert_eq!(a.items()[1].archived_at, 10);
    }

    #[test]
    fn caps_at_500_and_drops_the_oldest() {
        let mut a = Archive::default();
        for i in 0..MAX_ITEMS + 5 {
            assert!(a.push(tab(&format!("https://s{i}.test/"), i as i64)));
        }
        assert_eq!(a.len(), MAX_ITEMS);
        assert_eq!(a.items()[0].archived_at, (MAX_ITEMS + 4) as i64);
        assert_eq!(a.items()[MAX_ITEMS - 1].archived_at, 5);
        assert!(a.items().iter().all(|t| !t.url.contains("s0.test") && !t.url.contains("s4.test")));
    }

    #[test]
    fn remove_returns_the_item_and_clear_empties() {
        let mut a = Archive::default();
        a.push(tab("https://a.test/", 1));
        a.push(tab("https://b.test/", 2));
        a.push(tab("https://c.test/", 3));
        assert_eq!(a.remove(1).map(|t| t.url), Some("https://b.test/".into()));
        assert_eq!(a.remove(9), None);
        assert_eq!(a.items().len(), 2);
        assert!(a.clear());
        assert!(a.is_empty());
        assert!(!a.clear());
    }

    #[test]
    fn from_items_filters_unsafe_urls_and_keeps_newest_500() {
        let mut input = vec![
            ArchivedTab { url: "javascript:alert(1)".into(), title: "bad".into(), workspace: "Geral".into(), group: None, archived_at: 999 },
            ArchivedTab { url: "file:///C:/secret.txt".into(), title: "bad2".into(), workspace: "Geral".into(), group: None, archived_at: 999 },
            ArchivedTab { url: "".into(), title: "empty".into(), workspace: "Geral".into(), group: None, archived_at: 999 },
        ];
        for i in 0..MAX_ITEMS + 10 {
            let ws = if i == MAX_ITEMS + 9 { "  ".into() } else { "Geral".to_string() };
            let group = if i == MAX_ITEMS + 9 { Some(" ".into()) } else { Some("G".into()) };
            input.push(ArchivedTab { url: format!("https://s{i}.test/"), title: format!("{i}"), workspace: ws, group, archived_at: i as i64 });
        }
        let a = Archive::from_items(input);
        assert_eq!(a.len(), MAX_ITEMS);
        assert_eq!(a.items()[0].archived_at, (MAX_ITEMS + 9) as i64);
        assert_eq!(a.items()[MAX_ITEMS - 1].archived_at, 10);
        assert!(a.items().iter().all(|t| t.url.starts_with("https://")));
        let fixed = &a.items()[0];
        assert_eq!(fixed.workspace, "Geral");
        assert_eq!(fixed.group, None);
    }

    #[test]
    fn json_round_trip_uses_documented_fields() {
        let value = serde_json::to_value(tab("https://a.test/", 5)).unwrap();
        assert_eq!(value["url"], "https://a.test/");
        assert_eq!(value["title"], "Title 5");
        assert_eq!(value["workspace"], "Estudos");
        assert_eq!(value["group"], "Dev");
        assert_eq!(value["archivedAt"], 5);
        let back: ArchivedTab = serde_json::from_value(value).unwrap();
        assert_eq!(back, tab("https://a.test/", 5));
    }

    #[test]
    fn file_round_trip_keeps_the_archive() {
        let dir = std::env::temp_dir().join(format!("godri-archive-file-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut a = Archive::default();
        a.push(tab("https://a.test/", 10));
        save_to(&dir, &a);
        assert_eq!(load_from(&dir).items(), a.items());
        std::fs::write(dir.join(FILE), "not json").unwrap();
        assert!(load_from(&dir).is_empty(), "a corrupt file gives an empty archive");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn erase_at_removes_the_file_and_its_leftovers() {
        let dir = std::env::temp_dir().join(format!("godri-archive-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for name in [FILE, "archive.json.corrupt", "archive.json.tmp"] {
            std::fs::write(dir.join(name), "{}").unwrap();
        }
        erase_at(&dir.join(FILE));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
