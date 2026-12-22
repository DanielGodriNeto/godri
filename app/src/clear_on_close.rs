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
    /// Extension storage (and extension pages). Its own choice: it is not site data.
    pub extensions: bool,
}

/// Storage locations inside the WebView2 profile. The UI origin is never cleared; unknown
/// origins are left alone. Normal tabs, popups and DevTools share the default profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Normal,
    Popup,
    DevTools,
    Extension,
    /// The embedded UI (`http://tandem.localhost/`).
    Ui,
    /// Anything unrecognised: leave it alone.
    Unknown,
}

/// A kind of data a `Plan` can erase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StorageKind {
    Cookies,
    Cache,
    History,
    SiteData,
    Permissions,
    Extensions,
}

/// Classifies an address into the profile origin whose storage it uses. Exact UI origin only:
/// lookalike hosts stay normal sites. Extension and DevTools pages have their own origins.
pub fn origin_of(uri: &str) -> Origin {
    let Ok(parsed) = uri.parse::<wry::http::Uri>() else { return Origin::Unknown };
    if crate::protocol::ui_origin_ok(&parsed) {
        return Origin::Ui;
    }
    match parsed.scheme_str() {
        Some("http" | "https") => match parsed.host() {
            Some(_) => Origin::Normal,
            None => Origin::Unknown,
        },
        Some("chrome-extension" | "edge-extension" | "extension") => match parsed.host() {
            Some(_) => Origin::Extension,
            None => Origin::Unknown,
        },
        Some("devtools") => Origin::DevTools,
        _ => Origin::Unknown,
    }
}

impl Plan {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// The storage matrix: whether `kind` from `origin` is erased by this plan. The UI origin
    /// and unknown origins are never erased. Extension origins only go when `extensions` is
    /// chosen, even if `site_data` is on.
    pub fn clears(&self, kind: StorageKind, origin: Origin) -> bool {
        if matches!(origin, Origin::Ui | Origin::Unknown) {
            return false;
        }
        if origin == Origin::Extension {
            return self.extensions && matches!(kind, StorageKind::Cookies | StorageKind::Cache | StorageKind::SiteData | StorageKind::Extensions);
        }
        match kind {
            StorageKind::Cookies => self.cookies,
            StorageKind::Cache => self.cache,
            StorageKind::History => self.history,
            StorageKind::SiteData => self.site_data,
            StorageKind::Permissions => self.permissions,
            StorageKind::Extensions => false,
        }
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
    /// The marker is there but cannot be understood: restore nothing and erase nothing.
    Unknown,
}

pub fn at_start_in(marker: &Path, first_instance: bool) -> StartAction {
    match (pending_in(marker), first_instance) {
        (Ok(None), _) => StartAction::Normal,
        (Ok(Some(plan)), true) => StartAction::ClearFirst(plan),
        (Err(_), true) => StartAction::Unknown,
        (_, false) => StartAction::Wait,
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

/// The plan a previous run left unfinished. A missing marker or an empty plan is nothing. An
/// error means the marker is there but cannot be understood (a corrupt one is set aside, not
/// deleted).
pub fn pending_in(marker: &Path) -> std::io::Result<Option<Plan>> {
    let parsed = match std::fs::read_to_string(marker) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        read => read.and_then(|text| serde_json::from_str::<Plan>(&text).map_err(|_| std::io::ErrorKind::InvalidData.into())),
    };
    if parsed.as_ref().is_err_and(|e| e.kind() == std::io::ErrorKind::InvalidData) {
        store::set_aside(marker);
    }
    parsed.map(|plan| Some(plan).filter(|p| !p.is_empty()))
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
/// `history` takes everything that records where the user went: the history file, the semantic
/// history index (`semantic.bin`), the site-reuse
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
        names.extend(["history.json", crate::history_log::JOURNAL, crate::embed_index::FILE, crate::feeds::ITEMS_FILE, crate::reuse::FILE_NAME, crate::session::FILE, crate::rules::FILE, AGENT_LOG, AGENT_LOG_OLD, RESEARCH_LOG, RESEARCH_LOG_OLD]);
    }
    if plan.permissions {
        names.push(crate::permissions::FILE);
    }
    names.into_iter().fold(true, |all, name| crate::reuse::erase_at_checked(&dir.join(name)) && all)
}

/// Erases the Servo data folder of the active named profile when the plan clears
/// engine browsing data. The default profile keeps Servo in memory (no folder).
/// Only the active named profile's own `servo` folder is touched; an invalid
/// slug or a missing folder is left alone.
pub fn erase_servo_in(local: &Path, active: Option<&str>, plan: &Plan) -> bool {
    let removes_engine = plan.cookies || plan.cache || plan.history || plan.site_data;
    if !removes_engine {
        return true;
    }
    let Some(slug) = active else { return true };
    if crate::profiles::validate_slug(slug).is_err() {
        return false;
    }
    let Some(dir) = crate::profiles::servo_dir_for(local, Some(slug)) else { return true };
    match std::fs::symlink_metadata(&dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => true,
        Err(_) => false,
        Ok(meta) if meta.file_type().is_symlink() || !meta.is_dir() => false,
        Ok(_) => std::fs::remove_dir_all(&dir).is_ok(),
    }
}

/// `erase_servo_in` with the process environment.
pub fn erase_servo_profile(plan: &Plan) -> bool {
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let Some(local) = local else { return true };
    erase_servo_in(&local, crate::profiles::active_slug().as_deref(), plan)
}

/// `erase_files_in` on the Godri data folder, plus the active named profile's
/// Servo folder when engine data is being cleared.
pub fn erase_files(plan: &Plan) -> bool {
    if plan.history {
        crate::agent::log::close_all();
    }
    let files_ok = store::data_dir().is_none_or(|dir| erase_files_in(&dir, plan));
    files_ok & erase_servo_profile(plan)
}

/// JavaScript run in the UI view before the engine clear, to keep the settings the UI stores in
/// its own origin (`localStorage` on `http://tandem.localhost/`).
pub const UI_SNAPSHOT_JS: &str = "(()=>{try{const e=[];for(let i=0;i<localStorage.length;i++){const k=localStorage.key(i);e.push([k,localStorage.getItem(k)]);}return e;}catch(_){return null;}})()";

pub fn ui_storage_snapshot_script() -> &'static str {
    UI_SNAPSHOT_JS
}

