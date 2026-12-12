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
            used_at: None,
            last_thumb: None,
            agent: None,
            reader: None,
            private,
        }
    }

    #[test]
    fn a_private_tab_does_not_persist_and_a_normal_one_does() {
        assert!(!blank(1, "https://a.test/", true).persists());
        assert!(blank(2, "https://a.test/", false).persists());
    }
}
