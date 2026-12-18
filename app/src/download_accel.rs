//! Automatic parallel segmented downloader with adaptive connection scaling, work-stealing
//! and persistent resume state. Built only on WinHTTP, std and serde.
//!
//! The segmentation, ramp-up and connection-limit backoff patterns are inspired by Prism
//! Download Manager (`https://github.com/FortoGraphy/prism-download-manager`), especially
//! `crates/prism-engine/src/segmented/supervisor.rs` and
//! `crates/prism-core/src/manager/jobs.rs`.
//!
//! Prism Download Manager is Copyright (c) 2026 Jan Sechovec and Prism contributors and is
//! licensed under the MIT License:
//!
//! Permission is hereby granted, free of charge, to any person obtaining a copy of this software
//! and associated documentation files (the "Software"), to deal in the Software without
//! restriction, including without limitation the rights to use, copy, modify, merge, publish,
//! distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the
//! Software is furnished to do so, subject to the following conditions:
//!
//! The above copyright notice and this permission notice shall be included in all copies or
//! substantial portions of the Software.
//!
//! THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING
//! BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND
//! NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
//! DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING
//! FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.

use std::cmp::min;
use std::fs::{File, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use url::Url;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetOption, WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_NO_PROXY, WINHTTP_DISABLE_REDIRECTS, WINHTTP_FLAG_SECURE, WINHTTP_OPTION_DISABLE_FEATURE,
    WINHTTP_QUERY_ACCEPT_RANGES, WINHTTP_QUERY_CONTENT_LENGTH, WINHTTP_QUERY_CONTENT_RANGE, WINHTTP_QUERY_ETAG, WINHTTP_QUERY_FLAG_NUMBER,
    WINHTTP_QUERY_LAST_MODIFIED, WINHTTP_QUERY_LOCATION, WINHTTP_QUERY_STATUS_CODE,
};

/// Connections a parallel download starts with; scaling grows from here when throughput improves.
pub const INITIAL_CONNECTIONS: usize = 6;
/// Hard safety ceiling. Adaptive scaling may pass the old 32-connection cap on large files.
pub const MAX_CONNECTIONS: usize = 128;
/// Files smaller than this always use one plain GET, even when the server supports ranges.
pub const MIN_PARALLEL: u64 = 1024 * 1024;
/// A worker only steals half of a segment when the victim still has more than this left.
pub const STEAL_THRESHOLD: u64 = 256 * 1024;
/// Never open more connections than there are meaningful bytes left to split between them.
const MIN_BYTES_PER_CONNECTION: u64 = 256 * 1024;
/// How often the supervisor compares aggregate throughput and adjusts the connection count.
const SAMPLE_INTERVAL: Duration = Duration::from_millis(120);
/// Throughput must improve by at least this percentage after opening more connections, or the
/// scaler rolls back and stabilizes.
const GAIN_PERCENT: f64 = 125.0;
/// Consecutive improved samples needed before keeping a connection increase (filters noise).
const GAIN_CONFIRMATIONS: u32 = 2;
/// Consecutive samples without improvement that mark a plateau and trigger rollback.
const PLATEAU_MISSES: u32 = 3;
const REFUSAL_BACKOFF_BASE: Duration = Duration::from_millis(50);
const REFUSAL_BACKOFF_MAX: Duration = Duration::from_secs(2);
const MAX_REFUSALS_WITHOUT_PROGRESS: u32 = 10;
const INITIAL_SEGMENTS: u64 = 4;
const CHUNK: usize = 64 * 1024;
/// Periodic resume-state cadence: save after this many freshly downloaded bytes...
const SAVE_EVERY: u64 = 16 * 1024 * 1024;
/// ...or this much time, whichever comes first. Failures and exits always save.
const SAVE_INTERVAL: Duration = Duration::from_secs(5);
const MAX_REDIRECTS: usize = 5;
const TIMEOUT_MS: i32 = 30_000;

#[derive(Debug)]
pub enum Error {
    BadUrl,
    Io,
    Network,
    Status(u32),
    TooManyRedirects,
    Downgrade,
    RangeIgnored,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::BadUrl => write!(f, "invalid url"),
            Error::Io => write!(f, "disk error"),
            Error::Network => write!(f, "network error"),
            Error::Status(code) => write!(f, "http status {code}"),
            Error::TooManyRedirects => write!(f, "too many redirects"),
            Error::Downgrade => write!(f, "https downgrade refused"),
            Error::RangeIgnored => write!(f, "server ignored range"),
        }
    }
}

impl std::error::Error for Error {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub bytes: u64,
    /// True when a valid `<dest>.godri-dl.json` was continued instead of restarting.
    pub resumed: bool,
    pub parallel: bool,
    pub connections: usize,
    pub steals: usize,
    /// Highest number of simultaneous connections used during the download.
    pub peak_connections: usize,
}

/// Decides how many concurrent connections to use. Starts moderate, grows while the file is
/// large enough and each increase has produced a real aggregate throughput gain, and rolls back
/// (then stabilizes) on a plateau or when the server refuses extra connections (429/503).
#[derive(Debug)]
struct AdaptiveScaler {
    target: usize,
    best_rate: f64,
    pending_from: Option<usize>,
    gain_samples: u32,
    miss_samples: u32,
    plateaued: bool,
    learned_limit: Option<usize>,
}

impl AdaptiveScaler {
    fn new(initial: usize) -> Self {
        Self {
            target: initial.clamp(1, MAX_CONNECTIONS),
            best_rate: 0.0,
            pending_from: None,
            gain_samples: 0,
            miss_samples: 0,
            plateaued: false,
            learned_limit: None,
        }
    }

    fn target(&self) -> usize {
        self.target
    }

    fn cap(&self, remaining: u64) -> usize {
        let by_size = ((remaining / MIN_BYTES_PER_CONNECTION).max(1) as usize).min(MAX_CONNECTIONS);
        by_size.min(self.learned_limit.unwrap_or(usize::MAX)).max(1)
    }

    /// Feeds one sample window and returns the new target.
    fn sample(&mut self, bytes: u64, elapsed: Duration, remaining: u64) -> usize {
        if bytes == 0 {
            return self.target;
        }
        let rate = bytes as f64 / elapsed.as_secs_f64().max(0.001);
        let cap = self.cap(remaining);
        if self.target > cap {
            self.target = cap;
            if self.pending_from.is_some_and(|old| old >= self.target) {
                self.pending_from = None;
            }
        }
        if let Some(old) = self.pending_from {
            let gained = self.best_rate > 0.0 && rate >= self.best_rate * (GAIN_PERCENT / 100.0);
            if gained {
                self.gain_samples += 1;
                self.miss_samples = 0;
                if self.gain_samples < GAIN_CONFIRMATIONS {
                    return self.target;
                }
                self.best_rate = rate.max(self.best_rate);
                self.pending_from = None;
                self.gain_samples = 0;
            } else {
                self.miss_samples += 1;
                if self.miss_samples < PLATEAU_MISSES {
                    return self.target;
                }
                self.target = old.min(cap).max(1);
                self.pending_from = None;
                self.gain_samples = 0;
                self.miss_samples = 0;
                self.plateaued = true;
                self.best_rate = self.best_rate.max(rate);
                return self.target;
            }
        }
        if self.plateaued {
            self.target = self.target.min(cap).max(1);
            return self.target;
        }
        self.best_rate = self.best_rate.max(rate);
        if rate > 0.0 && self.target < cap {
            let next = self.target.saturating_mul(2).max(self.target + 2).min(cap);
            if next > self.target {
                self.pending_from = Some(self.target);
                self.target = next;
            }
        }
        self.target
    }

    /// The server refused an extra connection (429/503): fall back to the connections that were
    /// working and stop growing for this download.
    fn refused(&mut self, connected: usize) -> usize {
        let working = connected.max(1);
        let limit = working.min(self.target.max(1));
        self.learned_limit = Some(self.learned_limit.map_or(limit, |l| l.min(limit)).max(1));
        self.target = self.target.min(limit).max(1);
        self.pending_from = None;
        self.gain_samples = 0;
        self.miss_samples = 0;
        self.plateaued = true;
        self.target
    }