/// Parses the JSON array returned by `UI_SNAPSHOT_JS`. `None` when it is not a string pair list.
pub fn parse_ui_snapshot(json: &str) -> Option<Vec<(String, String)>> {
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    let items = value.as_array()?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let pair = item.as_array()?;
        if pair.len() != 2 {
            return None;
        }
        out.push((pair[0].as_str()?.to_string(), pair[1].as_str()?.to_string()));
    }
    Some(out)
}

/// Script that puts the saved UI `localStorage` entries back after the engine clear.
pub fn ui_storage_restore_script(entries: &[(String, String)]) -> String {
    let json = serde_json::to_string(entries).unwrap_or_else(|_| "[]".into());
    format!("(()=>{{try{{const e={json};for(const [k,v] of e)localStorage.setItem(k,v);}}catch(_){{}}}})()")
}

/// Relative paths inside the WebView2 profile that belong to extension storage. Only these
/// exact stores are removed; site data, the UI origin data and unknown folders stay.
const EXTENSION_STORES: &[&str] = &[
    "Local Extension Settings",
    "Sync Extension Settings",
    "Extension State",
    "Extension Rules",
    "Extension Activity",
];
/// Extension entries in the shared `IndexedDB` folder, identified strictly by origin prefix.
const EXTENSION_INDEXED_PREFIXES: &[&str] = &["chrome-extension_", "edge-extension_"];

