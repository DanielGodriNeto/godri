//! Pure domain-to-workspace routing rules (no I/O, no cookie isolation).

pub const MAX_WORKSPACE_RULES: usize = 100;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceRule {
    pub host_suffix: String,
    pub workspace: String,
}

impl WorkspaceRule {
    pub fn new(host_suffix: &str, workspace: &str) -> Option<Self> {
        let suffix = host_suffix.trim().trim_start_matches('.').to_ascii_lowercase();
        let ws = workspace.trim().to_string();
        if suffix.is_empty() || ws.is_empty() || suffix.contains(char::is_whitespace) {
            return None;
        }
        Some(Self { host_suffix: suffix, workspace: ws })
    }

    pub fn matches(&self, host: &str) -> bool {
        let h = host.trim().to_ascii_lowercase();
        h == self.host_suffix || h.ends_with(&format!(".{}", self.host_suffix))
    }
}

/// Resolves the target workspace for `host`, picking the most specific matching suffix.
/// Ignores rules whose workspace is not in `valid_workspaces`, and returns `None` when
/// `current_workspace` already matches the resolved workspace.
pub fn resolve<'a>(
    rules: &'a [WorkspaceRule],
    host: &str,
    valid_workspaces: &[&str],
    current_workspace: Option<&str>,
) -> Option<&'a str> {
    let best = rules
        .iter()
        .take(MAX_WORKSPACE_RULES)
        .filter(|r| valid_workspaces.contains(&r.workspace.as_str()) && r.matches(host))
        .max_by_key(|r| r.host_suffix.len())?;

    if current_workspace == Some(best.workspace.as_str()) {
        return None;
    }
    Some(best.workspace.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suffix_matching_picks_most_specific_and_avoids_partial_labels() {
        let rules = vec![
            WorkspaceRule::new("a.com", "Work").unwrap(),
            WorkspaceRule::new("docs.a.com", "Docs").unwrap(),
        ];
        let valid = ["Work", "Docs"];

        assert_eq!(resolve(&rules, "mail.a.com", &valid, None), Some("Work"));
        assert_eq!(resolve(&rules, "docs.a.com", &valid, None), Some("Docs"));
        assert_eq!(resolve(&rules, "nota.com", &valid, None), None);
    }

    #[test]
    fn ignores_deleted_workspace_and_same_current_workspace() {
        let rules = vec![WorkspaceRule::new("a.com", "Deleted").unwrap()];
        assert_eq!(resolve(&rules, "a.com", &["Work"], None), None);

        let rules2 = vec![WorkspaceRule::new("a.com", "Work").unwrap()];
        assert_eq!(resolve(&rules2, "a.com", &["Work"], Some("Work")), None);
    }
}