    #[cfg(test)]
    fn plateaued(&self) -> bool {
        self.plateaued
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct DlState {
    url: String,
    size: u64,
    etag: Option<String>,
    last_modified: Option<String>,
    #[serde(default)]
    completed: Vec<(u64, u64)>,
}

/// Handle that closes itself on drop.
struct Handle(*mut std::ffi::c_void);

impl Handle {
    fn open(raw: *mut std::ffi::c_void) -> Result<Self, Error> {
        if raw.is_null() { Err(Error::Network) } else { Ok(Self(raw)) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: handle came from WinHTTP and is closed exactly once here.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

struct Resp {
    req: Handle,
    _conn: Handle,
    _session: Handle,
    status: u32,
}

fn status_of(req: &Handle) -> Result<u32, Error> {
    let (mut status, mut size) = (0u32, 4u32);
    // SAFETY: `status` is 4 writable bytes.
    unsafe {
        WinHttpQueryHeaders(req.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some(std::ptr::from_mut(&mut status).cast()), &mut size, std::ptr::null_mut())
    }
    .map_err(|_| Error::Network)?;
    Ok(status)
}

fn header(req: &Handle, level: u32) -> Option<String> {
    let mut size = 0u32;
    // SAFETY: asks for the required buffer size first.
    let _ = unsafe { WinHttpQueryHeaders(req.0, level, PCWSTR::null(), None, &mut size, std::ptr::null_mut()) };
    if size == 0 {
        return None;
    }
    let mut buf = vec![0u16; (size as usize + 1) / 2 + 1];
    let mut len = (buf.len() * 2) as u32;
    // SAFETY: `buf` is `len` writable bytes.
    unsafe { WinHttpQueryHeaders(req.0, level, PCWSTR::null(), Some(buf.as_mut_ptr().cast()), &mut len, std::ptr::null_mut()) }.ok()?;
    let n = (len as usize / 2).min(buf.len());
    let text = String::from_utf16_lossy(&buf[..n]).trim().to_string();
    (!text.is_empty()).then_some(text)
}

fn is_loopback(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost") || host.parse::<std::net::IpAddr>().map(|ip| ip.is_loopback()).unwrap_or(false)
}

fn path_and_query(url: &Url) -> String {
    let mut pq = url.path().to_string();
    if pq.is_empty() {
        pq.push('/');
    }
    if let Some(q) = url.query() {
        pq.push('?');
        pq.push_str(q);
    }
    pq
}

fn connect_once(url: &Url, headers: &str) -> Result<Resp, Error> {
    let host = url.host_str().ok_or(Error::BadUrl)?;
    let https = url.scheme() == "https";
    let port = url.port_or_known_default().ok_or(Error::BadUrl)?;
    let pq = path_and_query(url);
    let wide: Vec<u16> = headers.encode_utf16().collect();
    // SAFETY: plain WinHTTP calls; every raw handle is owned by a `Handle`.
    unsafe {
        let session = if is_loopback(host) {
            Handle::open(WinHttpOpen(&HSTRING::from("Godri"), WINHTTP_ACCESS_TYPE_NO_PROXY, PCWSTR::null(), PCWSTR::null(), 0))?
        } else {
            Handle::open(crate::net_proxy::open_winhttp_session(&HSTRING::from("Godri")))?
        };
        let _ = WinHttpSetTimeouts(session.0, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS);
        let conn = Handle::open(WinHttpConnect(session.0, &HSTRING::from(host), port, 0))?;
        let flags = if https { WINHTTP_FLAG_SECURE } else { Default::default() };
        let req = Handle::open(WinHttpOpenRequest(conn.0, &HSTRING::from("GET"), &HSTRING::from(pq.as_str()), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), flags))?;
        let off = WINHTTP_DISABLE_REDIRECTS.to_ne_bytes();
        WinHttpSetOption(Some(req.0), WINHTTP_OPTION_DISABLE_FEATURE, Some(&off)).map_err(|_| Error::Network)?;
        let extra = if wide.is_empty() { None } else { Some(wide.as_slice()) };
        WinHttpSendRequest(req.0, extra, None, 0, 0, 0).map_err(|_| Error::Network)?;
        WinHttpReceiveResponse(req.0, std::ptr::null_mut()).map_err(|_| Error::Network)?;
        let status = status_of(&req)?;
        Ok(Resp { req, _conn: conn, _session: session, status })
    }
}

fn open_get(url: &Url, headers: &str) -> Result<Resp, Error> {
    let mut current = url.clone();
    for _ in 0..=MAX_REDIRECTS {
        let resp = connect_once(&current, headers)?;
        match resp.status {
            301 | 302 | 303 | 307 | 308 => {
                let location = header(&resp.req, WINHTTP_QUERY_LOCATION).ok_or(Error::BadUrl)?;
                let next = current.join(&location).map_err(|_| Error::BadUrl)?;
                if !matches!(next.scheme(), "http" | "https") {
                    return Err(Error::BadUrl);
                }
                if current.scheme() == "https" && next.scheme() != "https" {
                    return Err(Error::Downgrade);
                }
                current = next;
            }
            _ => return Ok(resp),
        }
    }
    Err(Error::TooManyRedirects)
}

fn read_chunk(req: &Handle, buf: &mut [u8]) -> Result<usize, Error> {
    let mut read = 0u32;
    // SAFETY: `buf` is writable for its whole length.
    unsafe { WinHttpReadData(req.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut read) }.map_err(|_| Error::Network)?;
    Ok(read as usize)
}

fn parse_total(value: &str) -> Option<u64> {
    let (_, total) = value.split_once('/')?;
    total.trim().parse::<u64>().ok()
}

struct Probe {
    size: Option<u64>,
    etag: Option<String>,
    last_modified: Option<String>,
    ranges: bool,
}

fn probe(url: &Url) -> Result<Probe, Error> {
    let resp = open_get(url, "Range: bytes=0-0\r\n")?;
    let etag = header(&resp.req, WINHTTP_QUERY_ETAG);
    let last_modified = header(&resp.req, WINHTTP_QUERY_LAST_MODIFIED);
    match resp.status {
        206 => {
            let total = header(&resp.req, WINHTTP_QUERY_CONTENT_RANGE).and_then(|v| parse_total(&v));
            let accept = header(&resp.req, WINHTTP_QUERY_ACCEPT_RANGES).map(|v| v.to_ascii_lowercase().contains("bytes")).unwrap_or(false);
            Ok(Probe { size: total, etag, last_modified, ranges: total.is_some() && accept })
        }
        200 => {
            let len = header(&resp.req, WINHTTP_QUERY_CONTENT_LENGTH).and_then(|v| v.trim().parse::<u64>().ok());
            Ok(Probe { size: len, etag, last_modified, ranges: false })
        }
        other => Err(Error::Status(other)),
    }
}

fn state_path(dest: &Path) -> PathBuf {
    let mut name = dest.as_os_str().to_owned();
    name.push(".godri-dl.json");
    PathBuf::from(name)
}

fn load_state(path: &Path) -> Option<DlState> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

fn write_state_file(path: &Path, state: &DlState) {
    if let Ok(json) = serde_json::to_vec(state) {
        #[cfg(test)]
        test_gate::before_write(path);
        let _ = crate::store::write_atomic(path, &json);
    }
}

fn spawn_state_writer(state_file: PathBuf) -> (Sender<DlState>, JoinHandle<()>) {
    let (tx, rx): (Sender<DlState>, Receiver<DlState>) = mpsc::channel();
    let writer = std::thread::spawn(move || {
        for state in rx {
            write_state_file(&state_file, &state);
        }
    });
    (tx, writer)
}

fn flush_state_writer(shared: &Shared, writer: JoinHandle<()>) {
    shared.queue_save();
    shared.save_tx.lock().unwrap().take();
    let _ = writer.join();
}

#[cfg(test)]
pub(crate) mod test_gate {
    use std::path::Path;
    use std::sync::{Condvar, Mutex};
    use std::time::Duration;

    struct Gate {
        needle: Option<String>,
        skip: usize,
        entered: bool,
        release: bool,
        hits: usize,
        active: usize,
        max_active: usize,
    }

    static GATE: Mutex<Gate> =
        Mutex::new(Gate { needle: None, skip: 0, entered: false, release: false, hits: 0, active: 0, max_active: 0 });
    static CV: Condvar = Condvar::new();

    pub struct GateGuard;

    impl Drop for GateGuard {
        fn drop(&mut self) {
            let mut g = GATE.lock().unwrap();
            g.release = true;
            g.needle = None;
            CV.notify_all();
        }
    }

    pub fn install(needle: &str, skip: usize) -> GateGuard {
        let mut g = GATE.lock().unwrap();
        *g = Gate { needle: Some(needle.to_string()), skip, entered: false, release: false, hits: 0, active: 0, max_active: 0 };
        CV.notify_all();
        GateGuard
    }

    pub fn wait_entered(timeout: Duration) -> bool {
        let g = GATE.lock().unwrap();
        let (g, _) = CV.wait_timeout_while(g, timeout, |g| !g.entered && g.needle.is_some()).unwrap();
        g.entered
    }

    pub fn release() {
        let mut g = GATE.lock().unwrap();
        g.release = true;
        CV.notify_all();
    }

    pub fn hits() -> usize {
        GATE.lock().unwrap().hits
    }

    pub fn max_active() -> usize {
        GATE.lock().unwrap().max_active
    }

    pub fn before_write(path: &Path) {
        let mut g = GATE.lock().unwrap();
        let hit = g.needle.as_deref().is_some_and(|n| path.to_string_lossy().contains(n));
        if !hit {
            return;
        }
        g.hits += 1;
        g.active += 1;
        g.max_active = g.max_active.max(g.active);
        if g.skip > 0 {
            g.skip -= 1;
        } else {
            g.entered = true;
            CV.notify_all();
            while !g.release {
                g = CV.wait(g).unwrap();
            }
        }
        g.active -= 1;
    }
}

fn merge_ranges(mut ranges: Vec<(u64, u64)>) -> Vec<(u64, u64)> {
    ranges.retain(|(a, b)| b > a);
    ranges.sort_unstable();
    let mut out: Vec<(u64, u64)> = Vec::new();
    for (a, b) in ranges {
        if let Some(last) = out.last_mut() {
            if a <= last.1 {
                last.1 = last.1.max(b);
                continue;
            }
        }
        out.push((a, b));
    }
    out
}

fn missing_ranges(size: u64, done: &[(u64, u64)]) -> Vec<(u64, u64)> {
    let mut out = Vec::new();
    let mut cur = 0u64;
    for &(a, b) in done {
        let a = a.min(size);
        let b = b.min(size);
        if a > cur {
            out.push((cur, a));
        }
        cur = cur.max(b);
    }
    if cur < size {
        out.push((cur, size));
    }
    out.retain(|(a, b)| b > a);
    out
}

struct Seg {
    start: u64,
    end: u64,
    pos: u64,
    owner: Option<usize>,
    done: bool,
}

fn build_segments(missing: &[(u64, u64)]) -> Vec<Seg> {
    let total: u64 = missing.iter().map(|(a, b)| b - a).sum();
    let target = (total / INITIAL_SEGMENTS).max(512 * 1024);
    let mut segs = Vec::new();
    for &(a, b) in missing {
        let mut s = a;
        while s < b {
            let e = min(s.saturating_add(target), b);
            segs.push(Seg { start: s, end: e, pos: s, owner: None, done: false });
            s = e;
        }
    }
    segs
}

fn bytes_save_due(last: u64, done: u64) -> bool {
    done.saturating_sub(last) >= SAVE_EVERY
}

fn time_save_due(elapsed: Duration) -> bool {
    elapsed >= SAVE_INTERVAL
}

struct Shared {
    orig: String,
    url: Url,
    size: u64,
    etag: Option<String>,
    last_modified: Option<String>,
    base_done: Vec<(u64, u64)>,
    dest: PathBuf,
    segs: Mutex<Vec<Seg>>,
    cv: Condvar,
    failed: AtomicBool,
    error: Mutex<Option<Error>>,
    steals: AtomicUsize,
    requests: AtomicUsize,
    progress: AtomicU64,
    last_save: AtomicU64,
    save_tx: Mutex<Option<Sender<DlState>>>,
    target: AtomicUsize,
    active: AtomicUsize,
    peak: AtomicUsize,
    connected: AtomicUsize,
    running: AtomicUsize,
    scaling: Mutex<AdaptiveScaler>,
    slot_wait: Mutex<()>,
    slot_cv: Condvar,
}

impl Shared {
    fn fail(&self, err: Error) {
        if !self.failed.swap(true, Ordering::SeqCst) {
            if let Ok(mut slot) = self.error.lock() {
                *slot = Some(err);
            }
        }
        self.cv.notify_all();
        self.slot_cv.notify_all();
    }

    fn acquire_slot(&self) -> bool {
        loop {
            if self.failed.load(Ordering::SeqCst) {
                return false;
            }
            let target = self.target.load(Ordering::SeqCst).max(1);
            let mut active = self.active.load(Ordering::SeqCst);
            loop {
                if active >= target {
                    break;
                }
                match self.active.compare_exchange(active, active + 1, Ordering::SeqCst, Ordering::SeqCst) {
                    Ok(_) => {
                        self.peak.fetch_max(active + 1, Ordering::SeqCst);
                        return true;
                    }
                    Err(now) => active = now,
                }
            }
            let guard = self.slot_wait.lock().unwrap();
            let _ = self.slot_cv.wait_timeout(guard, Duration::from_millis(20)).unwrap();
        }
    }

    fn release_slot(&self) {
        self.active.fetch_sub(1, Ordering::SeqCst);
        self.slot_cv.notify_all();
    }

    fn report_refusal(&self) {
        let connected = self.connected.load(Ordering::SeqCst);
        if let Ok(mut scaler) = self.scaling.lock() {
            let target = scaler.refused(connected);
            self.target.store(target, Ordering::SeqCst);
        }
        self.slot_cv.notify_all();
    }

    fn snapshot_state(&self) -> DlState {
        let intervals: Vec<(u64, u64, u64)> = {
            let segs = self.segs.lock().unwrap();
            segs.iter().map(|s| (s.start, s.pos, s.end)).collect()
        };
        let mut all = self.base_done.clone();
        for (start, pos, end) in intervals {
            if pos > start {
                all.push((start, pos.min(end).max(start)));
            }
        }
        DlState {
            url: self.orig.clone(),
            size: self.size,
            etag: self.etag.clone(),
            last_modified: self.last_modified.clone(),
            completed: merge_ranges(all),
        }
    }

    fn queue_save(&self) {
        let state = self.snapshot_state();
        let tx = self.save_tx.lock().unwrap().clone();
        if let Some(tx) = tx {
            let _ = tx.send(state);
        }
    }

    fn maybe_save_bytes(&self, done: u64) {
        let last = self.last_save.load(Ordering::Relaxed);
        if bytes_save_due(last, done)
            && self.last_save.compare_exchange(last, done, Ordering::SeqCst, Ordering::SeqCst).is_ok()
        {
            self.queue_save();
        }
    }
}

struct ConnectedGuard<'a>(&'a Shared);

impl<'a> ConnectedGuard<'a> {
    fn new(shared: &'a Shared) -> Self {
        shared.connected.fetch_add(1, Ordering::SeqCst);
        Self(shared)
    }
}

impl Drop for ConnectedGuard<'_> {
    fn drop(&mut self) {
        self.0.connected.fetch_sub(1, Ordering::SeqCst);
    }
}

fn run_segment(idx: usize, start: u64, end: u64, shared: &Shared, file: &mut Option<File>) -> Result<(), Error> {
    let headers = format!("Range: bytes={}-{}\r\n", start, end - 1);
    let resp = open_get(&shared.url, &headers)?;
    shared.requests.fetch_add(1, Ordering::SeqCst);
    if resp.status == 200 {
        return Err(Error::RangeIgnored);
    }
    if resp.status != 206 {
        return Err(Error::Status(resp.status));
    }
    let _connected = ConnectedGuard::new(shared);
    if file.is_none() {
        *file = Some(OpenOptions::new().write(true).open(&shared.dest).map_err(|_| Error::Io)?);
    }
    let f = file.as_mut().expect("opened");
    let mut buf = vec![0u8; CHUNK];
    loop {
        if shared.failed.load(Ordering::SeqCst) {
            return Ok(());
        }
        let n = read_chunk(&resp.req, &mut buf).map_err(|_| Error::Network)?;
        if n == 0 {
            return Err(Error::Network);
        }
        // Reserve the bytes under the lock before writing, so a concurrent steal can never
        // shrink the segment below bytes already handed to the disk.
        let (offset, take) = {
            let mut segs = shared.segs.lock().unwrap();
            let seg = &mut segs[idx];
            if seg.pos >= seg.end {
                seg.done = true;
                drop(segs);
                shared.cv.notify_all();
                return Ok(());
            }
            let room = (seg.end - seg.pos) as usize;
            let take = min(n, room);
            let offset = seg.pos;
            seg.pos += take as u64;
            (offset, take)
        };
        f.seek(SeekFrom::Start(offset)).map_err(|_| Error::Io)?;
        f.write_all(&buf[..take]).map_err(|_| Error::Io)?;
        let finished = {
            let mut segs = shared.segs.lock().unwrap();
            let seg = &mut segs[idx];
            if seg.pos >= seg.end {
                seg.done = true;
                true
            } else {
                false
            }
        };
        let done = shared.progress.fetch_add(take as u64, Ordering::SeqCst) + take as u64;
        shared.maybe_save_bytes(done);
        if finished {
            shared.cv.notify_all();
            return Ok(());
        }
    }
}

struct RunningGuard<'a>(&'a Shared);

impl Drop for RunningGuard<'_> {
    fn drop(&mut self) {
        self.0.running.fetch_sub(1, Ordering::SeqCst);
        self.0.slot_cv.notify_all();
        self.0.cv.notify_all();
    }
}

