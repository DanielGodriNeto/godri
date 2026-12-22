//! Private memory of this process and of the processes it started (the WebView2
//! browser and its renderers), read through the Win32 process API.

use std::collections::HashMap;
use std::ffi::c_void;
use std::process::Child;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use servo::profile_traits::mem::MemoryReportResult;

/// Minimum gap between Servo memory reports while the policy asks for them.
pub const SAMPLE_INTERVAL: Duration = Duration::from_secs(5);
/// Share of the memory ceiling above which hidden Servo tabs keep being sampled.
pub const CEILING_TRIGGER_PERCENT: u64 = 70;

type Handle = *mut c_void;

/// Last tree sample taken off the event loop by the ticker thread.
static CACHED_TREE_MB: AtomicU64 = AtomicU64::new(0);

/// Last tree sample for the status bar only. Hibernation must not read it: showing a number
/// never unloads tabs.
static DISPLAY_TREE_MB: AtomicU64 = AtomicU64::new(0);

/// Shortest time between two display samples, so a page that keeps retitling itself cannot
/// keep the process list being walked.
const MIN_SAMPLE_GAP: Duration = Duration::from_secs(2);

/// Processes of other profiles this one started; their trees are not this profile's memory.
/// The handles stay open for the life of the app, so Windows cannot give their pids to anyone else.
static OTHER_PROFILES: Mutex<Vec<Child>> = Mutex::new(Vec::new());

/// Leaves `child` and everything below it out of the tree samples.
pub fn exclude_from_tree(child: Child) {
    OTHER_PROFILES.lock().unwrap_or_else(PoisonError::into_inner).push(child);
}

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
    bytes_to_megabytes(bytes as u64)
}

fn bytes_to_megabytes(bytes: u64) -> u64 {
    bytes / (1024 * 1024)
}

/// MB per open tab from a Servo memory report, matched by the `url(...)` path prefix
/// Servo puts on document and layout reports. Process-wide reports (WebRender, network
/// caches, shared JS heap) and reports for URLs no tab owns are left out. URLs are only
/// compared, never returned or stored.
pub fn tab_megabytes(report: &MemoryReportResult, tabs: &[(u32, &str)]) -> HashMap<u32, u64> {
    tab_bytes(report, tabs).into_iter().map(|(id, b)| (id, bytes_to_megabytes(b))).collect()
}

fn tab_bytes(report: &MemoryReportResult, tabs: &[(u32, &str)]) -> HashMap<u32, u64> {
    let mut prefixes: HashMap<String, u32> = HashMap::with_capacity(tabs.len());
    for &(id, url) in tabs {
        if !url.is_empty() {
            prefixes.insert(format!("url({url})"), id);
        }
    }
    let mut bytes: HashMap<u32, u64> = HashMap::new();
    for process in &report.results {
        for entry in &process.reports {
            let Some(prefix) = entry.path.first() else { continue };
            let Some(&id) = prefixes.get(prefix.as_str()) else { continue };
            let slot = bytes.entry(id).or_insert(0);
            *slot = slot.saturating_add(entry.size as u64);
        }
    }
    bytes
}

/// Last Servo memory sample per tab id, in bytes. Only numbers and tab ids are kept.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct MemoryReporter {
    bytes: HashMap<u32, u64>,
}

impl MemoryReporter {
    /// Replaces the stored sample with a fresh report for the currently open tabs.
    pub fn apply_report(&mut self, report: &MemoryReportResult, tabs: &[(u32, &str)]) {
        self.bytes = tab_bytes(report, tabs);
    }

    /// Last sampled memory of `tab_id` in MB; `None` when no report named it.
    pub fn tab_megabytes(&self, tab_id: u32) -> Option<u64> {
        self.bytes.get(&tab_id).map(|&bytes| bytes_to_megabytes(bytes))
    }

    /// Sum of the last samples in MB, for the ceiling trigger.
    pub fn sum_megabytes(&self) -> u64 {
        bytes_to_megabytes(self.bytes.values().fold(0u64, |sum, &b| sum.saturating_add(b)))
    }

    pub fn forget(&mut self, tab_id: u32) {
        self.bytes.remove(&tab_id);
    }
}

/// True when `sum_mb` is strictly above `ceiling_mb` at `CEILING_TRIGGER_PERCENT`.
pub fn over_ceiling(sum_mb: u64, ceiling_mb: u64) -> bool {
    ceiling_mb > 0 && sum_mb.saturating_mul(100) > ceiling_mb.saturating_mul(CEILING_TRIGGER_PERCENT)
}

