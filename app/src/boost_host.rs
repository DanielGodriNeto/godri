//! Browser side of Boosts: answers `boost_get`, `boost_set`, `boost_zap_start` and a picked
//! selector from the page, pushing `window.godri.onBoost(json)`.

use crate::boost_actions::BoostReply;
use crate::{Browser, UiCommand};

impl Browser {
    /// Handles the Boost commands. True when the command was one of them.
    pub(crate) fn boost_command(&mut self, cmd: &UiCommand) -> bool {
        match cmd {
            UiCommand::BoostGet => {
                let reply = self.model.boost_get();
                self.reply_boost(&reply);
            }
            UiCommand::BoostSet { boost } => {
                let reply = self.model.boost_set(boost.clone());
                if reply.is_ok() {
                    self.push_state();
                }
                self.reply_boost(&reply);
            }
            UiCommand::BoostZapStart => {
                let reply = self.model.boost_zap_start();
                self.reply_boost(&reply);
            }
            _ => return false,
        }
        true
    }

    /// A selector picked in a page by the zap script.
    pub(crate) fn boost_picked(&mut self, view_id: u64, uri: &str, selector: &str) {
        let reply = self.model.boost_picked(view_id, uri, selector);
        if reply.is_ok() {
            self.push_state();
        }
        self.reply_boost(&reply);
    }

    fn reply_boost(&mut self, reply: &BoostReply) {
        let json = serde_json::to_string(reply).unwrap_or_else(|_| "{\"status\":\"error\"}".into());
        if let Some(ui) = &self.ui {
            let _ = ui.evaluate_script(&format!("window.godri && window.godri.onBoost && window.godri.onBoost({json})"));
        } else if self.native.is_some() {
            if let Some(message) = &reply.message {
                self.native_toast = Some(message.clone());
                self.sync_native();
            }
        }
    }
}
