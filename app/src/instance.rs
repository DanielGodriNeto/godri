//! One Godri per profile: a named mutex tells a second instance that the first one is there.
//! "Clear on close" must never run in the second one, because the WebView2 profile is shared
//! and a clear would wipe the first instance's open pages and logins.

use std::sync::OnceLock;

use windows::core::HSTRING;
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Threading::CreateMutexW;

/// Stable 64-bit FNV-1a, enough to name a mutex after a folder.
fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf29ce484222325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100000001b3))
}

/// The mutex name for one profile. The WebView2 profile is the folder in
/// `WEBVIEW2_USER_DATA_FOLDER`, or the default next to the exe; the Godri data folder is
/// `%APPDATA%\Godri`. Both go into the name, so the same profile always collides and an
/// isolated test profile never collides with the real one.
pub fn mutex_name(webview_folder: &str, appdata: &str) -> String {
    format!("Local\\Godri.Instance.{:016x}", fnv(&format!("{}|{}", webview_folder.to_ascii_lowercase(), appdata.to_ascii_lowercase())))
}

fn current_name() -> String {
    let folder = std::env::var("WEBVIEW2_USER_DATA_FOLDER").ok().or_else(|| std::env::current_exe().ok().map(|p| p.to_string_lossy().into_owned())).unwrap_or_default();
    // Default profile keeps the existing `APPDATA` scope byte-for-byte; named profiles use
    // their resolved data root, so two profiles with the same WebView2 folder would still differ.
    let appdata = if crate::profiles::active_slug().is_some() {
        crate::store::data_dir().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| std::env::var("APPDATA").unwrap_or_default())
    } else {
        std::env::var("APPDATA").unwrap_or_default()
    };
    mutex_name(&folder, &appdata)
}

/// True when this process is the first Godri on its profile. Decided once; the mutex is held
/// until the process ends. When the mutex cannot be created, this says `false`: when in doubt,
/// nothing is cleared.
pub fn is_first() -> bool {
    static FIRST: OnceLock<bool> = OnceLock::new();
    *FIRST.get_or_init(|| {
        // SAFETY: a plain named-mutex create; the handle is leaked on purpose (held for the process life).
        let created = unsafe { CreateMutexW(None, false, &HSTRING::from(current_name())) };
        match created {
            Ok(_handle) => unsafe { GetLastError() != ERROR_ALREADY_EXISTS },
            Err(_) => false,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_profile_gets_the_same_name_and_another_profile_another() {
        let a = mutex_name("C:\\App\\godri.exe", "C:\\Users\\x\\AppData\\Roaming");
        assert_eq!(a, mutex_name("c:\\app\\GODRI.exe", "c:\\users\\x\\appdata\\roaming"));
        assert_ne!(a, mutex_name("C:\\Temp\\iso\\wv", "C:\\Users\\x\\AppData\\Roaming"));
        assert_ne!(a, mutex_name("C:\\App\\godri.exe", "C:\\Temp\\iso\\appdata"));
        assert!(a.starts_with("Local\\Godri.Instance."));
    }

    #[test]
    fn different_data_roots_with_the_same_webview_folder_get_different_mutexes() {
        let folder = "C:\\Users\\x\\AppData\\Local\\Godri\\profiles\\x\\webview2";
        let a = mutex_name(folder, "C:\\Users\\x\\AppData\\Roaming\\Godri\\profiles\\a");
        let b = mutex_name(folder, "C:\\Users\\x\\AppData\\Roaming\\Godri\\profiles\\b");
        assert_ne!(a, b);
        assert_eq!(a, mutex_name(folder, "c:\\users\\x\\appdata\\roaming\\godri\\profiles\\A"));
    }
}
