//! `%APPDATA%\Godri\agent.log`: time, command, tab id and host. The entry
//! type holds nothing else, so typed text, script code, cookies and page
//! content cannot end up in the file.

use std::collections::{BTreeMap, HashMap};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender, SyncSender, TrySendError};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Duration;

const FILE_NAME: &str = "agent.log";
/// Past this size the file is moved to `agent.log.1`.
const MAX_BYTES: u64 = 1024 * 1024;
/// Lines waiting for the writer thread; when full, a new line is dropped instead of
/// blocking the command path.
const QUEUE_CAP: usize = 1024;

pub struct Entry<'a> {
    pub unix: i64,
    pub cmd: &'a str,
    pub tab: Option<u32>,
    pub host: &'a str,
}

impl Entry<'_> {
    pub fn line(&self) -> String {
        let tab = self.tab.map_or_else(|| "-".to_string(), |t| t.to_string());
        format!("{} {} tab={} host={}", iso_utc(self.unix), clean_word(self.cmd), tab, clean_host(self.host))
    }
}

/// Host of a URL, or `-`.
pub fn host_of(url: &str) -> String {
    url::Url::parse(url).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_else(|| "-".into())
}

fn clean_word(text: &str) -> String {
    let word: String = text.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').take(24).collect();
    if word.is_empty() { "-".into() } else { word }
}

pub(crate) fn clean_host(host: &str) -> String {
    let kept: String = host
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']'))
        .take(253)
        .collect();
    if kept.is_empty() { "-".into() } else { kept }
}

/// `2026-12-08T10:00:00Z` from Unix seconds.
pub fn iso_utc(unix: i64) -> String {
    let days = unix.div_euclid(86_400);
    let secs = unix.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", secs / 3600, secs % 3600 / 60, secs % 60)
}

/// Days since 1970-01-01 to (year, month, day); Howard Hinnant's algorithm.
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// Appends one entry; failures are ignored, the log must never stop a command.
pub fn append(entry: &Entry) {
    append_line(FILE_NAME, &entry.line());
}

/// Appends `line` to the data file `file_name`, rotating it past 1 MiB. The caller builds the
/// line from clean parts only. Failures are ignored.
pub fn append_line(file_name: &str, line: &str) {
    let Some(path) = crate::store::path(file_name) else { return };
    let Some(tx) = sender() else { return };
    let _ = enqueue(tx, &LOST, Msg::Line(path, line.to_string()));
}

/// Closes the open log files after draining queued lines. Call before erasing a log
/// so a stale handle cannot keep writing to the deleted file.
pub fn close_all() {
    let Some(Some(tx)) = SENDER.get() else { return };
    let (done, wait) = mpsc::channel();
    if tx.send(Msg::Close(done)).is_ok() {
        let _ = wait.recv_timeout(Duration::from_secs(1));
    }
}

/// `done(true)` once every line queued before this call is synced to disk. Never blocks:
/// a full queue answers `done(false)` at once.
#[allow(dead_code)] // wired by the shutdown work
pub fn flush(done: Box<dyn FnOnce(bool) + Send>) {
    match SENDER.get() {
        None => done(true),
        Some(None) => done(false),
        Some(Some(tx)) => flush_on(tx, done),
    }
}

fn flush_on(tx: &SyncSender<Msg>, done: Box<dyn FnOnce(bool) + Send>) {
    if let Err(TrySendError::Full(msg) | TrySendError::Disconnected(msg)) = tx.try_send(Msg::Flush(done)) {
        if let Msg::Flush(done) = msg {
            done(false);
        }
    }
}

enum Msg {
    Line(PathBuf, String),
    Close(Sender<()>),
    Flush(Box<dyn FnOnce(bool) + Send>),
}

/// Lines dropped on a full queue, per file, until the worker notes them there.
type Lost = Mutex<BTreeMap<PathBuf, u64>>;
static LOST: Lost = Mutex::new(BTreeMap::new());

static SENDER: OnceLock<Option<SyncSender<Msg>>> = OnceLock::new();

fn sender() -> Option<&'static SyncSender<Msg>> {
    SENDER
        .get_or_init(|| spawn_worker(MAX_BYTES, QUEUE_CAP, &LOST))
        .as_ref()
}