fn claim_work(id: usize, shared: &Shared) -> Option<(usize, u64, u64)> {
    let mut segs = shared.segs.lock().unwrap();
    loop {
        if shared.failed.load(Ordering::SeqCst) {
            return None;
        }
        if let Some(i) = segs.iter().position(|s| s.owner.is_none() && !s.done && s.pos < s.end) {
            segs[i].owner = Some(id);
            let (start, end) = (segs[i].pos, segs[i].end);
            return Some((i, start, end));
        }
        // Work-stealing: halve the largest remaining segment above the threshold.
        let victim = segs
            .iter()
            .enumerate()
            .filter(|(_, s)| s.owner.is_some() && s.owner != Some(id) && !s.done && s.end.saturating_sub(s.pos) > STEAL_THRESHOLD)
            .max_by_key(|(_, s)| s.end.saturating_sub(s.pos))
            .map(|(i, s)| (i, s.end.saturating_sub(s.pos)));
        if let Some((vi, remaining)) = victim {
            let split = segs[vi].pos + remaining / 2;
            let old_end = segs[vi].end;
            segs[vi].end = split;
            let idx = segs.len();
            segs.push(Seg { start: split, end: old_end, pos: split, owner: Some(id), done: false });
            shared.steals.fetch_add(1, Ordering::SeqCst);
            return Some((idx, split, old_end));
        }
        if segs.iter().all(|s| s.done) {
            return None;
        }
        let (guard, _) = shared.cv.wait_timeout(segs, Duration::from_millis(20)).unwrap();
        segs = guard;
    }
}

