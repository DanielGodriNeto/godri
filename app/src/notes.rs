//! Local notes: quick title/body notes stored only on this computer.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::store;

pub const FILE: &str = "local-notes.json";
pub const MAX_TITLE: usize = 200;
pub const MAX_BODY: usize = 20_000;
pub const WARN_CORRUPT: &str = "O arquivo de notas locais está corrompido; começando com uma lista vazia.";
pub const WARN_UNREADABLE: &str = "Não foi possível ler as notas locais; começando com uma lista vazia.";
pub const WARN_NO_DIR: &str = "Não foi possível localizar a pasta de dados do Godri; as notas locais não foram carregadas.";
pub const ERR_SAVE: &str = "Não foi possível salvar as notas locais.";
pub const ERR_EMPTY_TITLE: &str = "A nota precisa de um título.";
pub const ERR_NOT_FOUND: &str = "Nota não encontrada.";

pub fn title_limit_error() -> String {
    format!("O título da nota passa do limite de {MAX_TITLE} caracteres.")
}

pub fn body_limit_error() -> String {
    format!("O texto da nota passa do limite de {MAX_BODY} caracteres.")
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub id: u64,
    pub title: String,
    pub body: String,
    pub created_at: i64,
    pub updated_at: i64,
}

/// The local notes loaded from `local-notes.json`; every mutation writes the whole list
/// atomically before it becomes visible in memory.
#[derive(Clone, Debug, Default)]
pub struct Notes {
    dir: Option<PathBuf>,
    items: Vec<Note>,
    next_id: u64,
    warning: Option<String>,
}

impl Notes {
    /// Loads from the current Godri data folder. A missing file is an empty list; a corrupt
    /// or unreadable one starts empty and keeps a warning for the UI.
    pub fn load() -> Self {
        match store::data_dir() {
            Some(dir) => Self::load_from(dir),
            None => Self {
                dir: None,
                items: Vec::new(),
                next_id: 1,
                warning: Some(WARN_NO_DIR.to_string()),
            },
        }
    }

    pub fn load_from(dir: impl AsRef<Path>) -> Self {
        let dir = dir.as_ref().to_path_buf();
        let file = dir.join(FILE);
        let (items, warning) = match std::fs::read_to_string(&file) {
            Ok(text) => match serde_json::from_str::<Vec<Note>>(&text) {
                Ok(items) => (items, None),
                Err(_) => {
                    store::set_aside(&file);
                    (Vec::new(), Some(WARN_CORRUPT.to_string()))
                }
            },
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => (Vec::new(), None),
            Err(_) => (Vec::new(), Some(WARN_UNREADABLE.to_string())),
        };
        let mut notes = Self { dir: Some(dir), items, next_id: 1, warning };
        notes.normalize_ids();
        notes
    }

    pub fn items(&self) -> &[Note] {
        &self.items
    }

    pub fn warning(&self) -> Option<&str> {
        self.warning.as_deref()
    }

    pub fn create(&mut self, title: &str, body: &str, now: i64) -> Result<Note, String> {
        let (title, body) = clean_fields(title, body)?;
        let id = self.next_id.max(1);
        let note = Note { id, title, body, created_at: now, updated_at: now };
        let mut next = self.items.clone();
        next.insert(0, note.clone());
        self.persist_candidate(next)?;
        self.next_id = id.saturating_add(1).max(1);
        Ok(note)
    }

    pub fn update(&mut self, id: u64, title: &str, body: &str, now: i64) -> Result<Note, String> {
        let (title, body) = clean_fields(title, body)?;
        let Some(pos) = self.items.iter().position(|n| n.id == id) else {
            return Err(ERR_NOT_FOUND.to_string());
        };
        let mut next = self.items.clone();
        let note = &mut next[pos];
        note.title = title;
        note.body = body;
        note.updated_at = now;
        let note = note.clone();
        self.persist_candidate(next)?;
        Ok(note)
    }

    pub fn delete(&mut self, id: u64) -> Result<(), String> {
        let Some(pos) = self.items.iter().position(|n| n.id == id) else {
            return Err(ERR_NOT_FOUND.to_string());
        };
        let mut next = self.items.clone();
        next.remove(pos);
        self.persist_candidate(next)
    }

    fn persist_candidate(&mut self, items: Vec<Note>) -> Result<(), String> {
        let dir = self.dir.clone().ok_or_else(|| WARN_NO_DIR.to_string())?;
        write_list(&dir, &items)?;
        self.items = items;
        self.warning = None;
        Ok(())
    }

