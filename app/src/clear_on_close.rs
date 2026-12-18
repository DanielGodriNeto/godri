//! "Clear on close": what to erase when Godri quits (opt-in, off by default). This module is the
//! pure part: the plan, the marker that survives a clear that did not finish, and the rules for
//! who may clear. The WebView2 call lives in `webview2_ext`, the wiring in `main`.
//!
//! Order of events, so nothing races (`run_exit_in` holds it):
//! 1. The session is saved (only when `history` is off: with it on, the session is erased).
//! 2. The plan is written to `pending-clear.json` BEFORE anything is erased.
//! 3. Every page view (tabs, panels, agent tabs) is destroyed, so no page can write cookies or
//!    storage while or after the clear runs. If that cannot be guaranteed the clear is skipped
//!    and the marker stays.
//! 4. The async WebView2 clear runs; the app waits for it, at most `WAIT_AT_EXIT`.
//! 5. Done: the Godri files are erased and the marker is removed. Failed or timed out: the
//!    marker stays.
//! 6. On the next start, with a marker present, the clear runs (and finishes, at most
//!    `WAIT_AT_START`) before the session is restored or any tab is created.
//!
//! Only the Godri profile is touched: the WebView2 profile of this app, and files under its own
//! data folder. Default Servo tabs keep no profile on disk (`ServoBuilder` without a config
//! directory), so there is nothing of theirs to clear; named profiles pass a per-profile
//! `config_dir` and their Servo data lives under that profile's own folder.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::store;

const MARKER: &str = "pending-clear.json";
/// How long quitting waits for WebView2 to finish clearing.
pub const WAIT_AT_EXIT: Duration = Duration::from_secs(6);
/// How long a start waits for a leftover clear before it gives up and skips the session restore.
pub const WAIT_AT_START: Duration = Duration::from_secs(20);

/// What the user chose to erase. Every field is off until the user turns it on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Plan {
    pub cookies: bool,
    pub cache: bool,
    /// Godri's own history (and the site-reuse memory), plus the engine's browsing history.
    pub history: bool,
    /// Local storage, IndexedDB, service workers and the like.
    pub site_data: bool,
    /// The remembered site permissions. Never part of any other choice.
    pub permissions: bool,
}

impl Plan {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// Which WebView2 data kinds a plan covers (`COREWEBVIEW2_BROWSING_DATA_KINDS` bit flags).
/// Passwords, autofill, download history and settings are never in the list.
pub fn engine_kinds(plan: &Plan) -> i32 {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_BROWSING_DATA_KINDS_BROWSING_HISTORY as HISTORY, COREWEBVIEW2_BROWSING_DATA_KINDS_CACHE_STORAGE as CACHE_STORAGE,
        COREWEBVIEW2_BROWSING_DATA_KINDS_COOKIES as COOKIES, COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE as DISK_CACHE,
        COREWEBVIEW2_BROWSING_DATA_KINDS_FILE_SYSTEMS as FILE_SYSTEMS, COREWEBVIEW2_BROWSING_DATA_KINDS_INDEXED_DB as INDEXED_DB,
        COREWEBVIEW2_BROWSING_DATA_KINDS_LOCAL_STORAGE as LOCAL_STORAGE, COREWEBVIEW2_BROWSING_DATA_KINDS_SERVICE_WORKERS as SERVICE_WORKERS,
        COREWEBVIEW2_BROWSING_DATA_KINDS_WEB_SQL as WEB_SQL,
    };
    let mut kinds = 0;
    if plan.cookies {
        kinds |= COOKIES.0;
    }
    if plan.cache {
        kinds |= DISK_CACHE.0 | CACHE_STORAGE.0;
    }
    if plan.history {
        kinds |= HISTORY.0;
    }
    if plan.site_data {
        kinds |= FILE_SYSTEMS.0 | INDEXED_DB.0 | LOCAL_STORAGE.0 | WEB_SQL.0 | SERVICE_WORKERS.0;
    }
    kinds
}

