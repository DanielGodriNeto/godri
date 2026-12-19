//! Append-only history journal (`history.jsonl`) and the background writer.
//!
//! Visits, retitles, typed picks and removals are appended as one JSON line each
//! off the event loop. `history.json` (the compacted snapshot) is rewritten only
//! on compaction/exit, so a visit no longer rewrites the whole file. The loader
//! reads `history.json` and then replays the journal on top of it.

use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::library::{HistoryEntry, HISTORY_CAP};
use crate::store;

pub const FILE: &str = "history.json";
pub const JOURNAL: &str = "history.jsonl";
/// Journal lines before an asynchronous compaction into `history.json`.
pub(crate) const COMPACT_OPS: usize = 256;
/// Elapsed time with pending journal lines before a compaction on the next tick.
pub(crate) const COMPACT_INTERVAL: Duration = Duration::from_secs(60);
/// Bounded queue between the event loop and the writer thread.
const QUEUE: usize = 256;

/// One journal line. Ops are idempotent so replaying a journal that was already
/// folded into `history.json` (a crash before the journal was cleared) is safe.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Op {
    Visit { entry: HistoryEntry },
    Retitle { url: String, title: String },
    Typed { url: String, typed_count: u32 },
    Remove { id: u64 },
    RemoveUrl { url: String },
}

/// Messages for the writer thread.
enum Msg {
    Op(Op),
    Compact(Vec<HistoryEntry>),
    Clear,
    Sync(mpsc::Sender<()>),
}

/// Loads `history.json` + `history.jsonl` from `dir`.
pub fn load_from(dir: &Path) -> Vec<HistoryEntry> {
    let base: Vec<HistoryEntry> = store::load_from(dir, FILE).unwrap_or_default();
    let mut history: VecDeque<HistoryEntry> = base.into();
    if let Ok(bytes) = fs::read(dir.join(JOURNAL)) {
        for line in bytes.split(|b| *b == b'\n') {
            if line.is_empty() {
                continue;
            }
            // A torn/corrupt line (usually the last one after a crash) is skipped;
            // the rest of the journal and `history.json` still load.
            let Ok(op) = serde_json::from_slice::<Op>(line) else { continue };
            apply(&mut history, op);
        }
    }
    history.into_iter().collect()
}

fn apply(history: &mut VecDeque<HistoryEntry>, op: Op) {
    match op {
        Op::Visit { entry } => {
            if history.iter().any(|h| h.id == entry.id) {
                return;
            }
            if history.len() >= HISTORY_CAP {
                history.pop_back();
            }
            history.push_front(entry);
        }
        Op::Retitle { url, title } => {
            if let Some(h) = history.iter_mut().find(|h| h.url == url) {
                h.title = title;
            }
        }
        Op::Typed { url, typed_count } => {
            if let Some(h) = history.iter_mut().find(|h| h.url == url) {
                h.typed_count = typed_count;
            }
        }
        Op::Remove { id } => history.retain(|h| h.id != id),
        Op::RemoveUrl { url } => history.retain(|h| h.url != url),
    }
}

/// Background writer for the journal and snapshot compaction.
struct Writer {
    dir: PathBuf,
    tx: Option<SyncSender<Msg>>,
    handle: Option<JoinHandle<()>>,
}

impl Writer {
    fn spawn(dir: PathBuf) -> Self {
        let (tx, rx) = mpsc::sync_channel::<Msg>(QUEUE);
        let thread_dir = dir.clone();
        let handle = std::thread::Builder::new()
            .name("history-writer".into())
            .spawn(move || run_writer(thread_dir, rx));
        match handle {
            Ok(handle) => Self { dir, tx: Some(tx), handle: Some(handle) },
            Err(_) => Self { dir, tx: None, handle: None },
        }
    }

    /// Bounded queue: normally non-blocking; if the writer falls far behind, wait
    /// for room instead of dropping a visit. If the thread is gone, write inline.
    fn send(&mut self, msg: Msg) {
        if let Some(tx) = &self.tx {
            let pending = match tx.try_send(msg) {
                Ok(()) => return,
                Err(TrySendError::Full(msg)) => match tx.send(msg) {
                    Ok(()) => return,
                    Err(err) => err.0,
                },
                Err(TrySendError::Disconnected(msg)) => msg,
            };
            self.apply_sync(pending);
        } else {
            self.apply_sync(msg);
        }
    }

