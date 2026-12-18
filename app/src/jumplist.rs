//! Windows Taskbar Jump List ("Speed Dials" + "Tasks": Nova aba, Nova janela, Nova janela privada).

use std::collections::HashSet;

use windows::core::{Interface, HSTRING, PWSTR};
use windows::Win32::Foundation::E_OUTOFMEMORY;
use windows::Win32::Storage::EnhancedStorage::PKEY_Title;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemAlloc, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::Variant::VT_LPWSTR;
use windows::Win32::UI::Shell::Common::{IObjectArray, IObjectCollection};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{
    DestinationList, EnumerableObjectCollection, ICustomDestinationList, IShellLinkW, ShellLink,
};

const MAX_SPEED_DIALS: usize = 7;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JumpEntry {
    pub title: String,
    pub args: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CliLaunch {
    pub new_tab: bool,
    pub new_window: bool,
    pub private: bool,
    pub app: bool,
    pub urls: Vec<String>,
}

/// Parses command-line arguments, separating Godri Jump List / UI flags from URLs.
pub fn parse_cli_launch<I, S>(args: I) -> CliLaunch
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut out = CliLaunch::default();
    let mut skip_value = false;
    for raw in args {
        let a = raw.as_ref();
        if skip_value {
            skip_value = false;
            continue;
        }
        match a {
            "--native-ui" | "--webview-ui" | "--metrics" | "--measure" | "--profiles" | "--list-profiles" => {}
            "--profile" | "--measure-actions" => skip_value = true,
            _ if a.starts_with("--measure-actions=") || a.starts_with("--profile=") => {}
            "--new-tab" => out.new_tab = true,
            "--new-window" => out.new_window = true,
            "--private" => out.private = true,
            "--app" => out.app = true,
            _ if !a.starts_with("--") => out.urls.push(a.to_string()),
            _ => {}
        }
    }
    out
}

/// Builds the fixed Taskbar Jump List tasks ("Tasks" section).
pub fn build_tasks() -> Vec<JumpEntry> {
    vec![
        JumpEntry { title: "Nova aba".into(), args: "--new-tab".into() },
        JumpEntry { title: "Nova janela".into(), args: "--new-window".into() },
        JumpEntry { title: "Nova janela privada".into(), args: "--private".into() },
    ]
}

/// Builds up to `MAX_SPEED_DIALS` entries from user bookmarks followed by defaults.
pub fn build_speed_dials(bookmarks: &[(String, String)]) -> Vec<JumpEntry> {
    let defaults = [
        ("YouTube", "https://www.youtube.com/"),
        ("GitHub", "https://github.com/"),
        ("Wikipédia", "https://pt.wikipedia.org/"),
    ];
    let mut out = Vec::with_capacity(MAX_SPEED_DIALS);
    let mut seen = HashSet::new();
    for (title, url) in bookmarks.iter().map(|(t, u)| (t.as_str(), u.as_str())).chain(defaults) {
        if out.len() >= MAX_SPEED_DIALS {
            break;
        }
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            continue;
        }
        if !seen.insert(url.to_string()) {
            continue;
        }
        let clean_title = title.trim();
        let label = if clean_title.is_empty() { url } else { clean_title };
        let quoted = format!("\"{}\"", url.replace('"', ""));
        out.push(JumpEntry { title: label.chars().take(64).collect(), args: quoted });
    }
    out
}

/// A VT_LPWSTR PROPVARIANT owning a CoTaskMemAlloc copy of `title`. The `PROPVARIANT` drop
/// calls `PropVariantClear`, which frees that buffer with `CoTaskMemFree`, so the string must
/// never point at a Rust buffer (dropping both would double-free and corrupt the heap).
fn title_propvariant(title: &str) -> windows::core::Result<PROPVARIANT> {
    let wide: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes = wide.len() * std::mem::size_of::<u16>();
    // SAFETY: CoTaskMemAlloc returns `bytes` bytes or null; owned by `pv` through drop.
    let buf = unsafe { CoTaskMemAlloc(bytes) } as *mut u16;
    if buf.is_null() {
        return Err(windows::core::Error::from_hresult(E_OUTOFMEMORY));
    }
    // SAFETY: `buf` holds `wide.len()` u16 values; `wide` is alive and non-overlapping.
    unsafe { std::ptr::copy_nonoverlapping(wide.as_ptr(), buf, wide.len()) };
    let mut pv = PROPVARIANT::default();
    // SAFETY: zeroed PROPVARIANT; VT_LPWSTR owns the CoTaskMemAlloc buffer until drop.
    unsafe {
        let inner = &mut *pv.Anonymous.Anonymous;
        inner.vt = VT_LPWSTR;
        inner.Anonymous.pwszVal = PWSTR(buf);
    }
    Ok(pv)
}

fn make_shell_link(exe: &str, entry: &JumpEntry) -> windows::core::Result<IShellLinkW> {
    // SAFETY: STA COM is active on this thread; CoCreateInstance and ShellLink interfaces are valid.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(exe))?;
        link.SetArguments(&HSTRING::from(&entry.args))?;
        link.SetDescription(&HSTRING::from(&entry.title))?;
        link.SetIconLocation(&HSTRING::from(exe), 0)?;
        let store: IPropertyStore = link.cast()?;
        let pv = title_propvariant(&entry.title)?;
        store.SetValue(&PKEY_Title, &pv)?;
        store.Commit()?;
        Ok(link)
    }
}

fn to_object_array(exe: &str, entries: &[JumpEntry]) -> windows::core::Result<IObjectArray> {
    // SAFETY: COM apartment initialized on calling thread; ShellLink objects added into EnumerableObjectCollection.
    unsafe {
        let col: IObjectCollection =
            CoCreateInstance(&EnumerableObjectCollection, None, CLSCTX_INPROC_SERVER)?;
        for entry in entries {
            let link = make_shell_link(exe, entry)?;
            col.AddObject(&link)?;
        }
        col.cast()
    }
}