fn spawn_worker(max_bytes: u64, cap: usize, lost: &'static Lost) -> Option<SyncSender<Msg>> {
    let (tx, rx) = mpsc::sync_channel(cap);
    std::thread::Builder::new()
        .name("agent-log".into())
        .spawn(move || run_worker(rx, max_bytes, lost))
        .ok()
        .map(|_| tx)
}

fn run_worker(rx: Receiver<Msg>, max_bytes: u64, lost: &Lost) {
    let mut logger = Logger::new(max_bytes);
    while let Ok(msg) = rx.recv() {
        match msg {
            Msg::Line(path, line) => {
                logger.line(path, line);
                logger.note_lost(lost);
            }
            Msg::Close(done) => {
                logger.note_lost(lost);
                logger.close_all();
                let _ = done.send(());
            }
            Msg::Flush(done) => {
                logger.note_lost(lost);
                let ok = logger.sync();
                if catch_unwind(AssertUnwindSafe(|| done(ok))).is_err() {
                    logger.note_panic();
                }
            }
        }
    }
}

fn enqueue(tx: &SyncSender<Msg>, lost: &Lost, msg: Msg) -> bool {
    match tx.try_send(msg) {
        Ok(()) => true,
        Err(TrySendError::Full(Msg::Line(path, _))) => {
            *lost.lock().unwrap_or_else(PoisonError::into_inner).entry(path).or_default() += 1;
            false
        }
        Err(_) => false,
    }
}

struct Logger {
    files: HashMap<PathBuf, Sink>,
    max_bytes: u64,
    /// A line was lost since the last flush.
    failed: bool,
}

impl Logger {
    fn new(max_bytes: u64) -> Self {
        Self { files: HashMap::new(), max_bytes, failed: false }
    }

    fn sync(&mut self) -> bool {
        let mut ok = !std::mem::take(&mut self.failed);
        for file in self.files.values().filter_map(|sink| sink.file.as_ref()) {
            ok &= file.sync_data().is_ok();
        }
        ok
    }

    fn line(&mut self, path: PathBuf, line: String) {
        let max = self.max_bytes;
        self.failed |= !self.files.entry(path.clone()).or_insert_with(|| Sink::new(path, max)).append(&line);
    }

    fn note_lost(&mut self, lost: &Lost) {
        let lost = std::mem::take(&mut *lost.lock().unwrap_or_else(PoisonError::into_inner));
        for (path, count) in lost {
            self.line(path, format!("{} dropped count={count}", iso_utc(crate::unix_now())));
        }
    }

    /// In `app.log`, next to the logs already open.
    fn note_panic(&mut self) {
        let Some(path) = self.files.keys().next().map(|path| path.with_file_name("app.log")) else { return };
        self.line(path, format!("{} callback panicked file={FILE_NAME}", iso_utc(crate::unix_now())));
    }

    fn close_all(&mut self) {
        self.files.clear();
    }
}

/// One open log file; kept open across lines and rotated by size.
struct Sink {
    path: PathBuf,
    max_bytes: u64,
    file: Option<File>,
    len: u64,
    #[cfg(test)]
    opens: u32,
}

impl Sink {
    fn new(path: PathBuf, max_bytes: u64) -> Self {
        Self {
            path,
            max_bytes,
            file: None,
            len: 0,
            #[cfg(test)]
            opens: 0,
        }
    }

    /// False when the line did not reach the file.
    fn append(&mut self, line: &str) -> bool {
        if self.file.is_none() {
            self.open();
        }
        if self.file.is_some() && self.len > self.max_bytes {
            self.rotate();
        }
        let Some(file) = self.file.as_mut() else { return false };
        let written = writeln!(file, "{line}").is_ok();
        if written {
            self.len += line.len() as u64 + 1;
        }
        written
    }

    fn open(&mut self) {
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if std::fs::metadata(&self.path).is_ok_and(|m| m.len() > self.max_bytes) {
            self.rename_old();
        }
        match OpenOptions::new().create(true).append(true).open(&self.path) {
            Ok(file) => {
                self.len = file.metadata().map_or(0, |m| m.len());
                self.file = Some(file);
                #[cfg(test)]
                {
                    self.opens += 1;
                }
            }
            Err(_) => self.file = None,
        }
    }

    fn rename_old(&mut self) {
        let mut old = self.path.as_os_str().to_owned();
        old.push(".1");
        let _ = std::fs::rename(&self.path, old);
    }