/// Erases extension storage inside `profile` without touching the profile folder itself, site
/// data, the UI origin or unknown folders. `root` is the app's WebView2 user data folder; the
/// profile must be its `EBWebView\Default` (or `EBWebView\Profile N`) directory. Refuses any
/// other folder so the wrong profile is never erased. True when everything targeted is gone.
pub fn clear_extension_storage_in(profile: &Path, root: &Path) -> bool {
    let (Ok(profile), Ok(root)) = (profile.canonicalize(), root.canonicalize()) else { return false };
    if !profile.is_dir() || !profile.starts_with(&root) || profile == root {
        return false;
    }
    let Some(name) = profile.file_name().and_then(|n| n.to_str()) else { return false };
    let profile_name_ok = name.eq_ignore_ascii_case("Default") || name.to_ascii_lowercase().starts_with("profile ");
    let parent_ok = profile.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str()).is_some_and(|n| n.eq_ignore_ascii_case("EBWebView"));
    if !profile_name_ok || !parent_ok {
        return false;
    }
    let mut all = true;
    for store in EXTENSION_STORES {
        all &= remove_store(&profile.join(store));
    }
    let indexed = profile.join("IndexedDB");
    if let Ok(entries) = std::fs::read_dir(&indexed) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if EXTENSION_INDEXED_PREFIXES.iter().any(|p| name.starts_with(p)) {
                all &= remove_store(&entry.path());
            }
        }
    }
    all
}