/// What a start does about a clear a previous run left unfinished.
#[derive(Debug, PartialEq, Eq)]
pub enum StartAction {
    /// Nothing pending.
    Normal,
    /// Clear this first, before the session is restored or any tab exists.
    ClearFirst(Plan),
    /// Something is pending but another Godri is running on this profile: leave it alone (a
    /// clear would wipe that one's pages) and let the marker wait for a start with no other.
    Wait,
}

pub fn at_start_in(marker: &Path, first_instance: bool) -> StartAction {
    match (pending_in(marker), first_instance) {
        (None, _) => StartAction::Normal,
        (Some(plan), true) => StartAction::ClearFirst(plan),
        (Some(_), false) => StartAction::Wait,
    }
}

/// May this process clear at exit? Not while another Godri runs on the same profile.
pub fn may_clear(first_instance: bool) -> bool {
    first_instance
}

/// Writes the marker (atomically). Called before anything is erased.
pub fn mark_pending_in(marker: &Path, plan: &Plan) {
    if let Ok(bytes) = serde_json::to_vec(plan) {
        if let Some(dir) = marker.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = store::write_atomic(marker, &bytes);
    }
}

/// The plan a previous run left unfinished. A missing, empty or corrupt marker is nothing (a
/// corrupt one is set aside, not deleted).
pub fn pending_in(marker: &Path) -> Option<Plan> {
    let text = std::fs::read_to_string(marker).ok()?;
    match serde_json::from_str::<Plan>(&text) {
        Ok(plan) => Some(plan).filter(|p| !p.is_empty()),
        Err(_) => {
            store::set_aside(marker);
            None
        }
    }
}

/// Removes the marker once everything in it was erased.
pub fn mark_done_in(marker: &Path) {
    let _ = std::fs::remove_file(marker);
}

/// After the exit-time clear: finished means the marker goes; timed out means it stays.
pub fn after_exit_in(marker: &Path, finished: bool) {
    if finished {
        mark_done_in(marker);
    }
}

/// The side effects of an exit-time clear, in the order `run_exit_in` calls them.
pub trait ExitSteps {
    /// Writes the open tabs to disk.
    fn save_session(&mut self);
    /// Hides the window and stops any later session write.
    fn hide_window(&mut self);
    /// Destroys every page view. False when that cannot be guaranteed.
    fn destroy_views(&mut self) -> bool;
    /// Clears the engine data of the plan. True only when the engine said it finished.
    fn clear_engine(&mut self) -> bool;
    /// Erases the Godri files of the plan. False when one could not be removed.
    fn erase_files(&mut self) -> bool;
}

/// The exit-time clear: save the session (when it is kept), mark pending, destroy the views, clear,
/// erase, unmark. The marker stays unless every step before the unmark succeeded. True when the
/// clear finished.
pub fn run_exit_in(marker: &Path, plan: &Plan, steps: &mut dyn ExitSteps) -> bool {
    if !plan.history {
        steps.save_session();
    }
    mark_pending_in(marker, plan);
    steps.hide_window();
    let finished = steps.destroy_views() && steps.clear_engine() && steps.erase_files();
    after_exit_in(marker, finished);
    finished
}

/// Path of the marker in the Godri data folder.
pub fn marker_path() -> Option<PathBuf> {
    store::path(MARKER)
}

/// The agent audit log and the copy it rotates to: each line holds the host the agent worked on.
const AGENT_LOG: &str = "agent.log";
const AGENT_LOG_OLD: &str = "agent.log.1";
/// The research agent's own audit log (host and time of each site it opened) and its rotation.
const RESEARCH_LOG: &str = crate::obscura::audit::FILE;
const RESEARCH_LOG_OLD: &str = "obscura-audit.log.1";

