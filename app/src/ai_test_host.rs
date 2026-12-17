//! The browser side of "Testar conexão" in the AI settings: one short request to the chosen
//! model on a worker thread, answered with a fixed sentence (`ai_service::test_json`).

use std::sync::atomic::{AtomicBool, Ordering};

use crate::{ai_service, Browser, UserEvent};

/// A test is running (one at a time, so a stuck click cannot pile up requests).
static RUNNING: AtomicBool = AtomicBool::new(false);

/// Frees the busy flag when the worker ends, even if it panics.
struct Free;

impl Drop for Free {
    fn drop(&mut self) {
        RUNNING.store(false, Ordering::SeqCst);
    }
}

impl Browser {
    fn ai_test_reply(&self, json: &str) {
        if let Some(ui) = &self.ui {
            let _ = ui.evaluate_script(&format!("window.godri && window.godri.onAiTest && window.godri.onAiTest({json})"));
        }
    }

    /// Tests the saved provider. Without one, nothing is sent and the user is told so.
    pub(crate) fn ai_test(&mut self) {
        if RUNNING.swap(true, Ordering::SeqCst) {
            return self.ai_test_reply(&serde_json::json!({ "status": "error", "message": "Espere o teste anterior terminar." }).to_string());
        }
        let provider = self.model.settings.ai_provider();
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let _free = Free;
            let json = ai_service::test_json(&ai_service::run_test_live(provider.as_ref()));
            let _ = proxy.send_event(UserEvent::AiTestDone(json));
        });
    }

    pub(crate) fn ai_test_done(&self, json: &str) {
        self.ai_test_reply(json);
    }
}
