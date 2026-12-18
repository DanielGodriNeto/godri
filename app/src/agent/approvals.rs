//! Sites the user allowed the agent to open during this run. A site where the
//! user holds cookies (probably logged in) needs a yes first; asking once per
//! host keeps the agent usable without letting it roam silently.

use std::collections::HashSet;

#[derive(Default)]
pub struct Approvals(HashSet<String>);

impl Approvals {
    pub fn allows(&self, host: &str) -> bool {
        self.0.contains(&host.to_ascii_lowercase())
    }

    pub fn allow(&mut self, host: &str) {
        self.0.insert(host.to_ascii_lowercase());
    }

    /// True when `url` belongs to a registrable site the user approved.
    pub fn allows_site(&self, url: &str) -> bool {
        let site = super::guard::registrable(&super::log::host_of(url));
        self.0.iter().any(|host| super::guard::registrable(host) == site)
    }
}

/// The host of a page that came from the network; `None` for blank pages,
/// browser error pages and anything that is not http(s). Those need no site approval.
pub fn site_of(href: &str) -> Option<String> {
    let parsed = url::Url::parse(href).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    parsed.host_str().map(str::to_string)
}

/// Must the user be asked before the agent first opens a site? Yes when the
/// profile holds cookies for it, and also when that cannot be checked.
pub fn needs_question(has_cookies: Option<bool>) -> bool {
    has_cookies != Some(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approval_is_remembered_per_host_ignoring_case() {
        let mut approvals = Approvals::default();
        assert!(!approvals.allows("bank.example"));
        approvals.allow("Bank.Example");
        assert!(approvals.allows("bank.example"));
        assert!(!approvals.allows("evil.example"));
    }

    #[test]
    fn sites_with_cookies_or_unknown_state_are_asked_about() {
        assert!(needs_question(Some(true)));
        assert!(needs_question(None));
        assert!(!needs_question(Some(false)));
    }

    #[test]
    fn only_network_pages_have_a_site() {
        assert_eq!(site_of("https://Shop.example/a#b").as_deref(), Some("shop.example"));
        assert_eq!(site_of("about:blank"), None);
        assert_eq!(site_of("chrome-error://chromewebdata/"), None);
        assert_eq!(site_of(""), None);
    }
}
