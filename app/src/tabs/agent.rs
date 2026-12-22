//! Tabs created for AI agents (docs/AI-MODE.md). Lives inside `tabs` so it
//! can use the private tab list; everything an agent may do goes through here.

use super::*;

/// Why the human has the tab, and where the page was when that began.
pub struct Waiting {
    /// Text shown in the UI.
    pub text: String,
    /// True when the agent asked for help itself; false when Godri detected the reason.
    pub by_agent: bool,
    /// Detection code the human is expected to resolve (`None` for an agent's own request).
    pub code: Option<&'static str>,
    /// Exact location (with fragment) when the tab was handed over.
    pub href: String,
}

/// What the human resolved: only this code, only on this exact location.
pub struct Resumed {
    pub href: String,
    pub code: &'static str,
}

/// Agent-specific state of a tab.
#[derive(Default)]
pub struct AgentTab {
    /// Set while the human has the tab (captcha, login, payment).
    pub waiting: Option<Waiting>,
    pub resumed: Option<Resumed>,
    /// Last `window.open`/`target=_blank` destination refused in this tab (`blocked_popup`).
    pub blocked_popup: Option<String>,
}

impl AgentTab {
    /// Records a new-window request that was cancelled; the status command reports it.
    pub fn block_popup(&mut self, url: String) {
        self.blocked_popup = Some(url);
    }


    /// Hands the tab to the human. A tab already waiting keeps its first
    /// reason. True when this call started the wait.
    pub fn hand_off(&mut self, text: String, by_agent: bool, code: Option<&'static str>, href: String) -> bool {
        if self.waiting.is_some() {
            return false;
        }
        self.waiting = Some(Waiting { text, by_agent, code, href });
        true
    }

    /// The human is done. Only the reason they handled, on the exact location
    /// where it began, stops being flagged. False when the tab was not waiting.
    pub fn resume(&mut self) -> bool {
        let Some(waiting) = self.waiting.take() else { return false };
        self.resumed = waiting.code.map(|code| Resumed { href: waiting.href, code });
        true
    }

    /// Picks what to hand over for the detections found at `href` (the page's
    /// real location). Any change of location, including `pushState` and
    /// fragments, re-arms every detector.
    pub fn decide(&mut self, codes: &[String], href: &str) -> Option<&'static str> {
        if self.resumed.as_ref().is_some_and(|r| r.href != href) {
            self.resumed = None;
        }
        let suppressed = self.resumed.as_ref().map(|r| r.code);
        scope::first_unresolved(codes, suppressed)
    }
}

/// What the agent is told about one of its tabs.
pub struct AgentInfo {
    pub id: u32,
    pub url: String,
    pub title: String,
    pub loading: bool,
    pub waiting: Option<String>,
    pub blocked_popup: Option<String>,
}

/// The Chromium view that answers "are there cookies?" for the normal profile. A private
/// view has its own empty cookie store, so it must never answer.
fn cookie_engine(tabs: &[Tab]) -> Option<&dyn Engine> {
    tabs.iter().filter(|t| t.persists()).filter_map(|t| t.engine.as_deref()).find(|e| e.kind() == EngineKind::Chromium)
}

/// The tabs "Parar IA" closes: the agent's own, still in its workspace.
fn agent_ids(tabs: &[Tab]) -> Vec<u32> {
    tabs.iter().filter(|t| scope::addressable(&t.workspace, t.agent.is_some())).map(|t| t.id).collect()
}

impl Tabs {
    /// The tab, only when an agent may address it.
    fn agent_tab(&self, id: u32) -> Option<&Tab> {
        self.tabs.iter().find(|t| t.id == id && scope::addressable(&t.workspace, t.agent.is_some()))
    }