    fn apply_sync(&self, msg: Msg) {
        match msg {
            Msg::Op(op) => {
                let _ = append_op(&self.dir, &op);
            }
            Msg::Compact(entries) => compact_files(&self.dir, &entries),
            Msg::Clear => clear_files(&self.dir),
            Msg::Sync(reply) => {
                let _ = reply.send(());
            }
        }
    }

    fn compact(&mut self, entries: Vec<HistoryEntry>) {
        self.send(Msg::Compact(entries));
    }

    fn clear(&mut self) {
        self.send(Msg::Clear);
    }

    fn sync(&mut self) {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.send(Msg::Sync(reply_tx));
        let _ = reply_rx.recv();
    }

    fn close(&mut self) {
        self.tx.take();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        self.close();
    }
}

fn run_writer(dir: PathBuf, rx: Receiver<Msg>) {
    ensure_trailing_newline(&dir.join(JOURNAL));
    while let Ok(msg) = rx.recv() {
        match msg {
            Msg::Op(op) => {
                let _ = append_op(&dir, &op);
            }
            Msg::Compact(entries) => compact_files(&dir, &entries),
            Msg::Clear => clear_files(&dir),
            Msg::Sync(reply) => {
                let _ = reply.send(());
            }
        }
    }
}

/// A crash can leave a partial last line. Add the missing newline so the next
/// append starts a fresh line instead of gluing itself to the corrupt tail.
fn ensure_trailing_newline(path: &Path) {
    let Ok(meta) = fs::metadata(path) else { return };
    if meta.len() == 0 {
        return;
    }
    let Ok(mut file) = fs::File::open(path) else { return };
    if file.seek(SeekFrom::End(-1)).is_err() {
        return;
    }
    let mut last = [0u8; 1];
    if file.read_exact(&mut last).is_ok() && last[0] != b'\n' {
        if let Ok(mut app) = OpenOptions::new().append(true).open(path) {
            let _ = app.write_all(b"\n");
        }
    }
}

fn append_op(dir: &Path, op: &Op) -> bool {
    let Ok(mut line) = serde_json::to_vec(op) else { return false };
    line.push(b'\n');
    let _ = fs::create_dir_all(dir);
    match OpenOptions::new().create(true).append(true).open(dir.join(JOURNAL)) {
        Ok(mut file) => file.write_all(&line).is_ok(),
        Err(_) => false,
    }
}

fn clear_journal(dir: &Path) {
    let path = dir.join(JOURNAL);
    let _ = store::write_atomic(&path, b"");
    let _ = fs::remove_file(&path);
}

fn compact_files(dir: &Path, entries: &Vec<HistoryEntry>) {
    let _ = fs::create_dir_all(dir);
    store::save_to(dir, FILE, &entries);
    clear_journal(dir);
}

fn clear_files(dir: &Path) {
    let _ = fs::create_dir_all(dir);
    let _ = store::write_atomic(&dir.join(FILE), b"[]");
    clear_journal(dir);
}

/// Journal state owned by the model: pending line count and the last compaction.
pub struct Journal {
    writer: Writer,
    ops: usize,
    last_compact: Instant,
}

impl Journal {
    pub fn open(dir: PathBuf) -> Self {
        Self { writer: Writer::spawn(dir), ops: 0, last_compact: Instant::now() }
    }

    pub fn record(&mut self, op: Op) {
        self.writer.send(Msg::Op(op));
        self.ops = self.ops.saturating_add(1);
    }

    pub fn clear(&mut self) {
        self.writer.clear();
        self.ops = 0;
        self.last_compact = Instant::now();
    }

    pub fn pending(&self) -> bool {
        self.ops > 0
    }

    /// Periodic/asynchronous compaction: returns true when it queued a snapshot.
    pub fn tick(&mut self, history: &VecDeque<HistoryEntry>, now: Instant) -> bool {
        if self.ops == 0 {
            return false;
        }
        let due = self.ops >= COMPACT_OPS || now.saturating_duration_since(self.last_compact) >= COMPACT_INTERVAL;
        if !due {
            return false;
        }
        self.compact_at(history, now);
        true
    }

    pub fn compact(&mut self, history: &VecDeque<HistoryEntry>) {
        let now = Instant::now();
        self.compact_at(history, now);
    }

    fn compact_at(&mut self, history: &VecDeque<HistoryEntry>, now: Instant) {
        let entries: Vec<HistoryEntry> = history.iter().cloned().collect();
        self.writer.compact(entries);
        self.ops = 0;
        self.last_compact = now;
    }

    pub fn sync(&mut self) {
        self.writer.sync();
    }

    pub fn discard(&mut self) {
        self.writer.close();
    }

