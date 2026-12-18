//! Disk persistence under `%APPDATA%\Godri\` (the I/O edge). Pure data
//! types live elsewhere; this module only reads and writes JSON files.

use std::path::{Path, PathBuf};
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

/// Reads and parses `name` under `dir`; `None` when missing or corrupt.
pub fn load_from<T: DeserializeOwned>(dir: &Path, name: &str) -> Option<T> {
    let file = dir.join(name);
    let text = std::fs::read_to_string(&file).ok()?;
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

/// Moves an unreadable file out of the way, keeping its bytes.
pub fn set_aside(file: &Path) {
    let mut aside = file.as_os_str().to_owned();
    aside.push(".corrupt");
    let _ = std::fs::rename(file, PathBuf::from(aside));
}

thread_local! {
    static SAVE_BUF: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Serializes `value` and writes it to `name` inside `dir` atomically.
pub fn save_to<T: Serialize>(dir: &Path, name: &str, value: &T) {
    SAVE_BUF.with(|buf| {
        let mut buf = buf.borrow_mut();
        buf.clear();
        if serde_json::to_writer(&mut *buf, value).is_err() {
            return;
        }
        let _ = std::fs::create_dir_all(dir);
        let _ = write_atomic(&dir.join(name), &buf);
    });
}

/// Serializes `value` and writes it to `name` atomically.
pub fn save<T: Serialize>(name: &str, value: &T) {
    let Some(dir) = data_dir() else { return };
    save_to(&dir, name, value);
}

/// Writes already-serialized JSON to `name` atomically.
pub fn save_bytes(name: &str, bytes: &[u8]) {
    let Some(dir) = data_dir() else { return };
    let _ = std::fs::create_dir_all(&dir);
    let _ = write_atomic(&dir.join(name), bytes);
}

/// Writes to a sibling temp file, then renames over `path`, so a crash
/// never leaves a half-written file behind.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut temp = path.as_os_str().to_owned();
    temp.push(".tmp");
    let temp = PathBuf::from(temp);
    std::fs::write(&temp, bytes)?;
    std::fs::rename(&temp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
