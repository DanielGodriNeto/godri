//! Local-only notes persisted atomically as JSON on disk (no sync, no network).

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const MAX_TITLE_CHARS: usize = 120;
pub const MAX_BODY_CHARS: usize = 20_000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub id: u64,
    pub title: String,
    pub body: String,
    pub created_at: u64,
    pub updated_at: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum NoteError {
    TitleTooLong,
    BodyTooLong,
    NotFound,
    Io(String),
}

pub struct NotesStore {
    path: PathBuf,
    notes: Vec<Note>,
    next_id: u64,
    pub corrupted_on_load: bool,
}

impl NotesStore {
    pub fn load(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let Ok(raw) = std::fs::read_to_string(&path) else {
            return Self { path, notes: Vec::new(), next_id: 1, corrupted_on_load: false };
        };
        match serde_json::from_str::<Vec<Note>>(&raw) {
            Ok(notes) => {
                let next_id = notes.iter().map(|n| n.id).max().unwrap_or(0) + 1;
                Self { path, notes, next_id, corrupted_on_load: false }
            }
            Err(_) => Self { path, notes: Vec::new(), next_id: 1, corrupted_on_load: true },
        }
    }

    pub fn list(&self) -> &[Note] {
        &self.notes
    }

    pub fn create(&mut self, title: &str, body: &str, now: u64) -> Result<Note, NoteError> {
        validate(title, body)?;
        let note = Note {
            id: self.next_id,
            title: title.to_string(),
            body: body.to_string(),
            created_at: now,
            updated_at: now,
        };
        self.next_id += 1;
        self.notes.push(note.clone());
        self.save()?;
        Ok(note)
    }

    pub fn update(&mut self, id: u64, title: &str, body: &str, now: u64) -> Result<Note, NoteError> {
        validate(title, body)?;
        let Some(n) = self.notes.iter_mut().find(|n| n.id == id) else {
            return Err(NoteError::NotFound);
        };
        n.title = title.to_string();
        n.body = body.to_string();
        n.updated_at = now;
        let updated = n.clone();
        self.save()?;
        Ok(updated)
    }

    pub fn delete(&mut self, id: u64) -> Result<(), NoteError> {
        let before = self.notes.len();
        self.notes.retain(|n| n.id != id);
        if self.notes.len() == before {
            return Err(NoteError::NotFound);
        }
        self.save()
    }

    fn save(&self) -> Result<(), NoteError> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| NoteError::Io(e.to_string()))?;
        }
        let tmp = tmp_path(&self.path);
        let json = serde_json::to_string_pretty(&self.notes).map_err(|e| NoteError::Io(e.to_string()))?;
        std::fs::write(&tmp, json).map_err(|e| NoteError::Io(e.to_string()))?;
        std::fs::rename(&tmp, &self.path).map_err(|e| NoteError::Io(e.to_string()))?;
        Ok(())
    }
}

fn validate(title: &str, body: &str) -> Result<(), NoteError> {
    if title.chars().count() > MAX_TITLE_CHARS {
        return Err(NoteError::TitleTooLong);
    }
    if body.chars().count() > MAX_BODY_CHARS {
        return Err(NoteError::BodyTooLong);
    }
    Ok(())
}

fn tmp_path(path: &Path) -> PathBuf {
    let mut s = path.as_os_str().to_os_string();
    s.push(".tmp");
    PathBuf::from(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_file(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("godri_notes_test_{name}_{}.json", std::process::id()))
    }

    #[test]
    fn crud_persists_and_delete_removes_from_disk() {
        let path = temp_file("crud");
        let _ = std::fs::remove_file(&path);

        let mut store = NotesStore::load(&path);
        let n1 = store.create("Titulo", "Corpo", 100).unwrap();
        let n2 = store.create("Outro", "Texto", 101).unwrap();
        assert_ne!(n1.id, n2.id);

        store.update(n1.id, "Editado", "Novo corpo", 102).unwrap();
        store.delete(n2.id).unwrap();

        let reloaded = NotesStore::load(&path);
        assert_eq!(reloaded.list().len(), 1);
        assert_eq!(reloaded.list()[0].title, "Editado");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn missing_or_corrupted_file_starts_empty_and_rejects_oversized() {
        let path = temp_file("corrupt");
        std::fs::write(&path, "{not valid json").unwrap();
        let mut store = NotesStore::load(&path);
        assert!(store.corrupted_on_load);
        assert!(store.list().is_empty());

        let big_title = "a".repeat(MAX_TITLE_CHARS + 1);
        assert_eq!(store.create(&big_title, "ok", 1), Err(NoteError::TitleTooLong));
        let big_body = "b".repeat(MAX_BODY_CHARS + 1);
        assert_eq!(store.create("ok", &big_body, 1), Err(NoteError::BodyTooLong));
        let _ = std::fs::remove_file(&path);
    }
}
