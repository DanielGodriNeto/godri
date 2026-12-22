//! One Godri per profile: a named mutex tells a second instance that the first one is there.
//! "Clear on close" must never run in the second one, because the WebView2 profile is shared
//! and a clear would wipe the first instance's open pages and logins.

use std::sync::OnceLock;
use std::time::{Duration, Instant};

use windows::core::HSTRING;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Threading::{CreateMutexW, OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};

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

/// A second named mutex that exists while an instance of this profile is closing.
fn closing_name(instance: &str) -> String {
    format!("{instance}.Closing")
}

/// Says that this process is saving its last data. The handle is never closed: the name
/// goes away when the process ends, however it ends.
pub fn announce_closing() {
    announce(&closing_name(&current_name()));
}

/// Waits, at most `limit`, for a closing instance of this profile to end, so that its
/// last saves are on disk before anything is read. False: it is still there.
pub fn wait_for_closing(limit: Duration) -> bool {
    wait_gone(&closing_name(&current_name()), limit)
}

fn announce(name: &str) {
    // SAFETY: a plain named-mutex create; the handle is leaked on purpose.
    let _ = unsafe { CreateMutexW(None, false, &HSTRING::from(name)) };
}

fn wait_gone(name: &str, limit: Duration) -> bool {
    let start = Instant::now();
    loop {
        // SAFETY: opening by name; the handle is closed at once so it does not keep the name alive.
        match unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, &HSTRING::from(name)) } {
            Err(_) => return true,
            Ok(handle) => {
                let _ = unsafe { CloseHandle(handle) };
            }
        }
        if start.elapsed() >= limit {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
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
    fn a_new_instance_waits_while_the_old_one_is_closing() {
        let name = closing_name(&mutex_name("test-closing", &std::process::id().to_string()));
        assert!(wait_gone(&name, Duration::ZERO), "nobody is closing");
        // SAFETY: the test owns this handle and closes it to stand for the old process ending.
        let held = unsafe { CreateMutexW(None, false, &HSTRING::from(&name)) }.unwrap();
        assert!(!wait_gone(&name, Duration::from_millis(80)), "the ceiling is honoured");
        let raw = held.0 as isize;
        let old = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            let _ = unsafe { CloseHandle(windows::Win32::Foundation::HANDLE(raw as *mut _)) };
        });
        assert!(wait_gone(&name, Duration::from_secs(10)));
        old.join().unwrap();
        announce(&name);
        assert!(!wait_gone(&name, Duration::ZERO), "announced");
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
