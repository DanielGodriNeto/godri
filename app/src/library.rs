//! Bookmarks, history, notes and the reading list: pure data plus a thin
//! load/save edge. Never holds cookies or page content.

use std::collections::{HashMap, VecDeque};

use serde::{Deserialize, Serialize};

use crate::store;

pub(crate) const HISTORY_CAP: usize = 5000;
/// How many history entries the UI state carries.
pub const HISTORY_SENT: usize = 300;
const DEFAULT_FOLDER: &str = "Favoritos";
const DAY: i64 = 86_400;
const TYPED_BONUS: u32 = 40;
pub(crate) const BOOKMARK_BONUS: u32 = 150;

/// Points of one visit by age: 4 days 100, 14 days 70, 31 days 50, 90 days 30, older 10.
fn visit_weight(age_secs: i64) -> u32 {
    match age_secs.max(0) / DAY {
        0..=4 => 100,
        5..=14 => 70,
        15..=31 => 50,
        32..=90 => 30,
        _ => 10,
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bookmark {
    pub id: u64,
    pub url: String,
    pub title: String,
    pub folder: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: u64,
    pub url: String,
    pub title: String,
    pub time: i64,
    /// Times the user picked this address from the address bar (old files have none).
    #[serde(default)]
    pub typed_count: u32,
}

/// Longest excerpt of a page kept in a note.
pub const MAX_NOTE_QUOTE: usize = 2_000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub id: u64,
    pub text: String,
    pub url: Option<String>,
    /// Text selected on the page when the note was made, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quote: Option<String>,
    pub time: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReadingItem {
    pub id: u64,
    pub url: String,
    pub title: String,
    pub time: i64,
}

/// Which file changed and must be written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dirty {
    Bookmarks,
    Notes,
    Reading,
}

#[derive(Default)]
pub struct Library {
    pub bookmarks: Vec<Bookmark>,
    /// Newest first.
    pub history: VecDeque<HistoryEntry>,
    pub notes: Vec<Note>,
    pub reading: Vec<ReadingItem>,
    /// Local vector index for semantic history search (opt-in; `semantic.bin`).
    pub semantic: crate::embed_index::EmbedIndex,
    next_id: u64,
}

/// Pages worth remembering: real web or file addresses only.
/// A selected excerpt: whitespace collapsed, bounded, `None` when blank.
fn clean_quote(quote: Option<String>) -> Option<String> {
    let quote = quote?;
    let words = quote.split_whitespace().collect::<Vec<_>>().join(" ");
    let bounded: String = words.chars().take(MAX_NOTE_QUOTE).collect();
    (!bounded.is_empty()).then_some(bounded)
}

fn is_recordable(url: &str) -> bool {
    !url.is_empty() && url != "about:blank" && !crate::tab_meta::is_internal(url)
}

impl Library {
    pub fn new(
        bookmarks: Vec<Bookmark>,
        history: Vec<HistoryEntry>,
        notes: Vec<Note>,
        reading: Vec<ReadingItem>,
    ) -> Self {
        let ids = bookmarks
            .iter()
            .map(|b| b.id)
            .chain(history.iter().map(|h| h.id))
            .chain(notes.iter().map(|n| n.id))
            .chain(reading.iter().map(|r| r.id));
        let next_id = ids.max().map_or(1, |m| m + 1);
        Self { bookmarks, history: history.into(), notes, reading, semantic: Default::default(), next_id }
    }

    fn take_id(&mut self) -> u64 {
        let id = self.next_id.max(1);
        self.next_id = id + 1;
        id
    }

    /// Adds a bookmark, or updates the one that already has this URL.
    pub fn add_bookmark(&mut self, url: &str, title: &str, folder: Option<&str>) -> bool {
        if url.is_empty() {
            return false;
        }
        let folder = folder.filter(|f| !f.is_empty()).unwrap_or(DEFAULT_FOLDER).to_string();
        if let Some(existing) = self.bookmarks.iter_mut().find(|b| b.url == url) {
            existing.title = title.to_string();
            existing.folder = folder;
            return true;
        }
        let id = self.take_id();
        self.bookmarks.push(Bookmark { id, url: url.into(), title: title.into(), folder });
        true
    }

    pub fn remove_bookmark(&mut self, id: u64) -> bool {
        remove_by(&mut self.bookmarks, |b| b.id == id)
    }

    /// Updates note `id` when it exists, otherwise creates a new note.
    pub fn save_note(&mut self, id: Option<u64>, text: &str, url: Option<String>, quote: Option<String>, now: i64) -> bool {
        let quote = clean_quote(quote);
        let existing = id.and_then(|id| self.notes.iter_mut().find(|n| n.id == id));
        if let Some(note) = existing {
            note.text = text.into();
            note.url = url;
            note.quote = quote;
            note.time = now;
            return true;
        }
        let id = self.take_id();
        self.notes.push(Note { id, text: text.into(), url, quote, time: now });
        true
    }

    pub fn remove_note(&mut self, id: u64) -> bool {
        remove_by(&mut self.notes, |n| n.id == id)
    }

    /// Adds to the reading list unless the URL is already there.
    pub fn add_reading(&mut self, url: &str, title: &str, now: i64) -> bool {
        if url.is_empty() || self.reading.iter().any(|r| r.url == url) {
            return false;
        }
        let id = self.take_id();
        self.reading.push(ReadingItem { id, url: url.into(), title: title.into(), time: now });
        true
    }

    pub fn remove_reading(&mut self, id: u64) -> bool {
        remove_by(&mut self.reading, |r| r.id == id)
    }

    /// Records a committed page. A repeat of the newest URL only refreshes
    /// its title. True when something changed.
    pub fn record_visit(&mut self, url: &str, title: &str, now: i64) -> bool {
        if !is_recordable(url) {
            return false;
        }
        if let Some(last) = self.history.front_mut().filter(|h| h.url == url) {
            let retitled = !title.is_empty() && last.title != title;
            if retitled {
                last.title.clear();
                last.title.push_str(title);
            }
            return retitled;
        }
        let id = self.take_id();
        if self.history.len() >= HISTORY_CAP {
            if let Some(old) = self.history.pop_back() {
                self.semantic.remove(old.id);
            }
        }
        self.history.push_front(HistoryEntry { id, url: url.into(), title: title.into(), time: now, typed_count: 0 });
        true
    }

    /// Updates the title of the newest entry for `url` (title-only change).
    pub fn retitle(&mut self, url: &str, title: &str) -> bool {
        let entry = self.history.iter_mut().find(|h| h.url == url);
        match entry {
            Some(h) if !title.is_empty() && h.title != title => {
                h.title.clear();
                h.title.push_str(title);
                true
            }
            _ => false,
        }
    }

    pub fn clear_history(&mut self) -> bool {
        let had = !self.history.is_empty() || !self.semantic.is_empty();
        self.history.clear();
        self.semantic.clear();
        had
    }

    pub fn remove_history(&mut self, id: u64) -> bool {
        let removed = remove_by_deque(&mut self.history, |h| h.id == id);
        let removed_semantic = self.semantic.remove(id);
        removed || removed_semantic
    }

    /// The address of history entry `id`, if it exists.
    pub fn history_url(&self, id: u64) -> Option<&str> {
        self.history.iter().find(|h| h.id == id).map(|h| h.url.as_str())
    }

    /// Forgets every visit of `url` (the address bar's ×), and its vectors.
    pub fn remove_history_url(&mut self, url: &str) -> bool {
        let ids: Vec<u64> = self.history.iter().filter(|h| h.url == url).map(|h| h.id).collect();
        let mut removed = remove_by_deque(&mut self.history, |h| h.url == url);
        for id in ids {
            removed |= self.semantic.remove(id);
        }
        removed
    }

    /// Counts one pick of `url` from the address bar on its newest history entry.
    pub fn bump_typed(&mut self, url: &str) -> bool {
        let Some(entry) = self.history.iter_mut().find(|h| h.url == url) else { return false };
        entry.typed_count = entry.typed_count.saturating_add(1);
        true
    }

    /// Frecency of every known address: each visit counts by how recent it is, picks from the
    /// address bar and bookmarks add a bonus. `now` is Unix seconds.
    pub fn frecency_scores(&self, now: i64) -> HashMap<&str, u32> {
        let mut scores: HashMap<&str, u32> = HashMap::new();
        for h in &self.history {
            *scores.entry(h.url.as_str()).or_default() += visit_points(h, now);
        }
        for b in &self.bookmarks {
            *scores.entry(b.url.as_str()).or_default() += BOOKMARK_BONUS;
        }
        scores
    }

    /// Newest entries first, at most `HISTORY_SENT`.
    pub fn recent_history(&self) -> Vec<&HistoryEntry> {
        self.history.iter().take(HISTORY_SENT).collect()
    }
}

/// Points one visit adds to its address at `now` (Unix seconds).
pub(crate) fn visit_points(h: &HistoryEntry, now: i64) -> u32 {
    visit_weight(now.saturating_sub(h.time)) + h.typed_count.saturating_mul(TYPED_BONUS)
}

fn remove_by<T>(items: &mut Vec<T>, matches: impl Fn(&T) -> bool) -> bool {
    let before = items.len();
    items.retain(|item| !matches(item));
    items.len() != before
}

fn remove_by_deque<T>(items: &mut VecDeque<T>, matches: impl Fn(&T) -> bool) -> bool {
    let before = items.len();
    items.retain(|item| !matches(item));
    items.len() != before
}

// ---- persistence (I/O edge) ----

pub fn load() -> Library {
    let Some(dir) = store::data_dir() else { return Library::default() };
    let mut lib = load_from(&dir);
    lib.semantic = crate::embed_index::load();
    lib
}

/// Loads the library from `dir`; history merges `history.json` with the
/// append-only journal (`history.jsonl`).
pub fn load_from(dir: &std::path::Path) -> Library {
    Library::new(
        store::load_from(dir, "bookmarks.json").unwrap_or_default(),
        crate::history_log::load_from(dir),
        store::load_from(dir, "notes.json").unwrap_or_default(),
        store::load_from(dir, "reading.json").unwrap_or_default(),
    )
}

pub fn save(library: &Library, dirty: Dirty) {
    match dirty {
        Dirty::Bookmarks => store::save("bookmarks.json", &library.bookmarks),
        Dirty::Notes => store::save("notes.json", &library.notes),
        Dirty::Reading => store::save("reading.json", &library.reading),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_dedupes_consecutive_urls_and_updates_title() {
        let mut lib = Library::default();
        assert!(lib.record_visit("https://a.com/", "A", 1));
        assert!(!lib.record_visit("https://a.com/", "A", 2));
        assert!(lib.record_visit("https://a.com/", "A2", 3));
        assert_eq!(lib.history.len(), 1);
        assert_eq!(lib.history[0].title, "A2");
        assert!(lib.record_visit("https://b.com/", "B", 4));
        assert!(lib.record_visit("https://a.com/", "A", 5));
        assert_eq!(lib.history.len(), 3);
        assert_eq!(lib.history[0].url, "https://a.com/");
    }

    #[test]
    fn history_ignores_internal_and_blank_pages() {
        let mut lib = Library::default();
        assert!(!lib.record_visit("about:blank", "", 1));
        assert!(!lib.record_visit("godri://start", "Nova aba", 1));
        assert!(lib.history.is_empty());
    }

    #[test]
    fn history_is_capped_and_sends_newest_300() {
        let mut lib = Library::default();
        for i in 0..(HISTORY_CAP + 10) {
            lib.record_visit(&format!("https://s.com/{i}"), "t", i as i64);
        }
        assert_eq!(lib.history.len(), HISTORY_CAP);
        assert!(lib.history[0].url.ends_with(&format!("/{}", HISTORY_CAP + 9)));
        assert_eq!(lib.recent_history().len(), HISTORY_SENT);
    }

    #[test]
    fn retitle_changes_only_the_matching_entry() {
        let mut lib = Library::default();
        lib.record_visit("https://a.com/", "A", 1);
        lib.record_visit("https://b.com/", "B", 2);
        assert!(lib.retitle("https://a.com/", "A new"));
        assert!(!lib.retitle("https://a.com/", "A new"));
        assert!(!lib.retitle("https://zzz.com/", "x"));
        assert_eq!(lib.history.len(), 2);
        assert_eq!(lib.history[1].title, "A new");
    }

    #[test]
    fn clearing_history_clears_the_semantic_index() {
        let mut lib = Library::default();
        lib.record_visit("https://a.com/", "A", 1);
        let id = lib.history[0].id;
        lib.semantic.insert(id, "A", "a.com", vec![1.0, 0.0]);
        assert_eq!(lib.semantic.len(), 1);
        assert!(lib.clear_history());
        assert!(lib.semantic.is_empty(), "clearing history must erase the index");
        assert!(!lib.clear_history());
    }

    #[test]
    fn removing_history_entries_removes_them_from_the_index() {
        let mut lib = Library::default();
        lib.record_visit("https://a.com/", "A", 1);
        lib.record_visit("https://b.com/", "B", 2);
        let (a, b) = (lib.history[0].id, lib.history[1].id);
        lib.semantic.insert(a, "A", "a.com", vec![1.0]);
        lib.semantic.insert(b, "B", "b.com", vec![1.0]);
        assert!(lib.remove_history(a));
        assert_eq!(lib.semantic.len(), 1);
        assert!(lib.semantic.get(b).is_some());
        lib.record_visit("https://a.com/x", "A2", 3);
        let c = lib.history[0].id;
        lib.semantic.insert(c, "A2", "a.com", vec![1.0]);
        assert!(lib.remove_history_url("https://a.com/x"));
        assert_eq!(lib.semantic.len(), 1);
    }

    #[test]
    fn history_remove_and_clear() {
        let mut lib = Library::default();
        lib.record_visit("https://a.com/", "A", 1);
        lib.record_visit("https://b.com/", "B", 2);
        let id = lib.history[0].id;
        assert!(lib.remove_history(id));
        assert!(!lib.remove_history(id));
        assert!(lib.clear_history());
        assert!(!lib.clear_history());
    }

    const NOW: i64 = 100 * DAY;

    fn visit_at(lib: &mut Library, url: &str, days_ago: i64) {
        lib.record_visit(url, "t", NOW - days_ago * DAY);
    }

    #[test]
    fn visit_weight_steps_down_with_age() {
        let weights: Vec<u32> = [0, 4, 5, 14, 15, 31, 32, 90, 91, 400].iter().map(|d| visit_weight(d * DAY)).collect();
        assert_eq!(weights, [100, 100, 70, 70, 50, 50, 30, 30, 10, 10]);
        assert_eq!(visit_weight(-5), 100);
    }

    #[test]
    fn visit_points_tolerates_clock_behind_entry() {
        let h = HistoryEntry {
            id: 1,
            url: "https://a.com/".into(),
            title: "A".into(),
            time: NOW + DAY,
            typed_count: 1,
        };
        // Entry is in the future relative to `now`: age saturates at 0, full weight.
        assert_eq!(visit_points(&h, NOW), 100 + TYPED_BONUS);
        // Extreme values used to overflow the raw `now - h.time` subtraction.
        let extreme = HistoryEntry { time: i64::MAX, ..h };
        assert_eq!(visit_points(&extreme, i64::MIN), 100 + TYPED_BONUS);
    }

    #[test]
    fn frecency_adds_every_visit_by_age() {
        let mut lib = Library::default();
        visit_at(&mut lib, "https://a.com/", 60);
        visit_at(&mut lib, "https://b.com/", 1);
        visit_at(&mut lib, "https://a.com/", 20);
        let scores = lib.frecency_scores(NOW);
        assert_eq!(scores["https://a.com/"], 30 + 50);
        assert_eq!(scores["https://b.com/"], 100);
    }

    #[test]
    fn typed_picks_and_bookmarks_add_a_bonus() {
        let mut lib = Library::default();
        visit_at(&mut lib, "https://a.com/", 200);
        visit_at(&mut lib, "https://b.com/", 200);
        assert!(lib.bump_typed("https://a.com/"));
        assert!(lib.bump_typed("https://a.com/"));
        assert!(!lib.bump_typed("https://zzz.com/"));
        lib.add_bookmark("https://b.com/", "B", None);
        lib.add_bookmark("https://only-bookmark.com/", "O", None);
        let scores = lib.frecency_scores(NOW);
        assert_eq!(scores["https://a.com/"], 10 + 2 * TYPED_BONUS);
        assert_eq!(scores["https://b.com/"], 10 + BOOKMARK_BONUS);
        assert_eq!(scores["https://only-bookmark.com/"], BOOKMARK_BONUS);
    }

    #[test]
    fn typed_count_survives_a_new_visit_and_old_files_load() {
        let mut lib = Library::default();
        visit_at(&mut lib, "https://a.com/", 1);
        lib.bump_typed("https://a.com/");
        visit_at(&mut lib, "https://b.com/", 0);
        visit_at(&mut lib, "https://a.com/", 0);
        assert_eq!(lib.frecency_scores(NOW)["https://a.com/"], 100 + 100 + TYPED_BONUS);
        let old: Vec<HistoryEntry> = serde_json::from_str(r#"[{"id":1,"url":"https://a.com/","title":"A","time":5}]"#).unwrap();
        assert_eq!(old[0].typed_count, 0);
    }

    #[test]
    fn removing_an_address_drops_all_its_visits() {
        let mut lib = Library::default();
        visit_at(&mut lib, "https://a.com/", 3);
        visit_at(&mut lib, "https://b.com/", 2);
        visit_at(&mut lib, "https://a.com/", 1);
        assert!(lib.remove_history_url("https://a.com/"));
        assert!(!lib.remove_history_url("https://a.com/"));
        assert_eq!(lib.history.len(), 1);
    }

    #[test]
    fn bookmarks_update_instead_of_duplicate() {
        let mut lib = Library::default();
        assert!(lib.add_bookmark("https://a.com/", "A", None));
        assert!(lib.add_bookmark("https://a.com/", "A!", Some("Dev")));
        assert_eq!(lib.bookmarks.len(), 1);
        assert_eq!(lib.bookmarks[0].folder, "Dev");
        assert!(!lib.add_bookmark("", "x", None));
        assert!(lib.add_bookmark("https://b.com/", "B", Some("")));
        assert_eq!(lib.bookmarks[1].folder, "Favoritos");
        assert!(lib.remove_bookmark(lib.bookmarks[0].id));
    }

    #[test]
    fn notes_create_then_update_by_id() {
        let mut lib = Library::default();
        lib.save_note(None, "one", None, None, 1);
        let id = lib.notes[0].id;
        lib.save_note(Some(id), "two", Some("https://a.com".into()), None, 2);
        assert_eq!(lib.notes.len(), 1);
        assert_eq!((lib.notes[0].text.as_str(), lib.notes[0].time), ("two", 2));
        lib.save_note(Some(999), "new", None, None, 3);
        assert_eq!(lib.notes.len(), 2);
        assert!(lib.remove_note(id));
    }

    #[test]
    fn a_quote_is_cleaned_bounded_and_optional() {
        let mut lib = Library::default();
        lib.save_note(None, "", Some("https://a.com/p".into()), Some("  um\n  trecho   da pagina ".into()), 1);
        assert_eq!(lib.notes[0].quote.as_deref(), Some("um trecho da pagina"));
        assert_eq!(lib.notes[0].text, "");
        assert_eq!(lib.notes[0].url.as_deref(), Some("https://a.com/p"));
        let id = lib.notes[0].id;
        lib.save_note(Some(id), "comentario", Some("https://a.com/p".into()), Some(" \n ".into()), 2);
        assert_eq!(lib.notes[0].quote, None, "blank quote clears it");
        let long = "palavra ".repeat(400);
        lib.save_note(None, "x", None, Some(long), 3);
        assert_eq!(lib.notes[1].quote.as_deref().unwrap().chars().count(), MAX_NOTE_QUOTE);
    }

    #[test]
    fn old_notes_without_a_quote_still_load() {
        let note: Note = serde_json::from_str(r#"{"id":1,"text":"livre","url":null,"time":5}"#).unwrap();
        assert_eq!(note.quote, None);
        let plain = serde_json::to_string(&note).unwrap();
        assert!(!plain.contains("quote"), "no quote key when absent: {plain}");
        let with = Note { quote: Some("trecho".into()), ..note };
        assert!(serde_json::to_string(&with).unwrap().contains("\"quote\":\"trecho\""));
    }

    #[test]
    fn reading_list_skips_duplicates() {
        let mut lib = Library::default();
        assert!(lib.add_reading("https://a.com/", "A", 1));
        assert!(!lib.add_reading("https://a.com/", "A", 2));
        assert!(lib.remove_reading(lib.reading[0].id));
    }

    #[test]
    fn ids_continue_after_loading() {
        let lib = Library::new(
            vec![Bookmark { id: 7, url: "u".into(), title: "t".into(), folder: "f".into() }],
            Vec::new(),
            Vec::new(),
            Vec::new(),
        );
        let mut lib = lib;
        lib.add_reading("https://a.com/", "A", 1);
        assert_eq!(lib.reading[0].id, 8);
    }
}
