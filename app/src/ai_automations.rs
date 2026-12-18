//! Per-site automations: when a user web tab finishes loading, a host pattern chooses
//! deterministic actions (reader view, mute). No model is involved; agent and private tabs
//! are never touched.

use serde_json::Value;
use url::Url;

pub const MAX_AUTOMATIONS: usize = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Reader,
    Mute,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Automation {
    /// Lowercase host (`example.com`) or wildcard (`*.example.com`, which also matches the base).
    pub host: String,
    pub action: Action,
}

/// What the loaded tab is, for the hook.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TabLoad {
    pub agent: bool,
    pub private: bool,
    /// A web page in a live Chromium view (the only kind reader and mute apply to).
    pub readable: bool,
    pub reader_on: bool,
}

fn clean_host(pattern: &str) -> Option<String> {
    let p = pattern.trim().trim_end_matches('.').to_ascii_lowercase();
    if let Some(rest) = p.strip_prefix("*.") {
        (rest.contains('.') && crate::settings::is_host_name(rest)).then(|| format!("*.{rest}"))
    } else {
        crate::settings::is_host_name(&p).then_some(p)
    }
}

fn clean_action(name: &str) -> Option<Action> {
    match name.trim().to_ascii_lowercase().as_str() {
        "reader" => Some(Action::Reader),
        "mute" => Some(Action::Mute),
        _ => None,
    }
}

/// Trims and checks one rule; `None` when the host pattern or action is invalid.
pub fn clean(match_pattern: &str, action: &str) -> Option<Automation> {
    Some(Automation { host: clean_host(match_pattern)?, action: clean_action(action)? })
}

/// Valid rules of the `automations` setting, in order, at most `MAX_AUTOMATIONS`.
pub fn from_settings(settings: &Value) -> Vec<Automation> {
    let Some(list) = settings.get("automations").and_then(Value::as_array) else { return Vec::new() };
    let mut out = Vec::new();
    for item in list {
        if out.len() >= MAX_AUTOMATIONS {
            break;
        }
        let (Some(pattern), Some(action)) = (
            item.get("match").and_then(Value::as_str),
            item.get("action").and_then(Value::as_str),
        ) else {
            continue;
        };
        if let Some(rule) = clean(pattern, action) {
            out.push(rule);
        }
    }
    out
}

impl Automation {
    /// True when `url` is http(s) on a host this rule covers.
    pub fn matches(&self, url: &str) -> bool {
        let Ok(url) = Url::parse(url) else { return false };
        if !matches!(url.scheme(), "http" | "https") {
            return false;
        }
        let Some(host) = url.host_str() else { return false };
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        match self.host.strip_prefix("*.") {
            Some(base) => host == base || host.ends_with(&format!(".{base}")),
            None => host == self.host,
        }
    }
}

/// Actions to apply to a tab that just finished loading. Agent/private tabs and non-Chromium
/// or internal pages are skipped; duplicate actions collapse, and reader is skipped when on.
pub fn actions_for_load(automations: &[Automation], url: &str, tab: TabLoad) -> Vec<Action> {
    if tab.agent || tab.private || !tab.readable {
        return Vec::new();
    }
    let mut out = Vec::new();
    for rule in automations.iter().filter(|r| r.matches(url)) {
        if rule.action == Action::Reader && tab.reader_on {
            continue;
        }
        if !out.contains(&rule.action) {
            out.push(rule.action);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const WEB: TabLoad = TabLoad { agent: false, private: false, readable: true, reader_on: false };

    #[test]
    fn host_patterns_are_validated() {
        assert_eq!(clean_host(" Example.COM "), Some("example.com".into()));
        assert_eq!(clean_host("*.example.com"), Some("*.example.com".into()));
        assert_eq!(clean_host("*.com"), None);
        assert_eq!(clean_host("bad host"), None);
        assert_eq!(clean_host(""), None);
        assert_eq!(clean_host("https://example.com"), None);
        assert_eq!(clean_host("*."), None);
    }

    #[test]
    fn actions_are_bounded_to_reader_and_mute() {
        assert_eq!(clean("a.com", "reader"), Some(Automation { host: "a.com".into(), action: Action::Reader }));
        assert_eq!(clean("a.com", " MUTE "), Some(Automation { host: "a.com".into(), action: Action::Mute }));
        assert_eq!(clean("a.com", "eval"), None);
        assert_eq!(clean("bad host", "reader"), None);
    }

    #[test]
    fn matching_uses_the_host_and_wildcard_subdomains() {
        let exact = Automation { host: "example.com".into(), action: Action::Reader };
        assert!(exact.matches("https://example.com/a"));
        assert!(exact.matches("http://EXAMPLE.com:8080/x"));
        assert!(!exact.matches("https://sub.example.com/"));
        assert!(!exact.matches("https://example.com.evil.test/"));
        assert!(!exact.matches("godri://settings"));
        let wild = Automation { host: "*.example.com".into(), action: Action::Mute };
        assert!(wild.matches("https://example.com/"));
        assert!(wild.matches("https://a.b.example.com/"));
        assert!(!wild.matches("https://exampleXcom/"));
        assert!(!wild.matches("ftp://example.com/"));
    }

    #[test]
    fn settings_drop_invalid_rules_and_cap_the_list() {
        assert!(from_settings(&json!({})).is_empty());
        assert!(from_settings(&json!({"automations": "x"})).is_empty());
        let many: Vec<Value> = (0..MAX_AUTOMATIONS + 4).map(|i| json!({"match": format!("h{i}.com"), "action": "mute"})).collect();
        assert_eq!(from_settings(&json!({"automations": many})).len(), MAX_AUTOMATIONS);
        let got = from_settings(&json!({"automations": [
            3,
            {"match": "a.com", "action": "reader"},
            {"match": "b.com", "action": "nope"},
            {"match": "bad host", "action": "mute"},
            {"match": "*.c.com", "action": "mute"}
        ]}));
        assert_eq!(got, vec![
            Automation { host: "a.com".into(), action: Action::Reader },
            Automation { host: "*.c.com".into(), action: Action::Mute },
        ]);
    }

    #[test]
    fn the_load_hook_skips_agent_private_and_non_chromium_tabs() {
        let rules = vec![
            Automation { host: "a.com".into(), action: Action::Reader },
            Automation { host: "a.com".into(), action: Action::Mute },
            Automation { host: "a.com".into(), action: Action::Mute },
        ];
        assert_eq!(actions_for_load(&rules, "https://a.com/", WEB), vec![Action::Reader, Action::Mute]);
        assert_eq!(actions_for_load(&rules, "https://a.com/", TabLoad { agent: true, ..WEB }), vec![]);
        assert_eq!(actions_for_load(&rules, "https://a.com/", TabLoad { private: true, ..WEB }), vec![]);
        assert_eq!(actions_for_load(&rules, "https://a.com/", TabLoad { readable: false, ..WEB }), vec![]);
        assert_eq!(actions_for_load(&rules, "https://a.com/", TabLoad { reader_on: true, ..WEB }), vec![Action::Mute]);
        assert_eq!(actions_for_load(&rules, "https://other.com/", WEB), vec![]);
        assert_eq!(actions_for_load(&rules, "godri://settings", WEB), vec![]);
    }
}
