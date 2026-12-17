//! In-process measurement of app actions. Load-independent counters (cycle counts,
//! wakeups, frames, bytes, allocations) are preferred over wall time. Everything is a
//! no-op unless enabled by `GODRI_METRICS=1` or the `--metrics`/`--measure*` flags.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use serde::Serialize;

static ENABLED: AtomicBool = AtomicBool::new(false);
static START: OnceLock<Instant> = OnceLock::new();
static WAKEUPS: AtomicU64 = AtomicU64::new(0);
static FRAMES: AtomicU64 = AtomicU64::new(0);
static RECORDER: Mutex<Recorder> = Mutex::new(Recorder::new());

/// Enabled check; a single relaxed load on hot paths when measurement is off.
#[inline]
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// One event-loop dispatch (user or window event).
#[inline]
pub fn wakeup() {
    if enabled() {
        WAKEUPS.fetch_add(1, Ordering::Relaxed);
    }
}

/// One frame painted by the native chrome or the Servo host.
#[inline]
pub fn frame() {
    if enabled() {
        FRAMES.fetch_add(1, Ordering::Relaxed);
    }
}

fn now_ns() -> u64 {
    START.get().map_or(0, |start| u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX))
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Mark {
    pub label: String,
    pub ns: u64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionRecord {
    pub name: &'static str,
    pub start_ns: u64,
    pub end_ns: u64,
    pub wall_ms: f64,
    pub cycles: u64,
    pub private_bytes: u64,
    pub private_bytes_delta: i64,
    pub processes: u32,
    pub wakeups: u64,
    pub frames_drawn: u64,
    pub bytes_read: u64,
    pub bytes_written: u64,
    pub bytes_other: u64,
    pub marks: Vec<Mark>,
}

#[derive(Clone, Copy, Default)]
struct AppCounters {
    wakeups: u64,
    frames: u64,
}

fn app_counters() -> AppCounters {
    AppCounters {
        wakeups: WAKEUPS.load(Ordering::Relaxed),
        frames: FRAMES.load(Ordering::Relaxed),
    }
}

struct Active {
    name: &'static str,
    start_ns: u64,
    tree: TreeSnapshot,
    app: AppCounters,
    marks_start: usize,
}

#[derive(Default)]
struct Recorder {
    actions: Vec<ActionRecord>,
    marks: Vec<Mark>,
    current: Option<Active>,
}

impl Recorder {
    const fn new() -> Self {
        Self { actions: Vec::new(), marks: Vec::new(), current: None }
    }
}

fn recorder() -> std::sync::MutexGuard<'static, Recorder> {
    RECORDER.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Starts a named action bracket, finalizing any unfinished previous one.
pub fn action_begin(name: &'static str) {
    if !enabled() {
        return;
    }
    if recorder().current.is_some() {
        action_end();
    }
    // Snapshot the tree before reading app counters so measurement allocations cancel out.
    let tree = tree_snapshot();
    let app = app_counters();
    let mut rec = recorder();
    let marks_start = rec.marks.len();
    rec.current = Some(Active { name, start_ns: now_ns(), tree, app, marks_start });
}

/// Ends the current action and records its counter deltas.
pub fn action_end() {
    if !enabled() {
        return;
    }
    let end_ns = now_ns();
    // Read app counters before the end tree snapshot so snapshot allocations are not counted.
    let app = app_counters();
    let tree = tree_snapshot();
    let mut rec = recorder();
    let Some(active) = rec.current.take() else { return };
    let marks = rec.marks.get(active.marks_start..).map(<[Mark]>::to_vec).unwrap_or_default();
    let start_ns = active.start_ns;
    rec.actions.push(ActionRecord {
        name: active.name,
        start_ns,
        end_ns,
        wall_ms: end_ns.saturating_sub(start_ns) as f64 / 1_000_000.0,
        cycles: tree.cycles.saturating_sub(active.tree.cycles),
        private_bytes: tree.private_bytes,
        private_bytes_delta: tree.private_bytes as i64 - active.tree.private_bytes as i64,
        processes: tree.processes,
        wakeups: app.wakeups.saturating_sub(active.app.wakeups),
        frames_drawn: app.frames.saturating_sub(active.app.frames),
        bytes_read: tree.read_bytes.saturating_sub(active.tree.read_bytes),
        bytes_written: tree.write_bytes.saturating_sub(active.tree.write_bytes),
        bytes_other: tree.other_bytes.saturating_sub(active.tree.other_bytes),
        marks,
    });
}

/// Records a timing mark for the global timeline and any active action.
pub fn mark(label: &str) {
    if !enabled() {
        return;
    }
    let ns = now_ns();
    recorder().marks.push(Mark { label: label.to_string(), ns });
}

#[derive(Clone, Copy, Debug, Default)]
pub struct TreeSnapshot {
    pub processes: u32,
    pub cycles: u64,
    pub private_bytes: u64,
    pub read_bytes: u64,
    pub write_bytes: u64,
    pub other_bytes: u64,
}

type Handle = *mut c_void;

#[repr(C)]
struct ProcessEntry {
    size: u32,
    usage: u32,
    pid: u32,
    heap_id: usize,
    module_id: u32,
    threads: u32,
    parent_pid: u32,
    priority: i32,
    flags: u32,
    exe_file: [u16; 260],
}

#[repr(C)]
#[derive(Default)]
struct MemoryCounters {
    cb: u32,
    page_faults: u32,
    peak_working_set: usize,
    working_set: usize,
    quota_peak_paged: usize,
    quota_paged: usize,
    quota_peak_non_paged: usize,
    quota_non_paged: usize,
    pagefile: usize,
    peak_pagefile: usize,
    private_usage: usize,
}

#[repr(C)]
#[derive(Default)]
struct IoCounters {
    read_ops: u64,
    write_ops: u64,
    other_ops: u64,
    read_bytes: u64,
    write_bytes: u64,
    other_bytes: u64,
}

#[repr(C)]
#[derive(Default)]
struct FileTime {
    low: u32,
    high: u32,
}

#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentProcess() -> Handle;
    fn GetCurrentProcessId() -> u32;
    fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> Handle;
    fn Process32FirstW(snapshot: Handle, entry: *mut ProcessEntry) -> i32;
    fn Process32NextW(snapshot: Handle, entry: *mut ProcessEntry) -> i32;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
    fn CloseHandle(handle: isize) -> i32;
    fn QueryProcessCycleTime(handle: Handle, cycles: *mut u64) -> i32;
    fn K32GetProcessMemoryInfo(handle: Handle, counters: *mut MemoryCounters, cb: u32) -> i32;
    fn GetProcessIoCounters(handle: Handle, counters: *mut IoCounters) -> i32;
    fn GetProcessTimes(handle: Handle, creation: *mut FileTime, exit: *mut FileTime, kernel: *mut FileTime, user: *mut FileTime) -> i32;
}

