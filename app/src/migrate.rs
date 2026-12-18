//! One-time move of the data folders from the old product name to Godri (the I/O edge).
//!
//! Rules: the new folder wins whenever it exists; the old one is never touched then. When only
//! the old one exists it is renamed (atomic). If the rename fails (another volume, a lock), the
//! tree is copied to a staging folder, compared byte for byte, renamed into place, and only
//! then is the old tree deleted. Any failure leaves the old folder whole; `store::resolve_dir`
//! then keeps the app on the old folder until a later start succeeds.

use std::io;
use std::path::{Path, PathBuf};

/// What a migration did. Never carries a path, so it is safe to log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// No old folder: nothing to do.
    Nothing,
    /// Renamed in one step.
    Moved,
    /// Copied, verified, then the old folder removed.
    Copied,
    /// Copied and verified, but the old folder could not be fully removed (the new one is in use).
    CopiedOldRemains,
    /// Both folders exist: the new one is used, the old one is untouched.
    KeptBoth,
    /// Could not migrate: the old folder is intact.
    Failed,
}

impl Outcome {
    fn word(self) -> &'static str {
        match self {
            Outcome::Nothing => "nothing",
            Outcome::Moved => "moved",
            Outcome::Copied => "copied",
            Outcome::CopiedOldRemains => "copied_old_remains",
            Outcome::KeptBoth => "kept_both",
            Outcome::Failed => "failed",
        }
    }
}

/// The file operations a migration uses; tests swap them to force failures.
#[derive(Clone, Copy)]
pub struct Ops {
    pub rename: fn(&Path, &Path) -> io::Result<()>,
    pub copy_file: fn(&Path, &Path) -> io::Result<u64>,
}

pub const REAL: Ops = Ops { rename: |a, b| std::fs::rename(a, b), copy_file: |a, b| std::fs::copy(a, b) };

pub fn migrate_dir(old: &Path, new: &Path) -> Outcome {
    migrate_dir_with(old, new, REAL)
}

pub fn migrate_dir_with(old: &Path, new: &Path, ops: Ops) -> Outcome {
    if new.exists() {
        return if old.exists() { Outcome::KeptBoth } else { Outcome::Nothing };
    }
    if !old.is_dir() {
        return Outcome::Nothing;
    }
    if let Some(parent) = new.parent() {
        if std::fs::create_dir_all(parent).is_err() {
            return Outcome::Failed;
        }
    }
    if (ops.rename)(old, new).is_ok() {
        return Outcome::Moved;
    }
    copy_then_remove(old, new, ops)
}

fn staging_of(new: &Path) -> PathBuf {
    let mut name = new.as_os_str().to_owned();
    name.push(".migrating");
    PathBuf::from(name)
}

fn copy_then_remove(old: &Path, new: &Path, ops: Ops) -> Outcome {
    let staging = staging_of(new);
    let _ = std::fs::remove_dir_all(&staging);
    let staged = copy_tree(old, &staging, ops).is_ok() && trees_equal(old, &staging).unwrap_or(false);
    if !staged {
        let _ = std::fs::remove_dir_all(&staging);
        return Outcome::Failed;
    }
    if (ops.rename)(&staging, new).is_err() {
        let _ = std::fs::remove_dir_all(&staging);
        return Outcome::Failed;
    }
    // The new folder is complete and checked: only now may the old one go.
    if std::fs::remove_dir_all(old).is_ok() { Outcome::Copied } else { Outcome::CopiedOldRemains }
}

fn copy_tree(from: &Path, to: &Path, ops: Ops) -> io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let (source, target) = (entry.path(), to.join(entry.file_name()));
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy_tree(&source, &target, ops)?;
        } else if kind.is_file() {
            (ops.copy_file)(&source, &target)?;
        } else {
            return Err(io::Error::other("not a plain file or folder"));
        }
    }
    Ok(())
}

