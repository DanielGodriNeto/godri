//! The one durable writer: the caller hands over the bytes, a thread does the disk.
//!
//! Without `init` everything runs on the caller's thread. With it: the path is fixed at
//! request time, only the newest value per file is written, a failed write or erase is
//! retried with a capped backoff, and `seal` refuses later writes.
// The barrier, `init` and `seal` are wired by the shutdown work; until then only tests call them.
#![allow(dead_code)]

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

pub(crate) const RETRY_BASE: Duration = Duration::from_secs(1);
pub(crate) const RETRY_MAX: Duration = Duration::from_secs(60);
const ERASE_FAILED: &str = "erase failed";

pub type Done = Box<dyn FnOnce(bool) + Send>;
/// `Some(bytes)` writes the file, `None` erases it and its leftovers.
type Disk = Box<dyn Fn(&Path, Option<&[u8]>) -> io::Result<()> + Send + Sync>;
type OnError = Arc<dyn Fn(&Path, &io::Error) + Send + Sync>;
/// One thing a barrier waits for.
type Part = Box<dyn FnOnce(Done)>;

#[derive(Default)]
struct Slot {
    /// An erase is owed; it runs before `write` and stays until it happens.
    erase: bool,
    /// Callers waiting for the first attempt of that erase.
    delete: Vec<Done>,
    write: Option<Arc<Vec<u8>>>,
    /// What the worker is doing right now (`Some(None)` is an erase).
    busy: Option<Option<Arc<Vec<u8>>>>,
    seq: u64,
    attempts: u32,
    retry_at: Option<Instant>,
}

impl Slot {
    fn has_work(&self) -> bool {
        self.write.is_some() || self.erase
    }
}

struct Waiter {
    /// Files still owed, with the request number each must reach.
    want: HashMap<PathBuf, u64>,
    ok: bool,
    done: Done,
}

#[derive(Default)]
struct State {
    on_error: Option<OnError>,
    slots: HashMap<PathBuf, Slot>,
    sealed: HashSet<PathBuf>,
    waiters: Vec<Waiter>,
    seq: u64,
}

impl State {
    fn request(&mut self, path: &Path) -> &mut Slot {
        self.seq += 1;
        let slot = self.slots.entry(path.to_path_buf()).or_default();
        slot.seq = self.seq;
        slot
    }

    fn due(&self, now: Instant) -> Option<PathBuf> {
        self.slots
            .iter()
            .filter(|(_, s)| s.busy.is_none() && s.has_work() && s.retry_at.is_none_or(|at| at <= now))
            .min_by_key(|(_, s)| s.seq)
            .map(|(path, _)| path.clone())
    }

    fn next_retry(&self) -> Option<Instant> {
        self.slots.values().filter(|s| s.has_work()).filter_map(|s| s.retry_at).min()
    }
}

struct Writer {
    disk: Disk,
    state: Mutex<State>,
    wake: Condvar,
}