    pub fn close(&mut self) {
        self.writer.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("godri-history-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn entry(id: u64, url: &str, title: &str, time: i64) -> HistoryEntry {
        HistoryEntry { id, url: url.into(), title: title.into(), time, typed_count: 0 }
    }

    fn lines(path: &Path) -> usize {
        std::fs::read_to_string(path).map_or(0, |s| s.lines().filter(|l| !l.is_empty()).count())
    }

    #[test]
    fn migration_reads_old_history_json_and_replays_the_journal_on_top() {
        let dir = temp_dir("migrate");
        // Old format: plain array, entries without `typed_count`.
        std::fs::write(
            dir.join(FILE),
            r#"[{"id":1,"url":"https://old.example/","title":"Old","time":10},{"id":2,"url":"https://older.example/","title":"Older","time":5}]"#,
        )
        .unwrap();
        let mut journal = Journal::open(dir.clone());
        journal.record(Op::Visit { entry: entry(3, "https://new.example/", "New", 20) });
        journal.record(Op::Retitle { url: "https://old.example/".into(), title: "Old2".into() });
        journal.record(Op::Typed { url: "https://old.example/".into(), typed_count: 2 });
        journal.sync();
        journal.close();

        let loaded = load_from(&dir);
        assert_eq!(loaded.iter().map(|h| h.id).collect::<Vec<_>>(), vec![3, 1, 2]);
        assert_eq!(loaded[0].url, "https://new.example/");
        assert_eq!((loaded[1].title.as_str(), loaded[1].typed_count), ("Old2", 2));
        assert_eq!(loaded[2].typed_count, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn one_hundred_visits_append_small_lines_and_tick_leaves_history_json_alone() {
        let dir = temp_dir("hundred");
        let seed: Vec<HistoryEntry> = (1..=5000)
            .map(|i| entry(i, &format!("https://seed{i}.example/"), "Seed", 1_000 + i as i64))
            .collect();
        crate::store::save_to(&dir, FILE, &seed);
        let history_before = std::fs::read(dir.join(FILE)).unwrap();
        assert!(history_before.len() > 200_000, "baseline file is large: {} bytes", history_before.len());

        let mut lib = crate::library::Library::new(Vec::new(), load_from(&dir), Vec::new(), Vec::new());
        let mut journal = Journal::open(dir.clone());
        let mut tick_elapsed = Duration::ZERO;
        for i in 0..100 {
            let url = format!("https://visit{i}.example/");
            assert!(lib.record_visit(&url, "Visit", 20_000 + i as i64));
            let entry = lib.history.front().unwrap().clone();
            journal.record(Op::Visit { entry });
            let now = Instant::now();
            journal.tick(&lib.history, now);
            tick_elapsed += now.elapsed();
        }
        journal.sync();

        let history_after = std::fs::read(dir.join(FILE)).unwrap();
        assert_eq!(history_after, history_before, "tick did not rewrite history.json");
        let journal_bytes = std::fs::metadata(dir.join(JOURNAL)).unwrap().len();
        assert_eq!(lines(&dir.join(JOURNAL)), 100, "one line per visit");
        assert!(journal_bytes * 10 < history_before.len() as u64, "journal {journal_bytes} B vs snapshot {} B", history_before.len());
        assert!(tick_elapsed < Duration::from_secs(1), "tick is tiny (informational): {tick_elapsed:?}");
        println!("100 visits: journal {journal_bytes} bytes, snapshot {} bytes, tick total {tick_elapsed:?}", history_before.len());
        journal.close();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn crash_mid_line_keeps_previous_visits_and_ignores_the_corrupt_tail() {
        let dir = temp_dir("crash");
        crate::store::save_to(&dir, FILE, &[entry(1, "https://base.example/", "Base", 10)]);
        let snapshot_before = std::fs::read(dir.join(FILE)).unwrap();
        let valid = concat!(
            r#"{"op":"visit","entry":{"id":2,"url":"https://a.example/","title":"A","time":11,"typed_count":0}}"#,
            "\n",
            r#"{"op":"visit","entry":{"id":3,"url":"https://b.example/","title":"B","time":12,"typed_count":0}}"#,
            "\n",
            r#"{"op":"visit","entry":{"id":4,"url":"https://c.example/","title":"C","time":13,"typed_count":0}}"#,
            "\n",
            r#"{"op":"visit","entry":{"id":5,"url":"https://partial.example/"#,
        );
        std::fs::write(dir.join(JOURNAL), valid).unwrap();

        let loaded = load_from(&dir);
        assert_eq!(loaded.iter().map(|h| h.id).collect::<Vec<_>>(), vec![4, 3, 2, 1], "previous lines load");
        assert_eq!(std::fs::read(dir.join(FILE)).unwrap(), snapshot_before, "history.json is never lost");

        // The next session appends after the corrupt tail without gluing lines.
        let mut journal = Journal::open(dir.clone());
        journal.record(Op::Visit { entry: entry(5, "https://after.example/", "After", 14) });
        journal.sync();
        journal.close();
        let loaded = load_from(&dir);
        assert_eq!(loaded.iter().map(|h| h.id).collect::<Vec<_>>(), vec![5, 4, 3, 2, 1]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupted_journal_line_is_ignored_without_losing_history_json() {
        let dir = temp_dir("corrupt");
        crate::store::save_to(&dir, FILE, &[entry(2, "https://b.example/", "B", 20), entry(1, "https://a.example/", "A", 10)]);
        let snapshot_before = std::fs::read(dir.join(FILE)).unwrap();
        std::fs::write(
            dir.join(JOURNAL),
            concat!(
                "{not json\n",
                r#"{"op":"visit","entry":{"id":3,"url":"https://c.example/","title":"C","time":30,"typed_count":0}}"#,
                "\n",
                r#"{"op":"remove","id":"wrong-type"}"#,
                "\n",
            ),
        )
        .unwrap();
        let loaded = load_from(&dir);
        assert_eq!(loaded.iter().map(|h| h.id).collect::<Vec<_>>(), vec![3, 2, 1]);
        assert_eq!(std::fs::read(dir.join(FILE)).unwrap(), snapshot_before);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn removals_are_tombstones_and_compaction_rewrites_snapshot_and_clears_journal() {
        let dir = temp_dir("tombstone");
        let base = [entry(3, "https://c.example/", "C", 30), entry(2, "https://b.example/", "B", 20), entry(1, "https://a.example/", "A", 10)];
        crate::store::save_to(&dir, FILE, &base);
        let mut journal = Journal::open(dir.clone());
        journal.record(Op::Remove { id: 2 });
        journal.record(Op::RemoveUrl { url: "https://c.example/".into() });
        journal.sync();
        let loaded = load_from(&dir);
        assert_eq!(loaded.iter().map(|h| h.id).collect::<Vec<_>>(), vec![1]);
        let history: VecDeque<HistoryEntry> = loaded.into();
        journal.compact(&history);
        journal.sync();
        assert_eq!(load_from(&dir).iter().map(|h| h.id).collect::<Vec<_>>(), vec![1]);
        assert_eq!(lines(&dir.join(JOURNAL)), 0, "journal cleared after compaction");
        let saved: Vec<HistoryEntry> = crate::store::load_from(&dir, FILE).unwrap();
        assert_eq!(saved.iter().map(|h| h.id).collect::<Vec<_>>(), vec![1]);
        journal.close();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn clear_erases_the_journal_and_the_snapshot_urls() {
        let dir = temp_dir("clear");
        let mut journal = Journal::open(dir.clone());
        journal.record(Op::Visit { entry: entry(1, "https://secret.example/", "Secret", 10) });
        journal.sync();
        assert_eq!(lines(&dir.join(JOURNAL)), 1);
        journal.clear();
        journal.sync();
        journal.close();

        assert_eq!(load_from(&dir), Vec::<HistoryEntry>::new());
        let raw = std::fs::read(dir.join(FILE)).unwrap();
        assert!(!String::from_utf8_lossy(&raw).contains("secret"));
        let journal_file = dir.join(JOURNAL);
        assert!(!journal_file.exists() || std::fs::read(&journal_file).unwrap().is_empty(), "journal holds no old URLs");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_crash_between_snapshot_and_journal_clear_does_not_duplicate_entries() {
        let dir = temp_dir("dedupe");
        let entry1 = entry(1, "https://a.example/", "A", 10);
        // Simulates the crash window: journal still has the visit already in history.json.
        crate::store::save_to(&dir, FILE, &[entry1.clone()]);
        let mut line = serde_json::to_string(&Op::Visit { entry: entry1.clone() }).unwrap();
        line.push('\n');
        let typed = serde_json::to_string(&Op::Typed { url: "https://a.example/".into(), typed_count: 1 }).unwrap();
        std::fs::write(dir.join(JOURNAL), format!("{line}{typed}\n")).unwrap();
        let loaded = load_from(&dir);
        assert_eq!(loaded.len(), 1, "visit not duplicated");
        assert_eq!(loaded[0].typed_count, 1, "typed count set, not incremented twice");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
