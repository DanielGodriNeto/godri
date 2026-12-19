//! Private memory of this process and of the processes it started (the WebView2
//! browser and its renderers), read through the Win32 process API.

use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering};

type Handle = *mut c_void;

/// Last tree sample taken off the event loop by the ticker thread.
static CACHED_TREE_MB: AtomicU64 = AtomicU64::new(0);

/// `PROCESS_MEMORY_COUNTERS_EX` from psapi.h.
#[repr(C)]
#[derive(Default)]
struct Counters {
    cb: u32,
    page_fault_count: u32,
    peak_working_set_size: usize,
    working_set_size: usize,
    quota_peak_paged_pool_usage: usize,
    quota_paged_pool_usage: usize,
    quota_peak_non_paged_pool_usage: usize,
    quota_non_paged_pool_usage: usize,
    pagefile_usage: usize,
    peak_pagefile_usage: usize,
    private_usage: usize,
}

#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentProcess() -> Handle;
    fn K32GetProcessMemoryInfo(process: Handle, counters: *mut Counters, size: u32) -> i32;
    fn GetCurrentProcessId() -> u32;
    fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> Handle;
    fn Process32FirstW(snapshot: Handle, entry: *mut ProcessEntry) -> i32;
    fn Process32NextW(snapshot: Handle, entry: *mut ProcessEntry) -> i32;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
    fn K32EmptyWorkingSet(process: Handle) -> i32;
    fn SetProcessWorkingSetSize(process: Handle, min: usize, max: usize) -> i32;
}

/// `PROCESSENTRY32W` from tlhelp32.h.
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

/// Closes a handle from `OpenProcess` or a snapshot.
fn close(handle: Handle) {
    // SAFETY: callers pass a handle they own and never use it again.
    let _ = unsafe { windows::Win32::Foundation::CloseHandle(windows::Win32::Foundation::HANDLE(handle)) };
}

const TH32CS_SNAPPROCESS: u32 = 0x2;
const PROCESS_SET_QUOTA: u32 = 0x0100;
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
const TRIM_ACCESS: u32 = PROCESS_SET_QUOTA | PROCESS_QUERY_LIMITED_INFORMATION;

fn to_megabytes(bytes: usize) -> u64 {
    (bytes as u64) / (1024 * 1024)
}

/// Private bytes of the process behind `handle`; `None` if the query fails.
fn private_bytes(handle: Handle) -> Option<usize> {
    let mut counters = Counters::default();
    let size = std::mem::size_of::<Counters>() as u32;
    counters.cb = size;
    // SAFETY: `handle` is a live process handle and `counters` is a correctly sized,
    // initialized PROCESS_MEMORY_COUNTERS_EX.
    let ok = unsafe { K32GetProcessMemoryInfo(handle, &mut counters, size) };
    (ok != 0).then_some(counters.private_usage)
}

/// Private bytes of this process in MB; 0 if the query fails.
pub fn app_megabytes() -> u64 {
    // SAFETY: the pseudo-handle from GetCurrentProcess is always valid.
    to_megabytes(private_bytes(unsafe { GetCurrentProcess() }).unwrap_or(0))
}

/// Private MB of this process plus every process it started, WebView2 included.
/// Processes that cannot be read are skipped; if the process list fails, only this process counts.
pub fn tree_megabytes() -> u64 {
    // SAFETY: plain Win32 queries with no pointers kept past the call.
    let own = unsafe { GetCurrentProcessId() };
    let pids = descendants(own, &process_parents());
    let children: usize = pids.iter().filter_map(|pid| private_bytes_of(*pid)).sum();
    let own_bytes = private_bytes(unsafe { GetCurrentProcess() }).unwrap_or(0);
    to_megabytes(own_bytes.saturating_add(children))
}

/// Refreshes the cached tree sample and returns it (called from the ticker thread).
pub fn refresh_tree_megabytes() -> u64 {
    let mb = tree_megabytes();
    CACHED_TREE_MB.store(mb, Ordering::Relaxed);
    mb
}

/// Last sampled tree size in MB; cheap to read on the event loop.
pub fn cached_tree_megabytes() -> u64 {
    CACHED_TREE_MB.load(Ordering::Relaxed)
}

/// Asks Windows to trim the working set of the process behind `handle`.
fn trim_handle(handle: Handle) -> bool {
    if handle.is_null() {
        return false;
    }
    // SAFETY: `handle` is a live process handle (or current process pseudo-handle) with
    // PROCESS_SET_QUOTA | PROCESS_QUERY_LIMITED_INFORMATION. `-1isize as usize` asks the OS
    // to remove as many pages as possible from the working set.
    unsafe {
        SetProcessWorkingSetSize(handle, -1isize as usize, -1isize as usize) != 0
            || K32EmptyWorkingSet(handle) != 0
    }
}

fn trim_process(pid: u32) -> bool {
    // SAFETY: the handle is checked for null and closed before returning.
    unsafe {
        let handle = OpenProcess(TRIM_ACCESS, 0, pid);
        if handle.is_null() {
            return false;
        }
        let trimmed = trim_handle(handle);
        close(handle);
        trimmed
    }
}

