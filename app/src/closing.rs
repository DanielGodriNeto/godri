//! Closing the app without losing the last saves: one deadline for everything, a failure
//! that is never reported as success, and the Windows end-session message.

use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::WM_ENDSESSION;

/// Ceiling for the last saves when the app closes by itself.
pub const CLOSE_LIMIT: Duration = Duration::from_secs(6);
/// Windows ends a process that takes longer than about five seconds to answer.
const END_SESSION_LIMIT: Duration = Duration::from_secs(4);
/// Note left in the data folder when the last saves did not all reach the disk.
const FAILED_FILE: &str = "close-failed.txt";

/// What reached the disk before the deadline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Report {
    pub history: bool,
    pub files: bool,
}

impl Report {
    pub fn ok(self) -> bool {
        self.history && self.files
    }
}

/// Saves the history, then the queued files, both within `limit`.
pub fn finish(limit: Duration, history: impl FnOnce(Duration) -> bool, files: impl FnOnce(Duration) -> bool) -> Report {
    let deadline = Instant::now() + limit;
    let history = history(limit);
    let files = files(deadline.saturating_duration_since(Instant::now()));
    Report { history, files }
}

/// Writes down a failed close (no file names, no URLs). Waits briefly: the disk may be stuck.
pub fn record(dir: &Path, report: Report) {
    if report.ok() {
        return;
    }
    let time = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let line = format!("{time} history={} files={}\n", report.history, report.files);
    let file = dir.join(FAILED_FILE);
    let (done, wait) = mpsc::channel();
    std::thread::spawn(move || {
        let opened = std::fs::OpenOptions::new().create(true).append(true).open(file);
        let _ = done.send(opened.and_then(|mut f| f.write_all(line.as_bytes())).is_ok());
    });
    let _ = wait.recv_timeout(Duration::from_millis(500));
}

fn first_time(seen: &Mutex<HashSet<PathBuf>>, path: &Path) -> bool {
    seen.lock().unwrap_or_else(PoisonError::into_inner).insert(path.to_path_buf())
}

/// Starts the file writer. `notify` runs on its thread and must only post: one call per file.
pub fn start_writer(notify: impl Fn(String) + Send + Sync + 'static) -> bool {
    let seen = Mutex::default();
    crate::writer::init(move |path, _error| {
        if first_time(&seen, path) {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            notify(format!("Não consegui salvar {name}. Vou tentar de novo."));
        }
    })
}

type Flush = Box<dyn Fn(crate::writer::Done)>;

/// Saves what is queued when Windows ends the session: the process is killed right after
/// the answer, so no destructor runs. `history` flushes the journal.
pub fn watch_end_session(hwnd: isize, history: Option<Flush>) {
    let data = Box::into_raw(Box::new(history));
    // SAFETY: `hwnd` is this thread's window; `data` lives as long as the process.
    let _ = unsafe { SetWindowSubclass(HWND(hwnd as *mut _), Some(end_session_proc), 1, data as usize) };
}

