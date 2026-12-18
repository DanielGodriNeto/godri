//! The browser side of "Testar" on an MCP server: resolves the address, runs the JSON-RPC
//! handshake on a worker thread and answers `onMcpTest` with a fixed sentence JSON.

use std::sync::atomic::{AtomicBool, Ordering};

use crate::{ai_mcp, Browser, UserEvent};

static RUNNING: AtomicBool = AtomicBool::new(false);

struct Free;

impl Drop for Free {
    fn drop(&mut self) {
        RUNNING.store(false, Ordering::SeqCst);
    }
}

impl Browser {
    fn mcp_reply(&self, json: &str) {
        if let Some(ui) = &self.ui {
            let _ = ui.evaluate_script(&format!("window.godri && window.godri.onMcpTest && window.godri.onMcpTest({json})"));
        }
    }

    /// Tests the server at `url` or the saved server at `index`. Only the handshake runs; no
    /// tool is called and nothing is saved.
    pub(crate) fn mcp_test(&mut self, url: Option<&str>, index: Option<usize>) {
        let chosen = url.map(str::to_string).or_else(|| index.and_then(|i| self.model.settings.mcp_servers().get(i).map(|s| s.url.clone())));
        let Some(raw) = chosen else {
            return self.mcp_reply(&ai_mcp::test_json(&Err(ai_mcp::McpTestError::BadUrl)));
        };
        let Some(endpoint) = ai_mcp::parse_url(&raw) else {
            return self.mcp_reply(&ai_mcp::test_json(&Err(ai_mcp::McpTestError::BadUrl)));
        };
        if RUNNING.swap(true, Ordering::SeqCst) {
            return self.mcp_reply(&serde_json::json!({ "status": "error", "message": "Espere o teste anterior terminar." }).to_string());
        }
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let _free = Free;
            let json = ai_mcp::test_json(&ai_mcp::handshake(&endpoint));
            let _ = proxy.send_event(UserEvent::McpTestDone(json));
        });
    }

    pub(crate) fn mcp_test_done(&self, json: &str) {
        self.mcp_reply(json);
    }
}
