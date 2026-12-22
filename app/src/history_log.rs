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
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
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

impl Op {
    /// The user asked for something to be gone: losing it is never silent.
    fn removes(&self) -> bool {
        matches!(self, Op::Remove { .. } | Op::RemoveUrl { .. })
    }
}

/// How long a close waits for the writer thread.
const CLOSE_WAIT: Duration = Duration::from_secs(5);

type Done = Box<dyn FnOnce(bool) + Send>;

/// Messages for the writer thread.
enum Msg {
    Op(Op),
    Compact(Vec<HistoryEntry>),
    Clear(Option<Done>),
    Flush(Done),
}

/// Loads `history.json` + `history.jsonl` from `dir`.
pub fn load_from(dir: &Path) -> Vec<HistoryEntry> {
    let base: Vec<HistoryEntry> = store::load_from(dir, FILE).unwrap_or_default();
    let mut history: VecDeque<HistoryEntry> = base.into();
    if let Some(bytes) = store::read_bytes(&dir.join(JOURNAL)) {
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

/// Failures reported by tests, instead of the real data folder's `app.log`.
#[cfg(test)]
static REPORTED: std::sync::Mutex<Vec<(PathBuf, bool)>> = std::sync::Mutex::new(Vec::new());

/// What the writer thread and the event loop share.
#[derive(Default)]
struct Shared {
    /// Stop writing: what is still queued is dropped (`discard`).
    cancel: AtomicBool,
    /// An append, snapshot or clear failed and no later snapshot has made up for it.
    failed: AtomicBool,
}

/// Background writer for the journal and snapshot compaction. The queue has no limit and
/// nothing is ever written on the caller's thread.
struct Writer {
    /// Shared only so a `flusher` can reach the queue without keeping it open.
    tx: Option<Arc<Sender<Msg>>>,
    /// The thread and a channel that disconnects when it ends.
    thread: Option<(JoinHandle<()>, Receiver<()>)>,
    shared: Arc<Shared>,
    journal: PathBuf,
    /// A message was already refused and logged: there is no thread.
    dead: bool,
}

impl Writer {
    fn spawn(dir: PathBuf) -> Self {
        let (tx, rx) = mpsc::channel::<Msg>();
        let (alive, finished) = mpsc::channel::<()>();
        let shared = Arc::new(Shared::default());
        let theirs = shared.clone();
        let journal = dir.join(JOURNAL);
        let handle = std::thread::Builder::new().name("history-writer".into()).spawn(move || {
            let _alive = alive;
            run_writer(&dir, &rx, &theirs);
        });
        match handle {
            Ok(handle) => Self { tx: Some(Arc::new(tx)), thread: Some((handle, finished)), shared, journal, dead: false },
            Err(_) => Self { tx: None, thread: None, shared, journal, dead: false },
        }
    }

    fn send(&mut self, msg: Msg) {
        let refused = match &self.tx {
            Some(tx) => tx.send(msg).err().map(|e| e.0),
            None => Some(msg),
        };
        if let Some(msg) = &refused {
            // Logged once; a refused clear or removal every time.
            let erase = matches!(msg, Msg::Clear(_)) || matches!(msg, Msg::Op(op) if op.removes());
            if !std::mem::replace(&mut self.dead, true) || erase {
                report(&self.journal, erase);
            }
        }
        match refused {
            Some(Msg::Clear(Some(done)) | Msg::Flush(done)) => done(false),
            Some(Msg::Op(_) | Msg::Compact(_)) => self.shared.failed.store(true, Ordering::SeqCst),
            Some(Msg::Clear(None)) | None => {}
        }
    }

    /// Waits up to `limit` for the queue to drain; true when it did and nothing failed.
    fn close_within(&mut self, limit: Duration) -> bool {
        self.tx.take();
        if let Some((_, finished)) = &self.thread {
            if finished.recv_timeout(limit) == Err(RecvTimeoutError::Timeout) {
                return false;
            }
        }
        let joined = self.thread.take().is_none_or(|(handle, _)| handle.join().is_ok());
        joined && !self.shared.failed.load(Ordering::SeqCst)
    }

    /// Drops the queue and waits for the thread, so it cannot recreate an erased file.
    fn discard(&mut self) {
        self.shared.cancel.store(true, Ordering::SeqCst);
        self.tx.take();
        if let Some((handle, _)) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        self.close_within(CLOSE_WAIT);
    }
}

/// Records a failed write and logs it: appends and snapshots once per failing episode,
/// an erase that failed every time, since what it should have removed is still there.
fn fail(shared: &Shared, path: &Path, erase: bool) {
    if !shared.failed.swap(true, Ordering::SeqCst) || erase {
        report(path, erase);
    }
}

fn report(path: &Path, erase: bool) {
    #[cfg(not(test))]
    crate::writer::report_lost(path, erase);
    #[cfg(test)]
    REPORTED.lock().unwrap_or_else(|e| e.into_inner()).push((path.to_path_buf(), erase));
}

fn run_writer(dir: &Path, rx: &Receiver<Msg>, shared: &Shared) {
    ensure_trailing_newline(&dir.join(JOURNAL));
    let snapshot = |result: std::io::Result<()>, erase: bool| {
        match &result {
            Ok(()) => shared.failed.store(false, Ordering::SeqCst),
            Err(_) => fail(shared, &dir.join(FILE), erase),
        }
        result.is_ok()
    };
    // A file that could not be read stays as it is: a write would replace what it holds, and
    // new ids could collide with the ones in it. Only an explicit clear still goes through.
    let frozen = || [FILE, JOURNAL].iter().any(|name| crate::writer::is_sealed(&dir.join(name)));
    while let Ok(first) = rx.recv() {
        // Everything already queued is one batch: one journal handle, one sync.
        let mut journal: Option<fs::File> = None;
        let mut next = Some(first);
        while let Some(msg) = next {
            if shared.cancel.load(Ordering::SeqCst) {
                if let Msg::Clear(Some(done)) | Msg::Flush(done) = msg {
                    done(false);
                }
            } else {
                match msg {
                    // A removal by address is right whatever ids the unread snapshot holds, so
                    // a readable journal keeps it. Any other removal is lost: say so.
                    Msg::Op(op) if frozen()
                        && !(matches!(op, Op::RemoveUrl { .. }) && !crate::writer::is_sealed(&dir.join(JOURNAL))) =>
                    {
                        if op.removes() {
                            fail(shared, &dir.join(FILE), true);
                        } else {
                            shared.failed.store(true, Ordering::SeqCst);
                        }
                    }
                    Msg::Compact(_) if frozen() => shared.failed.store(true, Ordering::SeqCst),
                    Msg::Op(op) => {
                        if append_op(dir, &mut journal, &op).is_err() {
                            fail(shared, &dir.join(JOURNAL), op.removes());
                            journal = None;
                        }
                    }
                    Msg::Compact(entries) => {
                        sync_journal(dir, journal.take(), shared);
                        snapshot(compact_files(dir, &entries), false);
                    }
                    Msg::Clear(done) => {
                        sync_journal(dir, journal.take(), shared);
                        let ok = snapshot(clear_files(dir), true);
                        if let Some(done) = done {
                            done(ok);
                        }
                    }
                    Msg::Flush(done) => {
                        sync_journal(dir, journal.take(), shared);
                        done(!shared.failed.load(Ordering::SeqCst));
                    }
                }
            }
            next = rx.try_recv().ok();
        }
        sync_journal(dir, journal, shared);
    }
}

fn sync_journal(dir: &Path, journal: Option<fs::File>, shared: &Shared) {
    if journal.is_some_and(|file| file.sync_data().is_err()) {
        fail(shared, &dir.join(JOURNAL), false);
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

fn append_op(dir: &Path, journal: &mut Option<fs::File>, op: &Op) -> std::io::Result<()> {
    let mut line = serde_json::to_vec(op)?;
    line.push(b'\n');
    if journal.is_none() {
        fs::create_dir_all(dir)?;
        let path = dir.join(JOURNAL);
        // A failed append can leave a torn line; do not glue the next one to it.
        ensure_trailing_newline(&path);
        *journal = Some(OpenOptions::new().create(true).append(true).open(path)?);
    }
    journal.as_mut().map_or(Ok(()), |file| file.write_all(&line))
}

fn clear_journal(dir: &Path) -> std::io::Result<()> {
    let path = dir.join(JOURNAL);
    match fs::remove_file(&path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => store::write_durable(&path, b""),
        _ => Ok(()),
    }
}

/// The journal is only cleared once the snapshot is durably written.
fn compact_files(dir: &Path, entries: &[HistoryEntry]) -> std::io::Result<()> {
    store::write_durable(&dir.join(FILE), &serde_json::to_vec(entries)?)?;
    clear_journal(dir)
}

fn clear_files(dir: &Path) -> std::io::Result<()> {
    // Set-aside and temp copies hold URLs too.
    let copies = [FILE, JOURNAL].iter().fold(true, |all, name| crate::reuse::remove_copies(&dir.join(name)) && all);
    store::write_durable(&dir.join(FILE), b"[]")?;
    clear_journal(dir)?;
    if copies { Ok(()) } else { Err(std::io::Error::other("copy not erased")) }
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
        self.clear_with(None);
    }

    /// `clear`, telling whether the files were really erased.
    #[allow(dead_code)] // wired by the shutdown work
    pub fn clear_checked(&mut self, done: impl FnOnce(bool) + Send + 'static) {
        self.clear_with(Some(Box::new(done)));
    }

    fn clear_with(&mut self, done: Option<Done>) {
        self.writer.send(Msg::Clear(done));
        self.ops = 0;
        self.last_compact = Instant::now();
    }

    /// `done(true)` once everything queued before this call is on disk.
    #[allow(dead_code)] // wired by the shutdown work
    pub fn flush(&mut self, done: impl FnOnce(bool) + Send + 'static) {
        self.writer.send(Msg::Flush(Box::new(done)));
    }

    /// `flush` for a caller that cannot borrow the journal (the Windows end-session
    /// message). A closed journal has nothing left to save.
    pub fn flusher(&self) -> Box<dyn Fn(Done)> {
        let queue = self.writer.tx.as_ref().map(Arc::downgrade);
        Box::new(move |done| match queue.as_ref().and_then(std::sync::Weak::upgrade) {
            Some(tx) => {
                if let Err(refused) = tx.send(Msg::Flush(done)) {
                    if let Msg::Flush(done) = refused.0 {
                        done(false);
                    }
                }
            }
            None => done(true),
        })
    }

    /// A snapshot is owed: unfolded journal lines, or a failed write.
    pub fn pending(&self) -> bool {
        self.ops > 0 || self.writer.shared.failed.load(Ordering::SeqCst)
    }

    /// Periodic/asynchronous compaction: returns true when it queued a snapshot.
    pub fn tick(&mut self, history: &VecDeque<HistoryEntry>, now: Instant) -> bool {
        if !self.pending() {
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
        self.writer.send(Msg::Compact(entries));
        self.ops = 0;
        self.last_compact = now;
    }

    #[cfg(test)]
    pub fn sync(&mut self) {
        let (done, wait) = mpsc::channel();
        self.flush(move |ok| {
            let _ = done.send(ok);
        });
        let _ = wait.recv();
    }

    pub fn discard(&mut self) {
        self.writer.discard();
    }

    /// Closes the writer, waiting at most `limit`; true when everything was saved.
    pub fn close_within(&mut self, limit: Duration) -> bool {
        self.writer.close_within(limit)
    }

    pub fn close(&mut self) {
        self.writer.close_within(CLOSE_WAIT);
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

    fn flushed(journal: &mut Journal) -> bool {
        let (done, wait) = mpsc::channel();
        journal.flush(move |ok| done.send(ok).unwrap());
        wait.recv_timeout(Duration::from_secs(10)).unwrap()
    }

    /// Parks the writer thread until the returned sender is used or dropped.
    fn park(journal: &mut Journal) -> mpsc::Sender<()> {
        let (release, hold) = mpsc::channel::<()>();
        let (parked, wait) = mpsc::channel();
        journal.flush(move |_| {
            parked.send(()).unwrap();
            let _ = hold.recv();
        });
        wait.recv_timeout(Duration::from_secs(10)).unwrap();
        release
    }

    #[test]
    fn failed_snapshot_keeps_the_journal() {
        let dir = temp_dir("failed-snapshot");
        // A folder where `history.json` should be: the snapshot cannot be written.
        std::fs::create_dir_all(dir.join(FILE).join("keep")).unwrap();
        let mut journal = Journal::open(dir.clone());
        let first = entry(1, "https://a.example/", "A", 10);
        journal.record(Op::Visit { entry: first.clone() });
        let history: VecDeque<HistoryEntry> = vec![first].into();
        journal.compact(&history);
        assert!(!flushed(&mut journal), "a failed snapshot is never reported as saved");
        assert_eq!(lines(&dir.join(JOURNAL)), 1, "the journal still holds the visit");
        assert!(journal.pending(), "the snapshot is still owed");
        std::fs::remove_dir_all(dir.join(FILE)).unwrap();
        journal.compact(&history);
        assert!(flushed(&mut journal));
        assert!(!journal.pending());
        assert_eq!(lines(&dir.join(JOURNAL)), 0);
        journal.close();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failing_journal_is_reported_once_per_episode() {
        let dir = temp_dir("report");
        let (journal_path, snapshot) = (dir.join(JOURNAL), dir.join(FILE));
        let reports = || -> Vec<(PathBuf, bool)> {
            REPORTED.lock().unwrap().iter().filter(|(path, _)| path.starts_with(&dir)).cloned().collect()
        };
        let mut journal = Journal::open(dir.clone());
        let visit = |id| Op::Visit { entry: entry(id, "https://a.example/", "A", 10) };
        // A folder where the journal should be: no append can work.
        std::fs::create_dir_all(journal_path.join("keep")).unwrap();
        journal.record(visit(1));
        assert!(!flushed(&mut journal));
        journal.record(visit(2));
        assert!(!flushed(&mut journal));
        assert_eq!(reports(), vec![(journal_path.clone(), false)], "once, not per attempt");
        std::fs::remove_dir_all(&journal_path).unwrap();
        journal.compact(&VecDeque::new());
        assert!(flushed(&mut journal));
        // A new failure after the recovery is news again; a failed clear is an erase.
        std::fs::remove_file(&snapshot).unwrap();
        std::fs::create_dir_all(snapshot.join("keep")).unwrap();
        journal.clear();
        assert!(!flushed(&mut journal));
        assert_eq!(reports(), vec![(journal_path, false), (snapshot.clone(), true)]);
        journal.close();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_unreadable_journal_is_not_erased_by_a_compaction() {
        let dir = temp_dir("unreadable-journal");
        let line = serde_json::to_string(&Op::Visit { entry: entry(1, "https://a.example/", "A", 10) }).unwrap();
        std::fs::write(dir.join(JOURNAL), format!("{line}\n")).unwrap();
        let held = store::hold(&dir.join(JOURNAL), 0);
        assert!(load_from(&dir).is_empty());
        drop(held);
        let mut journal = Journal::open(dir.clone());
        journal.record(Op::Visit { entry: entry(1, "https://b.example/", "B", 20) });
        journal.compact(&VecDeque::new());
        assert!(!flushed(&mut journal), "not saved, and it says so");
        journal.close();
        assert_eq!(std::fs::read_to_string(dir.join(JOURNAL)).unwrap(), format!("{line}\n"));
        assert!(!dir.join(FILE).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_dead_history_thread_is_logged_once() {
        let dir = temp_dir("dead");
        let reports = || REPORTED.lock().unwrap().iter().filter(|(path, _)| path.starts_with(&dir)).count();
        let mut journal = Journal::open(dir.clone());
        journal.flush(|_| panic!("kills the writer thread (expected by this test)"));
        let deadline = Instant::now() + Duration::from_secs(10);
        while !journal.writer.thread.as_ref().is_some_and(|(handle, _)| handle.is_finished()) {
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        // Removals are told every time (below); everything else once.
        journal.record(Op::Typed { url: "https://a.com/".into(), typed_count: 1 });
        journal.record(Op::Typed { url: "https://a.com/".into(), typed_count: 2 });
        journal.compact(&VecDeque::new());
        assert_eq!(reports(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn journal_send_never_blocks() {
        let dir = temp_dir("nonblock");
        let mut journal = Journal::open(dir.clone());
        let release = park(&mut journal);
        // Far more than any bounded queue, with the writer stuck: every call returns.
        for i in 0..5000 {
            journal.record(Op::Remove { id: i });
        }
        journal.compact(&VecDeque::new());
        journal.clear();
        assert!(!dir.join(JOURNAL).exists(), "nothing is written on the caller's thread");
        assert!(!journal.close_within(Duration::from_millis(50)), "the deadline is honoured");
        drop(release);
        drop(journal);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn clear_reports_its_result_and_erases_orphan_snapshots() {
        let dir = temp_dir("clear-checked");
        std::fs::write(dir.join("history.json.1.0.tmp"), "secret").unwrap();
        let mut journal = Journal::open(dir.clone());
        journal.record(Op::Visit { entry: entry(1, "https://secret.example/", "S", 10) });
        let (done, wait) = mpsc::channel();
        journal.clear_checked(move |ok| done.send(ok).unwrap());
        assert_eq!(wait.recv_timeout(Duration::from_secs(10)), Ok(true));
        assert!(!dir.join("history.json.1.0.tmp").exists());
        assert!(!dir.join(JOURNAL).exists());
        assert!(journal.close_within(Duration::from_secs(10)));
        let (done, wait) = mpsc::channel();
        journal.clear_checked(move |ok| done.send(ok).unwrap());
        assert_eq!(wait.try_recv(), Ok(false), "a closed writer cannot confirm");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn discard_drops_what_is_still_queued() {
        let dir = temp_dir("discard");
        let mut journal = Journal::open(dir.clone());
        let release = park(&mut journal);
        journal.record(Op::Visit { entry: entry(1, "https://a.example/", "A", 10) });
        let shared = journal.writer.shared.clone();
        let waiter = std::thread::spawn(move || {
            journal.discard();
            journal
        });
        while !shared.cancel.load(Ordering::SeqCst) {
            std::thread::yield_now();
        }
        drop(release);
        waiter.join().unwrap();
        assert!(!dir.join(JOURNAL).exists(), "the queued visit was not written");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn clearing_history_also_erases_every_set_aside_and_temp_copy() {
        let dir = temp_dir("clear-copies");
        let names: Vec<String> = [FILE, JOURNAL]
            .iter()
            .flat_map(|name| [".corrupt", ".corrupt.1", ".corrupt.12", ".tmp", ".7.0.tmp"].map(|end| format!("{name}{end}")))
            .collect();
        for name in &names {
            std::fs::write(dir.join(name), "https://a.com/").unwrap();
        }
        let mut journal = Journal::open(dir.clone());
        journal.clear();
        journal.sync();
        let left: Vec<&String> = names.iter().filter(|name| dir.join(name).exists()).collect();
        assert!(left.is_empty(), "{left:?}");
        drop(journal);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn reported_removals(path: &Path) -> usize {
        REPORTED.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|(p, erase)| p == path && *erase).count()
    }

    #[test]
    fn a_removal_by_address_is_kept_while_the_snapshot_cannot_be_read() {
        let dir = temp_dir("frozen-remove-url");
        std::fs::write(dir.join(FILE), r#"[{"id":1,"url":"https://a.com/","title":"A","time":1}]"#).unwrap();
        crate::writer::seal(&dir.join(FILE));
        let mut journal = Journal::open(dir.clone());
        journal.record(Op::RemoveUrl { url: "https://a.com/".into() });
        journal.close();
        assert!(load_from(&dir).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_removal_that_cannot_be_kept_is_told_every_time() {
        // By id on a frozen history (ids may collide), by address with a frozen journal,
        // and when the append itself fails.
        for (tag, sealed, broken, op) in [
            ("told-id", Some(FILE), false, Op::Remove { id: 1 }),
            ("told-url", Some(JOURNAL), false, Op::RemoveUrl { url: "https://a.com/".into() }),
            ("told-append", None, true, Op::RemoveUrl { url: "https://a.com/".into() }),
        ] {
            let dir = temp_dir(tag);
            if let Some(name) = sealed {
                crate::writer::seal(&dir.join(name));
            }
            if broken {
                std::fs::create_dir(dir.join(JOURNAL)).unwrap();
            }
            let mut journal = Journal::open(dir.clone());
            journal.record(op.clone());
            journal.record(op);
            journal.close();
            let told = if broken { dir.join(JOURNAL) } else { dir.join(FILE) };
            assert_eq!(reported_removals(&told), 2, "{tag}");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn a_removal_the_dead_thread_refused_is_told_every_time() {
        let dir = temp_dir("dead-remove");
        let path = dir.join(JOURNAL);
        let mut writer = Writer { tx: None, thread: None, shared: Arc::default(), journal: path.clone(), dead: false };
        writer.send(Msg::Op(Op::Remove { id: 1 }));
        writer.send(Msg::Op(Op::Remove { id: 2 }));
        assert_eq!(reported_removals(&path), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
