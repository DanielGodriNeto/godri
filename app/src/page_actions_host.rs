//! Browser side of page actions: Picture-in-Picture of a video.

use crate::{pip, Browser, UserEvent};

impl Browser {
    /// Handles the page-action commands. True when the command was one of them.
    pub(crate) fn page_action_command(&mut self, cmd: &crate::UiCommand) -> bool {
        match cmd {
            crate::UiCommand::PictureInPicture => self.picture_in_picture(),
            _ => return false,
        }
        true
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
