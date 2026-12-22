//! Who may send UI commands (docs/IPC.md, "Origem das mensagens"). Deny by default: every command
//! needs the embedded UI origin. The allowlist for other origins is empty, because no web page
//! needs this channel. The match has no wildcard on purpose: a new `UiCommand` does not compile
//! until someone classifies it.

use std::sync::atomic::{AtomicU64, Ordering};

use crate::commands::{UiCommand, WindowCommand};
use crate::extensions::ExtCommand;
use crate::import_browser::ImportCommand;

impl UiCommand {
    /// True when a message from an origin other than the embedded UI may run this command.
    /// None may: only the UI shell sends them, and a page that got hold of this channel must
    /// not change settings, keys, permissions, history, notes, sessions, files or the agent.
    pub fn foreign_origin_may_send(&self) -> bool {
        use UiCommand as C;
        match self {
            C::Ready
            | C::Layout { .. }
            | C::Navigate { .. }
            | C::NewTab { .. }
            | C::NewPrivateTab { .. }
            | C::Select { .. }
            | C::Close { .. }
            | C::ReopenClosed
            | C::MoveTab { .. }
            | C::Pin { .. }
            | C::SetGroup { .. }
            | C::SetWorkspace { .. }
            | C::Swap
            | C::PermissionAnswer { .. }
            | C::PermissionRevoke { .. }
            | C::PermissionRevokeAll
            | C::Back
            | C::Forward
            | C::Reload
            | C::Stop
            | C::Zoom { .. }
            | C::SitePref { .. }
            | C::Find { .. }
            | C::Reader { .. }
            | C::Mute { .. }
            | C::Tile { .. }
            | C::TileSave { .. }
            | C::TileApply { .. }
            | C::TileDelete { .. }
            | C::TileResize { .. }
            | C::WebpanelAdd { .. }
            | C::WebpanelRemove { .. }
            | C::WebpanelOpen { .. }
            | C::WebpanelClose
            | C::WebpanelZoom { .. }
            | C::WebpanelMobile { .. }
            | C::Overlay { .. }
            | C::PanelLayout { .. }
            | C::Untile
            | C::Capture { .. }
            | C::Print
            | C::SavePdf
            | C::PickDownloadsDir
            | C::PageMenuPick { .. }
            | C::PageMenuClose
            | C::CaptureSave { .. }
            | C::SessionSave { .. }
            | C::SessionOpen { .. }
            | C::SessionDelete { .. }
            | C::Hibernate { .. }
            | C::FreeMemory
            | C::SettingsSet { .. }
            | C::BookmarkAdd { .. }
            | C::BookmarkRemove { .. }
            | C::NoteSave { .. }
            | C::NoteRemove { .. }
            | C::ReadingAdd { .. }
            | C::ReadingRemove { .. }
            | C::HistoryClear
            | C::HistoryRemove { .. }
            | C::HistoryRemoveUrl { .. }
            | C::OmniboxTyped { .. }
            | C::OmniboxQuery { .. }
            | C::SuggestQuery { .. }
            | C::DownloadOpen { .. }
            | C::GroupRename { .. }
            | C::AssistantAsk { .. }
            | C::Translate { .. }
            | C::FeedsGet
            | C::FeedAdd { .. }
            | C::FeedRemove { .. }
            | C::FeedRefresh
            | C::FeedRead { .. }
            | C::FeedDetect
            | C::AgentResume { .. }
            | C::AgentStop
            | C::AiProviderSet { .. }
            | C::AiProviderClear
            | C::AiKeySet { .. }
            | C::AiKeyClear { .. }
            | C::AiTest
            | C::DefaultBrowserGet
            | C::DefaultBrowserRegister
            | C::DefaultBrowserOpenSettings
            | C::NlCommand { .. }
            | C::McpTest { .. }
            | C::ObscuraStealth { .. }
            | C::ObscuraRun { .. }
            | C::PictureInPicture
            | C::PwaInstall
            | C::ProfileCreate { .. }
            | C::ProfileOpen { .. }
            | C::ProfileColorCycle
            | C::RulesCreate { .. }
            | C::RulesRemove { .. }
            | C::RulesToggle { .. }
            | C::RulesLogRevoke { .. }
            | C::RulesLogClear => false,
        }
    }
}

impl ExtCommand {
    /// Extension commands install, enable and remove code: UI origin only.
    pub fn foreign_origin_may_send(&self) -> bool {
        match self {
            Self::ExtList | Self::ExtInstall { .. } | Self::ExtInstallFolder | Self::ExtSet { .. } | Self::ExtRemove { .. } => false,
        }
    }
}

impl WindowCommand {
    /// Window commands (drag, resize, minimize, close): UI origin only.
    pub fn foreign_origin_may_send(&self) -> bool {
        match self {
            Self::WindowDrag | Self::WindowResize { .. } | Self::WindowMinimize | Self::WindowToggleMaximize | Self::WindowClose => false,
        }
    }
}

static REFUSED: AtomicU64 = AtomicU64::new(0);

/// Decides whether a UI message runs. `from_ui` says the message came from the embedded UI origin
/// (`protocol::ui_origin_ok`). Any other origin is dropped and counted unless the command is on the
/// allowlist (empty today); unknown text from another origin is dropped too. Nothing of the message
/// is logged: it may hold an API key.
pub fn admit(body: &str, from_ui: bool) -> bool {
    if from_ui || foreign_may_send(body) {
        return true;
    }
    let total = REFUSED.fetch_add(1, Ordering::Relaxed) + 1;
    eprintln!("godri: ipc: message from a foreign origin refused (total {total})");
    false
}

