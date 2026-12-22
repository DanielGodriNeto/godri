//! Browser extensions (WebView2): the switch, and the commands the Extensions settings page
//! sends. Every view shares one WebView2 environment, and the environment takes its options
//! once: all views must ask for the same ones, so `enable` is applied to the UI view and to
//! every page view, like the `devtools` arguments.
//!
//! Installing never happens without the user's yes: the package is checked and unpacked first
//! (`ext_install`), a native box lists what the extension may do, and only then does WebView2
//! get it.

use serde::Deserialize;
use winit::event_loop::EventLoopProxy;

use crate::engine::EngineKind;
use crate::ext_install::{self, Prepared};
use crate::ext_profile::{self, Installed};
use crate::UserEvent;

/// Extension × engine map: WebView2 extensions only run in Chromium. Servo tabs never load them.
pub fn engine_for(_extension_id: &str) -> EngineKind {
    EngineKind::Chromium
}

/// Whether `extension_id` runs in `engine`.
pub fn applies_to(extension_id: &str, engine: EngineKind) -> bool {
    engine_for(extension_id) == engine
}

/// Turns extension support on in a view's environment options.
pub fn enable(builder: wry::WebViewBuilder) -> wry::WebViewBuilder {
    use wry::WebViewBuilderExtWindows;
    builder.with_browser_extensions_enabled(true)
}

/// Messages from the Extensions settings page.
#[derive(Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum ExtCommand {
    ExtList,
    /// An extension id or a Chrome Web Store address.
    ExtInstall { text: String },
    /// Opens the folder picker for an unpacked extension.
    ExtInstallFolder,
    ExtSet { id: String, enabled: bool },
    ExtRemove { id: String },
}

impl ExtCommand {
    pub fn parse(body: &str) -> Option<Self> {
        serde_json::from_str(body).ok()
    }
}

fn say(proxy: &EventLoopProxy<UserEvent>, message: &str) {
    let _ = proxy.send_event(UserEvent::ExtMessage(message.to_string()));
}

/// Asks WebView2 for the installed list; it comes back as `UserEvent::ExtList`.
pub fn refresh(ui: &wry::WebView, proxy: &EventLoopProxy<UserEvent>) {
    let proxy = proxy.clone();
    ext_profile::list(ui, move |list| {
        let _ = proxy.send_event(UserEvent::ExtList(list));
    });
}

/// The script that hands the list to the settings page.
pub fn list_script(list: &[Installed]) -> String {
    let json = serde_json::to_string(list).unwrap_or_else(|_| "[]".into());
    format!("window.godri && window.godri.onExtensions && window.godri.onExtensions({json})")
}

fn install_from_store(text: &str, proxy: &EventLoopProxy<UserEvent>) {
    let Some(id) = ext_install::parse_input(text) else { return say(proxy, ext_install::InstallError::BadId.message()) };
    say(proxy, "Baixando e conferindo a extensão...");
    let proxy = proxy.clone();
    std::thread::spawn(move || {
        let _ = proxy.send_event(UserEvent::ExtPrepared(ext_install::prepare_store(&id)));
    });
}

fn pick_folder(proxy: &EventLoopProxy<UserEvent>) {
    let proxy = proxy.clone();
    crate::folder_picker::pick(move |folder| {
        if let Some(folder) = folder {
            let _ = proxy.send_event(UserEvent::ExtFolderPicked(folder));
        }
    });
}

fn after(proxy: &EventLoopProxy<UserEvent>, ok: bool, done: &'static str, failed: &'static str) {
    say(proxy, if ok { done } else { failed });
    let _ = proxy.send_event(UserEvent::ExtRefresh);
}

fn set_enabled(ui: &wry::WebView, proxy: &EventLoopProxy<UserEvent>, id: &str, enabled: bool) {
    let again = proxy.clone();
    if !ext_profile::set_enabled(ui, id, enabled, move |ok| after(&again, ok, "Extensão atualizada.", "Não consegui mudar a extensão.")) {
        say(proxy, "Não consegui mudar a extensão.");
    }
}