/// Sampling policy: at most one report every `SAMPLE_INTERVAL`, and only while a Servo tab
/// is visible or the last samples are above 70% of the memory ceiling.
pub fn should_sample(now: Instant, last: Option<Instant>, visible: bool, sum_mb: u64, ceiling_mb: u64) -> bool {
    let interval_elapsed = last.is_none_or(|at| now.saturating_duration_since(at) >= SAMPLE_INTERVAL);
    interval_elapsed && (visible || over_ceiling(sum_mb, ceiling_mb))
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

/// Pids below `root`, without the `excluded` processes and what they started.
fn tree_below(root: u32, procs: &[(u32, u32)], excluded: &[u32]) -> Vec<u32> {
    let kept: Vec<(u32, u32)> = procs.iter().copied().filter(|(pid, _)| !excluded.contains(pid)).collect();
    descendants(root, &kept)
}

/// The processes counted as this profile's children.
fn tree_pids() -> Vec<u32> {
    let excluded: Vec<u32> = OTHER_PROFILES.lock().unwrap_or_else(PoisonError::into_inner).iter().map(Child::id).collect();
    // SAFETY: a plain Win32 query with no arguments.
    let own = unsafe { GetCurrentProcessId() };
    tree_below(own, &process_parents(), &excluded)
}

/// Private MB of this process plus every process it started, WebView2 included.
/// Processes that cannot be read are skipped; if the process list fails, only this process counts.
pub fn tree_megabytes() -> u64 {
    let pids = tree_pids();
    let children: usize = pids.iter().filter_map(|pid| private_bytes_of(*pid)).sum();
    // SAFETY: the pseudo-handle from GetCurrentProcess is always valid.
    let own_bytes = private_bytes(unsafe { GetCurrentProcess() }).unwrap_or(0);
    to_megabytes(own_bytes.saturating_add(children))
}

/// Refreshes the cached tree sample and returns it. Runs on the worker thread, never on the UI thread.
pub fn refresh_tree_megabytes() -> u64 {
    let mb = tree_megabytes();
    CACHED_TREE_MB.store(mb, Ordering::Relaxed);
    mb
}

/// Coalesces tree-sample requests: at most one worker runs, and requests that arrive while it
/// runs collapse into one more sample. No timer is involved; an idle gate does nothing.
#[derive(Debug)]
pub struct RefreshGate {
    running: AtomicBool,
    pending: AtomicBool,
}

impl RefreshGate {
    pub const fn new() -> Self {
        Self { running: AtomicBool::new(false), pending: AtomicBool::new(false) }
    }

    /// Records a request. True when the caller must start a worker; false when one already runs.
    pub fn request(&self) -> bool {
        // SeqCst here and in `release`: with weaker orderings each side can miss the other's
        // store, and the last request is left with no worker.
        self.pending.store(true, Ordering::SeqCst);
        !self.running.swap(true, Ordering::SeqCst)
    }

    /// Worker: consumes a pending request. False when none is waiting.
    pub fn take_pending(&self) -> bool {
        self.pending.swap(false, Ordering::AcqRel)
    }

    /// Worker: gives up the slot. True when a request arrived meanwhile and the worker must go on
    /// (it re-claims the slot); false when the worker must stop.
    pub fn release(&self) -> bool {
        self.running.store(false, Ordering::SeqCst);
        self.pending.load(Ordering::SeqCst) && !self.running.swap(true, Ordering::SeqCst)
    }

    /// Frees the slot after a worker could not start.
    pub fn abort(&self) {
        self.running.store(false, Ordering::Release);
    }
}

/// Worker loop: one sample per consumed request, until no request is left. The worker keeps the
/// slot for `min_gap` after each sample, so requests made meanwhile collapse into the next one.
pub fn run_refresh_worker(gate: &RefreshGate, min_gap: Duration, mut sample: impl FnMut() -> u64) {
    /// Frees the slot if `sample` panics, so later requests can start a worker again.
    struct Slot<'a>(&'a RefreshGate);
    impl Drop for Slot<'_> {
        fn drop(&mut self) {
            if std::thread::panicking() {
                self.0.abort();
            }
        }
    }
    let _slot = Slot(gate);
    loop {
        while gate.take_pending() {
            sample();
            std::thread::sleep(min_gap);
        }
        if !gate.release() {
            return;
        }
    }
}

static REFRESH_GATE: RefreshGate = RefreshGate::new();

