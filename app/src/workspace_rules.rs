//! Workspace routing rules: "links of this site open in that workspace".
//! Pure matching and limits; `Tabs` applies the result when a tab is created.
//! Rules only organize tabs locally: they do not isolate cookies or logins (issue #80).

use serde_json::Value;

pub const MAX_WORKSPACE_RULES: usize = 100;
pub const SETTING: &str = "workspaceRules";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceRule {
    /// Lowercase host without `www.`; matches the host and its subdomains.
    pub host_suffix: String,
    pub workspace: String,
}

/// Normalizes a rule's domain: trimmed, lowercase, no trailing dot, no `*.` or `www.`.
pub fn clean_host_suffix(text: &str) -> Option<String> {
    let raw = text.trim().trim_end_matches('.').to_ascii_lowercase();
    let raw = raw.strip_prefix("*.").unwrap_or(&raw);
    let raw = raw.strip_prefix("www.").unwrap_or(raw);
    crate::settings::is_host_name(raw).then(|| raw.to_string())
}

/// Valid rules from settings `workspaceRules`, in order, at most `MAX_WORKSPACE_RULES`.
/// Invalid entries, an empty workspace and the agent workspace are dropped.
pub fn from_settings(settings: &Value) -> Vec<WorkspaceRule> {
    let Some(list) = settings.get(SETTING).and_then(Value::as_array) else { return Vec::new() };
    let mut out = Vec::new();
    for item in list {
        if out.len() >= MAX_WORKSPACE_RULES {
            break;
        }
        let host = item
            .get("hostSuffix")
            .or_else(|| item.get("host_suffix"))
            .and_then(Value::as_str)
            .and_then(clean_host_suffix);
        let workspace = item
            .get("workspace")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|w| !w.is_empty() && *w != crate::agent::rules::WORKSPACE);
        if let (Some(host), Some(workspace)) = (host, workspace) {
            out.push(WorkspaceRule { host_suffix: host, workspace: workspace.to_string() });
        }
    }
    out
}

impl WorkspaceRule {
    /// True when `host` is the suffix itself or a subdomain of it (label boundary).
    pub fn matches_host(&self, host: &str) -> bool {
        if host == self.host_suffix {
            return true;
        }
        let Some(prefix) = host.strip_suffix(&self.host_suffix) else { return false };
        prefix.ends_with('.')
    }
}

/// Workspace of the rule matching `url` (the most specific suffix wins); `None` when no
/// rule covers its host. Non-web addresses never match.
pub fn workspace_for(url: &str, rules: &[WorkspaceRule]) -> Option<String> {
    if rules.is_empty() {
        return None;
    }
    let host = crate::rules::host_of(url)?;
    let mut best: Option<&WorkspaceRule> = None;
    for rule in rules.iter().filter(|r| r.matches_host(&host)) {
        if best.is_none_or(|b| rule.host_suffix.len() > b.host_suffix.len()) {
            best = Some(rule);
        }
    }
    best.map(|r| r.workspace.clone())
}

