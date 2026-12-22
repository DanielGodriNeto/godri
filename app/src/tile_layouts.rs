//! Saved tile layouts: which pages sat side by side in a workspace and how the
//! area was shared, to bring back later. Holds only addresses and shares, like
//! `sessions.json`; never cookies or page content.

use serde::{Deserialize, Serialize};

use crate::store;
use crate::tile::{Split, MAX_TILES, MIN_TILES};

const FILE: &str = "tilelayouts.json";
pub const MAX_PER_WORKSPACE: usize = 8;
const MAX_TOTAL: usize = 60;
const MAX_NAME_CHARS: usize = 60;
const MAX_URL: usize = 2048;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedTile {
    pub id: u32,
    pub workspace: String,
    pub name: String,
    pub urls: Vec<String>,
    pub cols: Vec<f64>,
    pub row: f64,
}

impl SavedTile {
    /// The shares to apply; they were checked when the layout was kept.
    pub fn split(&self) -> Split {
        Split { cols: self.cols.clone(), row: self.row }
    }
}

/// What the UI lists for one saved layout.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TileLayoutView {
    pub id: u32,
    pub name: String,
    pub workspace: String,
    pub count: usize,
}

#[derive(Default)]
pub struct TileLayouts {
    items: Vec<SavedTile>,
    next_id: u32,
}

fn web_url(url: &str) -> bool {
    url.len() <= MAX_URL
        && (url.starts_with("https://") || url.starts_with("http://"))
        && !url.chars().any(|c| c.is_control() || c.is_whitespace())
}

fn well_formed(item: &SavedTile) -> bool {
    let count = item.urls.len();
    (MIN_TILES..=MAX_TILES).contains(&count)
        && item.urls.iter().all(|u| web_url(u))
        && !item.name.trim().is_empty()
        && Split::checked(count, &item.cols, item.row).is_some()
}

impl TileLayouts {
    /// Keeps the well-formed entries of a loaded file.
    pub fn from_items(items: Vec<SavedTile>) -> Self {
        let clean: Vec<SavedTile> = items.into_iter().filter(well_formed).take(MAX_TOTAL).collect();
        let next_id = clean.iter().map(|i| i.id).max().unwrap_or(0) + 1;
        Self { items: clean, next_id }
    }

    pub fn get(&self, id: u32) -> Option<&SavedTile> {
        self.items.iter().find(|i| i.id == id)
    }

    /// Keeps a layout of `workspace` under `name`; the same name there (ignoring
    /// case) is replaced. Errors say why nothing was kept.
    pub fn save(&mut self, name: &str, workspace: &str, urls: &[String], split: &Split) -> Result<u32, &'static str> {
        let name: String = name.trim().chars().take(MAX_NAME_CHARS).collect();
        let item = SavedTile { id: 0, workspace: workspace.to_string(), name, urls: urls.to_vec(), cols: split.cols.clone(), row: split.row };
        if !well_formed(&item) {
            return Err("Dê um nome ao layout. Só páginas http ou https entram no layout salvo.");
        }
        let same = |i: &SavedTile| i.workspace == item.workspace && i.name.to_lowercase() == item.name.to_lowercase();
        if let Some(old) = self.items.iter_mut().find(|i| same(i)) {
            *old = SavedTile { id: old.id, ..item };
            return Ok(old.id);
        }
        let in_workspace = self.items.iter().filter(|i| i.workspace == item.workspace).count();
        if in_workspace >= MAX_PER_WORKSPACE || self.items.len() >= MAX_TOTAL {
            return Err("Limite de layouts atingido neste espaço. Exclua um antes.");
        }
        let id = self.next_id;
        self.next_id += 1;
        self.items.push(SavedTile { id, ..item });
        Ok(id)
    }

    pub fn remove(&mut self, id: u32) -> bool {
        let before = self.items.len();
        self.items.retain(|i| i.id != id);
        self.items.len() != before
    }

    pub fn views(&self) -> Vec<TileLayoutView> {
        self.items
            .iter()
            .map(|i| TileLayoutView { id: i.id, name: i.name.clone(), workspace: i.workspace.clone(), count: i.urls.len() })
            .collect()
    }
}

pub fn load() -> TileLayouts {
    TileLayouts::from_items(store::load::<Vec<SavedTile>>(FILE).unwrap_or_default())
}

pub fn save(layouts: &TileLayouts) {
    store::save(FILE, &layouts.items);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn urls(n: usize) -> Vec<String> {
        (0..n).map(|i| format!("https://site{i}.com/")).collect()
    }

    #[test]
    fn a_layout_needs_a_name_two_to_four_web_pages_and_fitting_shares() {
        let mut l = TileLayouts::default();
        assert!(l.save("a", "Geral", &urls(2), &Split::even(2)).is_ok());
        assert!(l.save("  ", "Geral", &urls(2), &Split::even(2)).is_err());
        assert!(l.save("b", "Geral", &urls(1), &Split::even(1)).is_err());
        assert!(l.save("b", "Geral", &urls(5), &Split::even(4)).is_err());
        assert!(l.save("b", "Geral", &urls(3), &Split::even(2)).is_err());
        let bad = vec!["https://a.com".to_string(), "file:///c:/x".to_string()];
        assert!(l.save("b", "Geral", &bad, &Split::even(2)).is_err());
        assert_eq!(l.views().len(), 1);
    }

    #[test]
    fn the_same_name_in_a_workspace_replaces_and_keeps_the_id() {
        let mut l = TileLayouts::default();
        let a = l.save("Estudo", "Geral", &urls(2), &Split::even(2)).unwrap();
        let again = l.save("estudo", "Geral", &urls(3), &Split::even(3)).unwrap();
        assert_eq!(a, again);
        assert_eq!(l.get(a).unwrap().urls.len(), 3);
        let other = l.save("Estudo", "Trabalho", &urls(2), &Split::even(2)).unwrap();
        assert_ne!(a, other);
    }

    #[test]
    fn each_workspace_has_a_cap() {
        let mut l = TileLayouts::default();
        for i in 0..MAX_PER_WORKSPACE {
            l.save(&format!("l{i}"), "Geral", &urls(2), &Split::even(2)).unwrap();
        }
        assert!(l.save("extra", "Geral", &urls(2), &Split::even(2)).is_err());
        assert!(l.save("extra", "Trabalho", &urls(2), &Split::even(2)).is_ok());
    }

    #[test]
    fn removing_and_loading_keep_ids_unique() {
        let mut l = TileLayouts::default();
        let a = l.save("a", "Geral", &urls(2), &Split::even(2)).unwrap();
        assert!(l.remove(a));
        assert!(!l.remove(a));
        let good = SavedTile { id: 7, workspace: "Geral".into(), name: "ok".into(), urls: urls(2), cols: vec![0.5, 0.5], row: 0.5 };
        let bad = SavedTile { id: 9, cols: vec![0.9, 0.9], name: "bad".into(), ..good.clone() };
        let mut loaded = TileLayouts::from_items(vec![good, bad]);
        assert_eq!(loaded.views().len(), 1);
        assert_eq!(loaded.save("new", "Geral", &urls(2), &Split::even(2)).unwrap(), 8);
    }
}
