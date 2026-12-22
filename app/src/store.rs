//! Disk persistence under `%APPDATA%\Godri\` (the I/O edge). Pure data
//! types live elsewhere; this module only reads and writes JSON files.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::RwLock;

use serde::de::DeserializeOwned;
use serde::Serialize;

/// Selected data root for this process (a named profile); `None` keeps the
/// default `%APPDATA%\Godri` resolution.
static ROOT_OVERRIDE: RwLock<Option<PathBuf>> = RwLock::new(None);

/// Folder name under `%APPDATA%` and `%LOCALAPPDATA%`.
pub const DIR: &str = "Godri";
/// The folder the product used before it was renamed; `migrate` moves it to `DIR`.
pub const LEGACY_DIR: &str = "Tandem";
/// The exe name before the rename (names the WebView2 profile folder next to it).
pub const LEGACY_EXE: &str = "tandem.exe";

/// `base\Godri`, unless only `base\Tandem` exists (a migration that failed): then the old
/// folder stays in use, so the user never sees an empty profile.
pub fn resolve_dir(base: &Path) -> PathBuf {
    let (new, old) = (base.join(DIR), base.join(LEGACY_DIR));
    if !new.exists() && old.is_dir() { old } else { new }
}

/// Fixes the data root for this process (a named profile), or returns to the
/// default resolution with `None`. Called once in `main` before anything reads
/// or writes Godri data.
pub fn set_root(root: Option<PathBuf>) {
    if let Ok(mut guard) = ROOT_OVERRIDE.write() {
        *guard = root;
    }
}

/// Pure resolution: an explicit override wins; otherwise `%APPDATA%\Godri`
/// (falling back to the legacy `Tandem` folder while a migration failed).
pub fn resolve_data_dir(appdata: Option<&Path>, override_root: Option<&Path>) -> Option<PathBuf> {
    match override_root {
        Some(root) => Some(root.to_path_buf()),
        None => appdata.map(resolve_dir),
    }
}

pub fn data_dir() -> Option<PathBuf> {
    let override_root = ROOT_OVERRIDE.read().ok().and_then(|g| g.clone());
    let appdata = std::env::var_os("APPDATA").map(PathBuf::from);
    resolve_data_dir(appdata.as_deref(), override_root.as_deref())
}

/// Full path of a data file.
pub fn path(name: &str) -> Option<PathBuf> {
    Some(data_dir()?.join(name))
}