/// Workspace for a new tab at `url` opened from `current`: `None` keeps `current`.
/// Private and agent tabs ignore rules, the rule's own workspace is kept, and a rule pointing
/// to a workspace that does not exist (deleted or never created) is ignored without creating it.
pub fn route(
    url: &str,
    current: &str,
    ignore: bool,
    rules: &[WorkspaceRule],
    workspaces: &[String],
) -> Option<String> {
    if ignore {
        return None;
    }
    let target = workspace_for(url, rules)?;
    if target == current || target == crate::agent::rules::WORKSPACE {
        return None;
    }
    workspaces.iter().any(|w| w == &target).then_some(target)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rule(host: &str, workspace: &str) -> WorkspaceRule {
        WorkspaceRule { host_suffix: host.into(), workspace: workspace.into() }
    }

    #[test]
    fn suffix_matches_the_domain_and_subdomains_only() {
        let a = rule("a.com", "Trabalho");
        assert!(a.matches_host("a.com"));
        assert!(a.matches_host("docs.a.com"));
        assert!(a.matches_host("sub.docs.a.com"));
        assert!(!a.matches_host("nota.com"), "not a label boundary");
        assert!(!a.matches_host("a.com.evil.com"));
        assert!(!a.matches_host(""));
    }

    #[test]
    fn docs_match_the_parent_rule_and_nota_does_not() {
        let rules = vec![rule("a.com", "Trabalho")];
        assert_eq!(workspace_for("https://docs.a.com/x", &rules).as_deref(), Some("Trabalho"));
        assert_eq!(workspace_for("https://www.a.com/", &rules).as_deref(), Some("Trabalho"));
        assert_eq!(workspace_for("https://A.COM/x", &rules).as_deref(), Some("Trabalho"));
        assert_eq!(workspace_for("https://nota.com/", &rules), None);
        assert_eq!(workspace_for("godri://settings", &rules), None);
        assert_eq!(workspace_for("https://docs.a.com/", &[]), None);
    }

    #[test]
    fn the_most_specific_rule_wins() {
        let rules = vec![rule("a.com", "Geral"), rule("docs.a.com", "Estudos")];
        assert_eq!(workspace_for("https://docs.a.com/x", &rules).as_deref(), Some("Estudos"));
        assert_eq!(workspace_for("https://sub.docs.a.com/x", &rules).as_deref(), Some("Estudos"));
        assert_eq!(workspace_for("https://other.a.com/x", &rules).as_deref(), Some("Geral"));
        let reversed = vec![rule("docs.a.com", "Estudos"), rule("a.com", "Geral")];
        assert_eq!(workspace_for("https://docs.a.com/x", &reversed).as_deref(), Some("Estudos"));
    }

    #[test]
    fn host_suffixes_are_validated_and_normalized() {
        assert_eq!(clean_host_suffix(" Example.COM. ").as_deref(), Some("example.com"));
        assert_eq!(clean_host_suffix("*.example.com").as_deref(), Some("example.com"));
        assert_eq!(clean_host_suffix("www.example.com").as_deref(), Some("example.com"));
        for bad in ["", "bad host", "https://a.com", "a..b", ".a.com", "-a.com", "a.com/x", "*."] {
            assert_eq!(clean_host_suffix(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn settings_drop_invalid_rules_and_cap_the_list() {
        assert!(from_settings(&json!({})).is_empty());
        assert!(from_settings(&json!({ "workspaceRules": "x" })).is_empty());
        let many: Vec<Value> = (0..MAX_WORKSPACE_RULES + 5)
            .map(|i| json!({ "hostSuffix": format!("h{i}.com"), "workspace": "Trabalho" }))
            .collect();
        assert_eq!(from_settings(&json!({ "workspaceRules": many })).len(), MAX_WORKSPACE_RULES);
        let got = from_settings(&json!({ "workspaceRules": [
            3,
            { "hostSuffix": "A.com", "workspace": " Trabalho " },
            { "host_suffix": "b.com", "workspace": "Estudos" },
            { "hostSuffix": "bad host", "workspace": "Trabalho" },
            { "hostSuffix": "c.com", "workspace": "  " },
            { "hostSuffix": "d.com", "workspace": "Agentes" },
            { "hostSuffix": "www.e.com", "workspace": "Geral" }
        ] }));
        assert_eq!(got, vec![
            rule("a.com", "Trabalho"),
            rule("b.com", "Estudos"),
            rule("e.com", "Geral"),
        ]);
    }

    #[test]
    fn route_ignores_private_agent_missing_workspace_and_the_same_workspace() {
        let rules = vec![rule("a.com", "Estudos")];
        let spaces = vec!["Geral".to_string(), "Estudos".to_string()];
        assert_eq!(route("https://docs.a.com/x", "Geral", false, &rules, &spaces).as_deref(), Some("Estudos"));
        assert_eq!(route("https://docs.a.com/x", "Estudos", false, &rules, &spaces), None, "already in the rule's workspace");
        assert_eq!(route("https://docs.a.com/x", "Geral", true, &rules, &spaces), None, "private or agent tab");
        assert_eq!(route("https://docs.a.com/x", "Geral", false, &rules, &["Geral".to_string()]), None, "deleted workspace");
        assert_eq!(route("https://nota.com/", "Geral", false, &rules, &spaces), None);
        assert_eq!(route("https://docs.a.com/x", "Geral", false, &[], &spaces), None, "no rules keeps today's behaviour");
        let to_agent = vec![rule("a.com", "Agentes")];
        assert_eq!(route("https://a.com/", "Geral", false, &to_agent, &["Geral".to_string(), "Agentes".to_string()]), None);
    }
}