/// Erases the Godri files a plan names, under `dir` (each with its `.corrupt` and `.tmp` copies).
/// `history` takes everything that records where the user went: the history file, the site-reuse
/// memory, the last session (`session.json`, whose tabs are not restored afterwards), the
/// engine choices learned per site and the audit logs of the agents (`agent.log` and `obscura-audit.log`, which list hosts).
/// `permissions` takes the permission file and nothing else.
/// Kept on purpose, because the user made or asked for them: bookmarks, notes, the reading list,
/// named sessions, tile layouts, web panels, per-site zoom and settings and the tab-grouping model.
/// Never touches anything outside `dir`.
/// True when every file is gone.
pub fn erase_files_in(dir: &Path, plan: &Plan) -> bool {
    let mut names: Vec<&str> = Vec::new();
    if plan.history {
        names.extend(["history.json", crate::feeds::ITEMS_FILE, crate::reuse::FILE_NAME, crate::session::FILE, crate::rules::FILE, AGENT_LOG, AGENT_LOG_OLD, RESEARCH_LOG, RESEARCH_LOG_OLD]);
    }
    if plan.permissions {
        names.push(crate::permissions::FILE);
    }
    names.into_iter().fold(true, |all, name| crate::reuse::erase_at_checked(&dir.join(name)) && all)
}

