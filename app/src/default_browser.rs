//! Registering Godri as a candidate default browser on Windows (per-user registry keys).
//! Windows does not let a program silently take over as the default browser; this writes the
//! per-user client registration and the UI points the user to the Windows Settings page.

use serde::Serialize;
use std::process::Command;
#[cfg(windows)]
use std::os::windows::process::CommandExt;

pub const CLIENT_KEY: &str = r"Software\Clients\StartMenuInternet\Godri";
pub const REGISTERED_APPLICATIONS: &str = r"Software\RegisteredApplications";
pub const REGISTERED_VALUE: &str = "Godri";
pub const CAPABILITIES_PATH: &str = r"Software\Clients\StartMenuInternet\Godri\Capabilities";
pub const APP_NAME: &str = "Godri";
pub const APP_DESCRIPTION: &str = "Navegador híbrido: Servo e Chromium lado a lado.";

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub registered: bool,
    pub matches_current: bool,
    pub command: Option<String>,
    pub message: Option<String>,
}

/// Command line stored under `shell\open\command`: this executable plus the URL argument.
pub fn open_command(exe: &str) -> String {
    format!("\"{exe}\" \"%1\"")
}

/// Icon value: the executable and its icon index.
pub fn icon_value(exe: &str) -> String {
    format!("\"{exe}\",0")
}

/// All (key, value name, data) triples the per-user registration writes. An empty value name
/// means the key's default value.
pub fn entries(exe: &str) -> Vec<(String, String, String)> {
    let capa = CAPABILITIES_PATH;
    let assoc = format!(r"{CAPABILITIES_PATH}\URLAssociations");
    vec![
        (CLIENT_KEY.to_string(), String::new(), APP_NAME.to_string()),
        (CLIENT_KEY.to_string(), "FriendlyTypeName".to_string(), APP_NAME.to_string()),
        (format!(r"{CLIENT_KEY}\shell\open\command"), String::new(), open_command(exe)),
        (capa.to_string(), "ApplicationName".to_string(), APP_NAME.to_string()),
        (capa.to_string(), "ApplicationDescription".to_string(), APP_DESCRIPTION.to_string()),
        (capa.to_string(), "ApplicationIcon".to_string(), icon_value(exe)),
        (assoc.clone(), "http".to_string(), REGISTERED_VALUE.to_string()),
        (assoc, "https".to_string(), REGISTERED_VALUE.to_string()),
        (REGISTERED_APPLICATIONS.to_string(), REGISTERED_VALUE.to_string(), CAPABILITIES_PATH.to_string()),
    ]
}

/// Writes every registration entry through `write`; refuses an empty executable.
pub fn register_with(
    exe: &str,
    write: &mut dyn FnMut(&str, &str, &str) -> Result<(), String>,
) -> Result<(), String> {
    if exe.trim().is_empty() {
        return Err("caminho do executável vazio".into());
    }
    for (key, value, data) in entries(exe) {
        write(&key, &value, &data)?;
    }
    Ok(())
}

