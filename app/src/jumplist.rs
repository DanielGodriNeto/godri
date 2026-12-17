//! Windows Taskbar Jump List ("Speed Dials" + "Tasks": Nova aba, Nova janela, Nova janela privada).

use std::collections::HashSet;

use windows::core::{Interface, HSTRING, PWSTR};
use windows::Win32::Storage::EnhancedStorage::PKEY_Title;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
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
            "--native-ui" | "--webview-ui" | "--metrics" | "--measure" => {}
            "--measure-actions" => skip_value = true,
            _ if a.starts_with("--measure-actions=") => {}
            "--new-tab" => out.new_tab = true,
            "--new-window" => out.new_window = true,
            "--private" => out.private = true,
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

fn make_shell_link(exe: &str, entry: &JumpEntry) -> windows::core::Result<IShellLinkW> {
    // SAFETY: STA COM is active on this thread; CoCreateInstance and ShellLink interfaces are valid.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(exe))?;
        link.SetArguments(&HSTRING::from(&entry.args))?;
        link.SetDescription(&HSTRING::from(&entry.title))?;
        link.SetIconLocation(&HSTRING::from(exe), 0)?;
        let store: IPropertyStore = link.cast()?;
        let mut wide: Vec<u16> = entry.title.encode_utf16().chain(std::iter::once(0)).collect();
        let mut pv = PROPVARIANT::default();
        {
            let inner = &mut *pv.Anonymous.Anonymous;
            inner.vt = VT_LPWSTR;
            inner.Anonymous.pwszVal = PWSTR(wide.as_mut_ptr());
        }
        // SetValue copies the string; the Rust Vec keeps ownership, so do not let
        // PROPVARIANT's Drop free the same buffer (double free).
        let set = store.SetValue(&PKEY_Title, &pv);
        std::mem::forget(pv);
        set?;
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
    std::thread::spawn(move || install_sync(&exe_str, &speed_dials, &tasks));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_launch_separates_flags_from_urls() {
        let parsed = parse_cli_launch([
            "--native-ui",
            "--private",
            "--new-window",
            "https://example.com/",
            "--unknown-flag",
        ]);
        assert!(parsed.private);
        assert!(parsed.new_window);
        assert!(!parsed.new_tab);
        assert_eq!(parsed.urls, vec!["https://example.com/".to_string()]);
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
    fn speed_dials_deduplicate_filter_and_cap_at_seven() {
        let bms = vec![
            ("YouTube".into(), "https://www.youtube.com/".into()),
            ("Local".into(), "godri://start".into()),
            ("Chess".into(), "https://www.chess.com/".into()),
            ("Docs".into(), "https://docs.google.com/".into()),
            ("ChatGPT".into(), "https://chatgpt.com/".into()),
            ("Walmart".into(), "https://www.walmart.com/".into()),
            ("Radio".into(), "https://radio.garden/".into()),
            ("Extra".into(), "https://example.org/".into()),
        ];
        let sd = build_speed_dials(&bms);
        assert_eq!(sd.len(), 7);
        assert!(sd.iter().all(|e| !e.args.contains("godri://")));
    }
}