/// Removes one known store inside the profile; missing is fine, a symlink is left alone.
fn remove_store(path: &Path) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(path) else { return true };
    if meta.file_type().is_symlink() {
        return true;
    }
    let outcome = if meta.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) };
    outcome.is_ok()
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
        assert!(!plan.cache && !plan.history && !plan.permissions && !plan.extensions);
    }

    #[test]
    fn permissions_are_never_implied_by_another_choice() {
        let all_but = Plan { cookies: true, cache: true, history: true, site_data: true, permissions: false, ..Plan::default() };
        assert!(!all_but.permissions);
        let only_permissions = Plan { permissions: true, ..Plan::default() };
        assert_eq!(engine_kinds(&only_permissions), 0);
    }

    #[test]
    fn engine_kinds_never_include_passwords_autofill_or_downloads() {
        use webview2_com::Microsoft::Web::WebView2::Win32::*;
        let everything = Plan { cookies: true, cache: true, history: true, site_data: true, permissions: true, extensions: true };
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

    const ALL_FILES: [&str; 16] = [
        "history.json", "history.jsonl", "semantic.bin", "feed-items.json", "feeds.json", "site-reuse.json", "session.json", "engine-rules.json", "permissions.json", "bookmarks.json", "notes.json", "reading.json", "sessions.json", "tilelayouts.json", "webpanels.json", "site_prefs.json",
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
        for gone in ["history.json", "history.jsonl", "semantic.bin", "feed-items.json", "site-reuse.json", "session.json", "engine-rules.json", "agent.log", "obscura-audit.log"] {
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
    fn a_corrupt_marker_is_unknown_and_kept_aside_and_an_empty_plan_is_nothing() {
        let marker = temp_marker("corrupt");
        std::fs::write(&marker, "{not json").unwrap();
        assert_eq!(at_start_in(&marker, true), StartAction::Unknown);
        assert!(!marker.exists());
        assert!(marker.with_extension("json.corrupt").exists());
        std::fs::write(&marker, "{}").unwrap();
        assert_eq!(at_start_in(&marker, true), StartAction::Normal);
        std::fs::remove_dir_all(marker.parent().unwrap()).unwrap();
    }

    #[test]
    fn the_plan_holds_the_extensions_choice_separately() {
        let s = Settings::from_value(json!({"clearOnClose": {"enabled": true, "extensions": true}})).unwrap();
        let plan = s.clear_on_close().unwrap();
        assert!(plan.extensions);
        assert!(!plan.cookies && !plan.cache && !plan.history && !plan.site_data && !plan.permissions);
    }

    #[test]
    fn origins_are_classified_and_the_ui_origin_is_excluded_from_every_choice() {
        assert_eq!(origin_of("http://tandem.localhost/index.html"), Origin::Ui);
        assert_eq!(origin_of("http://TANDEM.localhost:80/"), Origin::Ui);
        assert_eq!(origin_of("http://tandem.localhost.evil.com/"), Origin::Normal);
        assert_eq!(origin_of("https://example.com/a"), Origin::Normal);
        assert_eq!(origin_of("chrome-extension://abcdef/popup.html"), Origin::Extension);
        assert_eq!(origin_of("edge-extension://abcdef/popup.html"), Origin::Extension);
        assert_eq!(origin_of("devtools://devtools/bundled/inspector.html"), Origin::DevTools);
        assert_eq!(origin_of("file:///C:/secret.html"), Origin::Unknown);
        assert_eq!(origin_of("about:blank"), Origin::Unknown);
        assert_eq!(origin_of("not a url"), Origin::Unknown);

        let everything = Plan { cookies: true, cache: true, history: true, site_data: true, permissions: true, extensions: true };
        for kind in [StorageKind::Cookies, StorageKind::Cache, StorageKind::History, StorageKind::SiteData, StorageKind::Permissions, StorageKind::Extensions] {
            assert!(!everything.clears(kind, Origin::Ui), "UI {kind:?} must survive");
            assert!(!everything.clears(kind, Origin::Unknown), "unknown origin {kind:?} must survive");
        }
    }

    #[test]
    fn the_storage_matrix_covers_normal_popups_devtools_and_extensions() {
        let nothing = Plan::default();
        let only_site = Plan { site_data: true, ..Plan::default() };
        let only_ext = Plan { extensions: true, ..Plan::default() };
        let all = Plan { cookies: true, cache: true, history: true, site_data: true, permissions: true, extensions: true };
        let origins = [Origin::Normal, Origin::Popup, Origin::DevTools];
        for origin in origins {
            for kind in [StorageKind::Cookies, StorageKind::Cache, StorageKind::History, StorageKind::SiteData, StorageKind::Permissions] {
                assert!(!nothing.clears(kind, origin), "off must keep {kind:?} at {origin:?}");
                assert!(all.clears(kind, origin), "all must clear {kind:?} at {origin:?}");
            }
            assert!(only_site.clears(StorageKind::SiteData, origin), "site data covers {origin:?}");
            assert!(!only_site.clears(StorageKind::Cookies, origin));
            assert!(!only_site.clears(StorageKind::Extensions, origin), "extension storage is not site data");
            assert!(!only_ext.clears(StorageKind::Extensions, origin), "extension storage only lives in the extension origin");
        }
        assert!(only_ext.clears(StorageKind::SiteData, Origin::Extension));
        assert!(only_ext.clears(StorageKind::Extensions, Origin::Extension));
        assert!(!only_site.clears(StorageKind::SiteData, Origin::Extension), "extensions need their own option");
        assert!(!all.clears(StorageKind::SiteData, Origin::Ui));
        assert!(!all.clears(StorageKind::Extensions, Origin::Ui));
    }

    #[test]
    fn ui_local_storage_snapshot_restores_preferences_safely() {
        let parsed = parse_ui_snapshot(r#"[["tandem.themes","{\"a\":1}"],["tandem.panel","left"]]"#).unwrap();
        assert_eq!(parsed, vec![("tandem.themes".into(), "{\"a\":1}".into()), ("tandem.panel".into(), "left".into())]);
        let script = ui_storage_restore_script(&parsed);
        assert!(script.contains("tandem.themes"));
        assert!(script.contains("localStorage.setItem"));
        assert!(parse_ui_snapshot("null").is_none());
        assert!(parse_ui_snapshot("not json").is_none());
        assert_eq!(parse_ui_snapshot("[]").unwrap(), Vec::<(String, String)>::new());
        assert!(ui_storage_snapshot_script().contains("localStorage.length"));
    }

    fn profile_tree(tag: &str) -> (PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("godri-profile-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let profile = root.join("EBWebView").join("Default");
        std::fs::create_dir_all(profile.join("Local Extension Settings").join("ext-a")).unwrap();
        std::fs::create_dir_all(profile.join("Sync Extension Settings").join("ext-a")).unwrap();
        std::fs::create_dir_all(profile.join("Extension State")).unwrap();
        std::fs::create_dir_all(profile.join("IndexedDB").join("chrome-extension_abc_0.indexeddb.leveldb")).unwrap();
        std::fs::create_dir_all(profile.join("IndexedDB").join("http_example.com_0.indexeddb.leveldb")).unwrap();
        std::fs::create_dir_all(profile.join("Local Storage").join("leveldb")).unwrap();
        std::fs::create_dir_all(profile.join("Unknown Origin")).unwrap();
        for dir in [
            profile.join("Local Extension Settings").join("ext-a"),
            profile.join("Sync Extension Settings").join("ext-a"),
            profile.join("Extension State"),
            profile.join("IndexedDB").join("chrome-extension_abc_0.indexeddb.leveldb"),
            profile.join("IndexedDB").join("http_example.com_0.indexeddb.leveldb"),
            profile.join("Local Storage").join("leveldb"),
            profile.join("Unknown Origin"),
        ] {
            std::fs::write(dir.join("data"), b"secret").unwrap();
        }
        std::fs::write(profile.join("Local Storage").join("leveldb").join("data"), b"tandem.localhost").unwrap();
        (root, profile)
    }

    #[test]
    fn extension_clear_only_touches_extension_storage_inside_the_checked_profile() {
        let (root, profile) = profile_tree("ext");
        assert!(clear_extension_storage_in(&profile, &root));
        assert!(!profile.join("Local Extension Settings").exists());
        assert!(!profile.join("Sync Extension Settings").exists());
        assert!(!profile.join("Extension State").exists());
        assert!(!profile.join("IndexedDB").join("chrome-extension_abc_0.indexeddb.leveldb").exists());
        assert!(profile.join("IndexedDB").join("http_example.com_0.indexeddb.leveldb").exists(), "site IndexedDB stays");
        assert!(profile.join("Local Storage").join("leveldb").join("data").exists(), "UI/site localStorage stays");
        assert!(profile.join("Unknown Origin").join("data").exists(), "unknown origin stays");
        assert!(profile.exists(), "profile folder itself is never removed");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn erase_servo_removes_only_the_active_named_profile_when_engine_data_is_cleared() {
        let root = std::env::temp_dir().join(format!("godri-servo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let local = root.join("local");
        let servo_a = local.join("Godri").join("profiles").join("a").join("servo");
        let servo_b = local.join("Godri").join("profiles").join("b").join("servo");
        let servo_default = local.join("Godri").join("servo");
        for dir in [&servo_a, &servo_b, &servo_default] {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join("cookie_jar.json"), b"{}").unwrap();
        }
        assert!(erase_servo_in(&local, None, &Plan { cookies: true, ..Plan::default() }));
        assert!(servo_default.join("cookie_jar.json").exists(), "default profile is never touched");
        assert!(erase_servo_in(&local, Some("a"), &Plan { extensions: true, ..Plan::default() }));
        assert!(servo_a.join("cookie_jar.json").exists(), "only engine-data choices remove servo");
        assert!(erase_servo_in(&local, Some("a"), &Plan { cookies: true, ..Plan::default() }));
        assert!(!servo_a.exists());
        assert!(servo_b.join("cookie_jar.json").exists(), "another profile's servo stays");
        assert!(!erase_servo_in(&local, Some("../a"), &Plan { history: true, ..Plan::default() }));
        assert!(marker_stays_for_invalid_profile(&local));
        std::fs::remove_dir_all(&root).unwrap();
    }

    fn marker_stays_for_invalid_profile(local: &Path) -> bool {
        local.join("Godri").join("profiles").join("b").join("servo").exists()
    }

    #[test]
    fn extension_clear_refuses_another_profile_or_a_bad_layout() {
        let (root, profile) = profile_tree("guard");
        let other_root = std::env::temp_dir().join(format!("godri-profile-other-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&other_root);
        std::fs::create_dir_all(&other_root).unwrap();
        assert!(!clear_extension_storage_in(&profile, &other_root), "profile outside the expected folder is refused");
        assert!(profile.join("Local Extension Settings").join("ext-a").exists(), "nothing was erased");
        assert!(!clear_extension_storage_in(&root, &root), "the root itself is never a profile");
        assert!(!clear_extension_storage_in(&root.join("EBWebView").join("NotDefault"), &root));
        std::fs::remove_dir_all(&root).unwrap();
        std::fs::remove_dir_all(&other_root).unwrap();
    }

    #[test]
    fn an_unreadable_marker_is_unknown_and_stays() {
        let marker = temp_marker("locked");
        mark_pending_in(&marker, &Plan { history: true, ..Plan::default() });
        let held = store::hold(&marker, 0);
        assert_eq!(at_start_in(&marker, true), StartAction::Unknown);
        drop(held);
        assert!(marker.exists());
        std::fs::remove_dir_all(marker.parent().unwrap()).unwrap();
    }
}