fn same_command(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

/// Removes every value the registration wrote through `delete_value` and `delete_key`: the
/// `Godri` value in `RegisteredApplications` (leaving other apps alone) and the whole client
/// subtree. Missing entries are not an error, so removing twice is harmless.
pub fn unregister_with(
    delete_value: &mut dyn FnMut(&str, &str) -> Result<(), String>,
    delete_key: &mut dyn FnMut(&str) -> Result<(), String>,
) -> Result<(), String> {
    delete_value(REGISTERED_APPLICATIONS, REGISTERED_VALUE)?;
    delete_key(CLIENT_KEY)
}

/// Reads the registration through `query` and compares it with `current_exe`.
pub fn status_with_for(
    current_exe: &str,
    query: &mut dyn FnMut(&str, &str) -> Result<Option<String>, String>,
) -> Status {
    let command = query(&format!(r"{CLIENT_KEY}\shell\open\command"), "").ok().flatten();
    let registered_app = query(REGISTERED_APPLICATIONS, REGISTERED_VALUE).ok().flatten();
    let registered = command.is_some() && registered_app.as_deref() == Some(CAPABILITIES_PATH);
    let matches_current = !current_exe.trim().is_empty()
        && command.as_deref().is_some_and(|c| same_command(c, &open_command(current_exe)));
    let message = (registered && !matches_current)
        .then(|| "Godri está registrado, mas apontando para outro executável.".to_string());
    Status { registered, matches_current, command, message }
}

pub fn status_with(
    query: &mut dyn FnMut(&str, &str) -> Result<Option<String>, String>,
) -> Status {
    let exe = current_exe().unwrap_or_default();
    status_with_for(&exe, query)
}

/// Reads the first `REG_SZ` value from `reg query` output; `None` when unset or absent.
pub fn parse_reg_output(text: &str) -> Option<String> {
    for line in text.lines() {
        if let Some((_, rest)) = line.split_once("REG_SZ") {
            let value = rest.trim();
            if !value.is_empty() && value != "(value not set)" {
                return Some(value.to_string());
            }
        }
    }
    None
}

pub fn current_exe() -> Result<String, String> {
    std::env::current_exe()
        .map(|p| p.to_string_lossy().into_owned())
        .map_err(|e| format!("Não foi possível descobrir o programa atual: {e}"))
}

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn reg_tool() -> std::path::PathBuf {
    std::env::var_os("SystemRoot")
        .map(|root| std::path::PathBuf::from(root).join("System32").join("reg.exe"))
        .filter(|p| p.exists())
        .unwrap_or_else(|| std::path::PathBuf::from("reg"))
}

fn run_reg(args: &[&str]) -> Result<std::process::Output, String> {
    let mut cmd = Command::new(reg_tool());
    cmd.args(args);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.output().map_err(|e| format!("Não foi possível chamar o registro do Windows: {e}"))
}

fn reg_write(key: &str, value: &str, data: &str) -> Result<(), String> {
    let full = format!(r"HKCU\{key}");
    let mut args: Vec<&str> = vec!["add", &full];
    if value.is_empty() {
        args.push("/ve");
    } else {
        args.push("/v");
        args.push(value);
    }
    args.extend(["/t", "REG_SZ", "/d", data, "/f"]);
    let out = run_reg(&args)?;
    if out.status.success() {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        Err(format!("O registro do Windows recusou a gravação: {}", err.trim().chars().take(160).collect::<String>()))
    }
}

fn reg_query(key: &str, value: &str) -> Result<Option<String>, String> {
    let full = format!(r"HKCU\{key}");
    let mut args: Vec<&str> = vec!["query", &full];
    if value.is_empty() {
        args.push("/ve");
    } else {
        args.push("/v");
        args.push(value);
    }
    let out = run_reg(&args)?;
    if !out.status.success() {
        return Ok(None);
    }
    Ok(parse_reg_output(&String::from_utf8_lossy(&out.stdout)))
}

fn reg_key_exists(key: &str) -> bool {
    let full = format!(r"HKCU\{key}");
    run_reg(&["query", &full]).is_ok_and(|o| o.status.success())
}

fn reg_delete_key(key: &str) -> Result<(), String> {
    let full = format!(r"HKCU\{key}");
    let out = run_reg(&["delete", &full, "/f"])?;
    if out.status.success() || !reg_key_exists(key) {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        Err(format!("O registro do Windows recusou a remoção: {}", err.trim().chars().take(160).collect::<String>()))
    }
}

fn reg_delete_value(key: &str, value: &str) -> Result<(), String> {
    if reg_query(key, value)?.is_none() {
        return Ok(());
    }
    let full = format!(r"HKCU\{key}");
    let out = run_reg(&["delete", &full, "/v", value, "/f"])?;
    if out.status.success() {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        Err(format!("O registro do Windows recusou a remoção: {}", err.trim().chars().take(160).collect::<String>()))
    }
}

/// Current per-user registration compared with this executable.
pub fn status() -> Status {
    status_with(&mut reg_query)
}

/// Writes the per-user registration for `exe`.
pub fn register(exe: &str) -> Result<(), String> {
    register_with(exe, &mut reg_write)
}

/// Removes the per-user registration written by `register`.
pub fn unregister() -> Result<(), String> {
    unregister_with(&mut reg_delete_value, &mut reg_delete_key)
}

/// Opens the Windows default-apps page. Only called on an explicit click in Settings.
pub fn open_settings() -> Result<(), String> {
    let mut cmd = Command::new("cmd");
    cmd.args(["/C", "start", "", "ms-settings:defaultapps"]);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.spawn().map(|_| ()).map_err(|e| format!("Não foi possível abrir as Configurações do Windows: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn entries_declare_the_client_command_and_capabilities() {
        let list = entries(r"C:\Apps\Godri\godri.exe");
        let get = |key: &str, value: &str| {
            list.iter().find(|(k, v, _)| k == key && v == value).map(|(_, _, d)| d.clone())
        };
        assert_eq!(get(CLIENT_KEY, "").as_deref(), Some("Godri"));
        assert_eq!(get(CLIENT_KEY, "FriendlyTypeName").as_deref(), Some("Godri"));
        assert_eq!(
            get(r"Software\Clients\StartMenuInternet\Godri\shell\open\command", "").as_deref(),
            Some(r#""C:\Apps\Godri\godri.exe" "%1""#)
        );
        assert_eq!(get(CAPABILITIES_PATH, "ApplicationName").as_deref(), Some("Godri"));
        assert_eq!(get(CAPABILITIES_PATH, "ApplicationIcon").as_deref(), Some(r#""C:\Apps\Godri\godri.exe",0"#));
        assert_eq!(get(r"Software\Clients\StartMenuInternet\Godri\Capabilities\URLAssociations", "http").as_deref(), Some("Godri"));
        assert_eq!(get(r"Software\Clients\StartMenuInternet\Godri\Capabilities\URLAssociations", "https").as_deref(), Some("Godri"));
        assert_eq!(get(REGISTERED_APPLICATIONS, REGISTERED_VALUE).as_deref(), Some(CAPABILITIES_PATH));
        assert!(APP_DESCRIPTION.contains("Servo"));
    }

    #[test]
    fn register_with_then_status_reports_registered_and_matches() {
        let mut map: BTreeMap<(String, String), String> = BTreeMap::new();
        let exe = r"C:\Apps\Godri\godri.exe";
        let mut write = |key: &str, value: &str, data: &str| {
            map.insert((key.to_string(), value.to_string()), data.to_string());
            Ok(())
        };
        register_with(exe, &mut write).unwrap();
        let mut query = |key: &str, value: &str| {
            Ok(map.get(&(key.to_string(), value.to_string())).cloned())
        };
        let s = status_with_for(exe, &mut query);
        assert!(s.registered);
        assert!(s.matches_current);
        assert_eq!(s.command.as_deref(), Some(r#""C:\Apps\Godri\godri.exe" "%1""#));
        assert_eq!(s.message, None);
    }

    #[test]
    fn status_detects_an_older_executable_and_missing_registration() {
        let mut map: BTreeMap<(String, String), String> = BTreeMap::new();
        let old = r"C:\Old\godri.exe";
        let mut write = |key: &str, value: &str, data: &str| {
            map.insert((key.to_string(), value.to_string()), data.to_string());
            Ok(())
        };
        register_with(old, &mut write).unwrap();
        let mut query = |key: &str, value: &str| {
            Ok(map.get(&(key.to_string(), value.to_string())).cloned())
        };
        let current = r"C:\New\godri.exe";
        let s = status_with_for(current, &mut query);
        assert!(s.registered);
        assert!(!s.matches_current);
        assert!(s.message.as_deref().is_some_and(|m| m.contains("outro")));

        let mut empty = |_: &str, _: &str| Ok(None);
        let none = status_with_for(current, &mut empty);
        assert!(!none.registered);
        assert!(!none.matches_current);
        assert_eq!(none.command, None);
    }

    #[test]
    fn reg_query_output_keeps_the_command_and_ignores_unset() {
        let text = "\r\nHKEY_CURRENT_USER\\Software\\Clients\\StartMenuInternet\\Godri\\shell\\open\\command\r\n    (Default)    REG_SZ    \"C:\\Apps\\Godri\\godri.exe\" \"%1\"\r\n\r\n";
        assert_eq!(parse_reg_output(text).as_deref(), Some(r#""C:\Apps\Godri\godri.exe" "%1""#));
        let unset = "    (Default)    REG_SZ    (value not set)\r\n";
        assert_eq!(parse_reg_output(unset), None);
        assert_eq!(parse_reg_output(""), None);
    }

    #[test]
    fn register_refuses_an_empty_executable() {
        let mut write = |_: &str, _: &str, _: &str| Ok(());
        assert!(register_with("", &mut write).is_err());
        assert!(register_with("   ", &mut write).is_err());
    }

    #[test]
    fn entries_have_no_duplicate_key_and_value() {
        let list = entries(r"C:\Apps\Godri\godri.exe");
        let mut seen = std::collections::BTreeSet::new();
        for (key, value, _) in &list {
            assert!(seen.insert((key.clone(), value.clone())), "duplicate entry {key} / {value}");
        }
    }

    #[test]
    fn registering_twice_keeps_a_single_value_per_entry() {
        let mut map: BTreeMap<(String, String), String> = BTreeMap::new();
        let exe = r"C:\Apps\Godri\godri.exe";
        let mut write = |key: &str, value: &str, data: &str| {
            map.insert((key.to_string(), value.to_string()), data.to_string());
            Ok(())
        };
        register_with(exe, &mut write).unwrap();
        let first = map.clone();
        register_with(exe, &mut write).unwrap();
        assert_eq!(map, first);
        assert_eq!(map.len(), entries(exe).len());
    }

    #[test]
    fn unregister_with_removes_every_written_value_and_key() {
        use std::cell::RefCell;
        let map = RefCell::new(BTreeMap::<(String, String), String>::new());
        let exe = r"C:\Apps\Godri\godri.exe";
        let mut write = |key: &str, value: &str, data: &str| {
            map.borrow_mut().insert((key.to_string(), value.to_string()), data.to_string());
            Ok(())
        };
        register_with(exe, &mut write).unwrap();
        // Another app's registration in the shared key must survive.
        map.borrow_mut().insert(
            (REGISTERED_APPLICATIONS.to_string(), "Outro".to_string()),
            r"Software\Clients\StartMenuInternet\Outro\Capabilities".to_string(),
        );
        {
            let mut delete_value = |key: &str, value: &str| {
                map.borrow_mut().remove(&(key.to_string(), value.to_string()));
                Ok(())
            };
            let mut delete_key = |key: &str| {
                let prefix = format!(r"{key}\");
                map.borrow_mut().retain(|(k, _), _| k != key && !k.starts_with(&prefix));
                Ok(())
            };
            unregister_with(&mut delete_value, &mut delete_key).unwrap();
        }
        let left = map.borrow().clone();
        assert_eq!(left.len(), 1, "only the other app's value remains: {left:?}");
        assert!(left.contains_key(&(REGISTERED_APPLICATIONS.to_string(), "Outro".to_string())));
        let mut query = |key: &str, value: &str| {
            Ok(left.get(&(key.to_string(), value.to_string())).cloned())
        };
        let s = status_with_for(exe, &mut query);
        assert!(!s.registered);
        assert!(!s.matches_current);
        assert_eq!(s.command, None);
    }

    #[test]
    fn unregister_with_is_idempotent_on_an_empty_registry() {
        let mut calls = Vec::new();
        let mut delete_value = |key: &str, value: &str| {
            calls.push(format!("value:{key}:{value}"));
            Ok(())
        };
        let mut delete_key = |key: &str| {
            calls.push(format!("key:{key}"));
            Ok(())
        };
        unregister_with(&mut delete_value, &mut delete_key).unwrap();
        unregister_with(&mut delete_value, &mut delete_key).unwrap();
        assert_eq!(calls.len(), 4);
        assert!(calls.contains(&format!("value:{REGISTERED_APPLICATIONS}:{REGISTERED_VALUE}")));
        assert!(calls.contains(&format!("key:{CLIENT_KEY}")));
    }
}