fn worker(id: usize, shared: &Shared) {
    let _running = RunningGuard(shared);
    let mut file: Option<File> = None;
    let mut refusal_attempts: u32 = 0;
    loop {
        if shared.failed.load(Ordering::SeqCst) || !shared.acquire_slot() {
            break;
        }
        let Some((idx, start, end)) = claim_work(id, shared) else {
            shared.release_slot();
            break;
        };
        match run_segment(idx, start, end, shared, &mut file) {
            Ok(()) => {
                refusal_attempts = 0;
                shared.release_slot();
            }
            Err(Error::Status(code)) if code == 429 || code == 503 => {
                {
                    let mut segs = shared.segs.lock().unwrap();
                    let seg = &mut segs[idx];
                    if seg.owner == Some(id) && !seg.done {
                        seg.owner = None;
                    }
                }
                shared.cv.notify_all();
                shared.report_refusal();
                shared.release_slot();
                refusal_attempts += 1;
                if refusal_attempts >= MAX_REFUSALS_WITHOUT_PROGRESS {
                    shared.fail(Error::Status(code));
                    break;
                }
                let shift = refusal_attempts.min(6);
                let delay = REFUSAL_BACKOFF_BASE.saturating_mul(1u32 << shift).min(REFUSAL_BACKOFF_MAX);
                std::thread::sleep(delay);
            }
            Err(err) => {
                shared.fail(err);
                shared.release_slot();
                break;
            }
        }
    }
}

fn simple_download(url: &Url, dest: &Path) -> Result<u64, Error> {
    let resp = open_get(url, "")?;
    if resp.status != 200 {
        return Err(Error::Status(resp.status));
    }
    let mut out = File::create(dest).map_err(|_| Error::Io)?;
    let mut buf = vec![0u8; CHUNK];
    let mut total = 0u64;
    loop {
        let n = read_chunk(&resp.req, &mut buf)?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n]).map_err(|_| Error::Io)?;
        total += n as u64;
    }
    out.flush().map_err(|_| Error::Io)?;
    Ok(total)
}