    /// Opens `url` in a new background Chromium tab of the agent workspace.
    /// The user's active tab stays as it is. Refuses beyond `max` agent tabs
    /// (`too_many_tabs`) and when the browser view cannot be created.
    pub fn agent_open(&mut self, url: &str, max: usize) -> Result<u32, &'static str> {
        if self.tabs.iter().filter(|t| t.agent.is_some()).count() >= max {
            return Err("too_many_tabs");
        }
        self.push_tab(url.to_string(), initial_title(url), scope::WORKSPACE.to_string(), false);
        let index = self.tabs.len() - 1;
        self.tabs[index].agent = Some(AgentTab::default());
        if !self.spawn_engine(index, EngineKind::Chromium, &[]) {
            self.tabs.pop();
            return Err("tab_create_failed");
        }
        self.sync_views();
        Ok(self.tabs[index].id)
    }

    /// Whether the shared profile holds cookies for `url`; `None` when there is
    /// no normal Chromium view to ask (the gateway then asks the user).
    pub fn has_cookies_for(&self, url: &str) -> Option<bool> {
        Some(!cookie_engine(&self.tabs)?.cookies(url).is_empty())
    }

    pub fn agent_infos(&self) -> Vec<AgentInfo> {
        self.tabs.iter().filter_map(|t| self.agent_info(t.id)).collect()
    }

    pub fn agent_info(&self, id: u32) -> Option<AgentInfo> {
        let tab = self.agent_tab(id)?;
        let waiting = tab.agent.as_ref().and_then(|a| a.waiting.as_ref());
        Some(AgentInfo {
            id: tab.id,
            url: tab.url.clone(),
            title: tab.title.clone(),
            loading: tab.engine.as_ref().is_some_and(|e| e.loading()),
            waiting: waiting.map(|w| w.text.clone()),
            blocked_popup: tab.agent.as_ref().and_then(|a| a.blocked_popup.clone()),
        })
    }

    /// Records that the Chromium view of an agent tab asked for a new window and was refused.
    /// False when `view_id` does not belong to an agent tab.
    pub fn agent_block_popup(&mut self, view_id: u64, url: &str) -> bool {
        let Some(tab) = self.tabs.iter_mut().find(|t| t.agent.is_some() && t.engine.as_ref().and_then(|e| e.view_id()) == Some(view_id)) else {
            return false;
        };
        let Some(agent) = tab.agent.as_mut() else { return false };
        agent.block_popup(url.to_string());
        true
    }

    pub fn agent_engine(&self, id: u32) -> Option<&dyn Engine> {
        self.agent_tab(id)?.engine.as_deref()
    }

    /// Loads `url` in an agent tab. False when the tab is not addressable.
    pub fn agent_load(&self, id: u32, url: &str) -> bool {
        let Some(engine) = self.agent_engine(id) else { return false };
        engine.load(url);
        true
    }

    /// Hands the tab to the human: the agent's commands are refused until it
    /// is handed back. The tab is not brought to the front (the UI shows a
    /// badge and a notice instead), so keystrokes never land in it by surprise.
    /// `None` when the tab is not addressable; `Some(true)` when the wait began now.
    pub fn agent_hand_off(&mut self, id: u32, text: String, by_agent: bool, code: Option<&'static str>) -> Option<bool> {
        let tab = self.tabs.iter_mut().find(|t| t.id == id)?;
        let href = tab.url.clone();
        let agent = tab.agent.as_mut().filter(|_| scope::addressable(&tab.workspace, true))?;
        Some(agent.hand_off(text, by_agent, code, href))
    }

    /// Like `agent_hand_off` for what Godri detected at `href`.
    pub fn agent_hand_off_detected(&mut self, id: u32, code: &'static str, href: &str) -> Option<bool> {
        let text = scope::detection_reason(code)?.to_string();
        let tab = self.tabs.iter_mut().find(|t| t.id == id)?;
        let agent = tab.agent.as_mut().filter(|_| scope::addressable(&tab.workspace, true))?;
        Some(agent.hand_off(text, false, Some(code), href.to_string()))
    }

    /// What to hand over for the detections at `href`, if anything.
    pub fn agent_decide(&mut self, id: u32, codes: &[String], href: &str) -> Option<&'static str> {
        let tab = self.tabs.iter_mut().find(|t| t.id == id)?;
        tab.agent.as_mut().filter(|_| scope::addressable(&tab.workspace, true))?.decide(codes, href)
    }

    /// The human is done: the agent may act again. Only the reason they
    /// handled stops being flagged, and only on the exact location.
    pub fn agent_resume(&mut self, id: u32) -> bool {
        let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) else { return false };
        tab.agent.as_mut().is_some_and(AgentTab::resume)
    }

    /// "Parar IA": closes every agent tab. The user's tabs are never touched.
    pub fn agent_close_all(&mut self, settings: &Settings) -> usize {
        let ids = agent_ids(&self.tabs);
        for id in &ids {
            self.close_tab(*id, settings, false);
        }
        ids.len()
    }

    /// Closes an agent tab without putting it on the reopen stack.
    pub fn agent_close(&mut self, id: u32, settings: &Settings) -> bool {
        if self.agent_tab(id).is_none() {
            return false;
        }
        self.close_tab(id, settings, false);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tabs::private::tests::{blank, Fake};

    fn with_engine(id: u32, private: bool) -> Tab {
        let mut tab = blank(id, "https://a.test/", private);
        tab.engine = Some(Box::new(Fake { url: "https://a.test/", title: "A" }));
        tab
    }

    #[test]
    fn a_private_tab_is_never_asked_about_cookies() {
        assert!(cookie_engine(&[with_engine(1, true)]).is_none(), "no eligible view: unknown, so the gateway asks");
        let tabs = [with_engine(1, true), with_engine(2, false)];
        let chosen = cookie_engine(&tabs).expect("the normal tab answers");
        assert!(std::ptr::addr_eq(chosen, tabs[1].engine.as_deref().unwrap()));
    }

    #[test]
    fn stopping_closes_agent_tabs_and_never_user_tabs() {
        let user = blank(1, "https://a.test/", false);
        let mut agent = blank(2, "https://b.test/", false);
        agent.agent = Some(AgentTab::default());
        agent.workspace = scope::WORKSPACE.into();
        let mut moved = blank(3, "https://c.test/", false);
        moved.agent = Some(AgentTab::default());
        assert_eq!(agent_ids(&[user, agent, moved]), [2]);
    }

    fn codes(list: &[&str]) -> Vec<String> {
        list.iter().map(|c| c.to_string()).collect()
    }

    fn waiting_on(code: &'static str, href: &str) -> AgentTab {
        let mut tab = AgentTab::default();
        tab.hand_off("x".into(), false, Some(code), href.into());
        tab
    }

    #[test]
    fn resuming_silences_only_the_handled_reason() {
        let mut tab = waiting_on("captcha", "https://shop.test/checkout");
        assert!(tab.resume());
        let here = "https://shop.test/checkout";
        assert_eq!(tab.decide(&codes(&["captcha"]), here), None);
        assert_eq!(tab.decide(&codes(&["captcha", "card"]), here), Some("card"));
        assert_eq!(tab.decide(&codes(&["captcha", "password"]), here), Some("password"));
        assert_eq!(tab.decide(&codes(&["captcha", "payment"]), here), Some("payment"));
    }

    #[test]
    fn any_location_change_rearms_every_detector() {
        let mut tab = waiting_on("captcha", "https://shop.test/a");
        tab.resume();
        assert_eq!(tab.decide(&codes(&["captcha"]), "https://shop.test/a"), None);
        assert_eq!(tab.decide(&codes(&["captcha"]), "https://shop.test/a#step2"), Some("captcha"));
        assert_eq!(tab.decide(&codes(&["captcha"]), "https://shop.test/a"), Some("captcha"), "re-armed for good");
    }

    #[test]
    fn pushstate_to_a_card_form_is_flagged_after_a_resume() {
        let mut tab = waiting_on("password", "https://bank.test/login");
        tab.resume();
        assert_eq!(tab.decide(&codes(&["password"]), "https://bank.test/login"), None);
        assert_eq!(tab.decide(&codes(&["card"]), "https://bank.test/pay"), Some("card"));
    }

    #[test]
    fn an_agent_request_suppresses_nothing_when_returned() {
        let mut tab = AgentTab::default();
        assert!(tab.hand_off("preciso de ajuda".into(), true, None, "https://a.test/".into()));
        assert!(tab.resume());
        assert_eq!(tab.decide(&codes(&["password"]), "https://a.test/"), Some("password"));
    }

    #[test]
    fn a_waiting_tab_keeps_its_first_reason() {
        let mut tab = AgentTab::default();
        assert!(tab.hand_off("primeiro".into(), false, Some("password"), "u".into()));
        assert!(!tab.hand_off("segundo".into(), true, None, "u".into()));
        assert_eq!(tab.waiting.as_ref().map(|w| w.text.as_str()), Some("primeiro"));
        assert!(!AgentTab::default().resume(), "resuming a tab that is not waiting does nothing");
    }

    #[test]
    fn a_blocked_popup_is_kept_in_the_agent_tab() {
        let mut tab = AgentTab::default();
        assert_eq!(tab.blocked_popup, None);
        tab.block_popup("https://a.example/x".into());
        assert_eq!(tab.blocked_popup.as_deref(), Some("https://a.example/x"));
        tab.block_popup("https://b.example/y".into());
        assert_eq!(tab.blocked_popup.as_deref(), Some("https://b.example/y"), "latest destination wins");
    }
}