unsafe extern "system" fn end_session_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, _id: usize, data: usize) -> LRESULT {
    if msg == WM_ENDSESSION && wparam.0 != 0 {
        crate::instance::announce_closing();
        // SAFETY: `data` is the box leaked by `watch_end_session`.
        let history = unsafe { &*(data as *const Option<Flush>) };
        let report = finish(END_SESSION_LIMIT, |limit| history.as_ref().is_none_or(|flush| drain(flush, limit)), crate::writer::barrier);
        if let Some(dir) = crate::store::data_dir() {
            record(&dir, report);
        }
    }
    // SAFETY: passing the message on unchanged.
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

fn drain(flush: &Flush, limit: Duration) -> bool {
    let (done, wait) = mpsc::channel();
    flush(Box::new(move |ok| {
        let _ = done.send(ok);
    }));
    wait.recv_timeout(limit) == Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history_log::{Journal, Op};
    use crate::library::HistoryEntry;
    use crate::store;
    use std::path::Path;

    /// The data folder of the child process; only the parent test sets it.
    const CHILD: &str = "GODRI_CLOSING_CHILD";

    #[test]
    fn both_parts_share_one_deadline() {
        let start = Instant::now();
        let limit = Duration::from_millis(400);
        let mut left = Duration::MAX;
        let report = finish(
            limit,
            |d| {
                std::thread::sleep(d.min(Duration::from_millis(150)));
                true
            },
            |d| {
                left = d;
                std::thread::sleep(d);
                false
            },
        );
        assert!(left <= Duration::from_millis(250), "files get what is left: {left:?}");
        assert!(start.elapsed() < limit * 3);
        assert_eq!(report, Report { history: true, files: false });
        assert!(!report.ok(), "a missed deadline is never a success");
    }

    #[test]
    fn only_a_failure_is_recorded() {
        let dir = std::env::temp_dir().join(format!("godri-closing-record-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        record(&dir, Report { history: true, files: true });
        assert!(!dir.join(FAILED_FILE).exists());
        record(&dir, Report { history: true, files: false });
        let text = std::fs::read_to_string(dir.join(FAILED_FILE)).unwrap();
        assert!(text.contains("files=false"), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn one_notice_per_file() {
        let seen = Mutex::default();
        assert!(first_time(&seen, Path::new("a.json")));
        assert!(!first_time(&seen, Path::new("a.json")));
        assert!(first_time(&seen, Path::new("b.json")));
    }

    /// The writer is process wide, so the scenario runs in a process of its own.
    #[test]
    fn closing_keeps_the_last_save_and_the_ui_thread_never_syncs() {
        let dir = std::env::temp_dir().join(format!("godri-closing-child-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "closing::tests::child_scenario", "--ignored"])
            .env(CHILD, &dir)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success() && text.contains("1 passed"), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[ignore = "run by closing_keeps_the_last_save_and_the_ui_thread_never_syncs"]
    fn child_scenario() {
        let Some(dir) = std::env::var_os(CHILD).map(std::path::PathBuf::from) else { return };
        let notices = std::sync::Arc::new(Mutex::new(Vec::new()));
        let seen = notices.clone();
        assert!(start_writer(move |message| seen.lock().unwrap().push(message)));
        let mut journal = Journal::open(dir.clone());
        store::SYNCS.with(|count| count.set(0));
        // A full queue: many files, each saved many times, then closed at once.
        for round in 0..100u32 {
            for file in 0..20 {
                store::save_to(&dir, &format!("f{file}.json"), &round);
                assert_eq!(store::load_from::<u32>(&dir, &format!("f{file}.json")), Some(round), "stale read");
            }
            let entry = HistoryEntry { id: u64::from(round), url: format!("https://e.test/{round}"), title: "t".into(), time: 0, typed_count: 0 };
            journal.record(Op::Visit { entry });
        }
        let report = finish(CLOSE_LIMIT, |d| journal.close_within(d), crate::writer::barrier);
        assert!(report.ok(), "{report:?}");
        for file in 0..20 {
            assert_eq!(std::fs::read_to_string(dir.join(format!("f{file}.json"))).unwrap(), "99");
        }
        assert_eq!(crate::history_log::load_from(&dir).len(), 100);
        assert_eq!(store::SYNCS.with(std::cell::Cell::get), 0, "the caller's thread synced");
        // A file that cannot be written: reported, noticed once, never a success.
        std::fs::create_dir_all(dir.join("blocked.json")).unwrap();
        store::save_to(&dir, "blocked.json", &1);
        for _ in 0..2 {
            let report = finish(Duration::from_secs(2), |_| true, crate::writer::barrier);
            assert!(!report.files);
        }
        assert_eq!(notices.lock().unwrap().len(), 1);
        assert_eq!(store::SYNCS.with(std::cell::Cell::get), 0);
    }
}
