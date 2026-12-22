//! The browser side of natural-language commands: runs the deterministic parser and maps
//! the intent to existing UI commands. No model is called here.

use crate::ai_nl::{self, NlIntent};
use crate::commands::UiCommand as C;
use crate::Browser;

const UNKNOWN: &str = "Não entendi o comando. Exemplos: nova aba, recarregar, voltar, zoom 125%, modo leitura, localizar texto, silenciar aba, abrir example.com.";

impl Browser {
    fn nl_reply(&self, json: &str) {
        if let Some(ui) = &self.ui {
            let _ = ui.evaluate_script(&format!("window.godri && window.godri.onNlCommand && window.godri.onNlCommand({json})"));
        }
    }

    /// Parses `text` and applies the resulting local command, then replies with `onNlCommand`
    /// and a toast. Unknown text changes nothing.
    pub(crate) fn nl_command(&mut self, text: &str) {
        let Some(intent) = ai_nl::parse(text) else {
            let json = serde_json::json!({ "status": "unknown", "action": null, "message": UNKNOWN }).to_string();
            self.nl_reply(&json);
            self.toast(UNKNOWN);
            return;
        };
        let now = crate::unix_now();
        let active = self.model.tabs.active_id();
        let zoom = self.model.tabs.view().into_iter().find(|t| t.active).map(|t| t.zoom).unwrap_or(1.0);
        let default_zoom = self.model.settings.default_zoom();
        let mut cmds: Vec<C> = Vec::new();
        let mut problem: Option<String> = None;
        match &intent {
            NlIntent::NewTab => cmds.push(C::NewTab { url: None }),
            NlIntent::CloseTab => match active {
                Some(id) => cmds.push(C::Close { id }),
                None => problem = Some("Não há aba para fechar.".into()),
            },
            NlIntent::Reload => cmds.push(C::Reload),
            NlIntent::Back => cmds.push(C::Back),
            NlIntent::Forward => cmds.push(C::Forward),
            NlIntent::ZoomIn => cmds.push(C::Zoom { level: (zoom + 0.1).min(5.0) }),
            NlIntent::ZoomOut => cmds.push(C::Zoom { level: (zoom - 0.1).max(0.25) }),
            NlIntent::ZoomReset => cmds.push(C::Zoom { level: default_zoom }),
            NlIntent::ZoomSet(level) => cmds.push(C::Zoom { level: *level }),
            NlIntent::Reader { on } => cmds.push(C::Reader { on: *on }),
            NlIntent::Find { text } => cmds.push(C::Find { text: text.clone(), backwards: None, clear: None }),
            NlIntent::Mute { muted } => match active {
                Some(id) => cmds.push(C::Mute { id, muted: *muted }),
                None => problem = Some("Não há aba ativa para silenciar.".into()),
            },
            NlIntent::Open { text } => cmds.push(C::Navigate { text: text.clone(), tab: active }),
        }
        if problem.is_none() {
            for cmd in cmds {
                if let Some(refusal) = self.model.dispatch(cmd, now) {
                    problem = Some(refusal);
                    break;
                }
            }
        }
        self.push_state();
        let (status, message) = match problem {
            Some(refusal) => ("error", refusal),
            None => ("ok", intent.message()),
        };
        let json = serde_json::json!({ "status": status, "action": intent.name(), "message": message }).to_string();
        self.nl_reply(&json);
        self.toast(&message);
    }
}
