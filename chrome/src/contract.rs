//! UI contract: the read-only snapshot the native UI receives from the core.
//! Lists are `Arc<[T]>` so a revision change shares the data instead of copying it.

use std::fmt;
use std::sync::Arc;

use crate::state::HitTarget;
use crate::surface::Rect;

/// Kind of control an `Item` is. `Label` is drawn but never takes a click.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Button,
    Tab,
    TextInput,
    Link,
    ListItem,
    MenuItem,
    Toggle,
    Slider,
    Label,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ItemFlags {
    pub enabled: bool,
    pub selected: bool,
    pub checked: bool,
    pub focusable: bool,
}

/// One part of a slice in window coordinates: the single source for clicks, focus and accessibility.
/// Not `Copy`, because `HitTarget` owns strings. The name is not stored here: each slice
/// exposes `item_name` for accessibility and tooltips, so moving the mouse never allocates.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub target: HitTarget,
    pub rect: Rect,
    pub role: Role,
    pub flags: ItemFlags,
}

/// Target under (x, y): the last enabled, non-label item that contains the point, else `HitTarget::None`.
pub fn hit(items: &[Item], x: f64, y: f64) -> HitTarget {
    items
        .iter()
        .rev()
        .find(|it| it.flags.enabled && it.role != Role::Label && it.rect.contains(x, y))
        .map_or(HitTarget::None, |it| it.target.clone())
}

/// Per-section revision counters. A section whose counter did not move needs no clone and no damage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Revisions {
    pub tabs: u64,
    pub nav: u64,
    pub downloads: u64,
    pub notes: u64,
    pub feeds: u64,
    pub agent: u64,
    pub prompt: u64,
    pub settings: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AgentPhase {
    #[default]
    Off,
    Planning,
    Acting,
    Waiting,
    Paused,
    WithUser,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PermissionReq {
    pub id: u64,
    pub tab: u32,
    pub origin: String,
    pub top_origin: String,
    pub kind: String,
    pub expired: bool,
}

/// Site security state shown in the address bar.
/// `Secure` is reserved until an engine confirms it (the app does not set it now).
/// `CertError` is set from the tab engine's certificate error (Chromium only; Servo reports none).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Security {
    #[default]
    Unknown,
    Secure,
    Insecure,
    CertError,
}

pub(crate) fn starts_ascii_ci(s: &str, prefix: &str) -> bool {
    s.len() >= prefix.len() && s.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
}

pub fn is_local_url(url: &str) -> bool {
    let cleaned: String = url
        .trim_matches(|c: char| c <= '\x20')
        .chars()
        .filter(|c| !matches!(c, '\t' | '\r' | '\n'))
        .map(|c| if c == '\\' { '/' } else { c })
        .collect();
    let authority = cleaned
        .split_once("://")
        .map(|(_, rest)| rest.split(['/', '?', '#']).next().unwrap_or(""))
        .unwrap_or("");
    let host = authority.rsplit('@').next().unwrap_or("");
    let host = if let Some(rest) = host.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        host.split(':').next().unwrap_or("")
    };
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    if let Ok(ip) = host.parse::<std::net::Ipv4Addr>() {
        return ip.is_loopback();
    }
    host.parse::<std::net::Ipv6Addr>().is_ok_and(|ip| ip.is_loopback())
}

pub fn page_security(url: &str) -> Security {
    let url = url.trim_matches(|c: char| c <= '\x20');
    if starts_ascii_ci(url, "http://") && !is_local_url(url) {
        Security::Insecure
    } else {
        Security::Unknown
    }
}

/// Origin (scheme, host, port) of an http or https URL. `None` for anything else.
pub fn origin_of(url: &str) -> Option<(String, String, u16)> {
    let url = url.trim_matches(|c: char| c <= '\x20');
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    let default_port = match scheme.as_str() {
        "http" => 80,
        "https" => 443,
        _ => return None,
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit('@').next().unwrap_or("");
    let (host, port) = if let Some(inner) = authority.strip_prefix('[') {
        let (host, after) = inner.split_once(']')?;
        (host, after.strip_prefix(':'))
    } else {
        match authority.rsplit_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        }
    };
    if host.is_empty() {
        return None;
    }
    let port = match port {
        None | Some("") => default_port,
        Some(p) => p.parse::<u16>().ok()?,
    };
    Some((scheme, host.to_ascii_lowercase(), port))
}

/// True when a certificate error came from the same origin as the page.
/// Sub-resource errors from other origins must not mark the page.
pub fn cert_error_applies(page_url: &str, error_uri: &str) -> bool {
    match (origin_of(page_url), origin_of(error_uri)) {
        (Some(page), Some(error)) => page == error,
        _ => false,
    }
}