/// Downloads `url` into `dest`, automatically using parallel ranges, work-stealing and
/// persistent resume when the server supports them.
pub fn download(url_text: &str, dest: &Path) -> Result<Outcome, Error> {
    let url = Url::parse(url_text).map_err(|_| Error::BadUrl)?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(Error::BadUrl);
    }
    let state_file = state_path(dest);
    let probe = probe(&url)?;
    let parallel = probe.ranges && probe.size.is_some_and(|s| s >= MIN_PARALLEL);
    if !parallel {
        let _ = std::fs::remove_file(&state_file);
        let bytes = simple_download(&url, dest)?;
        return Ok(Outcome { bytes, resumed: false, parallel: false, connections: 1, steals: 0, peak_connections: 1 });
    }
    let size = probe.size.expect("checked");
    let mut resumed = false;
    let mut base_done: Vec<(u64, u64)> = Vec::new();
    let existing = load_state(&state_file);
    let valid = existing.is_some_and(|st| {
        st.url == url_text
            && st.size == size
            && st.etag == probe.etag
            && st.last_modified == probe.last_modified
            && std::fs::metadata(dest).map(|m| m.len() == size).unwrap_or(false)
    });
    if valid {
        if let Some(st) = load_state(&state_file) {
            base_done = merge_ranges(st.completed);
            resumed = true;
        }
    } else {
        let _ = std::fs::remove_file(&state_file);
    }
    if resumed {
        OpenOptions::new().write(true).open(dest).map_err(|_| Error::Io)?.set_len(size).map_err(|_| Error::Io)?;
    } else {
        let file = File::create(dest).map_err(|_| Error::Io)?;
        file.set_len(size).map_err(|_| Error::Io)?;
    }
    let missing = missing_ranges(size, &base_done);
    if missing.is_empty() {
        let _ = std::fs::remove_file(&state_file);
        return Ok(Outcome { bytes: size, resumed, parallel: true, connections: 0, steals: 0, peak_connections: 0 });
    }
    let segs = build_segments(&missing);
    let total_missing: u64 = missing.iter().map(|(a, b)| b - a).sum();
    let initial_target = ((total_missing / MIN_BYTES_PER_CONNECTION).max(1) as usize).min(INITIAL_CONNECTIONS).max(1);
    let (state_tx, state_writer) = spawn_state_writer(state_file.clone());
    let shared = Shared {
        orig: url_text.to_string(),
        url,
        size,
        etag: probe.etag,
        last_modified: probe.last_modified,
        base_done,
        dest: dest.to_path_buf(),
        segs: Mutex::new(segs),
        cv: Condvar::new(),
        failed: AtomicBool::new(false),
        error: Mutex::new(None),
        steals: AtomicUsize::new(0),
        requests: AtomicUsize::new(0),
        progress: AtomicU64::new(0),
        last_save: AtomicU64::new(0),
        save_tx: Mutex::new(Some(state_tx)),
        target: AtomicUsize::new(initial_target),
        active: AtomicUsize::new(0),
        peak: AtomicUsize::new(0),
        connected: AtomicUsize::new(0),
        running: AtomicUsize::new(0),
        scaling: Mutex::new(AdaptiveScaler::new(initial_target)),
        slot_wait: Mutex::new(()),
        slot_cv: Condvar::new(),
    };
    shared.queue_save();
    let shared_ref = &shared;
    std::thread::scope(|scope| {
        let mut spawned = 0usize;
        while spawned < initial_target && spawned < MAX_CONNECTIONS {
            let id = spawned;
            spawned += 1;
            shared_ref.running.fetch_add(1, Ordering::SeqCst);
            scope.spawn(move || worker(id, shared_ref));
        }
        let mut last_bytes = 0u64;
        let mut last_at = Instant::now();
        let mut last_save_at = Instant::now();
        loop {
            if shared.failed.load(Ordering::SeqCst) || shared.running.load(Ordering::SeqCst) == 0 {
                break;
            }
            let wake_at = Instant::now() + SAMPLE_INTERVAL;
            while Instant::now() < wake_at {
                if shared.failed.load(Ordering::SeqCst) || shared.running.load(Ordering::SeqCst) == 0 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            if shared.failed.load(Ordering::SeqCst) || shared.running.load(Ordering::SeqCst) == 0 {
                break;
            }
            let now = Instant::now();
            let bytes = shared.progress.load(Ordering::SeqCst);
            if time_save_due(now.saturating_duration_since(last_save_at)) {
                last_save_at = now;
                shared.queue_save();
            }
            let delta = bytes.saturating_sub(last_bytes);
            let elapsed = now.duration_since(last_at);
            last_bytes = bytes;
            last_at = now;
            let remaining = total_missing.saturating_sub(bytes);
            let new_target = {
                let mut scaler = shared.scaling.lock().unwrap();
                let target = scaler.sample(delta, elapsed, remaining);
                shared.target.store(target, Ordering::SeqCst);
                target
            };
            shared.slot_cv.notify_all();
            while spawned < new_target && spawned < MAX_CONNECTIONS {
                let id = spawned;
                spawned += 1;
                shared_ref.running.fetch_add(1, Ordering::SeqCst);
                scope.spawn(move || worker(id, shared_ref));
            }
        }
    });
    let connections = shared.requests.load(Ordering::SeqCst);
    let steals = shared.steals.load(Ordering::SeqCst);
    let peak_connections = shared.peak.load(Ordering::SeqCst);
    if shared.failed.load(Ordering::SeqCst) {
        flush_state_writer(&shared, state_writer);
        return Err(shared.error.lock().ok().and_then(|mut e| e.take()).unwrap_or(Error::Network));
    }
    // Every byte must be covered before dropping the state file.
    let guard = shared.segs.lock().unwrap();
    let all_done = guard.iter().all(|s| s.done && s.pos >= s.end);
    let covered = merge_ranges(shared.base_done.iter().copied().chain(guard.iter().map(|s| (s.start, s.pos))).collect());
    drop(guard);
    let complete = all_done && covered.len() == 1 && covered[0].0 == 0 && covered[0].1 >= size;
    if !complete {
        flush_state_writer(&shared, state_writer);
        return Err(Error::Network);
    }
    shared.save_tx.lock().unwrap().take();
    let _ = state_writer.join();
    let _ = std::fs::remove_file(&state_file);
    Ok(Outcome { bytes: size, resumed, parallel: true, connections, steals, peak_connections })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::net::{TcpListener, TcpStream};
    use std::sync::atomic::AtomicU64 as TestAtomic;
    use std::sync::Arc;

    #[derive(Default)]
    struct ServerCfg {
        data: Vec<u8>,
        etag: String,
        accept_ranges: bool,
        /// Bytes the server will send before cutting connections; u64::MAX means never.
        cut_after: u64,
        chunk: usize,
        delay_ms: u64,
        /// When nonzero, extra concurrent connections get HTTP 429.
        max_allowed: usize,
        /// When nonzero, all connections share this fixed aggregate bandwidth (bytes/s).
        fixed_bandwidth_bps: u64,
    }

    struct Pacer {
        next: Instant,
        rate: f64,
    }

    struct DecGuard<'a>(&'a AtomicUsize);

    impl Drop for DecGuard<'_> {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }

    struct Server {
        port: u16,
        data: Arc<Mutex<Vec<u8>>>,
        etag: Arc<Mutex<String>>,
        served: Arc<TestAtomic>,
        cut_after: Arc<TestAtomic>,
        active: Arc<AtomicUsize>,
        max_active: Arc<AtomicUsize>,
        refused: Arc<TestAtomic>,
        max_pending: Arc<AtomicUsize>,
        stop: Arc<AtomicBool>,
    }

    impl Server {
        fn start(cfg: ServerCfg) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            listener.set_nonblocking(true).unwrap();
            let data = Arc::new(Mutex::new(cfg.data));
            let etag = Arc::new(Mutex::new(cfg.etag));
            let served = Arc::new(TestAtomic::new(0));
            let cut_after = Arc::new(TestAtomic::new(cfg.cut_after));
            let active = Arc::new(AtomicUsize::new(0));
            let max_active = Arc::new(AtomicUsize::new(0));
            let refused = Arc::new(TestAtomic::new(0));
            let pending = Arc::new(AtomicUsize::new(0));
            let max_pending = Arc::new(AtomicUsize::new(0));
            let pacer = Arc::new(Mutex::new(Pacer { next: Instant::now(), rate: cfg.fixed_bandwidth_bps as f64 }));
            let stop = Arc::new(AtomicBool::new(false));
            let chunk = if cfg.chunk == 0 { 64 * 1024 } else { cfg.chunk };
            let delay = Duration::from_millis(cfg.delay_ms);
            let accept = cfg.accept_ranges;
            let max_allowed = cfg.max_allowed;
            let (d, e, s, ca, ac, ma, rf, pe, mpe, pa, st) = (
                data.clone(),
                etag.clone(),
                served.clone(),
                cut_after.clone(),
                active.clone(),
                max_active.clone(),
                refused.clone(),
                pending.clone(),
                max_pending.clone(),
                pacer.clone(),
                stop.clone(),
            );
            std::thread::spawn(move || loop {
                if st.load(Ordering::SeqCst) {
                    break;
                }
                match listener.accept() {
                    Ok((stream, _)) => {
                        let (d, e, s, ca, ac, ma, rf, pe, mpe, pa) = (
                            d.clone(),
                            e.clone(),
                            s.clone(),
                            ca.clone(),
                            ac.clone(),
                            ma.clone(),
                            rf.clone(),
                            pe.clone(),
                            mpe.clone(),
                            pa.clone(),
                        );
                        std::thread::spawn(move || {
                            handle(stream, &d, &e, accept, &s, &ca, &ac, &ma, &rf, &pe, &mpe, &pa, max_allowed, chunk, delay)
                        });
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(2)),
                    Err(_) => break,
                }
            });
            Self { port, data, etag, served, cut_after, active, max_active, refused, max_pending, stop }
        }

        fn url(&self) -> String {
            format!("http://127.0.0.1:{}/file.bin", self.port)
        }

        fn set_cut_after(&self, value: u64) {
            self.cut_after.store(value, Ordering::SeqCst);
        }

        fn served(&self) -> u64 {
            self.served.load(Ordering::SeqCst)
        }

        fn reset_served(&self) {
            self.served.store(0, Ordering::SeqCst);
        }

        fn refused(&self) -> u64 {
            self.refused.load(Ordering::SeqCst)
        }

        fn max_pending(&self) -> usize {
            self.max_pending.load(Ordering::SeqCst)
        }
    }

    impl Drop for Server {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            let _ = self.active.load(Ordering::SeqCst);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn handle(
        mut stream: TcpStream,
        data: &Arc<Mutex<Vec<u8>>>,
        etag: &Arc<Mutex<String>>,
        accept_ranges: bool,
        served: &Arc<TestAtomic>,
        cut_after: &Arc<TestAtomic>,
        active: &Arc<AtomicUsize>,
        max_active: &Arc<AtomicUsize>,
        refused: &Arc<TestAtomic>,
        pending: &Arc<AtomicUsize>,
        max_pending: &Arc<AtomicUsize>,
        pacer: &Arc<Mutex<Pacer>>,
        max_allowed: usize,
        chunk: usize,
        delay: Duration,
    ) {
        use std::time::Duration;
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let mut head = Vec::new();
        let mut buf = [0u8; 4096];
        while !head.windows(4).any(|w| w == b"\r\n\r\n") {
            match stream.read(&mut buf) {
                Ok(0) | Err(_) => return,
                Ok(n) => head.extend_from_slice(&buf[..n]),
            }
            if head.len() > 64 * 1024 {
                return;
            }
        }
        let text = String::from_utf8_lossy(&head);
        let mut lines = text.split("\r\n");
        let req_line = lines.next().unwrap_or("");
        if !req_line.starts_with("GET ") {
            let _ = stream.write_all(b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            return;
        }
        let now_pending = pending.fetch_add(1, Ordering::SeqCst) + 1;
        max_pending.fetch_max(now_pending, Ordering::SeqCst);
        let _pending = DecGuard(pending);
        if max_allowed > 0 {
            let allowed = loop {
                let cur = active.load(Ordering::SeqCst);
                if cur >= max_allowed {
                    break false;
                }
                if active.compare_exchange(cur, cur + 1, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
                    max_active.fetch_max(cur + 1, Ordering::SeqCst);
                    break true;
                }
            };
            if !allowed {
                refused.fetch_add(1, Ordering::SeqCst);
                let _ = stream.write_all(b"HTTP/1.1 429 Too Many Requests\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                return;
            }
        } else {
            let now_active = active.fetch_add(1, Ordering::SeqCst) + 1;
            max_active.fetch_max(now_active, Ordering::SeqCst);
        }
        let _active = DecGuard(active);
        let range = lines.find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.eq_ignore_ascii_case("range").then(|| v.trim().to_string())
        });
        let body = data.lock().unwrap().clone();
        let tag = etag.lock().unwrap().clone();
        let total = body.len() as u64;
        let parsed = range.and_then(|r| {
            let spec = r.strip_prefix("bytes=")?;
            let (a, b) = spec.split_once('-')?;
            let start: u64 = a.parse().ok()?;
            let end: u64 = if b.is_empty() { total.saturating_sub(1) } else { b.parse().ok()? };
            Some((start, end.min(total.saturating_sub(1))))
        });
        let use_range = accept_ranges && parsed.is_some();
        let (start, end, status, extra) = if use_range {
            let (a, b) = parsed.unwrap();
            if a > b || a >= total {
                let _ = stream.write_all(format!("HTTP/1.1 416 Range Not Satisfiable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes());
                return;
            }
            (a, b, 206, format!("Content-Range: bytes {a}-{b}/{total}\r\nAccept-Ranges: bytes\r\n"))
        } else {
            (0, total.saturating_sub(1), 200, if accept_ranges { "Accept-Ranges: bytes\r\n".to_string() } else { String::new() })
        };
        let len = if total == 0 { 0 } else { end - start + 1 };
        let head = format!(
            "HTTP/1.1 {status} X\r\nContent-Length: {len}\r\nETag: \"{tag}\"\r\nLast-Modified: Mon, 01 Jan 2024 00:00:00 GMT\r\n{extra}Connection: close\r\n\r\n"
        );
        if stream.write_all(head.as_bytes()).is_err() {
            return;
        }
        let limit = cut_after.load(Ordering::SeqCst);
        let mut sent = 0u64;
        while sent < len {
            let room = (len - sent) as usize;
            let this = room.min(chunk);
            let already = served.load(Ordering::SeqCst);
            if already >= limit {
                break;
            }
            let allowed = ((limit - already) as usize).min(this);
            let offset = (start as usize) + sent as usize;
            let fixed_rate = pacer.lock().unwrap().rate;
            if fixed_rate > 0.0 {
                let wait = {
                    let mut p = pacer.lock().unwrap();
                    let now = Instant::now();
                    let start_at = p.next.max(now);
                    p.next = start_at + Duration::from_secs_f64(allowed as f64 / fixed_rate);
                    start_at.saturating_duration_since(now)
                };
                if !wait.is_zero() {
                    std::thread::sleep(wait);
                }
            }
            if stream.write_all(&body[offset..offset + allowed]).is_err() {
                break;
            }
            served.fetch_add(allowed as u64, Ordering::SeqCst);
            sent += allowed as u64;
            if allowed < this {
                break;
            }
            if fixed_rate <= 0.0 && !delay.is_zero() {
                std::thread::sleep(delay);
            }
        }
        let _ = stream.flush();
    }

    fn assert_same(got: &[u8], want: &[u8]) {
        assert_eq!(got.len(), want.len(), "length mismatch");
        if let Some(pos) = got.iter().zip(want).position(|(a, b)| a != b) {
            panic!("byte mismatch at {pos}: got {} want {}", got[pos], want[pos]);
        }
    }

    fn payload(len: usize, seed: u64) -> Vec<u8> {
        let mut state = seed;
        let mut out = Vec::with_capacity(len);
        for _ in 0..len {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            out.push((state >> 33) as u8);
        }
        out
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("godri-dl-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    static GATE_TESTS: Mutex<()> = Mutex::new(());

    #[test]
    fn resume_after_cut_at_half_matches_sha256() {
        let data = payload(4 * 1024 * 1024, 83);
        let cut = data.len() as u64 / 2;
        let server = Server::start(ServerCfg {
            data: data.clone(),
            etag: "half".into(),
            accept_ranges: true,
            cut_after: cut,
            chunk: 32 * 1024,
            delay_ms: 2,
            ..Default::default()
        });
        let dir = temp_dir("half");
        let dest = dir.join("file.bin");
        assert!(download(&server.url(), &dest).is_err(), "interruption at 50% must fail the first run");
        let st = load_state(&state_path(&dest)).expect("state saved on interruption");
        let covered: u64 = st.completed.iter().map(|(a, b)| b - a).sum();
        let pct = covered * 100 / data.len() as u64;
        assert!((35..=65).contains(&pct), "saved progress should be around half: {pct}%");
        server.set_cut_after(u64::MAX);
        server.reset_served();
        let outcome = download(&server.url(), &dest).unwrap();
        assert!(outcome.resumed && outcome.parallel, "{outcome:?}");
        let missing = data.len() as u64 - covered;
        assert!(server.served() >= missing, "resume must fetch the missing bytes");
        assert!(server.served() <= missing + 512 * 1024, "resume must not fetch everything again: {}", server.served());
        let got = std::fs::read(&dest).unwrap();
        assert_same(&got, &data);
        assert_eq!(crate::sha256::hash(&got), crate::sha256::hash(&data), "resumed bytes must match the source SHA-256");
        assert!(!state_path(&dest).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mismatched_state_size_or_corrupt_json_restarts_from_scratch() {
        let data = payload(2 * 1024 * 1024, 97);
        let cut = data.len() as u64 / 2;
        let server = Server::start(ServerCfg {
            data: data.clone(),
            etag: "v1".into(),
            accept_ranges: true,
            cut_after: cut,
            chunk: 32 * 1024,
            delay_ms: 2,
            ..Default::default()
        });
        let dir = temp_dir("badstate");
        let dest = dir.join("file.bin");
        assert!(download(&server.url(), &dest).is_err());
        let state_at = state_path(&dest);
        let mut st = load_state(&state_at).expect("state saved on interruption");
        st.size += 1;
        std::fs::write(&state_at, serde_json::to_vec(&st).unwrap()).unwrap();
        server.set_cut_after(u64::MAX);
        server.reset_served();
        let outcome = download(&server.url(), &dest).unwrap();
        assert!(!outcome.resumed, "mismatched size must not resume");
        assert!(server.served() >= data.len() as u64, "size mismatch restarts the whole download");
        assert_same(&std::fs::read(&dest).unwrap(), &data);
        assert!(!state_at.exists());

        std::fs::write(&state_at, b"not json").unwrap();
        server.reset_served();
        let outcome = download(&server.url(), &dest).unwrap();
        assert!(!outcome.resumed, "corrupt state must not resume");
        assert!(server.served() >= data.len() as u64);
        assert_same(&std::fs::read(&dest).unwrap(), &data);
        assert!(!state_at.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn periodic_state_saves_do_not_block_workers_and_keep_higher_cadence() {
        let _serial = GATE_TESTS.lock().unwrap();
        let total = 17 * 1024 * 1024;
        let data = payload(total, 71);
        let server = Server::start(ServerCfg {
            data: data.clone(),
            etag: "v1".into(),
            accept_ranges: true,
            cut_after: u64::MAX,
            chunk: 64 * 1024,
            delay_ms: 0,
            fixed_bandwidth_bps: 16 * 1024 * 1024,
            ..Default::default()
        });
        let dir = temp_dir("savegate");
        let needle = format!("godri-dl-{}-savegate", std::process::id());
        let gate = test_gate::install(&needle, 1);
        let dest = dir.join("file.bin");
        let url = server.url();
        let dest_thread = dest.clone();
        let handle = std::thread::spawn(move || download(&url, &dest_thread));
        assert!(test_gate::wait_entered(Duration::from_secs(20)), "a periodic state save should be triggered");
        let deadline = Instant::now() + Duration::from_secs(5);
        while server.served() < total as u64 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        let progressed = server.served() >= total as u64;
        let served_while_stalled = server.served();
        test_gate::release();
        let outcome = handle.join().unwrap().expect("download succeeds");
        let hits = test_gate::hits();
        let max_active = test_gate::max_active();
        drop(gate);
        assert!(
            progressed,
            "state write must not hold the segment lock: server served {served_while_stalled} of {total} while a save was stalled"
        );
        assert!(outcome.parallel, "{outcome:?}");
        assert_same(&std::fs::read(&dest).unwrap(), &data);
        assert!(!state_path(&dest).exists());
        assert!(!PathBuf::from(format!("{}.tmp", state_path(&dest).display())).exists());
        assert!(hits <= 3, "17 MiB should save rarely (initial + at most one periodic), got {hits} writes");
        assert_eq!(max_active, 1, "state writes must be serialized");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parallel_work_stealing_is_byte_identical() {
        let data = payload(4 * 1024 * 1024, 7);
        let server = Server::start(ServerCfg { data: data.clone(), etag: "v1".into(), accept_ranges: true, cut_after: u64::MAX, chunk: 32 * 1024, delay_ms: 2, ..Default::default() });
        let dir = temp_dir("parallel");
        let dest = dir.join("file.bin");
        let outcome = download(&server.url(), &dest).unwrap();
        assert!(outcome.parallel, "large ranged file must use parallel path");
        assert!(outcome.steals > 0, "idle workers should steal halves: {outcome:?}");
        assert!(outcome.connections >= 4, "expected several range requests: {outcome:?}");
        assert!(server.max_active.load(Ordering::SeqCst) >= 2, "expected concurrent connections");
        assert!(outcome.bytes == data.len() as u64);
        assert_same(&std::fs::read(&dest).unwrap(), &data);
        assert!(!state_path(&dest).exists(), "state file must be removed on success");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn interruption_between_half_and_ninety_percent_resumes_only_missing_bytes() {
        let data = payload(4 * 1024 * 1024, 11);
        let cut = data.len() as u64 * 65 / 100;
        let server = Server::start(ServerCfg { data: data.clone(), etag: "v1".into(), accept_ranges: true, cut_after: cut, chunk: 32 * 1024, delay_ms: 2, ..Default::default() });
        let dir = temp_dir("resume");
        let dest = dir.join("file.bin");
        let first = download(&server.url(), &dest);
        assert!(first.is_err(), "interruption must fail the first run");
        assert!(server.served() >= cut, "server should stop around 65%");
        let st = load_state(&state_path(&dest)).expect("state saved on failure");
        let covered: u64 = st.completed.iter().map(|(a, b)| b - a).sum();
        assert!(covered > 0 && covered < data.len() as u64, "partial progress saved: {covered}");
        let pct = covered * 100 / data.len() as u64;
        assert!((20..=90).contains(&pct), "saved progress in a sane range: {pct}%");
        server.set_cut_after(u64::MAX);
        server.reset_served();
        let outcome = download(&server.url(), &dest).unwrap();
        assert!(outcome.resumed && outcome.parallel);
        let missing = data.len() as u64 - covered;
        assert!(server.served() >= missing, "resume must fetch the missing bytes");
        assert!(server.served() <= missing + 512 * 1024, "resume must not fetch the whole file again: served {} missing {missing}", server.served());
        assert_same(&std::fs::read(&dest).unwrap(), &data);
        assert!(!state_path(&dest).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn server_without_ranges_falls_back_to_simple_download() {
        let data = payload(2 * 1024 * 1024, 23);
        let server = Server::start(ServerCfg { data: data.clone(), etag: "v1".into(), accept_ranges: false, cut_after: u64::MAX, chunk: 64 * 1024, delay_ms: 0, ..Default::default() });
        let dir = temp_dir("norange");
        let dest = dir.join("file.bin");
        let outcome = download(&server.url(), &dest).unwrap();
        assert!(!outcome.parallel && !outcome.resumed);
        assert_same(&std::fs::read(&dest).unwrap(), &data);
        assert!(!state_path(&dest).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn small_file_uses_simple_download_even_with_ranges() {
        let data = payload(200 * 1024, 31);
        let server = Server::start(ServerCfg { data: data.clone(), etag: "v1".into(), accept_ranges: true, cut_after: u64::MAX, chunk: 32 * 1024, delay_ms: 0, ..Default::default() });
        let dir = temp_dir("small");
        let dest = dir.join("file.bin");
        let outcome = download(&server.url(), &dest).unwrap();
        assert!(!outcome.parallel);
        assert_same(&std::fs::read(&dest).unwrap(), &data);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn changed_etag_restarts_safely_instead_of_mixing_bytes() {
        let old = payload(4 * 1024 * 1024, 41);
        let new = payload(4 * 1024 * 1024, 99);
        let cut = old.len() as u64 * 60 / 100;
        let server = Server::start(ServerCfg { data: old.clone(), etag: "v1".into(), accept_ranges: true, cut_after: cut, chunk: 32 * 1024, delay_ms: 2, ..Default::default() });
        let dir = temp_dir("etag");
        let dest = dir.join("file.bin");
        assert!(download(&server.url(), &dest).is_err());
        assert!(load_state(&state_path(&dest)).unwrap().completed.iter().any(|(a, b)| b > a));
        *server.data.lock().unwrap() = new.clone();
        *server.etag.lock().unwrap() = "v2".into();
        server.set_cut_after(u64::MAX);
        server.reset_served();
        let outcome = download(&server.url(), &dest).unwrap();
        assert!(!outcome.resumed, "changed ETag must restart, not resume");
        assert!(server.served() >= new.len() as u64, "restart downloads the full new file");
        assert_same(&std::fs::read(&dest).unwrap(), &new);
        assert!(!state_path(&dest).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scaler_grows_past_32_while_throughput_keeps_rising() {
        let mut scaler = AdaptiveScaler::new(INITIAL_CONNECTIONS);
        assert_eq!(scaler.target(), INITIAL_CONNECTIONS);
        let remaining = 64 * 1024 * 1024;
        let mut rate = 1_000_000.0f64;
        for _ in 0..16 {
            let bytes = (rate * 0.12) as u64;
            let before = scaler.target();
            let after = scaler.sample(bytes, Duration::from_millis(120), remaining);
            assert!(after >= before);
            if after > before {
                rate *= 2.0;
            }
        }
        assert!(scaler.target() > 32, "should pass 32 when throughput keeps improving: {}", scaler.target());
        assert_eq!(scaler.target(), MAX_CONNECTIONS);
    }

    #[test]
    fn scaler_rolls_back_and_stabilizes_on_plateau() {
        let mut scaler = AdaptiveScaler::new(INITIAL_CONNECTIONS);
        let remaining = 64 * 1024 * 1024;
        let bytes = 1_000_000;
        let scaled = scaler.sample(bytes, Duration::from_millis(120), remaining);
        assert_eq!(scaled, INITIAL_CONNECTIONS * 2);
        let mut rolled_back = scaled;
        for _ in 0..PLATEAU_MISSES {
            rolled_back = scaler.sample(bytes, Duration::from_millis(120), remaining);
            if rolled_back == INITIAL_CONNECTIONS {
                break;
            }
        }
        assert_eq!(rolled_back, INITIAL_CONNECTIONS, "plateau must roll back the over-provisioned connections");
        assert!(scaler.plateaued());
        let later = scaler.sample(bytes * 4, Duration::from_millis(120), remaining);
        assert_eq!(later, INITIAL_CONNECTIONS, "after a plateau it stays stable");
    }

    #[test]
    fn scaler_backs_off_on_429_or_503() {
        let mut scaler = AdaptiveScaler::new(INITIAL_CONNECTIONS);
        let remaining = 64 * 1024 * 1024;
        let _ = scaler.sample(1_000_000, Duration::from_millis(120), remaining);
        let target = scaler.refused(3);
        assert_eq!(target, 3, "falls back to the connections that were working");
        assert!(scaler.plateaued());
        let later = scaler.sample(10_000_000, Duration::from_millis(120), remaining);
        assert!(later <= 3, "never grows again after a refusal: {later}");
    }

    #[test]
    fn adaptive_scaling_passes_32_connections_when_throughput_grows() {
        let data = payload(20 * 1024 * 1024, 53);
        let server = Server::start(ServerCfg {
            data: data.clone(),
            etag: "v1".into(),
            accept_ranges: true,
            cut_after: u64::MAX,
            chunk: 8 * 1024,
            delay_ms: 12,
            ..Default::default()
        });
        let dir = temp_dir("scaleup");
        let dest = dir.join("file.bin");
        let outcome = download(&server.url(), &dest).unwrap();
        assert!(outcome.parallel, "{outcome:?}");
        assert!(outcome.peak_connections > 32, "large file with rising throughput should pass 32 connections: {outcome:?}");
        assert!(server.max_active.load(Ordering::SeqCst) > 32, "server should see more than 32 concurrent connections");
        assert_same(&std::fs::read(&dest).unwrap(), &data);
        assert!(!state_path(&dest).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn adaptive_scaling_stabilizes_and_rolls_back_on_plateau() {
        let data = payload(8 * 1024 * 1024, 59);
        let server = Server::start(ServerCfg {
            data: data.clone(),
            etag: "v1".into(),
            accept_ranges: true,
            cut_after: u64::MAX,
            chunk: 32 * 1024,
            delay_ms: 0,
            fixed_bandwidth_bps: 16 * 1024 * 1024,
            ..Default::default()
        });
        let dir = temp_dir("plateau");
        let dest = dir.join("file.bin");
        let outcome = download(&server.url(), &dest).unwrap();
        assert!(outcome.parallel, "{outcome:?}");
        assert!(
            outcome.peak_connections <= INITIAL_CONNECTIONS * 2,
            "constant aggregate throughput must stop after one probe and roll back: {outcome:?}"
        );
        assert_same(&std::fs::read(&dest).unwrap(), &data);
        assert!(!state_path(&dest).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn adaptive_scaling_backs_off_on_http_429() {
        let data = payload(2 * 1024 * 1024, 61);
        let server = Server::start(ServerCfg {
            data: data.clone(),
            etag: "v1".into(),
            accept_ranges: true,
            cut_after: u64::MAX,
            chunk: 32 * 1024,
            delay_ms: 4,
            max_allowed: 3,
            ..Default::default()
        });
        let dir = temp_dir("refuse429");
        let dest = dir.join("file.bin");
        let outcome = download(&server.url(), &dest).unwrap();
        assert!(outcome.parallel, "{outcome:?}");
        assert!(server.refused() > 0, "server should have answered 429 to excess connections");
        assert!(
            outcome.peak_connections <= INITIAL_CONNECTIONS,
            "after a refusal it must not open further connections: {outcome:?}"
        );
        assert!(
            server.max_pending() <= INITIAL_CONNECTIONS + 2,
            "backoff must stop retry storms: pending {}",
            server.max_pending()
        );
        assert!(server.max_active.load(Ordering::SeqCst) <= 3);
        assert_same(&std::fs::read(&dest).unwrap(), &data);
        assert!(!state_path(&dest).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_cadence_waits_for_bytes_or_time() {
        assert!(!bytes_save_due(0, 1024 * 1024), "1 MiB must no longer trigger a save");
        assert!(!bytes_save_due(0, SAVE_EVERY - 1));
        assert!(bytes_save_due(0, SAVE_EVERY), "16 MiB triggers a save");
        assert!(!bytes_save_due(SAVE_EVERY, SAVE_EVERY + 1024 * 1024));
        assert!(!time_save_due(Duration::from_secs(1)), "1 s must not trigger a save");
        assert!(!time_save_due(SAVE_INTERVAL - Duration::from_millis(1)));
        assert!(time_save_due(SAVE_INTERVAL), "5 s triggers a save");
    }

    #[test]
    fn single_state_writer_serializes_concurrent_requests() {
        let _serial = GATE_TESTS.lock().unwrap();
        let dir = temp_dir("writer");
        let path = state_path(&dir.join("file.bin"));
        let needle = format!("godri-dl-{}-writer", std::process::id());
        let gate = test_gate::install(&needle, usize::MAX);
        let (tx, writer) = spawn_state_writer(path.clone());
        let mut senders = Vec::new();
        for t in 0..8u64 {
            let tx = tx.clone();
            senders.push(std::thread::spawn(move || {
                for i in 0..25u64 {
                    let state = DlState {
                        url: format!("http://127.0.0.1/{t}/{i}"),
                        size: 100 + i,
                        etag: Some(format!("e{t}")),
                        last_modified: None,
                        completed: vec![(0, i)],
                    };
                    tx.send(state).unwrap();
                }
            }));
        }
        drop(tx);
        for sender in senders {
            sender.join().unwrap();
        }
        writer.join().unwrap();
        let hits = test_gate::hits();
        let max_active = test_gate::max_active();
        drop(gate);
        assert_eq!(hits, 200, "every queued snapshot must be written");
        assert_eq!(max_active, 1, "one writer thread must serialize writes to the same .tmp");
        let last: DlState = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(last.size, 124, "final snapshot must be intact");
        assert!(!PathBuf::from(format!("{}.tmp", path.display())).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