impl Writer {
    fn new(disk: Disk) -> Self {
        Self { disk, state: Mutex::default(), wake: Condvar::new() }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Switches to queued mode; someone must then call `step`.
    fn queue(&self, on_error: Box<dyn Fn(&Path, &io::Error) + Send + Sync>) {
        self.lock().on_error = Some(Arc::from(on_error));
    }

    /// Queued mode with its worker thread. False: no thread, writes stay synchronous.
    fn start(self: &Arc<Self>, on_error: Box<dyn Fn(&Path, &io::Error) + Send + Sync>) -> bool {
        let mut state = self.lock();
        if state.on_error.is_some() {
            return true;
        }
        let worker = self.clone();
        let spawned = std::thread::Builder::new().name("file-writer".into()).spawn(move || worker.run()).is_ok();
        if spawned {
            state.on_error = Some(Arc::from(on_error));
        }
        spawned
    }

    fn run(&self) {
        loop {
            if self.step(Instant::now()) {
                continue;
            }
            let state = self.lock();
            let now = Instant::now();
            if state.due(now).is_some() {
                continue;
            }
            match state.next_retry() {
                Some(at) => drop(self.wake.wait_timeout(state, at.saturating_duration_since(now))),
                None => drop(self.wake.wait(state)),
            }
        }
    }

    /// Does one due file's disk work; false when nothing is due.
    fn step(&self, now: Instant) -> bool {
        let (path, erase, delete, write, seq) = {
            let mut state = self.lock();
            let Some(path) = state.due(now) else { return false };
            let Some(slot) = state.slots.get_mut(&path) else { return false };
            let erase = std::mem::take(&mut slot.erase);
            let delete = std::mem::take(&mut slot.delete);
            let write = slot.write.take();
            slot.busy = Some(write.clone());
            let seq = slot.seq;
            (path, erase, delete, write, seq)
        };
        let erased = if erase { (self.disk)(&path, None) } else { Ok(()) };
        let written = write.as_ref().map_or(Ok(()), |bytes| (self.disk)(&path, Some(bytes.as_slice())));
        let ok = erased.is_ok() && written.is_ok();
        let (on_error, finished) = {
            let mut guard = self.lock();
            let state = &mut *guard;
            if let Some(slot) = state.slots.get_mut(&path) {
                slot.busy = None;
                if ok {
                    slot.attempts = 0;
                    slot.retry_at = None;
                } else {
                    slot.erase |= erased.is_err();
                    // A newer request wins. Otherwise the bytes go again: they failed, or
                    // the retried erase would take them.
                    if slot.seq == seq {
                        slot.write = write;
                    }
                    slot.attempts = slot.attempts.saturating_add(1);
                    let factor = 1u32 << (slot.attempts - 1).min(16);
                    // An erase that arrived meanwhile does not wait for the backoff.
                    slot.retry_at = slot.delete.is_empty().then(|| now + RETRY_BASE.saturating_mul(factor).min(RETRY_MAX));
                }
                if !slot.has_work() {
                    state.slots.remove(&path);
                }
            }
            let mut finished = Vec::new();
            for mut waiter in std::mem::take(&mut state.waiters) {
                if waiter.want.get(&path).is_some_and(|&target| !ok || seq >= target) {
                    waiter.want.remove(&path);
                    waiter.ok &= ok;
                }
                if waiter.want.is_empty() {
                    finished.push(waiter);
                } else {
                    state.waiters.push(waiter);
                }
            }
            (state.on_error.clone(), finished)
        };
        if let Some(report) = on_error {
            for error in [erased.as_ref().err(), written.as_ref().err()].into_iter().flatten() {
                report(&path, error);
            }
        }
        for done in delete {
            done(erased.is_ok());
        }
        for waiter in finished {
            (waiter.done)(waiter.ok);
        }
        true
    }

    fn write(&self, path: &Path, bytes: Vec<u8>) -> bool {
        let mut state = self.lock();
        if state.sealed.contains(path) {
            return false;
        }
        if state.on_error.is_none() {
            drop(state);
            return (self.disk)(path, Some(&bytes)).is_ok();
        }
        state.request(path).write = Some(Arc::new(bytes));
        self.wake.notify_one();
        true
    }

    fn delete(&self, path: &Path, done: Done) {
        let mut state = self.lock();
        if state.on_error.is_none() {
            drop(state);
            return done((self.disk)(path, None).is_ok());
        }
        let slot = state.request(path);
        slot.write = None;
        slot.retry_at = None;
        slot.erase = true;
        slot.delete.push(done);
        self.wake.notify_one();
    }

    /// The caller is erasing `path` by itself: an older queued write must not bring it back.
    /// False while the worker is still on that file (it erases it again right after).
    fn forget(&self, path: &Path) -> bool {
        let mut state = self.lock();
        if !state.slots.contains_key(path) {
            return true;
        }
        let slot = state.request(path);
        slot.write = None;
        slot.retry_at = None;
        slot.erase = true;
        let idle = slot.busy.is_none();
        self.wake.notify_one();
        idle
    }

    fn seal(&self, path: &Path) {
        self.lock().sealed.insert(path.to_path_buf());
    }

    fn flush(&self, done: Done) {
        let mut state = self.lock();
        if state.slots.is_empty() {
            drop(state);
            return done(true);
        }
        let want = state.slots.iter().map(|(path, slot)| (path.clone(), slot.seq)).collect();
        for slot in state.slots.values_mut() {
            slot.retry_at = None;
        }
        state.waiters.push(Waiter { want, ok: true, done });
        self.wake.notify_one();
    }

    fn pending(&self, path: &Path) -> bool {
        self.lock().slots.contains_key(path)
    }

    /// The value the disk will hold, when it is not there yet (`Some(None)`: erased).
    fn queued(&self, path: &Path) -> Option<Option<Vec<u8>>> {
        let state = self.lock();
        let slot = state.slots.get(path)?;
        let value = if slot.write.is_some() {
            slot.write.clone()
        } else if slot.erase {
            None
        } else {
            slot.busy.clone()?
        };
        Some(value.map(|bytes| bytes.to_vec()))
    }

    #[cfg(test)]
    fn next_retry(&self) -> Option<Instant> {
        self.lock().next_retry()
    }
}

fn disk(path: &Path, bytes: Option<&[u8]>) -> io::Result<()> {
    match bytes {
        Some(bytes) => crate::store::write_durable(path, bytes),
        None if crate::reuse::erase_copies(path) => Ok(()),
        None => Err(io::Error::other(ERASE_FAILED)),
    }
}

fn global() -> &'static Arc<Writer> {
    static GLOBAL: OnceLock<Arc<Writer>> = OnceLock::new();
    GLOBAL.get_or_init(|| Arc::new(Writer::new(Box::new(disk))))
}