/// Security state for a page. `cert_error_uri` is the URI of the last certificate
/// error the engine reported for this tab, if it is still current.
pub fn security_with_cert(url: &str, cert_error_uri: Option<&str>) -> Security {
    match cert_error_uri {
        Some(uri) if cert_error_applies(url, uri) => Security::CertError,
        _ => page_security(url),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    Network,
    Certificate,
    Hung,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FindState {
    pub current: u32,
    pub total: u32,
    pub searching: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    SaveFailed,
    ClearFailed,
    MarkerUnreadable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadState {
    Running,
    Paused,
    Done,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DownloadItem {
    pub id: u64,
    pub name: String,
    pub state: DownloadState,
    pub percent: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteItem {
    pub id: u64,
    pub text: String,
    pub url: String,
}

/// Tab thumbnail (C17). The UI reads it; the backend produces it.
#[derive(Clone, PartialEq, Eq)]
pub struct Thumbnail {
    pub tab: u32,
    pub width: u32,
    pub height: u32,
    pub pixels: Arc<[u8]>,
}

// Pixels are omitted on purpose: a debug log must not dump the whole bitmap.
impl fmt::Debug for Thumbnail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Thumbnail")
            .field("tab", &self.tab)
            .field("width", &self.width)
            .field("height", &self.height)
            .field("bytes", &self.pixels.len())
            .finish()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Translation {
    pub req: u64,
    pub text: String,
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileItem {
    pub slug: String,
    pub name: String,
    pub color: u32,
    pub active: bool,
}

/// Everything the new slices read. The default value shows nothing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UiSnapshot {
    pub revisions: Revisions,
    pub agent: AgentPhase,
    pub agent_tab: Option<u32>,
    pub agent_steps: Arc<[String]>,
    pub permission: Option<PermissionReq>,
    pub security: Security,
    pub problem: Option<Problem>,
    pub find: Option<FindState>,
    pub notice: Option<Notice>,
    pub downloads: Arc<[DownloadItem]>,
    pub notes: Arc<[NoteItem]>,
    pub thumbnail: Option<Thumbnail>,
    pub translation: Option<Translation>,
    pub profiles: Arc<[ProfileItem]>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{ChromeSnapshot, HitTarget, Slot};
    use crate::surface::Rect;
    use std::sync::Arc;

    #[test]
    fn empty_snapshot_shows_nothing() {
        let ui = UiSnapshot::default();
        assert_eq!(ui.agent, AgentPhase::Off);
        assert_eq!(ui.security, Security::Unknown);
        assert!(ui.permission.is_none());
        assert!(ui.problem.is_none());
        assert!(ui.find.is_none());
        assert!(ui.notice.is_none());
        assert!(ui.thumbnail.is_none());
        assert!(ui.translation.is_none());
        assert!(ui.downloads.is_empty() && ui.notes.is_empty() && ui.profiles.is_empty());
        assert_eq!(ui.revisions, Revisions::default());
        assert_eq!(ChromeSnapshot::default().ui, ui);
    }

    #[test]
    fn a_revision_change_is_seen_only_in_its_section() {
        let before = Revisions::default();
        let after = Revisions { agent: 1, ..before };
        assert_ne!(before, after);
        assert_eq!(after.tabs, before.tabs);
        assert_eq!(after.nav, before.nav);
        assert_eq!(after.downloads, before.downloads);
    }

    #[test]
    fn cloning_a_snapshot_shares_its_lists() {
        let notes: Arc<[NoteItem]> = Arc::from(vec![NoteItem { id: 1, text: "a".into(), url: String::new() }]);
        let ui = UiSnapshot { notes: Arc::clone(&notes), ..UiSnapshot::default() };
        let copy = ui.clone();
        assert!(Arc::ptr_eq(&copy.notes, &notes));
    }

    #[test]
    fn part_targets_compare_by_slot_and_index() {
        assert_eq!(HitTarget::Part(Slot::Tabs, 1), HitTarget::Part(Slot::Tabs, 1));
        assert_ne!(HitTarget::Part(Slot::Tabs, 1), HitTarget::Part(Slot::Toolbar, 1));
        assert_ne!(HitTarget::Part(Slot::Tabs, 1), HitTarget::Part(Slot::Tabs, 2));
    }

    fn item(target: HitTarget, rect: Rect, role: Role, enabled: bool) -> Item {
        Item { target, rect, role, flags: ItemFlags { enabled, ..ItemFlags::default() } }
    }

    #[test]
    fn hit_is_none_without_items_or_inside_them() {
        assert_eq!(hit(&[], 1.0, 1.0), HitTarget::None);
        let items = [item(HitTarget::Back, Rect::new(0.0, 0.0, 10.0, 10.0), Role::Button, true)];
        assert_eq!(hit(&items, 50.0, 50.0), HitTarget::None);
    }

    #[test]
    fn the_last_enabled_item_under_the_point_wins() {
        let items = [
            item(HitTarget::Back, Rect::new(0.0, 0.0, 100.0, 100.0), Role::Button, true),
            item(HitTarget::Forward, Rect::new(10.0, 10.0, 20.0, 20.0), Role::Button, true),
        ];
        assert_eq!(hit(&items, 15.0, 15.0), HitTarget::Forward);
        assert_eq!(hit(&items, 80.0, 80.0), HitTarget::Back);
    }

    #[test]
    fn disabled_items_are_skipped() {
        let items = [
            item(HitTarget::Back, Rect::new(0.0, 0.0, 100.0, 100.0), Role::Button, true),
            item(HitTarget::Forward, Rect::new(10.0, 10.0, 20.0, 20.0), Role::Button, false),
        ];
        assert_eq!(hit(&items, 15.0, 15.0), HitTarget::Back);
    }

    #[test]
    fn labels_never_take_a_click() {
        let label_only = [item(HitTarget::Omnibox, Rect::new(0.0, 0.0, 10.0, 10.0), Role::Label, true)];
        assert_eq!(hit(&label_only, 5.0, 5.0), HitTarget::None);
        let over_button = [
            item(HitTarget::Back, Rect::new(0.0, 0.0, 100.0, 100.0), Role::Button, true),
            item(HitTarget::Omnibox, Rect::new(10.0, 10.0, 20.0, 20.0), Role::Label, true),
        ];
        assert_eq!(hit(&over_button, 15.0, 15.0), HitTarget::Back);
    }

    #[test]
    fn cert_error_matches_only_the_same_origin() {
        let page = "https://example.com/a";
        assert!(cert_error_applies(page, "https://example.com/a"));
        assert!(cert_error_applies(page, "https://example.com/b?x=1"));
        assert!(cert_error_applies(page, "https://EXAMPLE.com:443/img.png"));
        assert!(cert_error_applies("https://example.com", "https://example.com:443/"));
        assert!(!cert_error_applies(page, "https://cdn.example.com/x.js"));
        assert!(!cert_error_applies(page, "https://example.com:8443/"));
        assert!(!cert_error_applies(page, "http://example.com/"));
        assert!(!cert_error_applies(page, "https://example.com.evil.net/"));
        assert!(!cert_error_applies(page, "file:///C:/x.html"));
        assert!(!cert_error_applies("about:blank", "https://example.com/"));
    }

    #[test]
    fn cert_error_follows_the_page_and_its_origin() {
        // Error on the current page: warning.
        assert_eq!(
            security_with_cert("https://bad.test/", Some("https://bad.test/")),
            Security::CertError
        );
        // Reload of the same origin keeps the warning while the error is current.
        assert_eq!(
            security_with_cert("https://bad.test/reload", Some("https://bad.test/")),
            Security::CertError
        );
        // Navigation to another origin (back or new page): no warning from the old error.
        assert_eq!(
            security_with_cert("https://other.test/", Some("https://bad.test/")),
            Security::Unknown
        );
        // No alert: falls back to the plain http classification.
        assert_eq!(security_with_cert("http://plain.test/", None), Security::Insecure);
        assert_eq!(security_with_cert("https://ok.test/", None), Security::Unknown);
    }

#[test]
    fn page_security_classifies_urls() {
        assert_eq!(page_security("http://example.com"), Security::Insecure);
        assert_eq!(page_security("HTTP://EXAMPLE.COM"), Security::Insecure);
        assert_eq!(page_security("https://example.com"), Security::Unknown);
        assert_eq!(page_security("http://localhost:3000/x"), Security::Unknown);
        assert_eq!(page_security("http://127.0.0.1/"), Security::Unknown);
        assert_eq!(page_security("http://127.0.0.2/"), Security::Unknown);
        assert_eq!(page_security("http://[::1]:8080/"), Security::Unknown);
        assert_eq!(page_security("http://127.0.0.1.evil.com/"), Security::Insecure);
        assert_eq!(page_security("http://localhost.example.com/"), Security::Insecure);
        assert_eq!(page_security("http://evil.example@localhost/"), Security::Unknown);
        assert_eq!(page_security("http://localhost@evil.example/"), Security::Insecure);
        assert_eq!(page_security("http://evil.example\\@localhost/"), Security::Insecure);
        assert_eq!(page_security("http://evil.example\t\n@localhost/"), Security::Unknown);
        assert_eq!(page_security("\x01http://example.com"), Security::Insecure);
        assert_eq!(page_security(" \x01 HTTP://EXAMPLE.COM \x1f"), Security::Insecure);
        assert_eq!(page_security("\x01https://example.com"), Security::Unknown);
        assert_eq!(page_security("godri://start"), Security::Unknown);
        assert_eq!(page_security("about:blank"), Security::Unknown);
        assert_eq!(page_security(""), Security::Unknown);
        assert_eq!(page_security("HTTP://127.0.0.1.EVIL.COM/"), Security::Insecure);
    }
}