    fn normalize_ids(&mut self) {
        let mut max = self.items.iter().map(|n| n.id).max().unwrap_or(0);
        let mut seen = HashSet::new();
        for note in &mut self.items {
            if note.id == 0 || !seen.insert(note.id) {
                max = max.saturating_add(1);
                note.id = max;
                seen.insert(note.id);
            }
        }
        self.next_id = max.saturating_add(1).max(1);
    }
}

fn clean_fields(title: &str, body: &str) -> Result<(String, String), String> {
    let title = title.trim();
    if title.is_empty() {
        return Err(ERR_EMPTY_TITLE.to_string());
    }
    if title.chars().count() > MAX_TITLE {
        return Err(title_limit_error());
    }
    if body.chars().count() > MAX_BODY {
        return Err(body_limit_error());
    }
    Ok((title.to_string(), body.to_string()))
}

fn write_list(dir: &Path, items: &[Note]) -> Result<(), String> {
    let bytes = serde_json::to_vec(items).map_err(|_| ERR_SAVE.to_string())?;
    std::fs::create_dir_all(dir).map_err(|_| ERR_SAVE.to_string())?;
    store::write_atomic(&dir.join(FILE), &bytes).map_err(|_| ERR_SAVE.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("godri-notes-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn disk_file(dir: &Path) -> PathBuf {
        dir.join(FILE)
    }

    #[test]
    fn missing_file_starts_empty_without_warning() {
        let dir = dir("missing");
        let notes = Notes::load_from(&dir);
        assert!(notes.items().is_empty());
        assert!(notes.warning().is_none());
        let absent = dir.join("does-not-exist");
        let notes = Notes::load_from(&absent);
        assert!(notes.items().is_empty());
        assert!(notes.warning().is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn corrupt_file_starts_empty_with_warning_and_does_not_break_saving() {
        let dir = dir("corrupt");
        let file = disk_file(&dir);
        std::fs::write(&file, b"{ this is not json").unwrap();
        let mut notes = Notes::load_from(&dir);
        assert!(notes.items().is_empty());
        let warning = notes.warning().expect("corrupt file warns");
        assert!(warning.to_lowercase().contains("corrompido"), "{warning}");
        assert!(dir.join(format!("{FILE}.corrupt")).exists(), "corrupt file kept aside");
        let created = notes.create("Depois", "texto", 10).unwrap();
        assert!(notes.warning().is_none());
        let reloaded = Notes::load_from(&dir);
        assert_eq!(reloaded.items(), &[created]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn create_update_delete_persist_and_delete_removes_from_disk() {
        let dir = dir("crud");
        let mut notes = Notes::load_from(&dir);
        let first = notes.create("Primeira", "corpo A", 100).unwrap();
        assert_eq!((first.id, first.created_at, first.updated_at), (1, 100, 100));
        let second = notes.create("Segunda", "corpo B", 110).unwrap();
        assert_ne!(first.id, second.id);

        let raw = std::fs::read_to_string(disk_file(&dir)).unwrap();
        assert!(raw.contains("Primeira") && raw.contains("Segunda"));
        let reloaded = Notes::load_from(&dir);
        assert_eq!(reloaded.items().len(), 2);
        let persisted = reloaded.items().iter().find(|n| n.id == first.id).unwrap();
        assert_eq!(persisted, &first);

        let edited = notes.update(first.id, "Primeira editada", "corpo A2", 200).unwrap();
        assert_eq!(edited.id, first.id);
        assert_eq!(edited.created_at, 100);
        assert_eq!(edited.updated_at, 200);
        assert_eq!((edited.title.as_str(), edited.body.as_str()), ("Primeira editada", "corpo A2"));
        let reloaded = Notes::load_from(&dir);
        assert_eq!(reloaded.items().iter().find(|n| n.id == first.id), Some(&edited));

        notes.delete(first.id).unwrap();
        assert!(notes.items().iter().all(|n| n.id != first.id));
        let raw = std::fs::read_to_string(disk_file(&dir)).unwrap();
        assert!(!raw.contains("Primeira editada"));
        assert!(raw.contains("Segunda"));
        let reloaded = Notes::load_from(&dir);
        assert_eq!(reloaded.items(), &[second]);
        assert!(!dir.join(format!("{FILE}.tmp")).exists());

        assert!(notes.delete(first.id).is_err());
        assert!(notes.update(999, "x", "y", 300).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn ids_stay_unique_after_deletes_reloads_and_duplicate_ids_on_disk() {
        let dir = dir("ids");
        let mut notes = Notes::load_from(&dir);
        let a = notes.create("A", "", 1).unwrap();
        let b = notes.create("B", "", 2).unwrap();
        let c = notes.create("C", "", 3).unwrap();
        notes.delete(b.id).unwrap();
        let d = notes.create("D", "", 4).unwrap();
        assert!(d.id > c.id, "deleted id is not reused: {} <= {}", d.id, c.id);
        for created in [&a, &c, &d] {
            assert!(notes.items().contains(created));
        }

        let duplicates = serde_json::to_string(&vec![
            Note { id: 1, title: "um".into(), body: String::new(), created_at: 1, updated_at: 1 },
            Note { id: 1, title: "dois".into(), body: String::new(), created_at: 2, updated_at: 2 },
            Note { id: 0, title: "zero".into(), body: String::new(), created_at: 3, updated_at: 3 },
        ])
        .unwrap();
        std::fs::write(disk_file(&dir), duplicates).unwrap();
        let mut notes = Notes::load_from(&dir);
        assert_eq!(notes.items().len(), 3);
        let mut ids: Vec<u64> = notes.items().iter().map(|n| n.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 3, "ids normalized to unique values");
        assert!(ids.iter().all(|id| *id > 0));
        let fresh = notes.create("Novo", "", 5).unwrap();
        assert!(ids.iter().all(|id| *id != fresh.id));
        let reloaded = Notes::load_from(&dir);
        let mut reloaded_ids: Vec<u64> = reloaded.items().iter().map(|n| n.id).collect();
        reloaded_ids.sort_unstable();
        reloaded_ids.dedup();
        assert_eq!(reloaded_ids.len(), 4);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn size_limits_refuse_with_clear_error_and_keep_data() {
        let dir = dir("limits");
        let mut notes = Notes::load_from(&dir);

        let long_title = "x".repeat(MAX_TITLE + 1);
        let err = notes.create(&long_title, "corpo", 1).unwrap_err();
        assert!(err.contains("título") && err.contains(&MAX_TITLE.to_string()), "{err}");
        assert!(notes.items().is_empty());
        assert!(!disk_file(&dir).exists());

        let long_body = "y".repeat(MAX_BODY + 1);
        let err = notes.create("ok", &long_body, 1).unwrap_err();
        assert!(err.contains("texto") && err.contains(&MAX_BODY.to_string()), "{err}");
        assert!(notes.items().is_empty());
        assert!(!disk_file(&dir).exists());

        let err = notes.create("   ", "corpo", 1).unwrap_err();
        assert!(err.contains("título"), "{err}");

        let exact_title = "t".repeat(MAX_TITLE);
        let exact_body = "b".repeat(MAX_BODY);
        let ok = notes.create(&exact_title, &exact_body, 5).unwrap();
        assert_eq!(ok.title.chars().count(), MAX_TITLE);
        assert_eq!(ok.body.chars().count(), MAX_BODY);

        let err = notes.update(ok.id, "ok", &long_body, 6).unwrap_err();
        assert!(err.contains("texto") && err.contains(&MAX_BODY.to_string()), "{err}");
        let err = notes.update(ok.id, &long_title, "curto", 6).unwrap_err();
        assert!(err.contains("título") && err.contains(&MAX_TITLE.to_string()), "{err}");
        let saved = notes.items().iter().find(|n| n.id == ok.id).unwrap();
        assert_eq!(saved.title, exact_title);
        assert_eq!(saved.body, exact_body);
        assert_eq!(saved.updated_at, 5);
        assert_eq!(Notes::load_from(&dir).items(), notes.items());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn text_is_stored_verbatim_as_plain_json_text() {
        let dir = dir("plain");
        let title = "<img src=x onerror=alert(1)>";
        let body = "<script>alert(1)</script> & \"aspas\"\nsegunda linha";
        let mut notes = Notes::load_from(&dir);
        let created = notes.create(title, body, 1).unwrap();
        assert_eq!((created.title.as_str(), created.body.as_str()), (title, body));
        let reloaded = Notes::load_from(&dir);
        let note = reloaded.items().iter().find(|n| n.id == created.id).unwrap();
        assert_eq!((note.title.as_str(), note.body.as_str()), (title, body));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