/// `erase_files_in` on the Godri data folder.
pub fn erase_files(plan: &Plan) -> bool {
    store::data_dir().is_none_or(|dir| erase_files_in(&dir, plan))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;
    use serde_json::json;

    #[test]
    fn off_by_default_and_when_nothing_is_chosen() {
        assert_eq!(Settings::default().clear_on_close(), None);
        let on_but_empty = Settings::from_value(json!({"clearOnClose": {"enabled": true}})).unwrap();
        assert_eq!(on_but_empty.clear_on_close(), None);
        let chosen_but_off = Settings::from_value(json!({"clearOnClose": {"enabled": false, "cookies": true}})).unwrap();
        assert_eq!(chosen_but_off.clear_on_close(), None);
        let not_a_bool = Settings::from_value(json!({"clearOnClose": {"enabled": "yes", "cookies": true}})).unwrap();
        assert_eq!(not_a_bool.clear_on_close(), None);
    }

    #[test]
    fn the_plan_holds_only_what_was_chosen() {
        let s = Settings::from_value(json!({"clearOnClose": {"enabled": true, "cookies": true, "siteData": true}})).unwrap();
        let plan = s.clear_on_close().unwrap();
        assert!(plan.cookies && plan.site_data);
        assert!(!plan.cache && !plan.history && !plan.permissions);
    }

    #[test]
    fn permissions_are_never_implied_by_another_choice() {
        let all_but = Plan { cookies: true, cache: true, history: true, site_data: true, permissions: false };
        assert!(!all_but.permissions);
        let only_permissions = Plan { permissions: true, ..Plan::default() };
        assert_eq!(engine_kinds(&only_permissions), 0);
    }

    #[test]
    fn engine_kinds_never_include_passwords_autofill_or_downloads() {
        use webview2_com::Microsoft::Web::WebView2::Win32::*;
        let everything = Plan { cookies: true, cache: true, history: true, site_data: true, permissions: true };
        let kinds = engine_kinds(&everything);
        for forbidden in [
            COREWEBVIEW2_BROWSING_DATA_KINDS_PASSWORD_AUTOSAVE.0,
            COREWEBVIEW2_BROWSING_DATA_KINDS_GENERAL_AUTOFILL.0,
            COREWEBVIEW2_BROWSING_DATA_KINDS_DOWNLOAD_HISTORY.0,
            COREWEBVIEW2_BROWSING_DATA_KINDS_SETTINGS.0,
            COREWEBVIEW2_BROWSING_DATA_KINDS_ALL_PROFILE.0,
        ] {
            assert_eq!(kinds & forbidden, 0, "bit {forbidden} must stay out");
        }
        assert_ne!(kinds & COREWEBVIEW2_BROWSING_DATA_KINDS_COOKIES.0, 0);
    }

    const ALL_FILES: [&str; 14] = [
        "history.json", "feed-items.json", "feeds.json", "site-reuse.json", "session.json", "engine-rules.json", "permissions.json", "bookmarks.json", "notes.json", "reading.json", "sessions.json", "tilelayouts.json", "webpanels.json", "site_prefs.json",
    ];

    /// A data folder with every file (and a `.corrupt` and `.tmp` copy of each) present.
    fn full_folder(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("godri-erase-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for name in ALL_FILES.into_iter().chain(["groups.json", "agent.log", "agent.log.1", "obscura-audit.log", "obscura-audit.log.1", "settings.json"]) {
            for suffix in ["", ".corrupt", ".tmp"] {
                std::fs::write(dir.join(format!("{name}{suffix}")), "https://secret.example/").unwrap();
            }
        }
        dir
    }

    fn left(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    #[test]
    fn history_takes_the_session_and_every_leftover_copy() {
        let dir = full_folder("history");
        erase_files_in(&dir, &Plan { history: true, ..Plan::default() });
        let kept = left(&dir);
        for gone in ["history.json", "feed-items.json", "site-reuse.json", "session.json", "engine-rules.json", "agent.log", "obscura-audit.log"] {
            assert!(!kept.iter().any(|n| n.starts_with(gone)), "{gone} must go, with its .tmp and .corrupt");
        }
        for stay in ["feeds.json", "permissions.json", "bookmarks.json", "notes.json", "reading.json", "sessions.json", "tilelayouts.json", "webpanels.json", "site_prefs.json", "groups.json", "settings.json"] {
            assert!(kept.contains(&stay.to_string()), "{stay} must stay");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn permissions_take_only_their_own_file() {
        let dir = full_folder("perm");
        erase_files_in(&dir, &Plan { permissions: true, ..Plan::default() });
        let kept = left(&dir);
        assert!(!kept.iter().any(|n| n.starts_with("permissions.json")));
        assert!(kept.contains(&"session.json".to_string()) && kept.contains(&"history.json".to_string()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn cookies_cache_and_site_data_touch_no_godri_file() {
        let dir = full_folder("engine-only");
        let before = left(&dir);
        erase_files_in(&dir, &Plan { cookies: true, cache: true, site_data: true, ..Plan::default() });
        assert_eq!(left(&dir), before);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Records each step and whether the marker existed when it ran.
    struct Recorder {
        marker: PathBuf,
        log: Vec<String>,
        destroys: bool,
        clears: bool,
        erases: bool,
    }

    impl Recorder {
        fn new(marker: &Path, destroys: bool, clears: bool) -> Self {
            Self { marker: marker.to_path_buf(), log: Vec::new(), destroys, clears, erases: true }
        }
        fn note(&mut self, step: &str) {
            let marked = if self.marker.exists() { "marked" } else { "unmarked" };
            self.log.push(format!("{step}:{marked}"));
        }
    }

    impl ExitSteps for Recorder {
        fn save_session(&mut self) {
            self.note("save");
        }
        fn hide_window(&mut self) {
            self.note("hide");
        }
        fn destroy_views(&mut self) -> bool {
            self.note("destroy");
            self.destroys
        }
        fn clear_engine(&mut self) -> bool {
            self.note("clear");
            self.clears
        }
        fn erase_files(&mut self) -> bool {
            self.note("erase");
            self.erases
        }
    }

    #[test]
    fn the_exit_runs_save_mark_destroy_clear_erase_unmark_in_that_order() {
        let marker = temp_marker("order");
        let mut steps = Recorder::new(&marker, true, true);
        assert!(run_exit_in(&marker, &Plan { cookies: true, ..Plan::default() }, &mut steps));
        assert_eq!(steps.log, ["save:unmarked", "hide:marked", "destroy:marked", "clear:marked", "erase:marked"]);
        assert!(!marker.exists(), "the marker goes only after the clear finished");
        std::fs::remove_dir_all(marker.parent().unwrap()).unwrap();
    }

    #[test]
    fn with_history_the_session_is_not_saved_first() {
        let marker = temp_marker("nosave");
        let mut steps = Recorder::new(&marker, true, true);
        run_exit_in(&marker, &Plan { history: true, ..Plan::default() }, &mut steps);
        assert!(!steps.log.iter().any(|s| s.starts_with("save")));
        std::fs::remove_dir_all(marker.parent().unwrap()).unwrap();
    }

    #[test]
    fn views_that_cannot_be_destroyed_skip_the_clear_and_keep_the_marker() {
        let marker = temp_marker("nodestroy");
        let plan = Plan { cookies: true, ..Plan::default() };
        let mut steps = Recorder::new(&marker, false, true);
        assert!(!run_exit_in(&marker, &plan, &mut steps));
        assert_eq!(steps.log, ["save:unmarked", "hide:marked", "destroy:marked"]);
        assert_eq!(at_start_in(&marker, true), StartAction::ClearFirst(plan));
        std::fs::remove_dir_all(marker.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_file_that_cannot_be_erased_keeps_the_marker() {
        let marker = temp_marker("noerase");
        let mut steps = Recorder::new(&marker, true, true);
        steps.erases = false;
        assert!(!run_exit_in(&marker, &Plan { history: true, ..Plan::default() }, &mut steps));
        assert!(marker.exists());
        std::fs::remove_dir_all(marker.parent().unwrap()).unwrap();
    }

    #[test]
    fn erasing_reports_a_copy_that_stays() {
        let dir = full_folder("stuck");
        // a directory named like a copy cannot be removed as a file
        std::fs::remove_file(dir.join("history.json.tmp")).unwrap();
        std::fs::create_dir(dir.join("history.json.tmp")).unwrap();
        assert!(!erase_files_in(&dir, &Plan { history: true, ..Plan::default() }));
        assert!(erase_files_in(&dir, &Plan { cookies: true, ..Plan::default() }));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_clear_that_did_not_finish_keeps_the_marker_and_erases_nothing() {
        let marker = temp_marker("noclear");
        let mut steps = Recorder::new(&marker, true, false);
        assert!(!run_exit_in(&marker, &Plan { history: true, ..Plan::default() }, &mut steps));
        assert!(!steps.log.iter().any(|s| s.starts_with("erase")));
        assert!(marker.exists());
        std::fs::remove_dir_all(marker.parent().unwrap()).unwrap();
    }

    fn temp_marker(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("godri-clear-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("pending-clear.json")
    }

    #[test]
    fn a_clear_that_timed_out_runs_first_on_the_next_start() {
        let marker = temp_marker("timeout");
        let plan = Plan { cookies: true, cache: true, ..Plan::default() };
        mark_pending_in(&marker, &plan);
        after_exit_in(&marker, false); // timed out: the marker must stay
        assert_eq!(at_start_in(&marker, true), StartAction::ClearFirst(plan));
        mark_done_in(&marker); // the start finished it
        assert_eq!(at_start_in(&marker, true), StartAction::Normal);
        std::fs::remove_dir_all(marker.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_finished_clear_leaves_no_marker() {
        let marker = temp_marker("done");
        mark_pending_in(&marker, &Plan { history: true, ..Plan::default() });
        after_exit_in(&marker, true);
        assert!(!marker.exists());
        assert_eq!(at_start_in(&marker, true), StartAction::Normal);
        std::fs::remove_dir_all(marker.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_second_instance_never_clears_and_keeps_the_marker() {
        assert!(may_clear(true));
        assert!(!may_clear(false));
        let marker = temp_marker("second");
        mark_pending_in(&marker, &Plan { cookies: true, ..Plan::default() });
        assert_eq!(at_start_in(&marker, false), StartAction::Wait);
        assert!(marker.exists());
        std::fs::remove_dir_all(marker.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_corrupt_or_empty_marker_is_nothing_and_is_kept_aside() {
        let marker = temp_marker("corrupt");
        std::fs::write(&marker, "{not json").unwrap();
        assert_eq!(at_start_in(&marker, true), StartAction::Normal);
        assert!(!marker.exists());
        assert!(marker.with_extension("json.corrupt").exists());
        std::fs::write(&marker, "{}").unwrap();
        assert_eq!(at_start_in(&marker, true), StartAction::Normal);
        std::fs::remove_dir_all(marker.parent().unwrap()).unwrap();
    }
}
