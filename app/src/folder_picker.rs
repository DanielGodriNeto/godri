//! The system "choose a folder" dialog. It runs on its own thread (the dialog blocks), and
//! only one can be open at a time. The chosen path is handed to `done` as plain text; the
//! caller must still validate it.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Shell::{
    FileOpenDialog, FileSaveDialog, IFileOpenDialog, IFileSaveDialog, IShellItem, SHCreateItemFromParsingName, FOS_FORCEFILESYSTEM, FOS_NOREADONLYRETURN, FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
};

static OPEN: AtomicBool = AtomicBool::new(false);
static SAVE_OPEN: AtomicBool = AtomicBool::new(false);

/// Opens the dialog; false when one is already open. `done` gets the folder, or `None` when
/// the user cancelled or the dialog failed.
pub fn pick(done: impl FnOnce(Option<PathBuf>) + Send + 'static) -> bool {
    if OPEN.swap(true, Ordering::AcqRel) {
        return false;
    }
    // Bench/tests: GODRI_BENCH_PICK_DIR answers the dialog with this folder.
    let answer = std::env::var_os("GODRI_BENCH_PICK_DIR").filter(|v| !v.is_empty()).map(PathBuf::from);
    std::thread::spawn(move || {
        let chosen = answer.or_else(ask);
        OPEN.store(false, Ordering::Release);
        done(chosen);
    });
    true
}

/// The system "save as" dialog, filled with `name` in `dir`. Blocks the calling thread (which
/// must already have COM started, as the UI thread has) until the user answers. `None` when
/// the user cancelled or the dialog failed. The caller must still validate the path and picks
/// a free name itself (an existing file is never overwritten).
pub fn save_as(owner: isize, dir: &std::path::Path, name: &str) -> Option<PathBuf> {
    // A page can start several downloads at once: only one dialog may be open, the others are cancelled.
    if SAVE_OPEN.swap(true, Ordering::AcqRel) {
        return None;
    }
    // SAFETY: COM is already started on the UI thread; every pointer comes from the dialog.
    let chosen = unsafe { show_save_dialog(owner, dir, name) };
    SAVE_OPEN.store(false, Ordering::Release);
    chosen
}

unsafe fn show_save_dialog(owner: isize, dir: &std::path::Path, name: &str) -> Option<PathBuf> {
    {
        let dialog: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        // Existing files are never replaced (the caller numbers the name), so the dialog's own
        // "replace?" prompt and read-only refusal would only mislead.
        let options = dialog.GetOptions().ok()? & !(FOS_OVERWRITEPROMPT | FOS_NOREADONLYRETURN);
        dialog.SetOptions(options | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST).ok()?;
        let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
        dialog.SetFileName(PCWSTR(wide(name).as_ptr())).ok()?;
        let folder: windows::core::Result<IShellItem> = SHCreateItemFromParsingName(PCWSTR(wide(&dir.to_string_lossy()).as_ptr()), None);
        if let Ok(folder) = folder {
            let _ = dialog.SetFolder(&folder);
        }
        // The owner window is disabled while the dialog is open, so the tab cannot be closed under it.
        dialog.Show(Some(HWND(owner as *mut std::ffi::c_void))).ok()?;
        let picked: PWSTR = dialog.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = picked.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(picked.0.cast()));
        path
    }
}

fn ask() -> Option<PathBuf> {
    // SAFETY: COM is started and stopped on this thread only, around the dialog.
    unsafe {
        let started = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let chosen = show_dialog();
        if started {
            CoUninitialize();
        }
        chosen
    }
}

unsafe fn show_dialog() -> Option<PathBuf> {
    let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
    dialog.SetOptions(dialog.GetOptions().ok()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST).ok()?;
    dialog.Show(None).ok()?;
    let name: PWSTR = dialog.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
    let path = name.to_string().ok().map(PathBuf::from);
    CoTaskMemFree(Some(name.0.cast()));
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pick_env_answers_the_dialog_and_resets_when_done() {
        let dir = std::env::temp_dir().join("godri-pick-test");
        std::env::set_var("GODRI_BENCH_PICK_DIR", &dir);
        let (tx, rx) = std::sync::mpsc::channel();
        assert!(pick(move |chosen| { let _ = tx.send(chosen); }));
        let got = rx.recv_timeout(std::time::Duration::from_secs(3)).expect("callback");
        std::env::remove_var("GODRI_BENCH_PICK_DIR");
        assert_eq!(got, Some(dir));
        assert!(!OPEN.load(Ordering::Acquire));
    }
}