fn remove(ui: &wry::WebView, proxy: &EventLoopProxy<UserEvent>, id: &str) {
    let (again, id_owned) = (proxy.clone(), id.to_string());
    let started = ext_profile::remove(ui, id, move |ok| {
        if ok {
            ext_install::delete_files(&id_owned);
        }
        after(&again, ok, "Extensão removida.", "Não consegui remover a extensão.");
    });
    if !started {
        say(proxy, "Não consegui remover a extensão.");
    }
}

/// Runs a command from the settings page. Ids are checked before they go anywhere.
pub fn handle(command: ExtCommand, ui: &wry::WebView, proxy: &EventLoopProxy<UserEvent>) {
    match command {
        ExtCommand::ExtList => refresh(ui, proxy),
        ExtCommand::ExtInstall { text } => install_from_store(&text, proxy),
        ExtCommand::ExtInstallFolder => pick_folder(proxy),
        ExtCommand::ExtSet { id, enabled } if crate::crx::is_extension_id(&id) => set_enabled(ui, proxy, &id, enabled),
        ExtCommand::ExtRemove { id } if crate::crx::is_extension_id(&id) => remove(ui, proxy, &id),
        ExtCommand::ExtSet { .. } | ExtCommand::ExtRemove { .. } => {}
    }
}

/// A package is ready (or failed): show what it may do, and install only on "yes".
pub fn prepared(result: Result<Prepared, ext_install::InstallError>, ui: &wry::WebView, proxy: &EventLoopProxy<UserEvent>) {
    let prepared = match result {
        Ok(prepared) => prepared,
        Err(error) => return say(proxy, error.message()),
    };
    if !crate::agent::winsec::confirm("Godri: instalar extensão", &ext_install::question(&prepared, crate::settings::load().agent_mode())) {
        ext_install::discard(&prepared);
        return say(proxy, "Instalação cancelada.");
    }
    let Ok(folder) = ext_install::commit(&prepared) else { return say(proxy, ext_install::InstallError::Disk.message()) };
    let again = proxy.clone();
    let started = ext_profile::add(ui, &folder, move |ok| {
        if !ok {
            ext_install::discard(&prepared);
        }
        after(&again, ok, "Extensão instalada.", "O Chromium recusou a extensão.");
    });
    if !started {
        say(proxy, "Não consegui instalar a extensão.");
    }
}

/// The user picked an unpacked folder: read it and ask, like a downloaded package.
pub fn folder_picked(folder: &std::path::Path, ui: &wry::WebView, proxy: &EventLoopProxy<UserEvent>) {
    prepared(ext_install::prepare_folder(folder), ui, proxy);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_parse_and_unknown_ones_do_not() {
        assert!(matches!(ExtCommand::parse(r#"{"cmd":"ext_list"}"#), Some(ExtCommand::ExtList)));
        assert!(matches!(ExtCommand::parse(r#"{"cmd":"ext_set","id":"a","enabled":true}"#), Some(ExtCommand::ExtSet { enabled: true, .. })));
        assert!(ExtCommand::parse(r#"{"cmd":"navigate","text":"x"}"#).is_none());
        assert!(ExtCommand::parse("nope").is_none());
    }

    #[test]
    fn the_list_script_carries_json() {
        let script = list_script(&[Installed { id: "x".into(), name: "A\"B".into(), enabled: true, engine: "chromium" }]);
        assert!(script.contains(r#"{"id":"x","name":"A\"B","enabled":true,"engine":"chromium"}"#));
    }

    #[test]
    fn extensions_only_map_to_chromium() {
        use crate::engine::EngineKind;
        assert_eq!(engine_for("ddkjiahejlhfcafbddmgiahcphecmpfh"), EngineKind::Chromium);
        assert_eq!(engine_for("qualquer-id"), EngineKind::Chromium);
        assert!(applies_to("ddkjiahejlhfcafbddmgiahcphecmpfh", EngineKind::Chromium));
        assert!(!applies_to("ddkjiahejlhfcafbddmgiahcphecmpfh", EngineKind::Servo));
    }
}