/// Starts the writer thread. `on_error` runs on it, once per failed attempt.
pub fn init(on_error: impl Fn(&Path, &io::Error) + Send + Sync + 'static) -> bool {
    global().start(Box::new(on_error))
}

/// Saves `bytes` to `path`. False: sealed, or (without `init`) the write failed.
/// After `init` true only means queued; `flush` confirms.
pub fn write(path: &Path, bytes: Vec<u8>) -> bool {
    global().write(path, bytes)
}

/// Erases `path` and its leftovers after anything already being written to it.
pub fn delete(path: &Path, done: impl FnOnce(bool) + Send + 'static) {
    global().delete(path, Box::new(done));
}

/// Drops what is queued for `path` before it is erased outside the queue. False when a
/// write of it is under way, so the erase is not yet certain.
pub(crate) fn forget(path: &Path) -> bool {
    global().forget(path)
}

/// Whether `error`, as given to `on_error`, came from an erase.
pub(crate) fn is_erase(error: &io::Error) -> bool {
    error.to_string() == ERASE_FAILED
}

/// One line in the data folder's `app.log`: the file name only, never its content or path.
pub(crate) fn log_failure(path: &Path, erase: bool) {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let what = if erase { "erase" } else { "write" };
    let unix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    crate::agent::log::append_line("app.log", &format!("{} {what} failed file={name}", crate::agent::log::iso_utc(unix as i64)));
}

/// Refuses every later write to `path` (what is already queued still goes).
pub fn seal(path: &Path) {
    global().seal(path);
}

/// `done(true)` once everything queued so far is durably on disk.
pub fn flush(done: impl FnOnce(bool) + Send + 'static) {
    global().flush(Box::new(done));
}

pub fn pending(path: &Path) -> bool {
    global().pending(path)
}

pub(crate) fn queued(path: &Path) -> Option<Option<Vec<u8>>> {
    global().queued(path)
}

/// The closing barrier: queued files and agent log lines, within `timeout`.
/// The history journal belongs to the model (`Journal::close_within`).
pub fn barrier(timeout: Duration) -> bool {
    barrier_with(timeout, vec![Box::new(|done| global().flush(done)), Box::new(|done| crate::agent::log::flush(done))])
}

