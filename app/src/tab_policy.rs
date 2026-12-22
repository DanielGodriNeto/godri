//! Tab behaviour the user can choose: where a new tab opens and which tab becomes active
//! when the active one is closed. Pure logic over positions; `Tabs` applies the answers.

use std::time::Instant;

/// Where a tab opened by the user (new tab, typed address, link in a new tab) is placed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NewTabAt {
    /// After the last tab.
    #[default]
    End,
    /// Right after the active tab; at the end when the active tab is pinned.
    AfterActive,
}

impl NewTabAt {
    pub fn parse(text: Option<&str>) -> Self {
        match text {
            Some("afterActive") => Self::AfterActive,
            _ => Self::End,
        }
    }
}

/// Which tab takes over when the active tab is closed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CloseTo {
    /// The tab that moved into the closed tab's place (the one on its right), or the last.
    #[default]
    Neighbor,
    /// The tab used most recently, in the same workspace.
    Recent,
}

impl CloseTo {
    pub fn parse(text: Option<&str>) -> Self {
        match text {
            Some("recent") => Self::Recent,
            _ => Self::Neighbor,
        }
    }
}

/// What the policy needs to know about a tab that stays open.
#[derive(Clone, Copy, Debug)]
pub struct Remaining {
    /// When the user last made this tab the active one; `None` for a tab never shown.
    pub used_at: Option<Instant>,
    pub same_workspace: bool,
}

/// Index (in the list without the closed tab) of the tab to activate. `closed` and `active`
/// are indexes in the list before the removal; `remaining` is the list after it, not empty.
pub fn active_after_close(closed: usize, active: usize, remaining: &[Remaining], policy: CloseTo) -> usize {
    let last = remaining.len().saturating_sub(1);
    if closed < active {
        return active - 1;
    }
    if closed > active {
        return active.min(last);
    }
    let neighbor = closed.min(last);
    if policy == CloseTo::Neighbor {
        return neighbor;
    }
    let used = remaining.iter().enumerate().filter(|(_, tab)| tab.same_workspace);
    used.filter_map(|(i, tab)| tab.used_at.map(|at| (at, i))).max().map_or(neighbor, |(_, i)| i)
}

/// Workspace for a new tab at `url` opened from `current`: the current workspace normally;
/// with site rules, the workspace of the most specific matching rule, when it exists.
/// Private and agent tabs ignore rules, and no rule creates a workspace.
pub fn workspace_for_new_tab(
    url: &str,
    current: &str,
    ignore_rules: bool,
    rules: &[crate::workspace_rules::WorkspaceRule],
    workspaces: &[String],
) -> String {
    crate::workspace_rules::route(url, current, ignore_rules, rules, workspaces).unwrap_or_else(|| current.to_string())
}