/// Same names, same sizes, same bytes.
fn trees_equal(a: &Path, b: &Path) -> io::Result<bool> {
    let list = |dir: &Path| -> io::Result<Vec<(std::ffi::OsString, bool)>> {
        let mut out = Vec::new();
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            out.push((entry.file_name(), entry.file_type()?.is_dir()));
        }
        out.sort();
        Ok(out)
    };
    let (left, right) = (list(a)?, list(b)?);
    if left != right {
        return Ok(false);
    }
    for (name, is_dir) in left {
        let (x, y) = (a.join(&name), b.join(&name));
        let same = if is_dir { trees_equal(&x, &y)? } else { std::fs::read(&x)? == std::fs::read(&y)? };
        if !same {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Appends `label outcome` with a unix time to `migration.log` in `dir`. The log carries no
/// paths. Skipped when there is nothing new to say (no old folder, or both exist: that would repeat on every start) and when `dir` does not exist (a failed run must not create the new folder).
pub fn log_result(dir: &Path, label: &str, outcome: Outcome) {
    use std::io::Write;
    if matches!(outcome, Outcome::Nothing | Outcome::KeptBoth) || !dir.is_dir() {
        return;
    }
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("migration.log")) {
        let _ = writeln!(file, "{secs} {label} {}", outcome.word());
    }
}

/// Migrates the roaming data folder (`%APPDATA%`). `%LOCALAPPDATA%\Tandem\extensions` is
/// deliberately left where it is: WebView2 keeps a reference to each installed extension's
/// folder, and moving it could silently break them. `store::resolve_dir` keeps using it.
/// Call before anything reads or writes Godri data.
pub fn run_in(roaming: Option<&Path>) {
    let Some(roaming) = roaming else { return };
    let outcome = migrate_dir(&roaming.join(crate::store::LEGACY_DIR), &roaming.join(crate::store::DIR));
    log_result(&roaming.join(crate::store::DIR), "appdata", outcome);
}

/// The WebView2 profile folder next to the exe is named after the exe (`tandem.exe.WebView2`
/// before the rename). Returns `(old, new)` for the running exe, or `None` when the exe already
/// has the old name.
pub fn webview_profile_dirs(exe: &Path) -> Option<(PathBuf, PathBuf)> {
    let (dir, name) = (exe.parent()?, exe.file_name()?.to_str()?);
    let old = dir.join(format!("{}.WebView2", crate::store::LEGACY_EXE));
    let new = dir.join(format!("{name}.WebView2"));
    (!name.eq_ignore_ascii_case(crate::store::LEGACY_EXE)).then_some((old, new))
}

/// Moves the old exe-named WebView2 profile (cookies, logins, site data) to the new name.
/// Skipped when `WEBVIEW2_USER_DATA_FOLDER` is set: then the profile is not exe-named.
fn run_webview_profile(log_dir: Option<&Path>) {
    if std::env::var_os("WEBVIEW2_USER_DATA_FOLDER").is_some() {
        return;
    }
    let Some((old, new)) = std::env::current_exe().ok().and_then(|exe| webview_profile_dirs(&exe)) else { return };
    let outcome = migrate_dir(&old, &new);
    if outcome == Outcome::Failed {
        // Without this WebView2 would create an empty new profile, and the next start would see
        // both folders and never retry. Keep this run on the old profile; the next start retries.
        std::env::set_var("WEBVIEW2_USER_DATA_FOLDER", &old);
    }
    if let Some(dir) = log_dir {
        log_result(dir, "webview", outcome);
    }
}

/// Migrations of the old Tandem names apply only to the default profile; named
/// profiles have their own roots and must never inherit or move Tandem data.
pub fn startup_runs_migrations(slug: Option<&str>) -> bool {
    slug.is_none()
}

pub fn run_at_startup() {
    if !startup_runs_migrations(crate::profiles::active_slug().as_deref()) {
        return;
    }
    let roaming = std::env::var_os("APPDATA").map(PathBuf::from);
    run_in(roaming.as_deref());
    run_webview_profile(roaming.map(|r| r.join(crate::store::DIR)).as_deref());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("godri-migrate-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn seed(dir: &Path) {
        std::fs::create_dir_all(dir.join("filters")).unwrap();
        std::fs::write(dir.join("settings.json"), b"{\"a\":1}").unwrap();
        std::fs::write(dir.join("filters").join("list.txt"), b"||ads^").unwrap();
    }

    fn no_rename(_: &Path, _: &Path) -> io::Result<()> {
        Err(io::Error::other("other volume"))
    }

    /// Rename fails for the first call only, as a cross-volume move would, then works.
    fn rename_only_staging(from: &Path, to: &Path) -> io::Result<()> {
        if from.to_string_lossy().ends_with(".migrating") { std::fs::rename(from, to) } else { Err(io::Error::other("other volume")) }
    }

    static COPIES: AtomicUsize = AtomicUsize::new(0);
    fn copy_second_fails(a: &Path, b: &Path) -> io::Result<u64> {
        if COPIES.fetch_add(1, Ordering::SeqCst) >= 1 { Err(io::Error::other("disk full")) } else { std::fs::copy(a, b) }
    }

    #[test]
    fn named_profiles_skip_tandem_migrations_but_the_default_runs_them() {
        assert!(startup_runs_migrations(None));
        assert!(!startup_runs_migrations(Some("trabalho")));
    }

    #[test]
    fn moves_the_old_folder_when_the_new_one_is_missing() {
        let base = scratch("move");
        seed(&base.join("Tandem"));
        assert_eq!(migrate_dir(&base.join("Tandem"), &base.join("Godri")), Outcome::Moved);
        assert!(!base.join("Tandem").exists());
        assert_eq!(std::fs::read(base.join("Godri").join("filters").join("list.txt")).unwrap(), b"||ads^");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn does_nothing_without_an_old_folder() {
        let base = scratch("none");
        assert_eq!(migrate_dir(&base.join("Tandem"), &base.join("Godri")), Outcome::Nothing);
        assert!(!base.join("Godri").exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn never_overwrites_an_existing_new_folder_and_leaves_the_old_alone() {
        let base = scratch("both");
        seed(&base.join("Tandem"));
        std::fs::create_dir_all(base.join("Godri")).unwrap();
        std::fs::write(base.join("Godri").join("settings.json"), b"{\"new\":true}").unwrap();
        assert_eq!(migrate_dir(&base.join("Tandem"), &base.join("Godri")), Outcome::KeptBoth);
        assert_eq!(std::fs::read(base.join("Godri").join("settings.json")).unwrap(), b"{\"new\":true}");
        assert!(!base.join("Godri").join("filters").exists());
        assert_eq!(std::fs::read(base.join("Tandem").join("settings.json")).unwrap(), b"{\"a\":1}");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn falls_back_to_copy_verify_then_delete_when_rename_fails() {
        let base = scratch("copy");
        seed(&base.join("Tandem"));
        let ops = Ops { rename: rename_only_staging, copy_file: REAL.copy_file };
        assert_eq!(migrate_dir_with(&base.join("Tandem"), &base.join("Godri"), ops), Outcome::Copied);
        assert!(!base.join("Tandem").exists());
        assert!(!base.join("Godri.migrating").exists());
        assert_eq!(std::fs::read(base.join("Godri").join("settings.json")).unwrap(), b"{\"a\":1}");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_partial_copy_keeps_the_old_folder_whole_and_leaves_no_new_one() {
        let base = scratch("partial");
        seed(&base.join("Tandem"));
        COPIES.store(0, Ordering::SeqCst);
        let ops = Ops { rename: no_rename, copy_file: copy_second_fails };
        assert_eq!(migrate_dir_with(&base.join("Tandem"), &base.join("Godri"), ops), Outcome::Failed);
        assert_eq!(std::fs::read(base.join("Tandem").join("settings.json")).unwrap(), b"{\"a\":1}");
        assert_eq!(std::fs::read(base.join("Tandem").join("filters").join("list.txt")).unwrap(), b"||ads^");
        assert!(!base.join("Godri").exists(), "a half-built new folder would hide the old data");
        assert!(!base.join("Godri.migrating").exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_copy_that_does_not_match_the_source_is_rejected() {
        fn truncating_copy(a: &Path, b: &Path) -> io::Result<u64> {
            std::fs::copy(a, b)?;
            std::fs::write(b, b"")?;
            Ok(0)
        }
        let base = scratch("verify");
        seed(&base.join("Tandem"));
        let ops = Ops { rename: no_rename, copy_file: truncating_copy };
        assert_eq!(migrate_dir_with(&base.join("Tandem"), &base.join("Godri"), ops), Outcome::Failed);
        assert_eq!(std::fs::read(base.join("Tandem").join("settings.json")).unwrap(), b"{\"a\":1}");
        assert!(!base.join("Godri").exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn webview_profile_follows_the_exe_name() {
        let exe = Path::new(r"C:\apps\godri.exe");
        assert_eq!(webview_profile_dirs(exe), Some((PathBuf::from(r"C:\apps\tandem.exe.WebView2"), PathBuf::from(r"C:\apps\godri.exe.WebView2"))));
        assert_eq!(webview_profile_dirs(Path::new(r"C:\apps\Godri.exe")).unwrap().1, PathBuf::from(r"C:\apps\Godri.exe.WebView2"));
        assert_eq!(webview_profile_dirs(Path::new(r"C:\apps\TANDEM.EXE")), None, "an old-named exe keeps its folder");
    }

    #[test]
    fn run_in_migrates_roaming_logs_without_paths_and_leaves_local_extensions_alone() {
        let (roaming, local) = (scratch("run-r"), scratch("run-l"));
        seed(&roaming.join("Tandem"));
        seed(&local.join("Tandem"));
        run_in(Some(&roaming));
        assert!(roaming.join("Godri").join("settings.json").exists());
        assert!(local.join("Tandem").join("settings.json").exists() && !local.join("Godri").exists());
        let log = std::fs::read_to_string(roaming.join("Godri").join("migration.log")).unwrap();
        assert!(log.contains("appdata moved"));
        assert!(!log.contains(std::env::temp_dir().to_string_lossy().as_ref()) && !log.contains("Users"));
        run_in(Some(&roaming));
        assert_eq!(std::fs::read_to_string(roaming.join("Godri").join("migration.log")).unwrap().lines().count(), 1, "second run logs nothing");
        let _ = std::fs::remove_dir_all(&roaming);
        let _ = std::fs::remove_dir_all(&local);
    }
}