/// Asks for a fresh tree sample without blocking the caller (a tab or navigation event).
/// `done` receives each new sample on the worker thread. A request made while a worker runs is served
/// by that worker and its `done`, so every caller must pass an equivalent one.
/// Returns false when the worker could not start; the request then stays pending for the next one.
pub fn request_tree_refresh(done: impl Fn(u64) + Send + 'static) -> bool {
    if !REFRESH_GATE.request() {
        return true;
    }
    let spawned = std::thread::Builder::new()
        .name("godri-memory".into())
        .spawn(move || {
            run_refresh_worker(&REFRESH_GATE, MIN_SAMPLE_GAP, || {
                let mb = tree_megabytes();
                DISPLAY_TREE_MB.store(mb, Ordering::Relaxed);
                done(mb);
                mb
            })
        });
    if spawned.is_err() {
        REFRESH_GATE.abort();
        return false;
    }
    true
}

/// Last sampled tree size in MB; cheap to read on the event loop.
pub fn cached_tree_megabytes() -> u64 {
    CACHED_TREE_MB.load(Ordering::Relaxed)
}

/// Last number sampled for the status bar in MB; 0 before the first sample.
pub fn display_tree_megabytes() -> u64 {
    DISPLAY_TREE_MB.load(Ordering::Relaxed)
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

/// Trims the working set of this process and every process of this profile below it (such as
/// WebView2 browser and renderer processes), returning how many processes were trimmed cleanly.
pub fn trim_tree_working_set() -> usize {
    // SAFETY: the pseudo-handle from GetCurrentProcess is always valid.
    usize::from(trim_handle(unsafe { GetCurrentProcess() })) + trim_children(trim_process)
}

/// Runs `trim` on each child process and returns how many it trimmed.
fn trim_children(trim: impl Fn(u32) -> bool) -> usize {
    tree_pids().into_iter().filter(|&pid| trim(pid)).count()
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
pub trait CeilingReporter {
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

    pub fn check(&mut self, tab_id: u32, is_servo: bool, reporter: &dyn CeilingReporter) -> Option<CeilingWarning> {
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
    impl CeilingReporter for FakeReporter {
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
    fn idle_gate_starts_no_worker_and_takes_nothing() {
        let gate = RefreshGate::new();
        assert!(!gate.take_pending(), "no request, no sample");
        assert!(!gate.release(), "idle release stops at once");
    }

    #[test]
    fn requests_while_a_worker_runs_coalesce_into_one_start() {
        let gate = RefreshGate::new();
        assert!(gate.request(), "first request starts the worker");
        assert!(!gate.request(), "second request does not start another");
        assert!(!gate.request(), "third request does not start another");
    }

    #[test]
    fn a_burst_of_events_costs_one_sample_plus_one_for_the_burst() {
        let gate = RefreshGate::new();
        let cache = AtomicU64::new(0);
        let mut next = 0u64;
        assert!(gate.request());
        let mut calls = 0u32;
        run_refresh_worker(&gate, Duration::ZERO, || {
            calls += 1;
            next += 1;
            if calls == 1 {
                // Events arrive while the first sample runs.
                for _ in 0..50 {
                    gate.request();
                }
            }
            cache.store(next, Ordering::Relaxed);
            next
        });
        assert_eq!(calls, 2, "50 events during a sample = one more sample");
        assert_eq!(cache.load(Ordering::Relaxed), 2);
        assert!(!gate.take_pending(), "nothing pending after the worker stops");
    }

    #[test]
    fn after_an_event_the_cached_value_changes() {
        let gate = RefreshGate::new();
        let cache = AtomicU64::new(0);
        assert_eq!(cache.load(Ordering::Relaxed), 0);
        assert!(gate.request());
        run_refresh_worker(&gate, Duration::ZERO, || {
            cache.store(480, Ordering::Relaxed);
            480
        });
        assert_eq!(cache.load(Ordering::Relaxed), 480);
    }

    #[test]
    fn a_stopped_worker_leaves_the_gate_ready_for_the_next_event() {
        let gate = RefreshGate::new();
        assert!(gate.request());
        run_refresh_worker(&gate, Duration::ZERO, || 1);
        assert!(gate.request(), "after the worker stops, the next event starts a new one");
        run_refresh_worker(&gate, Duration::ZERO, || 2);
    }

    #[test]
    fn a_panicking_sample_frees_the_slot_for_the_next_request() {
        let gate = RefreshGate::new();
        assert!(gate.request());
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            run_refresh_worker(&gate, Duration::ZERO, || panic!("sample failed"));
        }));
        assert!(outcome.is_err(), "the panic reaches the caller");
        assert!(gate.request(), "after a panic a new request starts a worker");
    }

    #[test]
    fn abort_frees_the_slot_when_the_thread_cannot_start() {
        let gate = RefreshGate::new();
        assert!(gate.request());
        gate.abort();
        assert!(gate.request(), "slot is free again");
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

    const REPORT_FIXTURE: &str = include_str!("memory/fixtures/servo-memory-report.json");

    fn fixture_report() -> servo::profile_traits::mem::MemoryReportResult {
        serde_json::from_str(REPORT_FIXTURE).expect("fixture report parses")
    }

    #[test]
    fn parses_sample_report_into_megabytes_per_tab_and_drops_urls() {
        let report = fixture_report();
        let tabs = [(1u32, "https://a.example/"), (2u32, "https://b.example/"), (3u32, "https://c.example/")];
        let got = tab_megabytes(&report, &tabs);
        assert_eq!(got.get(&1).copied(), Some(15));
        assert_eq!(got.get(&2).copied(), Some(6));
        assert_eq!(got.get(&3).copied(), None);

        let mut reporter = MemoryReporter::default();
        reporter.apply_report(&report, &tabs);
        assert_eq!(reporter.tab_megabytes(1), Some(15));
        assert_eq!(reporter.tab_megabytes(2), Some(6));
        assert_eq!(reporter.tab_megabytes(3), None);
        let kept = format!("{reporter:?}");
        assert!(!kept.contains("example"), "stored state must not keep URLs: {kept}");
    }

    #[test]
    fn a_tab_without_a_report_is_unavailable() {
        let mut reporter = MemoryReporter::default();
        assert_eq!(reporter.tab_megabytes(1), None);
        reporter.apply_report(&fixture_report(), &[(1, "https://a.example/")]);
        assert_eq!(reporter.tab_megabytes(1), Some(15));
        assert_eq!(reporter.tab_megabytes(9), None);

        let empty: servo::profile_traits::mem::MemoryReportResult = serde_json::from_str(r#"{"results":[]}"#).unwrap();
        reporter.apply_report(&empty, &[(1, "https://a.example/")]);
        assert_eq!(reporter.tab_megabytes(1), None, "new report without this tab leaves it unavailable");
    }

    #[test]
    fn sampling_waits_five_seconds_and_needs_visibility_or_ceiling_pressure() {
        let t0 = Instant::now();
        assert!(should_sample(t0, None, true, 0, 0), "first sample with a visible tab");
        assert!(!should_sample(t0 + Duration::from_millis(4999), Some(t0), true, 0, 0));
        assert!(should_sample(t0 + Duration::from_secs(5), Some(t0), true, 0, 0));
        assert!(!should_sample(t0 + Duration::from_secs(5), Some(t0), false, 0, 0));
        assert!(!should_sample(t0 + Duration::from_secs(5), Some(t0), false, 1400, 2048));
        assert!(should_sample(t0 + Duration::from_secs(5), Some(t0), false, 1435, 2048));
        assert!(!should_sample(t0 + Duration::from_secs(5), Some(t0), false, 700, 1000), "exactly 70% does not trigger");
        assert!(should_sample(t0 + Duration::from_secs(5), Some(t0), false, 701, 1000));
        assert!(!should_sample(t0 + Duration::from_secs(5), Some(t0), false, 9000, 0), "no ceiling never samples hidden tabs");
    }

    #[test]
    fn parsing_cost_stays_below_one_percent_of_five_second_sampling() {
        let report = fixture_report();
        let tabs = [(1u32, "https://a.example/"), (2u32, "https://b.example/")];
        let runs = 200u32;
        let start = Instant::now();
        for _ in 0..runs {
            std::hint::black_box(tab_megabytes(&report, &tabs));
        }
        let per_sample = start.elapsed().as_secs_f64() / f64::from(runs);
        eprintln!("servo memory report parse: {:.3} ms/sample", per_sample * 1000.0);
        assert!(per_sample < SAMPLE_INTERVAL.as_secs_f64() * 0.01, "parse cost must stay below 1% of the 5 s interval");
    }

    #[test]
    fn a_requested_sample_runs_off_the_calling_thread_and_reports_back() {
        let (send, receive) = std::sync::mpsc::channel();
        assert!(request_tree_refresh(move |mb| {
            let _ = send.send((std::thread::current().id(), mb));
        }));
        let (worker, mb) = receive.recv_timeout(Duration::from_secs(10)).expect("a sample");
        assert_ne!(worker, std::thread::current().id());
        assert!(mb > 0, "the tree holds at least this process");
        assert_eq!(cached_tree_megabytes(), 0, "the display sample must not reach the hibernation ceiling");
        assert!(display_tree_megabytes() > 0);
    }

    #[test]
    fn a_request_during_a_sample_is_served_after_the_minimum_gap() {
        let gate = RefreshGate::new();
        let gap = Duration::from_millis(60);
        let mut at = Vec::new();
        assert!(gate.request());
        run_refresh_worker(&gate, gap, || {
            at.push(Instant::now());
            if at.len() == 1 {
                assert!(!gate.request());
            }
            0
        });
        assert_eq!(at.len(), 2, "the last request is not lost");
        assert!(at[1] - at[0] >= gap);
    }

    #[test]
    fn the_worker_keeps_the_slot_for_the_gap_after_its_last_sample() {
        let gate = RefreshGate::new();
        let gap = Duration::from_millis(500);
        let (send, receive) = std::sync::mpsc::channel();
        assert!(gate.request());
        std::thread::scope(|scope| {
            scope.spawn(|| {
                run_refresh_worker(&gate, gap, || {
                    let _ = send.send(Instant::now());
                    0
                })
            });
            let first = receive.recv_timeout(Duration::from_secs(10)).expect("first sample");
            std::thread::sleep(Duration::from_millis(20));
            let starts_worker = gate.request();
            assert!(!starts_worker, "a title change right after a sample must not sample at once");
            let second = receive.recv_timeout(Duration::from_secs(10)).expect("second sample");
            assert!(second - first >= gap);
        });
    }

    #[test]
    fn an_excluded_process_takes_its_whole_subtree_out() {
        let procs = [(2, 1), (3, 2), (4, 1)];
        assert_eq!(tree_below(1, &procs, &[2]), vec![4]);
    }

    /// A hidden child that lives until its input pipe is dropped.
    fn stand_in() -> (std::process::Child, std::process::ChildStdin) {
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut child = Command::new("cmd")
            .args(["/d", "/c", "pause"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .expect("stand-in child");
        let input = child.stdin.take().expect("piped input");
        (child, input)
    }

    #[test]
    fn a_spawned_profile_process_stays_out_of_the_tree() {
        let (child, _input) = stand_in();
        let pid = child.id();
        assert!(tree_pids().contains(&pid));
        exclude_from_tree(child);
        assert!(!tree_pids().contains(&pid));
    }

    #[test]
    fn trimming_reaches_own_children_but_not_another_profiles() {
        let (own_child, _own_input) = stand_in();
        let (other, _other_input) = stand_in();
        let (kept, left_out) = (own_child.id(), other.id());
        exclude_from_tree(other);
        let asked = std::cell::RefCell::new(Vec::new());
        // The fake trimmer only records pids, so no process is touched.
        trim_children(|pid| {
            asked.borrow_mut().push(pid);
            true
        });
        let asked = asked.into_inner();
        assert!(asked.contains(&kept));
        assert!(!asked.contains(&left_out));
    }

    #[test]
    fn a_request_racing_the_worker_release_is_never_lost() {
        const ROUNDS: usize = 200_000;
        let gate = RefreshGate::new();
        let (go, done) = (std::sync::atomic::AtomicUsize::new(0), std::sync::atomic::AtomicUsize::new(0));
        let starts_worker = AtomicBool::new(false);
        let wait = |flag: &std::sync::atomic::AtomicUsize, round: usize| {
            while flag.load(Ordering::Acquire) < round {
                std::hint::spin_loop();
            }
        };
        let mut lost = 0;
        std::thread::scope(|scope| {
            scope.spawn(|| {
                for round in 1..=ROUNDS {
                    wait(&go, round);
                    starts_worker.store(gate.request(), Ordering::Release);
                    done.store(round, Ordering::Release);
                }
            });
            for round in 1..=ROUNDS {
                // A worker holds the slot and has nothing left to do.
                gate.request();
                gate.take_pending();
                go.store(round, Ordering::Release);
                let goes_on = gate.release();
                wait(&done, round);
                if !goes_on && !starts_worker.load(Ordering::Acquire) {
                    lost += 1;
                }
                gate.take_pending();
                gate.abort();
            }
        });
        assert_eq!(lost, 0, "requests left with no worker to serve them");
    }
}
