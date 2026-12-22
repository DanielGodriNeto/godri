//! The one durable writer: the caller hands over the bytes, a thread does the disk.
//!
//! Without `init` everything runs on the caller's thread. With it: the path is fixed at
//! request time, only the newest value per file is written, a failed write or erase is
//! retried with a capped backoff, and `seal` refuses later writes. A failed erase stays owed:
//! every `flush` and `barrier` retries it and answers false until it happens. A failing file
//! is reported once, then noted again when it recovers. A panic in a callback is noted and
//! the queue goes on.
// The barrier, `init` and `seal` are wired by the shutdown work; until then only tests call them.
#![allow(dead_code)]

use std::collections::{HashMap, HashSet};
use std::io;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

pub(crate) const RETRY_BASE: Duration = Duration::from_secs(1);
pub(crate) const RETRY_MAX: Duration = Duration::from_secs(60);
const ERASE_FAILED: &str = "erase failed";
/// Failed outside the queue (`report_lost`): nothing will try again.
const LOST_SAVE: &str = "save lost";
const LOST_ERASE: &str = "erase lost";
const UNREADABLE: &str = "unreadable";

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
    /// Owed removals of the set-aside and temp copies only; the file stays. Run after `write`,
    /// so a save under way keeps its temp file.
    tidy: Vec<Done>,
    write: Option<Arc<Vec<u8>>>,
    /// What the worker is doing right now (`Some(None)` is an erase).
    busy: Option<Option<Arc<Vec<u8>>>>,
    seq: u64,
    attempts: u32,
    retry_at: Option<Instant>,
}

