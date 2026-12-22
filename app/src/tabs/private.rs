//! Private tabs (docs/issues/privacy.md#abas-privadas). One rule: `Tab::persists()`. Every
//! writer (history, session, reopen stack, reuse and grouping models, thumbnails) asks it, so a
//! private tab leaves nothing behind. Lives inside `tabs` for the private tab list.

use super::*;

impl Tab {
    /// False for a private tab: nothing about it may be saved or learned.
    pub(super) fn persists(&self) -> bool {
        !self.private
    }
}

/// Whether what happens in the active tab may be kept or sent out. No tab means no.
pub(super) fn active_tab_persists(tab: Option<&Tab>) -> bool {
    tab.is_some_and(|t| t.persists() && t.agent.is_none())
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A tab with no engine, for tests of the rules that read only its fields.
    pub fn blank(id: u32, url: &str, private: bool) -> Tab {
        Tab {
            id,
            url: url.into(),
            title: url.into(),
            engine: None,
            kind: EngineKind::Chromium,
            pinned: false,
            hibernated: false,
            loading: false,
            group: None,
            group_suggested: false,
            group_locked: false,
            workspace: "Geral".into(),
            zoom: 1.0,
            zoom_known: false,
            last_active: Instant::now(),
            suspended: false,
            used_at: None,
            last_thumb: None,
            scroll: (0.0, 0.0),
            agent: None,
            reader: None,
            private,
        }
    }

    /// Reports a fixed page, as an engine that just committed a navigation.
    pub struct Fake {
        pub url: &'static str,
        pub title: &'static str,
    }

    impl Engine for Fake {
        fn kind(&self) -> EngineKind {
            EngineKind::Chromium
        }
        fn load(&self, _: &str) {}
        fn back(&self) {}
        fn forward(&self) {}
        fn reload(&self) {}
        fn stop(&self) {}
        fn set_zoom(&self, _: f64) {}
        fn loading(&self) -> bool {
            false
        }
        fn set_visible(&self, _: bool) {}
        fn set_bounds(&self, _: Bounds) {}
        fn snapshot(&self) -> (Option<String>, Option<String>) {
            (Some(self.url.into()), Some(self.title.into()))
        }
        fn cookies(&self, _: &str) -> Vec<String> {
            Vec::new()
        }
    }

    fn browsing(private: bool) -> Tab {
        let mut tab = blank(1, "https://a.test/", private);
        tab.engine = Some(Box::new(Fake { url: "https://secret.test/page", title: "Secret" }));
        tab
    }

    #[test]
    fn a_normal_tab_reports_its_visit_for_the_history() {
        let mut out = Refresh::default();
        refresh_tab(&mut browsing(false), &mut out);
        assert_eq!(out.events.len(), 1);
    }

    #[test]
    fn a_private_tab_reports_nothing_to_the_history_but_still_updates() {
        let mut tab = browsing(true);
        let mut out = Refresh::default();
        refresh_tab(&mut tab, &mut out);
        assert!(out.events.is_empty());
        assert!(out.changed && tab.url == "https://secret.test/page" && tab.title == "Secret");
    }

    #[test]
    fn only_an_active_normal_tab_persists() {
        assert!(active_tab_persists(Some(&blank(1, "https://a.test/", false))));
        assert!(!active_tab_persists(Some(&blank(2, "https://secret.test/", true))));
        let mut agent = blank(3, "https://agent.test/", false);
        agent.agent = Some(AgentTab::default());
        assert!(!active_tab_persists(Some(&agent)));
        assert!(!active_tab_persists(None));
    }

    /// `Model::refresh` writes history and embeddings only from these events.
    #[test]
    fn an_agent_tab_reports_nothing_to_history_or_embeddings() {
        let mut tab = browsing(false);
        tab.agent = Some(AgentTab::default());
        let mut out = Refresh::default();
        refresh_tab(&mut tab, &mut out);
        assert!(out.events.is_empty());
    }

    #[test]
    fn a_private_tab_never_shows_up_in_history_stats() {
        let mut lib = crate::library::Library::default();
        let mut out = Refresh::default();
        refresh_tab(&mut browsing(true), &mut out);
        for ev in out.events {
            if let PageEvent::Committed { url, title } = ev {
                lib.record_visit(&url, &title, 1);
            }
        }
        assert_eq!(crate::history::stats(&lib.history).total, 0);

        let mut normal = blank(2, "https://a.test/", false);
        normal.engine = Some(Box::new(Fake { url: "https://public.test/page", title: "Public" }));
        let mut out = Refresh::default();
        refresh_tab(&mut normal, &mut out);
        for ev in out.events {
            if let PageEvent::Committed { url, title } = ev {
                lib.record_visit(&url, &title, 1);
            }
        }
        let stats = crate::history::stats(&lib.history);
        assert_eq!(stats.total, 1);
        assert!(stats.sites.iter().all(|s| s.site != "secret.test"));
        assert_eq!(stats.sites, vec![crate::history::SiteVisits { site: "public.test".into(), count: 1 }]);
    }

    #[test]
    fn a_private_tab_does_not_persist_and_a_normal_one_does() {
        assert!(!blank(1, "https://a.test/", true).persists());
        assert!(blank(2, "https://a.test/", false).persists());
    }

    #[test]
    fn the_session_never_holds_a_private_tab() {
        let tabs = vec![blank(1, "https://a.test/", false), blank(2, "https://secret.test/", true), blank(3, "https://b.test/", false)];
        let session = session_of(&tabs, 0, &["Geral".to_string()]);
        let urls: Vec<&str> = session.tabs.iter().map(|t| t.url.as_str()).collect();
        assert_eq!(urls, ["https://a.test/", "https://b.test/"]);
        assert!(!serde_json::to_string(&session).unwrap().contains("secret"));
    }

    #[test]
    fn the_session_active_tab_follows_the_saved_tab_and_ignores_a_private_front_tab() {
        let tabs = vec![blank(1, "https://a.test/", false), blank(2, "https://secret.test/", true), blank(3, "https://b.test/", false)];
        assert_eq!(session_of(&tabs, 2, &[]).active, 1);
        assert_eq!(session_of(&tabs, 1, &[]).active, 0, "a private front tab leaves the first saved tab active");
    }

    #[test]
    fn a_session_of_only_private_tabs_is_empty() {
        let tabs = vec![blank(1, "https://secret.test/", true)];
        assert!(session_of(&tabs, 0, &[]).tabs.is_empty());
    }

    #[test]
    fn closing_a_private_tab_does_not_feed_reopen_closed() {
        assert!(closed_entry(&blank(1, "https://secret.test/", true), true).is_none());
        assert_eq!(closed_entry(&blank(2, "https://a.test/", false), true).map(|c| c.url), Some("https://a.test/".to_string()));
        assert!(closed_entry(&blank(3, "https://a.test/", false), false).is_none());
    }

    #[test]
    fn switching_to_or_from_a_private_tab_teaches_the_reuse_model_nothing() {
        let (normal, private) = (blank(1, "https://a.test/", false), blank(2, "https://secret.test/", true));
        let mut reuse = Reuse::default();
        note_switch_between(&mut reuse, Some(&private), Some(&private), 100);
        assert!(!reuse.take_dirty());
        assert_eq!(reuse.probability("https://secret.test/"), Reuse::default().probability("https://secret.test/"));
        note_switch_between(&mut reuse, Some(&normal), Some(&private), 100);
        assert!(reuse.take_dirty(), "the normal tab that was left is still counted");
        assert_eq!(reuse.len(), 1);
    }

    #[test]
    fn grouping_does_not_learn_from_or_suggest_for_a_private_tab() {
        assert!(!teaches_grouping(&blank(1, "https://secret.test/", true)));
        assert!(teaches_grouping(&blank(2, "https://a.test/", false)));
        assert!(!teaches_grouping(&blank(3, "tandem://start", false)), "internal pages stay out as before");
    }

    #[test]
    fn a_private_tab_gets_no_thumbnail() {
        assert!(!may_thumbnail(&blank(1, "https://secret.test/", true)));
        assert!(may_thumbnail(&blank(2, "https://a.test/", false)));
        let mut agent = blank(3, "https://a.test/", false);
        agent.agent = Some(AgentTab::default());
        assert!(!may_thumbnail(&agent));
    }

    #[test]
    fn a_private_or_agent_tab_is_never_picked_for_hibernation() {
        let sites = crate::site_prefs::SitePrefs::default();
        let mut private = blank(1, "https://secret.test/", true);
        private.engine = Some(Box::new(Fake { url: "https://secret.test/", title: "S" }));
        assert!(!candidate_of(&private, false, false, 500, &sites).unloadable());
        let mut agent = blank(2, "https://agent.test/", false);
        agent.agent = Some(AgentTab::default());
        agent.engine = Some(Box::new(Fake { url: "https://agent.test/", title: "Ag" }));
        assert!(!candidate_of(&agent, false, false, 500, &sites).unloadable());
        assert!(!may_unload(&private));
        assert!(!may_unload(&agent));
        let mut normal = blank(3, "https://a.test/", false);
        normal.engine = Some(Box::new(Fake { url: "https://a.test/", title: "A" }));
        assert!(candidate_of(&normal, false, false, 500, &sites).unloadable());
        assert!(may_unload(&normal));
    }

    #[test]
    fn a_saved_layout_and_a_remembered_zoom_leave_private_tabs_out() {
        let tabs = vec![blank(1, "https://a.test/", false), blank(2, "https://secret.test/", true), blank(3, "https://b.test/", false)];
        assert_eq!(layout_urls(&tabs, &[3, 2, 1]), ["https://b.test/", "https://a.test/"]);
        assert!(!may_remember_site(&tabs[1]) && may_remember_site(&tabs[0]));
    }

    #[test]
    fn a_private_tab_runs_on_chromium_with_the_private_role_and_carries_no_cookies() {
        let (private, normal) = (blank(1, "https://secret.test/", true), blank(2, "https://a.test/", false));
        assert_eq!(engine_for(&private, EngineKind::Servo), EngineKind::Chromium);
        assert_eq!(engine_for(&normal, EngineKind::Servo), EngineKind::Servo);
        assert_eq!(role_of(&private), ViewRole::Private);
        assert_eq!(role_of(&normal), ViewRole::Tab);
        let cookies = vec!["sid=1".to_string()];
        assert!(carried_cookies(&private, &cookies).is_empty());
        assert_eq!(carried_cookies(&normal, &cookies).len(), 1);
    }

    #[test]
    fn an_agent_tab_keeps_the_agent_role_even_if_flagged_private() {
        let mut tab = blank(1, "https://a.test/", true);
        tab.agent = Some(AgentTab::default());
        assert_eq!(role_of(&tab), ViewRole::Agent);
    }

    #[test]
    fn a_tab_opened_from_a_private_tab_is_private() {
        assert!(child_is_private(&blank(1, "https://a.test/", true)));
        assert!(!child_is_private(&blank(2, "https://a.test/", false)));
    }

    #[test]
    fn the_engine_choice_of_a_private_tab_is_not_remembered() {
        assert!(!remembers_engine_choice(blank(1, "https://a.test/", true).persists()));
        assert!(remembers_engine_choice(blank(2, "https://a.test/", false).persists()));
    }
}