fn barrier_with(timeout: Duration, parts: Vec<Part>) -> bool {
    let (tx, rx) = mpsc::channel();
    let count = parts.len();
    for part in parts {
        let tx = tx.clone();
        part(Box::new(move |ok| {
            let _ = tx.send(ok);
        }));
    }
    drop(tx);
    let deadline = Instant::now() + timeout;
    (0..count).all(|_| rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) == Ok(true))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::mpsc;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("godri-writer-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The real disk, counting calls and refusing writes while `full` is set.
    struct Fake {
        writer: Arc<Writer>,
        calls: Arc<AtomicUsize>,
        full: Arc<AtomicBool>,
        errors: Arc<AtomicUsize>,
    }

    fn fake() -> Fake {
        let calls = Arc::new(AtomicUsize::new(0));
        let full = Arc::new(AtomicBool::new(false));
        let (c, f) = (calls.clone(), full.clone());
        let writer = Arc::new(Writer::new(Box::new(move |path, bytes| {
            c.fetch_add(1, Ordering::SeqCst);
            if f.load(Ordering::SeqCst) {
                return Err(io::Error::new(io::ErrorKind::StorageFull, "full"));
            }
            disk(path, bytes)
        })));
        Fake { writer, calls, full, errors: Arc::new(AtomicUsize::new(0)) }
    }

    /// Queued mode without a worker thread: the test runs each step itself.
    fn queued() -> Fake {
        let fake = fake();
        let errors = fake.errors.clone();
        fake.writer.queue(Box::new(move |_, _| {
            errors.fetch_add(1, Ordering::SeqCst);
        }));
        fake
    }

    fn drain(writer: &Writer, now: Instant) {
        while writer.step(now) {}
    }

    fn flush(writer: &Writer) -> mpsc::Receiver<bool> {
        let (done, wait) = mpsc::channel();
        writer.flush(Box::new(move |ok| done.send(ok).unwrap()));
        wait
    }

    fn delete(writer: &Writer, path: &Path) -> mpsc::Receiver<bool> {
        let (done, wait) = mpsc::channel();
        writer.delete(path, Box::new(move |ok| done.send(ok).unwrap()));
        wait
    }

    #[test]
    fn writer_coalesces_and_flushes() {
        let dir = temp_dir("coalesce");
        let file = dir.join("a.json");
        let f = queued();
        assert!(f.writer.write(&file, b"one".to_vec()));
        assert!(f.writer.write(&file, b"two".to_vec()));
        assert_eq!(f.calls.load(Ordering::SeqCst), 0, "the caller never touches the disk");
        assert!(f.writer.pending(&file));
        assert_eq!(f.writer.queued(&file), Some(Some(b"two".to_vec())));
        let wait = flush(&f.writer);
        assert!(wait.try_recv().is_err(), "not saved yet");
        drain(&f.writer, Instant::now());
        assert_eq!(wait.try_recv(), Ok(true));
        assert_eq!(f.calls.load(Ordering::SeqCst), 1, "only the newest version is written");
        assert_eq!(std::fs::read(&file).unwrap(), b"two");
        assert!(!f.writer.pending(&file));
        assert_eq!(flush(&f.writer).try_recv(), Ok(true), "nothing queued");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn writer_without_init_is_synchronous() {
        let dir = temp_dir("sync");
        let file = dir.join("a.json");
        let f = fake();
        assert!(f.writer.write(&file, b"one".to_vec()));
        assert_eq!(std::fs::read(&file).unwrap(), b"one");
        f.full.store(true, Ordering::SeqCst);
        assert!(!f.writer.write(&file, b"two".to_vec()), "the error goes back to the caller");
        assert_eq!(std::fs::read(&file).unwrap(), b"one");
        assert_eq!(delete(&f.writer, &file).try_recv(), Ok(false));
        f.full.store(false, Ordering::SeqCst);
        assert_eq!(delete(&f.writer, &file).try_recv(), Ok(true));
        assert!(!file.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn queued_write_keeps_its_profile_dir() {
        let dir = temp_dir("profiles");
        let (a, b) = (dir.join("a").join("x.json"), dir.join("b").join("x.json"));
        let f = queued();
        f.writer.write(&a, b"A".to_vec());
        f.writer.write(&b, b"B".to_vec());
        drain(&f.writer, Instant::now());
        assert_eq!(std::fs::read(&a).unwrap(), b"A");
        assert_eq!(std::fs::read(&b).unwrap(), b"B");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn erase_after_queued_write_leaves_no_file() {
        let dir = temp_dir("erase");
        let file = dir.join("a.json");
        std::fs::write(&file, "old").unwrap();
        std::fs::write(dir.join("a.json.5.0.tmp"), "orphan").unwrap();
        let f = queued();
        f.writer.write(&file, b"secret".to_vec());
        let wait = delete(&f.writer, &file);
        assert_eq!(f.writer.queued(&file), Some(None));
        drain(&f.writer, Instant::now());
        assert_eq!(wait.try_recv(), Ok(true));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        // A write requested after the delete still lands, in that order.
        let wait = delete(&f.writer, &file);
        f.writer.write(&file, b"new".to_vec());
        drain(&f.writer, Instant::now());
        assert_eq!(wait.try_recv(), Ok(true));
        assert_eq!(std::fs::read(&file).unwrap(), b"new");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn failed_write_keeps_previous_file_and_is_retried() {
        let dir = temp_dir("retry");
        let file = dir.join("a.json");
        std::fs::write(&file, "old").unwrap();
        let f = queued();
        f.full.store(true, Ordering::SeqCst);
        f.writer.write(&file, b"new".to_vec());
        let start = Instant::now();
        drain(&f.writer, start);
        assert_eq!((f.calls.load(Ordering::SeqCst), f.errors.load(Ordering::SeqCst)), (1, 1), "no busy retry");
        assert_eq!(std::fs::read(&file).unwrap(), b"old");
        assert!(f.writer.pending(&file));
        assert_eq!(f.writer.next_retry(), Some(start + RETRY_BASE));
        drain(&f.writer, start + RETRY_BASE);
        assert_eq!(f.writer.next_retry(), Some(start + RETRY_BASE + RETRY_BASE * 2), "backs off");
        let mut now = start;
        for _ in 0..20 {
            now = f.writer.next_retry().unwrap();
            drain(&f.writer, now);
        }
        assert_eq!(f.writer.next_retry(), Some(now + RETRY_MAX), "capped");
        f.full.store(false, Ordering::SeqCst);
        drain(&f.writer, now + RETRY_MAX);
        assert_eq!(std::fs::read(&file).unwrap(), b"new");
        assert!(!f.writer.pending(&file));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn failed_erase_is_retried_with_backoff_until_it_happens() {
        let dir = temp_dir("erase-retry");
        let file = dir.join("a.json");
        std::fs::write(&file, "secret").unwrap();
        let f = queued();
        f.full.store(true, Ordering::SeqCst);
        let wait = delete(&f.writer, &file);
        let start = Instant::now();
        drain(&f.writer, start);
        assert_eq!(wait.try_recv(), Ok(false));
        assert!(f.writer.pending(&file), "the erase is still owed");
        assert_eq!(f.writer.queued(&file), Some(None));
        assert_eq!(f.writer.next_retry(), Some(start + RETRY_BASE), "no busy loop");
        drain(&f.writer, start + RETRY_BASE);
        assert_eq!(f.writer.next_retry(), Some(start + RETRY_BASE * 3), "backs off");
        let wait = flush(&f.writer);
        drain(&f.writer, start + RETRY_BASE * 3);
        assert_eq!(wait.try_recv(), Ok(false), "not erased, not a success");
        f.full.store(false, Ordering::SeqCst);
        let wait = flush(&f.writer);
        drain(&f.writer, Instant::now());
        assert_eq!(wait.try_recv(), Ok(true));
        assert!(!file.exists());
        assert!(!f.writer.pending(&file));
        assert_eq!(f.writer.next_retry(), None, "idle has no timer");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_write_after_a_failed_erase_survives_the_retry() {
        let dir = temp_dir("erase-then-write");
        let file = dir.join("a.json");
        let aside = dir.join("a.json.corrupt");
        std::fs::write(&aside, "secret").unwrap();
        let stuck = Arc::new(AtomicBool::new(true));
        let s = stuck.clone();
        let writer = Writer::new(Box::new(move |path, bytes| {
            if bytes.is_none() && s.load(Ordering::SeqCst) {
                return Err(io::Error::other("locked"));
            }
            disk(path, bytes)
        }));
        writer.queue(Box::new(|_, _| {}));
        let wait = delete(&writer, &file);
        writer.write(&file, b"new".to_vec());
        let start = Instant::now();
        drain(&writer, start);
        assert_eq!(wait.try_recv(), Ok(false));
        assert_eq!(std::fs::read(&file).unwrap(), b"new");
        assert!(writer.pending(&file) && aside.exists());
        stuck.store(false, Ordering::SeqCst);
        drain(&writer, start + RETRY_BASE);
        assert!(!aside.exists(), "the erase happened");
        assert_eq!(std::fs::read(&file).unwrap(), b"new");
        assert!(!writer.pending(&file));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sealed_path_is_not_recreated() {
        let dir = temp_dir("seal");
        let file = dir.join("a.json");
        for f in [queued(), fake()] {
            f.writer.seal(&file);
            assert!(!f.writer.write(&file, b"back".to_vec()));
            drain(&f.writer, Instant::now());
            assert!(!file.exists());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn flush_reports_failure() {
        let dir = temp_dir("flush-fail");
        let f = queued();
        f.full.store(true, Ordering::SeqCst);
        f.writer.write(&dir.join("a.json"), b"x".to_vec());
        drain(&f.writer, Instant::now());
        // Waiting on a backoff: a flush retries at once and tells the truth.
        let wait = flush(&f.writer);
        drain(&f.writer, Instant::now());
        assert_eq!(wait.try_recv(), Ok(false));
        assert_eq!(f.calls.load(Ordering::SeqCst), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn caller_does_not_wait_for_a_stuck_disk_and_the_barrier_has_a_deadline() {
        let dir = temp_dir("stuck");
        let (release, hold) = mpsc::channel::<()>();
        let (entered, wait_entered) = mpsc::channel();
        let gate = Mutex::new((hold, entered));
        let writer = Arc::new(Writer::new(Box::new(move |path, bytes| {
            let gate = gate.lock().unwrap();
            let _ = gate.1.send(());
            let _ = gate.0.recv();
            disk(path, bytes)
        })));
        assert!(writer.start(Box::new(|_, _| {})));
        writer.write(&dir.join("0.json"), b"x".to_vec());
        wait_entered.recv_timeout(Duration::from_secs(10)).unwrap();
        for i in 1..500 {
            assert!(writer.write(&dir.join(format!("{i}.json")), b"x".to_vec()));
        }
        let stuck = writer.clone();
        assert!(!barrier_with(Duration::from_millis(50), vec![Box::new(move |done| stuck.flush(done))]));
        drop(release);
        let slow = writer.clone();
        assert!(barrier_with(Duration::from_secs(30), vec![Box::new(move |done| slow.flush(done))]));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 500);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn barrier_needs_every_part_to_confirm() {
        let yes = || -> Part { Box::new(|done| done(true)) };
        assert!(barrier_with(Duration::from_secs(5), vec![yes(), yes()]));
        assert!(!barrier_with(Duration::from_secs(5), vec![yes(), Box::new(|done| done(false))]));
        // A part that never answers (its thread is gone) is a failure, not a hang.
        assert!(!barrier_with(Duration::from_millis(20), vec![yes(), Box::new(|done| std::mem::forget(done))]));
    }
}