fn install_sync(exe: &str, speed_dials: &[JumpEntry], tasks: &[JumpEntry]) {
    // SAFETY: Dedicated background thread initializes STA COM, writes taskbar Jump List, and uninitializes on exit.
    unsafe {
        let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        if init.is_err() {
            return;
        }
        let _ = (|| -> windows::core::Result<()> {
            let list: ICustomDestinationList =
                CoCreateInstance(&DestinationList, None, CLSCTX_INPROC_SERVER)?;
            let mut min_slots = 0u32;
            let _removed: IObjectArray = list.BeginList(&mut min_slots)?;
            if !speed_dials.is_empty() {
                let sd_arr = to_object_array(exe, speed_dials)?;
                list.AppendCategory(&HSTRING::from("Speed Dials"), &sd_arr)?;
            }
            if !tasks.is_empty() {
                let task_arr = to_object_array(exe, tasks)?;
                list.AddUserTasks(&task_arr)?;
            }
            list.CommitList()?;
            Ok(())
        })();
        CoUninitialize();
    }
}

/// Installs the Windows Taskbar Jump List in a background thread so startup latency stays zero.
pub fn install_async(bookmarks: Vec<(String, String)>) {
    let Ok(exe) = std::env::current_exe() else { return };
    let exe_str = exe.to_string_lossy().into_owned();
    let speed_dials = build_speed_dials(&bookmarks);
    let tasks = build_tasks();
    std::thread::spawn(move || {
        let _span = crate::startup_trace::span("jumplist::install_sync");
        install_sync(&exe_str, &speed_dials, &tasks);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cli_flags_and_urls() {
        let l = parse_cli_launch(["--new-tab", "--private", "--native-ui", "https://a.test/", "--x"]);
        assert!(l.new_tab && l.private && !l.new_window && !l.app);
        assert_eq!(l.urls, vec!["https://a.test/".to_string()]);
        let app = parse_cli_launch(["--app", "--new-window", "https://app.example/"]);
        assert!(app.app && app.new_window && !app.private);
        assert_eq!(app.urls, vec!["https://app.example/".to_string()]);
    }

    #[test]
    fn cli_launch_ignores_profile_flags_and_their_value() {
        let parsed = parse_cli_launch(["--profile", "trabalho", "--profiles", "--profile=outro", "https://a.test/"]);
        assert_eq!(parsed.urls, vec!["https://a.test/".to_string()]);
        assert!(parse_cli_launch(["--profile", "trabalho", "https://b.test/"]).urls == vec!["https://b.test/".to_string()]);
    }

    #[test]
    fn speed_dials_keep_order_and_dedupe() {
        let b = vec![("Meu".to_string(), "https://github.com/".to_string()), ("X".into(), "ftp://x".into())];
        let d = build_speed_dials(&b);
        assert_eq!(d[0].title, "Meu");
        assert_eq!(d.iter().filter(|e| e.args.contains("github.com")).count(), 1);
        assert!(d.len() <= MAX_SPEED_DIALS);
    }

    #[test]
    fn cli_launch_ignores_measurement_flags_and_action_list() {
        let parsed = parse_cli_launch([
            "--measure-actions",
            "new-tab,wait:10",
            "--metrics",
            "--measure-actions=select:1,close:2",
            "https://example.com/",
        ]);
        assert_eq!(parsed.urls, vec!["https://example.com/".to_string()]);
        assert!(!parsed.new_tab && !parsed.private && !parsed.new_window);
    }

    #[test]
    fn tasks_cover_tab_window_and_private_window() {
        let tasks = build_tasks();
        assert_eq!(tasks.len(), 3);
        assert_eq!(tasks[0].args, "--new-tab");
        assert_eq!(tasks[1].args, "--new-window");
        assert_eq!(tasks[2].args, "--private");
    }

    #[test]
    fn title_propvariant_owns_a_co_task_memory_copy() {
        let title = "Godri title";
        let source: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
        let pv = title_propvariant(title).unwrap();
        let (vt, ptr) = unsafe {
            let inner = &*pv.Anonymous.Anonymous;
            (inner.vt, inner.Anonymous.pwszVal)
        };
        assert_eq!(vt, VT_LPWSTR);
        assert!(!ptr.is_null());
        assert_ne!(ptr.0 as *const u16, source.as_ptr(), "PROPVARIANT must not borrow a Rust buffer");
        let mut len = 0usize;
        while unsafe { *ptr.0.add(len) } != 0 {
            len += 1;
        }
        let copy = unsafe { std::slice::from_raw_parts(ptr.0, len) };
        assert_eq!(String::from_utf16_lossy(copy), title);
        drop(pv);
        drop(source);
    }

    #[test]
    fn shell_link_round_trip_does_not_corrupt_the_heap() {
        let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
        let entries = build_speed_dials(&[]);
        let handle = std::thread::spawn(move || unsafe {
            if CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_err() {
                return false;
            }
            let mut ok = true;
            for entry in &entries {
                ok &= make_shell_link(&exe, entry).is_ok();
            }
            CoUninitialize();
            ok
        });
        assert!(handle.join().unwrap(), "building ShellLink entries failed");
    }

    #[test]
    fn dropping_pv_then_rust_title_buffer_stays_safe() {
        for i in 0..64 {
            let title = format!("Titulo {i}");
            let pv = title_propvariant(&title).unwrap();
            drop(pv);
            assert_eq!(title, format!("Titulo {i}"));
        }
    }
}