/// Trims the working set of this process and every descendant process (such as WebView2
/// browser and renderer processes), returning how many processes were trimmed cleanly.
pub fn trim_tree_working_set() -> usize {
    // SAFETY: plain Win32 queries/trims on this process and its live descendants.
    let own = unsafe { GetCurrentProcessId() };
    let mut trimmed = usize::from(trim_handle(unsafe { GetCurrentProcess() }));
    for pid in descendants(own, &process_parents()) {
        if trim_process(pid) {
            trimmed += 1;
        }
    }
    trimmed
}

fn private_bytes_of(pid: u32) -> Option<usize> {
    // SAFETY: the handle is checked for null and closed before returning.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return None;
        }
        let bytes = private_bytes(handle);
        close(handle);
        bytes
    }
}

/// `(pid, parent pid)` of every running process; empty if the snapshot fails.
fn process_parents() -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    // SAFETY: `entry` is initialized with its size as the API requires; the snapshot handle is
    // checked against INVALID_HANDLE_VALUE and closed.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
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
        close(snapshot);
    }
    out
}

/// Pids of every process below `root` in the `(pid, parent)` list, children and deeper.
/// A reused parent pid can make the list loop; each pid is visited once.
fn descendants(root: u32, procs: &[(u32, u32)]) -> Vec<u32> {
    let mut found: Vec<u32> = Vec::new();
    let mut queue = vec![root];
    while let Some(parent) = queue.pop() {
        for &(pid, p) in procs {
            if p == parent && pid != root && !found.contains(&pid) {
                found.push(pid);
                queue.push(pid);
            }
        }
    }
    found
}

/// Abstracts memory reading so ceiling checks can be tested deterministically.
pub trait MemoryReporter {
    fn current_mb(&self) -> u64;
}

/// Warning emitted once per Servo tab when memory exceeds the configured ceiling.
/// Never switches engines automatically.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CeilingWarning {
    pub tab_id: u32,
    pub current_mb: u64,
    pub ceiling_mb: u64,
}

#[derive(Debug, Default)]
pub struct CeilingMonitor {
    ceiling_mb: u64,
    warned: std::collections::HashSet<u32>,
}

impl CeilingMonitor {
    pub fn new(ceiling_mb: u64) -> Self {
        Self { ceiling_mb, warned: std::collections::HashSet::new() }
    }

    pub fn check(&mut self, tab_id: u32, is_servo: bool, reporter: &dyn MemoryReporter) -> Option<CeilingWarning> {
        if !is_servo {
            return None;
        }
        let current_mb = reporter.current_mb();
        if current_mb <= self.ceiling_mb {
            return None;
        }
        self.warned
            .insert(tab_id)
            .then_some(CeilingWarning { tab_id, current_mb, ceiling_mb: self.ceiling_mb })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_bytes_to_megabytes() {
        assert_eq!(to_megabytes(0), 0);
        assert_eq!(to_megabytes(480 * 1024 * 1024 + 5), 480);
    }

    struct FakeReporter(u64);
    impl MemoryReporter for FakeReporter {
        fn current_mb(&self) -> u64 {
            self.0
        }
    }

    #[test]
    fn ceiling_warning_fires_once_per_servo_tab_above_ceiling() {
        let mut mon = CeilingMonitor::new(1024);
        assert_eq!(mon.check(1, true, &FakeReporter(900)), None);
        assert_eq!(mon.check(1, false, &FakeReporter(1500)), None);
        assert_eq!(
            mon.check(1, true, &FakeReporter(1500)),
            Some(CeilingWarning { tab_id: 1, current_mb: 1500, ceiling_mb: 1024 })
        );
        assert_eq!(mon.check(1, true, &FakeReporter(1600)), None);
    }

    #[test]
    fn reports_something_for_this_process() {
        assert!(app_megabytes() > 0);
    }

    #[test]
    fn the_tree_is_at_least_this_process() {
        assert!(tree_megabytes() >= app_megabytes());
    }

    #[test]
    fn descendants_follow_children_and_grandchildren_only() {
        // 10 is the root; 20 and 21 are its children; 30 is a child of 20; 40 is unrelated.
        let procs = [(10, 1), (20, 10), (21, 10), (30, 20), (40, 1), (50, 40)];
        let mut got = descendants(10, &procs);
        got.sort_unstable();
        assert_eq!(got, vec![20, 21, 30]);
    }

    #[test]
    fn descendants_survive_loops_and_a_root_that_is_its_own_descendant() {
        let procs = [(10, 20), (20, 10), (30, 30)];
        assert_eq!(descendants(10, &procs), vec![20]);
        assert!(descendants(99, &procs).is_empty());
    }

    #[test]
    fn trim_handle_rejects_null_handle() {
        assert!(!trim_handle(std::ptr::null_mut()));
    }

    #[test]
    fn trim_access_mask_includes_quota_and_limited_query() {
        assert_eq!(TRIM_ACCESS, 0x0100 | 0x1000);
    }

    #[test]
    fn trim_tree_working_set_trims_at_least_this_process() {
        assert!(trim_tree_working_set() >= 1);
    }
}