#[cfg(test)]
thread_local! {
    /// `write_durable` calls made by this thread: proof of who pays for the fsync.
    pub(crate) static SYNCS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The current bytes of `file`: a save still in the writer's queue is newer than the disk.
pub(crate) fn read_bytes(file: &Path) -> Option<Vec<u8>> {
    match crate::writer::queued(file) {
        Some(bytes) => bytes,
        None => read_disk(file),
    }
}

/// Only a missing file means "no data". Any other error is retried briefly; if it stays, the
/// file is protected: what could not be read is never overwritten.
fn read_disk(file: &Path) -> Option<Vec<u8>> {
    let mut waits = [10, 30, 60].into_iter();
    loop {
        match std::fs::read(file) {
            Ok(bytes) => return Some(bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
            Err(_) => match waits.next().filter(|_| !crate::writer::is_sealed(file)) {
                Some(ms) => std::thread::sleep(std::time::Duration::from_millis(ms)),
                None => {
                    crate::writer::protect(file);
                    return None;
                }
            },
        }
    }
}

/// `read_bytes` as UTF-8; anything else is a corrupt file and is set aside.
pub(crate) fn read_text(file: &Path) -> Option<String> {
    let text = String::from_utf8(read_bytes(file)?);
    if text.is_err() {
        set_aside(file);
    }
    text.ok()
}

/// Reads and parses `name` under `dir`; `None` when missing or corrupt.
pub fn load_from<T: DeserializeOwned>(dir: &Path, name: &str) -> Option<T> {
    let file = dir.join(name);
    let text = read_text(&file)?;
    let parsed = serde_json::from_str(&text);
    if parsed.is_err() {
        set_aside(&file);
    }
    parsed.ok()
}

/// Reads and parses `name`; `None` when missing or corrupt. A corrupt file
/// is renamed to `<name>.corrupt` first, so the next save can't destroy it.
pub fn load<T: DeserializeOwned>(name: &str) -> Option<T> {
    let file = path(name)?;
    load_from(file.parent()?, file.file_name()?.to_str()?)
}

/// The names a copy of `file` can be set aside under: `.corrupt`, then `.corrupt.1`...
fn asides(file: &Path) -> impl Iterator<Item = PathBuf> + '_ {
    (0..1000).map(move |n| {
        let mut aside = file.as_os_str().to_owned();
        aside.push(if n == 0 { ".corrupt".to_string() } else { format!(".corrupt.{n}") });
        PathBuf::from(aside)
    })
}

/// The first of them that is not taken, so an earlier copy is never replaced.
fn free_aside(file: &Path) -> std::io::Result<PathBuf> {
    use std::io::ErrorKind::{AlreadyExists, NotFound};
    asides(file)
        .find(|aside| std::fs::symlink_metadata(aside).is_err_and(|e| e.kind() == NotFound))
        .ok_or_else(|| AlreadyExists.into())
}

/// Moves an unreadable file out of the way, keeping its bytes and those of earlier copies.
/// If it cannot be moved it is protected instead.
pub fn set_aside(file: &Path) {
    let moved = free_aside(file).and_then(|aside| std::fs::rename(file, aside));
    if moved.is_err_and(|e| e.kind() != std::io::ErrorKind::NotFound) {
        crate::writer::protect(file);
    }
}

/// Whether a copy identical to `file` is already set aside.
fn is_kept(file: &Path) -> bool {
    std::fs::read(file).is_ok_and(|now| asides(file).any(|aside| std::fs::read(aside).is_ok_and(|old| old == now)))
}

/// `set_aside`, unless an identical copy is already kept (a failure that repeats on every start).
pub fn set_aside_once(file: &Path) {
    if !is_kept(file) {
        set_aside(file);
    }
}

/// Keeps a copy aside and leaves `file` where it is, for a replacement that may still fail.
pub fn copy_aside(file: &Path) -> std::io::Result<()> {
    if is_kept(file) {
        return Ok(());
    }
    match free_aside(file).and_then(|aside| std::fs::copy(file, aside)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Serializes `value` and writes it to `name` inside `dir` atomically.
pub fn save_to<T: Serialize>(dir: &Path, name: &str, value: &T) {
    let Ok(bytes) = serde_json::to_vec(value) else { return };
    crate::writer::write(&dir.join(name), bytes);
}

/// Serializes `value` and writes it to `name` atomically.
pub fn save<T: Serialize>(name: &str, value: &T) {
    let Some(dir) = data_dir() else { return };
    save_to(&dir, name, value);
}

/// Writes already-serialized JSON to `name` atomically.
pub fn save_bytes(name: &str, bytes: &[u8]) {
    let Some(dir) = data_dir() else { return };
    crate::writer::write(&dir.join(name), bytes.to_vec());
}

/// Durable atomic write: unique sibling temp file, synced, then renamed over `path`.
/// The previous file survives any failure, and the temp file is removed.
pub fn write_durable(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    #[cfg(test)]
    SYNCS.with(|count| count.set(count.get() + 1));
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut temp = path.as_os_str().to_owned();
    temp.push(format!(".{}.{}.tmp", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)));
    let temp = PathBuf::from(temp);
    let result = std::fs::File::create(&temp)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_all()
        })
        .and_then(|()| std::fs::rename(&temp, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result
}

/// Writes to a sibling temp file, then renames over `path`, so a crash
/// never leaves a half-written file behind.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if crate::writer::is_sealed(path) {
        return Err(std::io::Error::other("file left untouched: it could not be read"));
    }
    let mut temp = path.as_os_str().to_owned();
    temp.push(".tmp");
    let temp = PathBuf::from(temp);
    std::fs::write(&temp, bytes)?;
    std::fs::rename(&temp, path)
}