impl Slot {
    fn has_work(&self) -> bool {
        self.write.is_some() || self.erase || !self.tidy.is_empty()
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
    /// Protected before `init`: told as soon as there is someone to tell.
    unreported: Vec<PathBuf>,
    waiters: Vec<Waiter>,
    seq: u64,
    /// Failures already reported, as (file, is an erase).
    failing: HashSet<(PathBuf, bool)>,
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
    /// What the writer has to say about a file besides a failure.
    note: Box<dyn Fn(&Path, &'static str) + Send + Sync>,
    state: Mutex<State>,
    wake: Condvar,
}

impl Writer {
    fn new(disk: Disk) -> Self {
        Self { disk, note: Box::new(|_, _| {}), state: Mutex::default(), wake: Condvar::new() }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Switches to queued mode; someone must then call `step`.
    fn queue(&self, on_error: Box<dyn Fn(&Path, &io::Error) + Send + Sync>) {
        self.lock().on_error = Some(Arc::from(on_error));
        self.tell_unreported();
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
            drop(state);
            self.tell_unreported();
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
        let (path, erase, delete, tidy, write, seq) = {
            let mut state = self.lock();
            let Some(path) = state.due(now) else { return false };
            let Some(slot) = state.slots.get_mut(&path) else { return false };
            let erase = std::mem::take(&mut slot.erase);
            let delete = std::mem::take(&mut slot.delete);
            let tidy = std::mem::take(&mut slot.tidy);
            let write = slot.write.take();
            // `busy` is what readers get; a removal of copies alone changes nothing for them.
            slot.busy = (erase || write.is_some()).then(|| write.clone());
            let seq = slot.seq;
            (path, erase, delete, tidy, write, seq)
        };
        let erased = if erase { (self.disk)(&path, None) } else { Ok(()) };
        let written = write.as_ref().map_or(Ok(()), |bytes| (self.disk)(&path, Some(bytes.as_slice())));
        let tidied = tidy.is_empty() || crate::reuse::remove_copies(&path);
        let ok = erased.is_ok() && written.is_ok();
        let wrote = write.is_some() && written.is_ok();
        let (on_error, errors, recovered, finished) = {
            let mut guard = self.lock();
            let state = &mut *guard;
            if let Some(slot) = state.slots.get_mut(&path) {
                slot.busy = None;
                if ok {
                    slot.attempts = 0;
                    slot.retry_at = None;
                } else {
                    // Set since this step took it: an erase was asked for meanwhile.
                    let asked_to_erase = slot.erase;
                    slot.erase |= erased.is_err();
                    // A newer write or erase wins; a removal of copies does not. Otherwise the
                    // bytes go again: they failed, or the retried erase would take them.
                    if slot.seq == seq || slot.write.is_none() && !asked_to_erase {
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
            let mut errors = Vec::new();
            let mut recovered = false;
            // An erase that works also settles an older failed write: those bytes are gone.
            for (is_erase, error, settled) in [
                (true, erased.as_ref().err(), erase && erased.is_ok()),
                (false, written.as_ref().err(), erase && erased.is_ok() || wrote),
            ] {
                let key = (path.clone(), is_erase);
                if let Some(error) = error {
                    if state.failing.insert(key) {
                        errors.push(error);
                    }
                } else if settled {
                    recovered |= state.failing.remove(&key);
                }
            }
            recovered &= !state.failing.iter().any(|(failed, _)| *failed == path);
            (state.on_error.clone(), errors, recovered, finished)
        };
        if let Some(report) = on_error {
            for error in errors {
                self.guarded(&path, || report(&path, error));
            }
        }
        if recovered {
            self.guarded(&path, || (self.note)(&path, "recovered"));
        }
        for done in delete {
            let ok = erased.is_ok();
            self.guarded(&path, || done(ok));
        }
        for done in tidy {
            self.guarded(&path, || done(tidied));
        }
        for waiter in finished {
            self.guarded(&path, || (waiter.done)(waiter.ok));
        }
        true
    }

    /// A callback that panics must not take the writer thread, and the queue, with it.
    fn guarded(&self, path: &Path, callback: impl FnOnce()) {
        if catch_unwind(AssertUnwindSafe(callback)).is_err() {
            let _ = catch_unwind(AssertUnwindSafe(|| (self.note)(path, "callback panicked")));
        }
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

    fn delete_copies(&self, path: &Path, done: Done) {
        let mut state = self.lock();
        if state.on_error.is_none() {
            drop(state);
            return done(crate::reuse::remove_copies(path));
        }
        let slot = state.request(path);
        slot.retry_at = None;
        slot.tidy.push(done);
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

    /// Seals a file whose content could not be read or set aside, and tells it once.
    fn protect(&self, path: &Path) {
        let mut state = self.lock();
        if state.sealed.insert(path.to_path_buf()) {
            state.unreported.push(path.to_path_buf());
        }
        drop(state);
        self.tell_unreported();
    }

    fn report_lost(&self, path: &Path, erase: bool) {
        let error = io::Error::other(if erase { LOST_ERASE } else { LOST_SAVE });
        let report = self.lock().on_error.clone();
        match report {
            Some(report) => self.guarded(path, || report(path, &error)),
            None => log_failure(path, erase),
        }
    }

    fn tell_unreported(&self) {
        let (report, paths) = {
            let mut state = self.lock();
            let Some(report) = state.on_error.clone() else { return };
            (report, std::mem::take(&mut state.unreported))
        };
        for path in paths {
            self.guarded(&path, || report(&path, &io::Error::other(UNREADABLE)));
        }
    }

    fn is_sealed(&self, path: &Path) -> bool {
        self.lock().sealed.contains(path)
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
    GLOBAL.get_or_init(|| Arc::new(Writer { note: Box::new(log_event), ..Writer::new(Box::new(disk)) }))
}

/// Starts the writer thread. `on_error` runs on it, once when a file starts failing.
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

/// Removes the set-aside and temp copies of `path`, not the file, after what is queued for it.
pub(crate) fn delete_copies(path: &Path, done: impl FnOnce(bool) + Send + 'static) {
    global().delete_copies(path, Box::new(done));
}

/// Drops what is queued for `path` before it is erased outside the queue. False when a
/// write of it is under way, so the erase is not yet certain.
pub(crate) fn forget(path: &Path) -> bool {
    global().forget(path)
}

/// Whether `error`, as given to `on_error`, says a file could not be read and was protected.
pub(crate) fn is_unreadable(error: &io::Error) -> bool {
    error.to_string() == UNREADABLE
}

/// Whether `error`, as given to `on_error`, came from an erase.
pub(crate) fn is_erase(error: &io::Error) -> bool {
    let message = error.to_string();
    message == ERASE_FAILED || message == LOST_ERASE
}

/// Whether `error`, as given to `on_error`, is one nothing will retry.
pub(crate) fn is_lost(error: &io::Error) -> bool {
    let message = error.to_string();
    message == LOST_SAVE || message == LOST_ERASE
}

/// One line in the data folder's `app.log`: the file name only, never its content or path.
pub(crate) fn log_failure(path: &Path, erase: bool) {
    log_event(path, if erase { "erase failed" } else { "write failed" });
}

/// The `app.log` line for a protected file.
pub(crate) fn log_unreadable(path: &Path) {
    log_event(path, "unreadable, left untouched");
}

fn log_event(path: &Path, what: &'static str) {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let unix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    crate::agent::log::append_line("app.log", &format!("{} {what} file={name}", crate::agent::log::iso_utc(unix as i64)));
}

/// Failures told by `report_lost` in tests, which have no process-wide writer.
#[cfg(test)]
pub(crate) static TOLD: Mutex<Vec<(PathBuf, bool)>> = Mutex::new(Vec::new());

/// Tells the user that a save or an erase of `path`, made outside the queue, did not happen.
pub(crate) fn report_lost(path: &Path, erase: bool) {
    #[cfg(test)]
    TOLD.lock().unwrap_or_else(PoisonError::into_inner).push((path.to_path_buf(), erase));
    #[cfg(not(test))]
    global().report_lost(path, erase);
}

/// Refuses every later write to `path` (what is already queued still goes).
pub fn seal(path: &Path) {
    global().seal(path);
}

/// `seal`, and `on_error` is told (`is_unreadable`), now or when `init` runs.
pub(crate) fn protect(path: &Path) {
    global().protect(path);
}

pub(crate) fn is_sealed(path: &Path) -> bool {
    global().is_sealed(path)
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
    fn a_protected_path_refuses_writes_and_is_told_once_even_before_init() {
        let dir = temp_dir("protect");
        let (early, late) = (dir.join("a.json"), dir.join("b.json"));
        let f = fake();
        f.writer.protect(&early);
        let told = Arc::new(Mutex::new(Vec::new()));
        let t = told.clone();
        f.writer.queue(Box::new(move |path, error| {
            assert!(is_unreadable(error) && !is_erase(error));
            t.lock().unwrap().push(path.to_path_buf());
        }));
        for path in [&early, &late, &late] {
            f.writer.protect(path);
            assert!(f.writer.is_sealed(path) && !f.writer.write(path, b"x".to_vec()));
        }
        assert_eq!(*told.lock().unwrap(), vec![early, late]);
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

    /// A disk that blocks until the test drops the sender, then only counts: no real fsync.
    fn gated() -> (Arc<Writer>, mpsc::Sender<()>, mpsc::Receiver<()>, Arc<AtomicUsize>) {
        let (release, hold) = mpsc::channel::<()>();
        let (entered, wait_entered) = mpsc::channel();
        let gate = Mutex::new((hold, entered));
        let done = Arc::new(AtomicUsize::new(0));
        let count = done.clone();
        let writer = Arc::new(Writer::new(Box::new(move |_, _| {
            let gate = gate.lock().unwrap();
            let _ = gate.1.send(());
            let _ = gate.0.recv();
            count.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })));
        assert!(writer.start(Box::new(|_, _| {})));
        (writer, release, wait_entered, done)
    }

    #[test]
    fn caller_does_not_wait_for_a_stuck_disk_and_the_barrier_has_a_deadline() {
        let (writer, release, entered, done) = gated();
        writer.write(Path::new("0.json"), b"x".to_vec());
        entered.recv_timeout(Duration::from_secs(10)).unwrap();
        for i in 1..500 {
            assert!(writer.write(Path::new(&format!("{i}.json")), b"x".to_vec()));
        }
        assert_eq!(done.load(Ordering::SeqCst), 0, "no caller waited for the disk");
        let stuck = writer.clone();
        assert!(!barrier_with(Duration::from_millis(50), vec![Box::new(move |done| stuck.flush(done))]));
        drop(release);
        let slow = writer.clone();
        assert!(barrier_with(Duration::from_secs(30), vec![Box::new(move |done| slow.flush(done))]));
        assert_eq!(done.load(Ordering::SeqCst), 500);
    }

    #[test]
    fn flush_waits_for_the_file_the_worker_holds() {
        let (writer, release, entered, done) = gated();
        writer.write(Path::new("a.json"), b"1".to_vec());
        entered.recv_timeout(Duration::from_secs(10)).unwrap();
        // Only the busy slot.
        let busy = flush(&writer);
        // A newer value behind the busy one.
        writer.write(Path::new("a.json"), b"2".to_vec());
        let newer = flush(&writer);
        assert!(busy.try_recv().is_err() && newer.try_recv().is_err());
        drop(release);
        assert_eq!(busy.recv_timeout(Duration::from_secs(10)), Ok(true));
        assert_eq!(newer.recv_timeout(Duration::from_secs(10)), Ok(true));
        assert_eq!(done.load(Ordering::SeqCst), 2);
    }

    type Notes = Arc<Mutex<Vec<(PathBuf, &'static str)>>>;

    /// Queued mode over a disk that fails while the flag is set, keeping what was noted.
    fn noted(on_error: Box<dyn Fn(&Path, &io::Error) + Send + Sync>) -> (Writer, Arc<AtomicBool>, Notes) {
        let full = Arc::new(AtomicBool::new(false));
        let notes = Notes::default();
        let (f, n) = (full.clone(), notes.clone());
        let writer = Writer {
            note: Box::new(move |path, what| n.lock().unwrap().push((path.to_path_buf(), what))),
            ..Writer::new(Box::new(move |path, bytes| {
                if f.load(Ordering::SeqCst) {
                    return Err(io::Error::new(io::ErrorKind::StorageFull, "full"));
                }
                disk(path, bytes)
            }))
        };
        writer.queue(on_error);
        (writer, full, notes)
    }

    #[test]
    fn a_panicking_callback_does_not_stop_the_queue() {
        let dir = temp_dir("panic");
        let file = dir.join("a.json");
        let (writer, full, notes) = noted(Box::new(|_, _| panic!("on_error")));
        full.store(true, Ordering::SeqCst);
        writer.delete(&file, Box::new(|_| panic!("delete done")));
        writer.flush(Box::new(|_| panic!("flush done")));
        let after = flush(&writer);
        let start = Instant::now();
        drain(&writer, start);
        assert_eq!(after.try_recv(), Ok(false), "the callbacks behind the panic still ran");
        full.store(false, Ordering::SeqCst);
        writer.write(&file, b"next".to_vec());
        drain(&writer, start + RETRY_MAX);
        assert_eq!(std::fs::read(&file).unwrap(), b"next");
        assert_eq!(notes.lock().unwrap().iter().filter(|(_, w)| *w == "callback panicked").count(), 3);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failing_file_is_reported_once_and_so_is_its_recovery() {
        let dir = temp_dir("report");
        let (a, b) = (dir.join("a.json"), dir.join("b.json"));
        let errors = Arc::new(AtomicUsize::new(0));
        let e = errors.clone();
        let (writer, full, notes) = noted(Box::new(move |_, _| {
            e.fetch_add(1, Ordering::SeqCst);
        }));
        for round in 1..3 {
            full.store(true, Ordering::SeqCst);
            writer.write(&a, b"x".to_vec());
            writer.write(&b, b"x".to_vec());
            let mut now = Instant::now();
            for _ in 0..4 {
                drain(&writer, now);
                now = writer.next_retry().unwrap();
            }
            assert_eq!(errors.load(Ordering::SeqCst), 2 * round, "once per file, not per attempt");
            full.store(false, Ordering::SeqCst);
            drain(&writer, now);
            let recovered = notes.lock().unwrap().iter().filter(|(_, w)| *w == "recovered").count();
            assert_eq!(recovered, 2 * round);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failed_erase_keeps_flush_false_until_it_happens() {
        let dir = temp_dir("pending-erase");
        let file = dir.join("a.json");
        let (writer, full, _) = noted(Box::new(|_, _| {}));
        full.store(true, Ordering::SeqCst);
        let wait = delete(&writer, &file);
        drain(&writer, Instant::now());
        assert_eq!(wait.try_recv(), Ok(false));
        for _ in 0..3 {
            writer.write(&dir.join("other.json"), b"x".to_vec());
            let wait = flush(&writer);
            drain(&writer, Instant::now());
            assert_eq!(wait.try_recv(), Ok(false), "a later flush does not forget the erase");
        }
        full.store(false, Ordering::SeqCst);
        let wait = flush(&writer);
        drain(&writer, Instant::now());
        assert_eq!(wait.try_recv(), Ok(true));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The old file stays whole, no temp file is left and the retry lands once `unblock` ran.
    fn blocked_rename(tag: &str, block: impl FnOnce(&Path) -> Box<dyn FnOnce()>) {
        let dir = temp_dir(tag);
        let file = dir.join("a.json");
        std::fs::write(&file, "old").unwrap();
        let f = queued();
        let unblock = block(&file);
        f.writer.write(&file, b"new".to_vec());
        let wait = flush(&f.writer);
        let start = Instant::now();
        drain(&f.writer, start);
        assert_eq!(wait.try_recv(), Ok(false));
        assert_eq!(std::fs::read(&file).unwrap(), b"old");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "no temp file left");
        unblock();
        drain(&f.writer, start + RETRY_MAX);
        assert_eq!(std::fs::read(&file).unwrap(), b"new");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn rename_onto_an_open_destination_keeps_the_old_file() {
        use std::os::windows::fs::OpenOptionsExt;
        blocked_rename("open-dest", |file| {
            // Read and write sharing only: nobody may replace the file while it is open.
            let held = std::fs::OpenOptions::new().read(true).share_mode(1 | 2).open(file).unwrap();
            Box::new(move || drop(held))
        });
    }

    #[cfg(windows)]
    #[test]
    fn rename_onto_a_read_only_destination_keeps_the_old_file() {
        blocked_rename("readonly-dest", |file| {
            let set = |file: &Path, on: bool| {
                let mut perms = std::fs::metadata(file).unwrap().permissions();
                perms.set_readonly(on);
                std::fs::set_permissions(file, perms).unwrap();
            };
            set(file, true);
            let file = file.to_path_buf();
            Box::new(move || set(&file, false))
        });
    }

    #[test]
    fn barrier_needs_every_part_to_confirm() {
        let yes = || -> Part { Box::new(|done| done(true)) };
        assert!(barrier_with(Duration::from_secs(5), vec![yes(), yes()]));
        assert!(!barrier_with(Duration::from_secs(5), vec![yes(), Box::new(|done| done(false))]));
        // A part that never answers (its thread is gone) is a failure, not a hang.
        assert!(!barrier_with(Duration::from_millis(20), vec![yes(), Box::new(|done| std::mem::forget(done))]));
    }

    #[test]
    fn a_save_or_erase_lost_outside_the_queue_is_told() {
        let f = fake();
        let told = Arc::new(Mutex::new(Vec::new()));
        let t = told.clone();
        f.writer.queue(Box::new(move |path, error| t.lock().unwrap().push((path.to_path_buf(), is_erase(error)))));
        let file = PathBuf::from("a.json");
        f.writer.report_lost(&file, false);
        f.writer.report_lost(&file, true);
        assert_eq!(*told.lock().unwrap(), vec![(file.clone(), false), (file, true)]);
    }

    #[test]
    fn copies_are_removed_on_the_writer_thread_after_the_save_under_way() {
        let dir = temp_dir("copies");
        let file = dir.join("session.json");
        let copy = dir.join("session.json.corrupt");
        std::fs::write(&copy, b"old").unwrap();
        let fake = queued();
        assert!(fake.writer.write(&file, b"now".to_vec()));
        let (tx, rx) = mpsc::channel();
        fake.writer.delete_copies(&file, Box::new(move |ok| tx.send(ok).unwrap()));
        assert!(copy.exists(), "nothing is removed on the caller's thread");
        assert_eq!(fake.writer.queued(&file), Some(Some(b"now".to_vec())));
        drain(&fake.writer, Instant::now());
        assert!(rx.try_recv().unwrap() && !copy.exists());
        assert_eq!(std::fs::read(&file).unwrap(), b"now");

        // Alone, it leaves the file as it is, and readers still go to the disk for it.
        std::fs::write(&copy, b"old").unwrap();
        fake.writer.delete_copies(&file, Box::new(|_| {}));
        assert_eq!(fake.writer.queued(&file), None);
        drain(&fake.writer, Instant::now());
        assert!(!copy.exists() && file.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_copy_removal_during_a_failing_save_keeps_the_bytes_unless_erased() {
        // While the first write of each file is failing, something else is asked of it.
        for erase_first in [false, true] {
            let dir = temp_dir(if erase_first { "tidy-erased" } else { "tidy-failing" });
            let file = dir.join("session.json");
            let slot: Arc<OnceLock<Arc<Writer>>> = Arc::default();
            let (theirs, first) = (slot.clone(), AtomicBool::new(true));
            let writer = Arc::new(Writer::new(Box::new(move |path, bytes| {
                if !first.swap(false, Ordering::SeqCst) {
                    return disk(path, bytes);
                }
                let writer = theirs.get().unwrap();
                if erase_first {
                    writer.delete(path, Box::new(|_| {}));
                }
                writer.delete_copies(path, Box::new(|_| {}));
                Err(io::Error::new(io::ErrorKind::StorageFull, "full"))
            })));
            assert!(slot.set(writer.clone()).is_ok());
            writer.queue(Box::new(|_, _| {}));
            assert!(writer.write(&file, b"now".to_vec()));
            let start = Instant::now();
            drain(&writer, start);
            drain(&writer, start + RETRY_MAX);
            assert!(!writer.pending(&file));
            assert_eq!(std::fs::read(&file).ok(), (!erase_first).then(|| b"now".to_vec()), "{erase_first}");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