    fn rotate(&mut self) {
        self.file = None;
        self.rename_old();
        self.len = 0;
        self.open();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_time_command_tab_and_host_only() {
        let entry = Entry { unix: 1_765_195_200, cmd: "type", tab: Some(4), host: "example.com" };
        assert_eq!(entry.line(), "2025-12-08T12:00:00Z type tab=4 host=example.com");
    }

    #[test]
    fn epoch_and_leap_day_convert_correctly() {
        assert_eq!(iso_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso_utc(951_782_400), "2000-02-29T00:00:00Z");
    }

    #[test]
    fn host_is_extracted_from_urls_and_never_the_path_or_query() {
        let host = host_of("https://user:pass@shop.example.com:8443/cart?token=abc#frag");
        assert_eq!(host, "shop.example.com");
        assert_eq!(host_of("not a url"), "-");
    }

    #[test]
    fn hostile_text_cannot_inject_lines_or_fields() {
        let entry = Entry { unix: 0, cmd: "read\nFAKE", tab: None, host: "a.com\r\n2099 forged host=x" };
        let line = entry.line();
        assert!(line.chars().all(|c| !c.is_control()));
        assert_eq!(line.lines().count(), 1);
        assert!(line.starts_with("1970-01-01T00:00:00Z readFAKE tab=- host=a.com2099forgedhostx"));
    }

    #[test]
    fn an_entry_has_no_room_for_typed_text() {
        // The struct only accepts these four fields; typed text has nowhere to go.
        let typed = "hunter2-card-4111111111111111";
        let entry = Entry { unix: 0, cmd: "type", tab: Some(1), host: "bank.test" };
        assert!(!entry.line().contains(typed));
        assert_eq!(entry.line().split(' ').count(), 4);
    }

    fn temp_log(tag: &str) -> (std::path::PathBuf, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("godri-log-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("agent.log");
        (dir, path)
    }

    #[test]
    fn one_open_serves_many_lines() {
        let (dir, path) = temp_log("open-count");
        let mut sink = Sink::new(path.clone(), MAX_BYTES);
        for i in 0..100 {
            sink.append(&format!("line-{i}"));
        }
        assert_eq!(sink.opens, 1, "the file must stay open across appends");
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.lines().count(), 100);
        assert_eq!(text.lines().last(), Some("line-99"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn rotation_past_the_limit_moves_to_the_old_copy() {
        let (dir, path) = temp_log("rotate");
        let mut sink = Sink::new(path.clone(), 16);
        sink.append("first-line-1234567890");
        sink.append("second-line-12345678901");
        sink.append("third-line");
        let old = std::fs::read_to_string(path.with_extension("log.1")).unwrap();
        let new = std::fs::read_to_string(&path).unwrap();
        assert_eq!(old, "second-line-12345678901\n");
        assert_eq!(new, "third-line\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn full_queue_drops_lines_without_blocking() {
        let (tx, _rx) = mpsc::sync_channel::<Msg>(1);
        assert!(enqueue(&tx, lost(), Msg::Line(PathBuf::from("a"), "one".into())));
        assert!(!enqueue(&tx, lost(), Msg::Line(PathBuf::from("b"), "two".into())));
    }

    #[test]
    fn worker_writes_queued_lines_in_order_and_drains_on_close() {
        let (dir, path) = temp_log("queue");
        let tx = spawn_worker(MAX_BYTES, 64, lost()).unwrap();
        for i in 0..20 {
            assert!(enqueue(&tx, lost(), Msg::Line(path.clone(), format!("q{i}"))));
        }
        let (done, wait) = mpsc::channel();
        tx.send(Msg::Close(done)).unwrap();
        wait.recv_timeout(Duration::from_secs(5)).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<String> = text.lines().map(str::to_string).collect();
        assert_eq!(lines, (0..20).map(|i| format!("q{i}")).collect::<Vec<_>>());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn logger_reopens_after_close_and_erase() {
        let (dir, path) = temp_log("reopen");
        let mut logger = Logger::new(MAX_BYTES);
        logger.line(path.clone(), "before".into());
        logger.close_all();
        std::fs::remove_file(&path).unwrap();
        logger.line(path.clone(), "after".into());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "after\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn appended_line_keeps_the_exact_audit_fields() {
        let (dir, path) = temp_log("fields");
        let entry = Entry { unix: 1_765_195_200, cmd: "type", tab: Some(4), host: "example.com" };
        let mut sink = Sink::new(path.clone(), MAX_BYTES);
        sink.append(&entry.line());
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "2025-12-08T12:00:00Z type tab=4 host=example.com\n"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn last_line_is_written_without_a_flush_or_close() {
        let (dir, path) = temp_log("crash");
        let mut sink = Sink::new(path.clone(), MAX_BYTES);
        sink.append("last-line");
        // No drop/flush: a crash right here must still leave the written line in the file.
        std::mem::forget(sink);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "last-line\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn file_permissions_are_not_changed_by_append() {
        let (dir, path) = temp_log("perms");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, "kept\n").unwrap();
        let mut perms = std::fs::metadata(&path).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&path, perms).unwrap();
        let mut sink = Sink::new(path.clone(), MAX_BYTES);
        sink.append("ignored");
        let meta = std::fs::metadata(&path).unwrap();
        assert!(meta.permissions().readonly(), "readonly attribute must stay as the user left it");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "kept\n");
        let mut perms = meta.permissions();
        perms.set_readonly(false);
        let _ = std::fs::set_permissions(&path, perms);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn flush_answers_after_the_queued_lines_are_on_disk() {
        let (dir, path) = temp_log("flush");
        let tx = spawn_worker(MAX_BYTES, 64, lost()).unwrap();
        for i in 0..20 {
            assert!(enqueue(&tx, lost(), Msg::Line(path.clone(), format!("f{i}"))));
        }
        let (done, wait) = mpsc::channel();
        flush_on(&tx, Box::new(move |ok| done.send(ok).unwrap()));
        assert!(wait.recv_timeout(Duration::from_secs(5)).unwrap());
        assert_eq!(std::fs::read_to_string(&path).unwrap().lines().count(), 20);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn flush_on_a_full_queue_reports_failure_without_blocking() {
        let (tx, _rx) = mpsc::sync_channel::<Msg>(1);
        assert!(enqueue(&tx, lost(), Msg::Line(PathBuf::from("a"), "one".into())));
        let (done, wait) = mpsc::channel();
        flush_on(&tx, Box::new(move |ok| done.send(ok).unwrap()));
        assert_eq!(wait.try_recv(), Ok(false));
    }

    #[test]
    fn flush_reports_a_line_that_could_not_be_written() {
        let (dir, path) = temp_log("flush-fail");
        std::fs::create_dir_all(&path).unwrap();
        let tx = spawn_worker(MAX_BYTES, 8, lost()).unwrap();
        assert!(enqueue(&tx, lost(), Msg::Line(path, "lost".into())));
        let (done, wait) = mpsc::channel();
        flush_on(&tx, Box::new(move |ok| done.send(ok).unwrap()));
        assert_eq!(wait.recv_timeout(Duration::from_secs(5)), Ok(false));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn lost() -> &'static Lost {
        Box::leak(Box::default())
    }

    #[test]
    fn lines_lost_to_a_full_queue_are_counted_and_written_later() {
        let (dir, path) = temp_log("lost");
        let lost = lost();
        let (tx, rx) = mpsc::sync_channel::<Msg>(1);
        assert!(enqueue(&tx, lost, Msg::Line(path.clone(), "kept".into())));
        assert!(!enqueue(&tx, lost, Msg::Line(path.clone(), "lost-1".into())));
        assert!(!enqueue(&tx, lost, Msg::Line(path.clone(), "lost-2".into())));
        drop(tx);
        run_worker(rx, MAX_BYTES, lost);
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.lines().filter(|l| l.ends_with(" dropped count=2")).count(), 1, "{text}");
        assert!(text.contains("kept\n") && !text.contains("lost-"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_panicking_flush_callback_does_not_stop_the_log() {
        let (dir, path) = temp_log("panic");
        let tx = spawn_worker(MAX_BYTES, 8, lost()).unwrap();
        assert!(enqueue(&tx, lost(), Msg::Line(path.clone(), "one".into())));
        flush_on(&tx, Box::new(|_| panic!("flush done")));
        let (done, wait) = mpsc::channel();
        flush_on(&tx, Box::new(move |ok| done.send(ok).unwrap()));
        assert_eq!(wait.recv_timeout(Duration::from_secs(5)), Ok(true));
        let noted = std::fs::read_to_string(path.with_file_name("app.log")).unwrap();
        assert!(noted.contains("callback panicked"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