/// Index where a new tab goes in a list of `len` tabs, when `active` is the active one.
pub fn insert_index(policy: NewTabAt, active: Option<(usize, bool)>, len: usize) -> usize {
    match (policy, active) {
        (NewTabAt::AfterActive, Some((index, pinned))) => crate::page_menu::insert_at(index, pinned, len),
        _ => len,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn tabs(ages: &[(u64, bool)]) -> Vec<Remaining> {
        let now = Instant::now();
        ages.iter().map(|&(secs, same)| Remaining { used_at: Some(now - Duration::from_secs(secs)), same_workspace: same }).collect()
    }

    #[test]
    fn unknown_settings_keep_todays_behaviour() {
        assert_eq!(NewTabAt::parse(None), NewTabAt::End);
        assert_eq!(NewTabAt::parse(Some("middle")), NewTabAt::End);
        assert_eq!(NewTabAt::parse(Some("afterActive")), NewTabAt::AfterActive);
        assert_eq!(CloseTo::parse(Some("x")), CloseTo::Neighbor);
        assert_eq!(CloseTo::parse(Some("recent")), CloseTo::Recent);
    }

    #[test]
    fn closing_a_background_tab_keeps_the_same_active_tab() {
        let rest = tabs(&[(5, true), (9, true), (1, true)]);
        for policy in [CloseTo::Neighbor, CloseTo::Recent] {
            assert_eq!(active_after_close(0, 2, &rest, policy), 1, "closed before active");
            assert_eq!(active_after_close(3, 1, &rest, policy), 1, "closed after active");
        }
    }

    #[test]
    fn neighbor_picks_the_tab_that_took_the_place_or_the_last() {
        let rest = tabs(&[(5, true), (9, true), (1, true)]);
        assert_eq!(active_after_close(1, 1, &rest, CloseTo::Neighbor), 1);
        assert_eq!(active_after_close(3, 3, &rest, CloseTo::Neighbor), 2);
        assert_eq!(active_after_close(0, 0, &rest, CloseTo::Neighbor), 0);
    }

    #[test]
    fn recent_picks_the_most_recently_used_tab_of_the_workspace() {
        let rest = tabs(&[(50, true), (3, true), (20, true)]);
        assert_eq!(active_after_close(1, 1, &rest, CloseTo::Recent), 1);
        let other_workspace = tabs(&[(50, true), (3, false), (20, true)]);
        assert_eq!(active_after_close(1, 1, &other_workspace, CloseTo::Recent), 2);
    }

    #[test]
    fn recent_falls_back_to_the_neighbor_when_the_workspace_is_empty() {
        let rest = tabs(&[(5, false), (1, false)]);
        assert_eq!(active_after_close(2, 2, &rest, CloseTo::Recent), 1);
        assert_eq!(active_after_close(0, 0, &rest, CloseTo::Recent), 0);
    }

    #[test]
    fn recent_ignores_tabs_that_were_never_shown() {
        let mut rest = tabs(&[(50, true), (3, true), (20, true)]);
        rest[1].used_at = None;
        assert_eq!(active_after_close(1, 1, &rest, CloseTo::Recent), 2);
        for tab in &mut rest {
            tab.used_at = None;
        }
        assert_eq!(active_after_close(1, 1, &rest, CloseTo::Recent), 1, "nothing to go by: the neighbor");
    }

    #[test]
    fn site_rules_route_new_tabs_by_domain() {
        use crate::workspace_rules::WorkspaceRule;
        let rules = vec![WorkspaceRule { host_suffix: "a.com".into(), workspace: "Trabalho".into() }];
        let spaces = vec!["Geral".to_string(), "Trabalho".to_string()];
        assert_eq!(workspace_for_new_tab("https://docs.a.com/x", "Geral", false, &rules, &spaces), "Trabalho");
        assert_eq!(workspace_for_new_tab("https://nota.com/", "Geral", false, &rules, &spaces), "Geral");
        assert_eq!(workspace_for_new_tab("https://docs.a.com/x", "Geral", true, &rules, &spaces), "Geral", "private/agent ignores rules");
        assert_eq!(workspace_for_new_tab("https://docs.a.com/x", "Geral", false, &rules, &["Geral".to_string()]), "Geral", "missing workspace is ignored");
        assert_eq!(workspace_for_new_tab("https://docs.a.com/x", "Trabalho", false, &rules, &spaces), "Trabalho", "from inside the rule's workspace it stays");
        assert_eq!(workspace_for_new_tab("https://docs.a.com/x", "Geral", false, &[], &spaces), "Geral", "no rules keeps today's behaviour");
    }

    #[test]
    fn new_tabs_go_to_the_end_or_after_the_active_tab() {
        assert_eq!(insert_index(NewTabAt::End, Some((1, false)), 5), 5);
        assert_eq!(insert_index(NewTabAt::AfterActive, Some((1, false)), 5), 2);
        assert_eq!(insert_index(NewTabAt::AfterActive, Some((4, false)), 5), 5);
        assert_eq!(insert_index(NewTabAt::AfterActive, Some((0, true)), 5), 5, "never among the pinned");
        assert_eq!(insert_index(NewTabAt::AfterActive, None, 0), 0);
    }
}
