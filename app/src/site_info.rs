//! Site information for the lock panel: the active page's host, connection, remembered
//! permissions and blocked count. Only data of the current page's origin is shown.

use serde::Serialize;
use url::Url;

use crate::engine::EngineKind;
use crate::permissions::{self, Entry};

/// JSON sent to `window.godri.onSiteInfo`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteInfo {
    pub host: String,
    /// Canonical origin (`scheme://host[:port]`), also the key for remembered permissions.
    pub origin: String,
    pub https: bool,
    /// Certificate issuer; `None` while neither engine exposes it for a loaded page.
    pub certificate_issuer: Option<String>,
    /// Remembered permissions of this origin only.
    pub permissions: Vec<Entry>,
    /// Requests the blocker dropped on the active page.
    pub blocked: u32,
    /// `chromium` or `servo`.
    pub engine: &'static str,
    pub clear_data_supported: bool,
}

/// Canonical http(s) origin of `url`, the same key permissions use. `None` for internal
/// pages and anything that is not an http(s) page with a host.
pub fn origin_of(url: &str) -> Option<String> {
    permissions::origin_key(url)
}

/// The site (registrable domain, or the host when it has none) of `url`, as Servo's
/// site data manager names sites.
pub fn site_of(url: &str) -> Option<String> {
    let parsed = Url::parse(url).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    let host = parsed.host_str()?.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    let domain = psl::domain(host.as_bytes()).and_then(|d| std::str::from_utf8(d.as_bytes()).ok()).unwrap_or(host.as_str());
    Some(domain.to_string())
}

fn engine_name(engine: EngineKind) -> &'static str {
    match engine {
        EngineKind::Chromium => "chromium",
        EngineKind::Servo => "servo",
    }
}

/// Builds the panel data for `url`, the active tab's engine and blocked count. `None` for
/// pages without an http(s) host (internal and other schemes).
pub fn build(url: &str, engine: EngineKind, blocked: u32, entries: &[Entry]) -> Option<SiteInfo> {
    let parsed = Url::parse(url).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    let host = parsed.host_str()?.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    let origin = origin_of(url)?;
    let permissions = entries.iter().filter(|e| e.origin == origin).cloned().collect();
    Some(SiteInfo {
        host,
        origin,
        https: parsed.scheme() == "https",
        certificate_issuer: None,
        permissions,
        blocked,
        engine: engine_name(engine),
        clear_data_supported: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::permissions::{Decision, Kind};

    fn entry(origin: &str, kind: Kind, decision: Decision) -> Entry {
        Entry { origin: origin.into(), kind, decision }
    }

    #[test]
    fn only_the_current_origin_permissions_are_listed() {
        let entries = vec![
            entry("https://example.com", Kind::Camera, Decision::Allow),
            entry("https://other.com", Kind::Microphone, Decision::Block),
            entry("https://example.com:8443", Kind::Geolocation, Decision::Allow),
        ];
        let info = build("https://example.com/page", EngineKind::Chromium, 7, &entries).expect("info");
        assert_eq!(info.host, "example.com");
        assert_eq!(info.origin, "https://example.com");
        assert!(info.https);
        assert_eq!(info.blocked, 7);
        assert_eq!(info.engine, "chromium");
        assert_eq!(info.permissions, vec![entry("https://example.com", Kind::Camera, Decision::Allow)]);
        assert!(info.clear_data_supported);
        assert_eq!(info.certificate_issuer, None, "neither engine exposes the certificate issuer");
    }

    #[test]
    fn internal_and_non_web_pages_have_no_site_info() {
        assert!(build("godri://start", EngineKind::Chromium, 0, &[]).is_none());
        assert!(build("about:blank", EngineKind::Servo, 0, &[]).is_none());
        assert!(origin_of("godri://settings").is_none());
    }

    #[test]
    fn http_pages_are_not_https_and_keep_the_port_in_the_origin() {
        let info = build("http://localhost:8080/x", EngineKind::Servo, 0, &[]).expect("info");
        assert!(!info.https);
        assert_eq!(info.origin, "http://localhost:8080");
        assert_eq!(info.engine, "servo");
    }

    #[test]
    fn site_for_servo_is_the_registrable_domain() {
        assert_eq!(site_of("https://www.news.example.com/a").as_deref(), Some("example.com"));
        assert_eq!(site_of("https://localhost:8080/").as_deref(), Some("localhost"));
        assert_eq!(site_of("godri://start"), None);
    }

    #[test]
    fn serializes_with_the_documented_names() {
        let info = build("https://example.com/", EngineKind::Servo, 3, &[]).expect("info");
        let json = serde_json::to_value(info).unwrap();
        assert_eq!(json["host"], "example.com");
        assert_eq!(json["origin"], "https://example.com");
        assert_eq!(json["https"], true);
        assert!(json["certificateIssuer"].is_null());
        assert_eq!(json["blocked"], 3);
        assert_eq!(json["engine"], "servo");
        assert_eq!(json["clearDataSupported"], true);
    }
}