fn foreign_may_send(body: &str) -> bool {
    if let Some(cmd) = UiCommand::parse(body) {
        return cmd.foreign_origin_may_send();
    }
    if let Some(cmd) = ExtCommand::parse(body) {
        return cmd.foreign_origin_may_send();
    }
    if let Some(cmd) = ImportCommand::parse(body) {
        return cmd.foreign_origin_may_send();
    }
    WindowCommand::parse(body).is_some_and(|cmd| cmd.foreign_origin_may_send())
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY_BODY: &str = r#"{"cmd":"ai_key_set","kind":"openai","key":"sk-secret"}"#;

    /// One valid body per command that changes or reveals something the page must never touch.
    const GUARDED: &[&str] = &[
        r#"{"cmd":"ai_provider_set","kind":"ollama","model":"m"}"#,
        r#"{"cmd":"ai_key_set","kind":"openai","key":"k"}"#,
        r#"{"cmd":"ai_key_clear","kind":"openai"}"#,
        r#"{"cmd":"default_browser_get"}"#,
        r#"{"cmd":"default_browser_register"}"#,
        r#"{"cmd":"default_browser_open_settings"}"#,
        r#"{"cmd":"settings_set","settings":{}}"#,
        r#"{"cmd":"site_pref","scripts":true}"#,
        r#"{"cmd":"permission_answer","id":1,"allow":true}"#,
        r#"{"cmd":"permission_revoke_all"}"#,
        r#"{"cmd":"obscura_stealth","on":true}"#,
        r#"{"cmd":"obscura_run","req":1,"task":"t"}"#,
        r#"{"cmd":"agent_resume","id":1}"#,
        r#"{"cmd":"agent_stop"}"#,
        r#"{"cmd":"assistant_ask","req":1,"mode":"summary","ids":[1]}"#,
        r#"{"cmd":"translate","req":1,"id":1,"lang":"pt-BR"}"#,
        r#"{"cmd":"nl_command","text":"nova aba"}"#,
        r#"{"cmd":"mcp_test","url":"https://a.example.com/mcp"}"#,
        r#"{"cmd":"history_clear"}"#,
        r#"{"cmd":"history_remove","id":1}"#,
        r#"{"cmd":"history_remove_url","url":"https://a.test"}"#,
        r#"{"cmd":"download_open","id":1}"#,
        r#"{"cmd":"pick_downloads_dir"}"#,
        r#"{"cmd":"capture"}"#,
        r#"{"cmd":"capture_save","png":"x"}"#,
        r#"{"cmd":"print"}"#,
        r#"{"cmd":"save_pdf"}"#,
        r#"{"cmd":"session_save","name":"n"}"#,
        r#"{"cmd":"session_delete","id":1}"#,
        r#"{"cmd":"note_save","text":"t"}"#,
        r#"{"cmd":"note_remove","id":1}"#,
        r#"{"cmd":"tile_save","name":"n"}"#,
        r#"{"cmd":"bookmark_add","url":"https://a.test","title":"a"}"#,
        r#"{"cmd":"bookmark_remove","id":1}"#,
        r#"{"cmd":"feed_add","url":"https://a.test/feed"}"#,
        r#"{"cmd":"webpanel_add","url":"https://a.test"}"#,
        r#"{"cmd":"profile_create","name":"Trabalho"}"#,
        r#"{"cmd":"profile_open","slug":"trabalho"}"#,
        r#"{"cmd":"profile_color_cycle"}"#,
        r#"{"cmd":"rules_create","text":"quando visitar example.com, fechar aba"}"#,
        r#"{"cmd":"rules_remove","id":1}"#,
        r#"{"cmd":"rules_toggle","id":1,"enabled":false}"#,
        r#"{"cmd":"rules_log_revoke","id":1}"#,
        r#"{"cmd":"rules_log_clear"}"#,
        r#"{"cmd":"navigate","text":"a.test"}"#,
        r#"{"cmd":"new_tab"}"#,
        r#"{"cmd":"new_private_tab"}"#,
        r#"{"cmd":"close","id":1}"#,
        r#"{"cmd":"ext_list"}"#,
        r#"{"cmd":"ext_install","text":"x"}"#,
        r#"{"cmd":"ext_install_folder"}"#,
        r#"{"cmd":"ext_set","id":"x","enabled":true}"#,
        r#"{"cmd":"ext_remove","id":"x"}"#,
        r#"{"cmd":"import_browsers"}"#,
        r#"{"cmd":"import_preferences","browser":"chrome","profile":"Default","confirm":true}"#,
        r#"{"cmd":"import_extensions","browser":"chrome","profile":"Default","confirm":true}"#,
        r#"{"cmd":"import_passwords","csv":"","confirm":true}"#,
        r#"{"cmd":"import_cookies","data":"[]","confirm":true}"#,
        r#"{"cmd":"window_close"}"#,
        r#"{"cmd":"window_minimize"}"#,
        "not json",
    ];

    #[test]
    fn a_foreign_origin_is_refused_for_every_command() {
        let before = REFUSED.load(Ordering::Relaxed);
        for body in GUARDED {
            assert!(!admit(body, false), "{body} must be refused");
        }
        assert!(REFUSED.load(Ordering::Relaxed) >= before + GUARDED.len() as u64);
    }

    #[test]
    fn the_guarded_bodies_are_real_commands() {
        for body in GUARDED.iter().filter(|b| **b != "not json") {
            let known = UiCommand::parse(body).is_some()
                || ExtCommand::parse(body).is_some()
                || ImportCommand::parse(body).is_some()
                || WindowCommand::parse(body).is_some();
            assert!(known, "{body} is not a command: the test would prove nothing");
        }
    }

    #[test]
    fn the_ui_origin_still_runs_everything() {
        for body in GUARDED {
            assert!(admit(body, true), "{body} must run for the UI");
        }
        assert!(admit(KEY_BODY, true));
    }
}