fn process_table() -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    // SAFETY: plain Win32 snapshot queries with a correctly sized PROCESSENTRY32W.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(0x2, 0);
        if snapshot.is_null() || snapshot as isize == -1 {
            return out;
        }
        let mut entry: ProcessEntry = std::mem::zeroed();
        entry.size = std::mem::size_of::<ProcessEntry>() as u32;
        let mut more = Process32FirstW(snapshot, &mut entry) != 0;
        while more {
            out.push((entry.pid, entry.parent_pid));
            more = Process32NextW(snapshot, &mut entry) != 0;
        }
        CloseHandle(snapshot as isize);
    }
    out
}

fn descendants(root: u32, procs: &[(u32, u32)]) -> Vec<u32> {
    let mut seen = vec![root];
    let mut out = Vec::new();
    let mut i = 0;
    while i < seen.len() {
        let parent = seen[i];
        i += 1;
        for &(pid, ppid) in procs {
            if ppid == parent && !seen.contains(&pid) {
                seen.push(pid);
                out.push(pid);
            }
        }
    }
    out
}

fn creation_time(handle: Handle) -> Option<u64> {
    let (mut c, mut e, mut k, mut u) = (FileTime::default(), FileTime::default(), FileTime::default(), FileTime::default());
    // SAFETY: handle is a live process handle and all out pointers are valid.
    let ok = unsafe { GetProcessTimes(handle, &mut c, &mut e, &mut k, &mut u) };
    (ok != 0).then_some(((c.high as u64) << 32) | c.low as u64)
}

fn open_pid(pid: u32) -> Handle {
    // SAFETY: plain OpenProcess returns null on failure.
    unsafe {
        let handle = OpenProcess(0x0410, 0, pid);
        if !handle.is_null() {
            return handle;
        }
        OpenProcess(0x1000, 0, pid)
    }
}

fn add_process(handle: Handle, snap: &mut TreeSnapshot) {
    // SAFETY: handle is a live process handle; each query writes its own initialized struct.
    unsafe {
        let mut cycles = 0u64;
        if QueryProcessCycleTime(handle, &mut cycles) != 0 {
            snap.cycles = snap.cycles.saturating_add(cycles);
        }
        let mut mem = MemoryCounters::default();
        mem.cb = std::mem::size_of::<MemoryCounters>() as u32;
        if K32GetProcessMemoryInfo(handle, &mut mem, mem.cb) != 0 {
            snap.private_bytes = snap.private_bytes.saturating_add(mem.private_usage as u64);
        }
        let mut io = IoCounters::default();
        if GetProcessIoCounters(handle, &mut io) != 0 {
            snap.read_bytes = snap.read_bytes.saturating_add(io.read_bytes);
            snap.write_bytes = snap.write_bytes.saturating_add(io.write_bytes);
            snap.other_bytes = snap.other_bytes.saturating_add(io.other_bytes);
        }
    }
    snap.processes = snap.processes.saturating_add(1);
}

/// Sums cycle, private memory and I/O counters over this process and its descendants.
pub fn tree_snapshot() -> TreeSnapshot {
    let mut snap = TreeSnapshot::default();
    // SAFETY: GetCurrentProcess returns a valid pseudo-handle.
    let root = unsafe { GetCurrentProcessId() };
    let root_created = creation_time(unsafe { GetCurrentProcess() }).unwrap_or(0);
    let pids = descendants(root, &process_table());
    for pid in std::iter::once(root).chain(pids) {
        let handle = open_pid(pid);
        if handle.is_null() {
            continue;
        }
        let keep = pid == root
            || root_created == 0
            || creation_time(handle).is_none_or(|created| created >= root_created);
        if keep {
            add_process(handle, &mut snap);
        }
        // SAFETY: handle was returned by OpenProcess and is closed once.
        unsafe { CloseHandle(handle as isize) };
    }
    snap
}

