//! Browser side of page actions: Picture-in-Picture of a video and installing a site as an app.

use crate::{pip, pwa, Browser, UserEvent};

impl Browser {
    /// Handles the page-action commands. True when the command was one of them.
    pub(crate) fn page_action_command(&mut self, cmd: &crate::UiCommand) -> bool {
        match cmd {
            crate::UiCommand::PictureInPicture => self.picture_in_picture(),
            crate::UiCommand::PwaInstall => self.pwa_install(),
            _ => return false,
        }
        true
    }

    fn pwa_install(&mut self) {
        if let Some(message) = pwa::refusal(self.model.tabs.pwa_facts()) {
            return self.pwa_reply(&pwa::error_json(message));
        }
        if !self.model.tabs.collect_pwa() {
            return self.pwa_reply(&pwa::error_json(pwa::BAD_PAGE));
        }
    }

    /// The page returned its manifest link and manifest text: validate and create the shortcut.
    pub(crate) fn pwa_page(&mut self, json: &str) {
        let reply = match pwa::install_from_page(json) {
            Ok(installed) => pwa::ok_json(&installed),
            Err(message) => pwa::error_json(message),
        };
        self.pwa_reply(&reply);
    }

    fn pwa_reply(&mut self, json: &str) {
        if let Some(ui) = &self.ui {
            let _ = ui.evaluate_script(&format!("window.godri && window.godri.onPwa && window.godri.onPwa({json})"));
        } else if self.native.is_some() {
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(json) {
                if let Some(message) = value.get("message").and_then(|v| v.as_str()) {
                    self.native_toast = Some(message.to_string());
                    self.sync_native();
                }
            }
        }
    }

    fn picture_in_picture(&mut self) {
        if let Some(message) = pip::refusal(self.model.tabs.pip_facts()) {
            self.toast(message);
            return;
        }
        if !self.model.tabs.start_picture_in_picture() {
            self.toast(pip::UNAVAILABLE);
        }
    }

    /// The page answered the toggle script (or a poll): keep polling while it is pending.
    pub(crate) fn picture_in_picture_result(&mut self, tab: u32, attempt: u32, json: &str) {
        let outcome = pip::parse(json);
        if outcome.status == "pending" {
            if attempt >= pip::MAX_POLLS {
                return self.picture_in_picture_reply(&pip::timeout_reply());
            }
            let proxy = self.proxy.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(pip::POLL_MS));
                let _ = proxy.send_event(UserEvent::PictureInPicturePoll(tab, attempt + 1));
            });
            return;
        }
        self.picture_in_picture_reply(&pip::reply(&outcome));
    }

    pub(crate) fn picture_in_picture_poll(&mut self, tab: u32, attempt: u32) {
        if !self.model.tabs.poll_picture_in_picture(tab, attempt) {
            self.picture_in_picture_reply(&pip::timeout_reply());
        }
    }

    fn picture_in_picture_reply(&mut self, reply: &pip::Reply) {
        let json = serde_json::to_string(reply).unwrap_or_else(|_| "{\"status\":\"error\",\"message\":\"\"}".into());
        if let Some(ui) = &self.ui {
            let _ = ui.evaluate_script(&format!("window.godri && window.godri.onPictureInPicture && window.godri.onPictureInPicture({json})"));
        } else if self.native.is_some() {
            self.native_toast = Some(reply.message.clone());
            self.sync_native();
        }
    }
}
