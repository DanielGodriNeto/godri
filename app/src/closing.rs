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

/// Saves the history, then the queued files, both within `limit`. A third of it is kept
/// for the files, so a stuck history cannot use it all.
pub fn finish(limit: Duration, history: impl FnOnce(Duration) -> bool, files: impl FnOnce(Duration) -> bool) -> Report {
    let deadline = Instant::now() + limit;
    let history = history(limit - limit / 3);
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

fn first_time(seen: &Mutex<HashSet<(PathBuf, bool)>>, path: &Path, erase: bool) -> bool {
    seen.lock().unwrap_or_else(PoisonError::into_inner).insert((path.to_path_buf(), erase))
}

fn notice(path: &Path, erase: bool) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let what = if erase { "apagar" } else { "salvar" };
    format!("Não consegui {what} {name}. Vou tentar de novo enquanto o Godri estiver aberto.")
}

fn lost_notice(path: &Path, erase: bool) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let what = if erase { "apagar" } else { "salvar" };
    format!("Não consegui {what} {name}.")
}

/// Erases after the queue drained. The erase runs even when it did not (it drops what is
/// queued for each file), but then the answer is false and the clear stays pending.
pub fn erase_after_drain(drain: impl FnOnce() -> bool, erase: impl FnOnce() -> bool) -> bool {
    let drained = drain();
    erase() && drained
}

/// What the user reads when a file was protected because it could not be read.
fn unreadable_notice(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    format!("Não consegui ler {name}. Não vou alterar esse arquivo até o Godri reiniciar.")
}

/// Starts the file writer. `notify` runs on its thread and must only post: one call per file.
pub fn start_writer(notify: impl Fn(String) + Send + Sync + 'static) -> bool {
    let seen = Mutex::default();
    crate::writer::init(move |path, error| {
        if crate::writer::is_unreadable(error) {
            crate::writer::log_unreadable(path);
            notify(unreadable_notice(path));
            return;
        }
        let erase = crate::writer::is_erase(error);
        crate::writer::log_failure(path, erase);
        // A lost save or erase answers something the user just did: told every time.
        if crate::writer::is_lost(error) {
            notify(lost_notice(path, erase));
        } else if first_time(&seen, path, erase) {
            notify(notice(path, erase));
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
    fn a_stuck_history_still_leaves_time_for_the_files() {
        let limit = Duration::from_millis(600);
        let mut left = Duration::ZERO;
        let report = finish(
            limit,
            |d| {
                std::thread::sleep(d);
                false
            },
            |d| {
                left = d;
                true
            },
        );
        assert!(left >= Duration::from_millis(100), "files got {left:?}");
        assert!(left <= limit);
        assert_eq!(report, Report { history: false, files: true });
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
        assert!(first_time(&seen, Path::new("a.json"), false));
        assert!(!first_time(&seen, Path::new("a.json"), false));
        assert!(first_time(&seen, Path::new("a.json"), true), "an erase is another notice");
        assert!(first_time(&seen, Path::new("b.json"), false));
        assert!(notice(Path::new("dir/a.json"), true).starts_with("Não consegui apagar a.json."));
        assert!(notice(Path::new("dir/a.json"), false).starts_with("Não consegui salvar a.json."));
    }

    #[test]
    fn a_clear_after_a_failed_drain_keeps_its_marker() {
        use crate::clear_on_close::{marker_path, run_exit_in, ExitSteps, Plan};
        struct Steps {
            drained: bool,
            erased: bool,
        }
        impl ExitSteps for Steps {
            fn save_session(&mut self) {}
            fn hide_window(&mut self) {}
            fn destroy_views(&mut self) -> bool {
                true
            }
            fn clear_engine(&mut self) -> bool {
                true
            }
            fn erase_files(&mut self) -> bool {
                let drained = self.drained;
                erase_after_drain(|| drained, || {
                    self.erased = true;
                    true
                })
            }
        }
        let dir = std::env::temp_dir().join(format!("godri-closing-marker-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let marker = dir.join(marker_path().and_then(|p| p.file_name().map(PathBuf::from)).unwrap_or_else(|| "clear".into()));
        let plan = Plan { history: true, ..Plan::default() };
        for drained in [false, true] {
            let mut steps = Steps { drained, erased: false };
            assert_eq!(run_exit_in(&marker, &plan, &mut steps), drained);
            assert!(steps.erased);
            assert_eq!(marker.exists(), !drained);
        }
        let _ = std::fs::remove_dir_all(&dir);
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
            .env("APPDATA", dir.join("appdata"))
            .env("LOCALAPPDATA", dir.join("local"))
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
        let (entered, wait_entered) = mpsc::channel();
        let (release, hold) = mpsc::channel::<()>();
        let hold = Mutex::new(hold);
        assert!(start_writer(move |message: String| {
            // Holds the writer thread on request, so that a save stays queued.
            if message.contains("hold.json") {
                let _ = entered.send(());
                let _ = hold.lock().unwrap().recv();
            }
            seen.lock().unwrap().push(message);
        }));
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
        std::fs::remove_dir_all(dir.join("blocked.json")).unwrap();
        assert!(crate::writer::barrier(CLOSE_LIMIT));
        // Windows ending the session: saved without a sync on this thread.
        store::save_to(&dir, "last.json", &7);
        let data: Option<Flush> = None;
        // SAFETY: a null window only reaches the default procedure; `data` outlives the call.
        unsafe { end_session_proc(HWND::default(), WM_ENDSESSION, WPARAM(1), LPARAM(0), 1, &data as *const _ as usize) };
        assert_eq!(std::fs::read_to_string(dir.join("last.json")).unwrap(), "7");
        assert_eq!(store::SYNCS.with(std::cell::Cell::get), 0);
        let log = std::fs::read_to_string(store::data_dir().unwrap().join("app.log")).unwrap();
        assert!(log.contains("write failed file=blocked.json") && !log.contains("godri-closing"), "{log}");
        // With saves still queued: an erase wins over them, and a profile copy sees them.
        let roaming = dir.join("appdata");
        let default = store::resolve_dir(&roaming);
        std::fs::create_dir_all(default.join("hold.json")).unwrap();
        std::fs::write(default.join("bookmarks.json"), "old").unwrap();
        store::save_to(&default, "hold.json", &1);
        wait_entered.recv_timeout(Duration::from_secs(10)).unwrap();
        store::save_to(&default, "bookmarks.json", &"new");
        store::save_to(&default, "reuse.json", &"stale");
        let profile = crate::profiles::create_next_profile_with_copy_in(&roaming, &dir.join("local"), Some("copia"), true, 1).unwrap();
        let copy = crate::profiles::data_root_for(&roaming, &profile.slug).join("bookmarks.json");
        let copied = std::fs::read_to_string(copy).unwrap();
        assert!(crate::reuse::erase_at_checked(&default.join("reuse.json")));
        std::fs::remove_dir_all(default.join("hold.json")).unwrap();
        release.send(()).unwrap();
        assert!(crate::writer::barrier(CLOSE_LIMIT));
        assert!(!default.join("reuse.json").exists(), "a stale save came back after the erase");
        assert_eq!(copied, "\"new\"", "the copy took the old value");
    }
}
