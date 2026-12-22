//! The one durable writer: the caller hands over the bytes, a thread does the disk.
//!
//! Without `init` everything runs on the caller's thread. With it: the path is fixed at
//! request time, only the newest value per file is written, a failure keeps the old file
//! and is retried with a capped backoff, and `seal` refuses later writes.
// The barrier, `init` and `seal` are wired by the shutdown work; until then only tests call them.
#![allow(dead_code)]

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

pub(crate) const RETRY_BASE: Duration = Duration::from_secs(1);
pub(crate) const RETRY_MAX: Duration = Duration::from_secs(60);

pub type Done = Box<dyn FnOnce(bool) + Send>;
/// `Some(bytes)` writes the file, `None` erases it and its leftovers.
type Disk = Box<dyn Fn(&Path, Option<&[u8]>) -> io::Result<()> + Send + Sync>;
type OnError = Arc<dyn Fn(&Path, &io::Error) + Send + Sync>;
/// One thing a barrier waits for.
type Part = Box<dyn FnOnce(Done)>;

#[derive(Default)]
struct Slot {
    /// Callers of a queued erase; it runs before `write`.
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
        self.write.is_some() || !self.delete.is_empty()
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
        let (path, delete, write, seq) = {
            let mut state = self.lock();
            let Some(path) = state.due(now) else { return false };
            let Some(slot) = state.slots.get_mut(&path) else { return false };
            let delete = std::mem::take(&mut slot.delete);
            let write = slot.write.take();
            slot.busy = Some(write.clone());
            let seq = slot.seq;
            (path, delete, write, seq)
        };
        let erased = if delete.is_empty() { Ok(()) } else { (self.disk)(&path, None) };
        let written = write.as_ref().map_or(Ok(()), |bytes| (self.disk)(&path, Some(bytes.as_slice())));
        let ok = erased.is_ok() && written.is_ok();
        let (on_error, finished) = {
            let mut guard = self.lock();
            let state = &mut *guard;
            if let Some(slot) = state.slots.get_mut(&path) {
                slot.busy = None;
                if written.is_ok() {
                    slot.attempts = 0;
                    slot.retry_at = None;
                } else {
                    // A newer request wins over the bytes that failed.
                    if !slot.has_work() {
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
        slot.delete.push(done);
        self.wake.notify_one();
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
        } else if !slot.delete.is_empty() {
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
        None if crate::reuse::erase_at_checked(path) => Ok(()),
        None => Err(io::Error::other("erase failed")),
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