/// Opens `file` letting others only `share` it (0: not even read), to force real I/O errors.
#[cfg(test)]
pub(crate) fn hold(file: &Path, share: u32) -> std::fs::File {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::OpenOptions::new().read(true).share_mode(share).open(file).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXCLUSIVE: u32 = 0;
    const READ_ONLY: u32 = 1;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("godri-store-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_file_that_cannot_be_read_is_never_overwritten() {
        let dir = temp_dir("unreadable");
        let file = dir.join("a.json");
        std::fs::write(&file, "[1]").unwrap();
        let held = hold(&file, EXCLUSIVE);
        assert_eq!(load_from::<Vec<u32>>(&dir, "a.json"), None);
        drop(held);
        save_to(&dir, "a.json", &Vec::<u32>::new());
        assert!(write_atomic(&file, b"[]").is_err());
        assert_eq!(std::fs::read(&file).unwrap(), b"[1]");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_read_error_that_passes_is_retried() {
        let dir = temp_dir("transient");
        let file = dir.join("a.json");
        std::fs::write(&file, "[1]").unwrap();
        let held = hold(&file, EXCLUSIVE);
        let release = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(20));
            drop(held);
        });
        assert_eq!(load_from::<Vec<u32>>(&dir, "a.json"), Some(vec![1]));
        release.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_corrupt_file_that_cannot_be_set_aside_is_never_overwritten() {
        let dir = temp_dir("no-aside");
        let file = dir.join("a.json");
        std::fs::write(&file, "{broken").unwrap();
        let held = hold(&file, READ_ONLY);
        assert_eq!(load_from::<Vec<u32>>(&dir, "a.json"), None);
        drop(held);
        save_to(&dir, "a.json", &Vec::<u32>::new());
        assert_eq!(std::fs::read(&file).unwrap(), b"{broken");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_that_is_not_utf8_is_kept_aside() {
        let dir = temp_dir("utf8");
        std::fs::write(dir.join("a.json"), [0xff, 0xfe]).unwrap();
        assert_eq!(load_from::<Vec<u32>>(&dir, "a.json"), None);
        assert_eq!(std::fs::read(dir.join("a.json.corrupt")).unwrap(), [0xff, 0xfe]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_dir_prefers_new_and_falls_back_to_old_only_when_new_is_missing() {
        let base = std::env::temp_dir().join(format!("godri-resolve-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        assert_eq!(resolve_dir(&base), base.join(DIR), "fresh install");
        std::fs::create_dir_all(base.join(LEGACY_DIR)).unwrap();
        assert_eq!(resolve_dir(&base), base.join(LEGACY_DIR), "migration failed: keep the old data in use");
        std::fs::create_dir_all(base.join(DIR)).unwrap();
        assert_eq!(resolve_dir(&base), base.join(DIR), "both exist: new wins");
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn resolve_data_dir_respects_the_profile_override_and_defaults_otherwise() {
        let app = Path::new("C:\\Users\\x\\AppData\\Roaming");
        let profile = Path::new("C:\\Users\\x\\AppData\\Roaming\\Godri\\profiles\\trabalho");
        assert_eq!(resolve_data_dir(Some(app), None), Some(app.join(DIR)));
        assert_eq!(resolve_data_dir(Some(app), Some(profile)), Some(profile.to_path_buf()));
        assert_eq!(resolve_data_dir(None, Some(profile)), Some(profile.to_path_buf()));
        assert_eq!(resolve_data_dir(None, None), None);
    }

    #[test]
    fn files_saved_in_one_root_are_not_seen_from_another_root() {
        let base = std::env::temp_dir().join(format!("godri-store-roots-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (a, b) = (base.join("a"), base.join("b"));
        let history = serde_json::json!([{"url": "https://a.test/", "title": "A"}]);
        save_to(&a, "history.json", &history);
        assert_eq!(load_from::<serde_json::Value>(&a, "history.json"), Some(history));
        assert_eq!(load_from::<serde_json::Value>(&b, "history.json"), None);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn atomic_write_replaces_content_and_leaves_no_temp() {
        let dir = std::env::temp_dir().join(format!("godri-store-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.json");
        write_atomic(&file, b"one").unwrap();
        write_atomic(&file, b"two").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"two");
        assert!(!dir.join("a.json.tmp").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("godri-durable-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut out: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        out.sort();
        out
    }

    #[test]
    fn durable_write_creates_the_folder_and_leaves_no_temp() {
        let dir = scratch("ok");
        let file = dir.join("sub").join("a.json");
        write_durable(&file, b"one").unwrap();
        write_durable(&file, b"two").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"two");
        assert_eq!(names(&dir.join("sub")), ["a.json"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn refused_durable_write_reports_the_error_and_removes_its_temp() {
        let dir = scratch("refused");
        // A folder where the file should be: the final swap is refused.
        std::fs::create_dir_all(dir.join("a.json").join("keep")).unwrap();
        assert!(write_durable(&dir.join("a.json"), b"new").is_err());
        assert_eq!(names(&dir), ["a.json"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_crash_before_the_swap_keeps_the_previous_file() {
        let dir = scratch("crash");
        let file = dir.join("a.json");
        write_durable(&file, br#"{"v":1}"#).unwrap();
        // Process killed mid-write (partial temp) and after the sync but before the rename.
        std::fs::write(dir.join("a.json.1.0.tmp"), br#"{"v""#).unwrap();
        std::fs::write(dir.join("a.json.1.1.tmp"), br#"{"v":2}"#).unwrap();
        assert_eq!(load_from::<serde_json::Value>(&dir, "a.json"), Some(serde_json::json!({"v": 1})));
        write_durable(&file, br#"{"v":3}"#).unwrap();
        assert_eq!(load_from::<serde_json::Value>(&dir, "a.json"), Some(serde_json::json!({"v": 3})));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn setting_aside_never_replaces_an_earlier_copy_and_erasing_takes_all() {
        let dir = temp_dir("aside-twice");
        let file = dir.join("a.json");
        for bytes in ["one", "two", "three"] {
            std::fs::write(&file, bytes).unwrap();
            set_aside(&file);
        }
        let read = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap_or_default();
        assert_eq!([read("a.json.corrupt"), read("a.json.corrupt.1"), read("a.json.corrupt.2")], ["one", "two", "three"]);
        assert!(crate::reuse::erase_copies(&file));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failure_that_repeats_keeps_one_identical_copy() {
        let dir = temp_dir("aside-once");
        let file = dir.join("a.json");
        for bytes in ["one", "one", "two", "one"] {
            std::fs::write(&file, bytes).unwrap();
            set_aside_once(&file);
        }
        let read = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap_or_default();
        assert_eq!([read("a.json.corrupt"), read("a.json.corrupt.1"), read("a.json.corrupt.2")], ["one", "two", ""]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
