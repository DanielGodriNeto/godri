//! The browser side of the user's filter lists: commands from Settings, the download
//! worker and the `onBlockerList` answers back to the UI.

use crate::commands::UiCommand;
use crate::{user_lists, Browser, UserEvent};

impl Browser {
    /// Handles the blocker list commands. True when the command was one of them.
    pub(crate) fn blocker_list_command(&mut self, cmd: &UiCommand) -> bool {
        match cmd {
            UiCommand::BlockListAddUrl { url } => {
                let raw = url.trim().to_string();
                if let Err(message) = user_lists::parse_fetch_url(&raw) {
                    self.blocker_list_reply(false, message);
                    return true;
                }
                self.blocker_list_reply(true, "Baixando lista...");
                let proxy = self.proxy.clone();
                std::thread::spawn(move || {
                    let result = user_lists::fetch_url(&raw);
                    let _ = proxy.send_event(UserEvent::BlockerListFetched(result));
                });
                true
            }
            UiCommand::BlockListAddFile { name, text } => {
                match user_lists::parse(text) {
                    Ok(parsed) => {
                        let count = parsed.rules.len();
                        let name = name.clone().unwrap_or_else(|| "Lista personalizada".into());
                        let origin = name.clone();
                        match self.model.add_user_list(name, "file", origin, parsed.rules) {
                            Ok(_) => {
                                self.push_state_only();
                                self.blocker_list_reply(true, &format!("Lista importada ({count} regras)."));
                            }
                            Err(message) => self.blocker_list_reply(false, &message),
                        }
                    }
                    Err(error) => self.blocker_list_reply(false, &format!("Lista inválida: {error}")),
                }
                true
            }
            UiCommand::BlockListRemove { id } => {
                if self.model.remove_user_list(*id) {
                    self.push_state_only();
                    self.blocker_list_reply(true, "Lista removida.");
                } else {
                    self.blocker_list_reply(false, "Lista não encontrada.");
                }
                true
            }
            _ => false,
        }
    }

    /// The download worker finished; stores a valid list or reports the fixed error text.
    pub(crate) fn blocker_list_fetched(&mut self, result: Result<user_lists::FetchedList, String>) {
        match result {
            Ok(list) => {
                let count = list.rules.len();
                match self.model.add_user_list(list.name, "url", list.origin, list.rules) {
                    Ok(_) => {
                        self.push_state_only();
                        self.blocker_list_reply(true, &format!("Lista importada ({count} regras)."));
                    }
                    Err(message) => self.blocker_list_reply(false, &message),
                }
            }
            Err(message) => self.blocker_list_reply(false, &message),
        }
    }

    fn blocker_list_reply(&self, ok: bool, message: &str) {
        let Some(ui) = &self.ui else { return };
        let json = serde_json::to_string(&serde_json::json!({"ok": ok, "message": message})).unwrap_or_else(|_| "{}".into());
        let _ = ui.evaluate_script(&format!("window.godri && window.godri.onBlockerList && window.godri.onBlockerList({json})"));
    }
}
