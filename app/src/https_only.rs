//! "Only HTTPS": an `http://` page on the open web is opened as `https://` instead.
//! Local and private addresses, intranet names and addresses with an explicit port are left
//! alone (dev servers and routers have no certificate). Pure logic; the tab asks it on every
//! top-level navigation.

use std::net::{IpAddr, Ipv4Addr};
use std::time::{Duration, Instant};

use url::{Host, Url};

/// How long after an upgrade an `http://` request for the same address counts as the site
/// bouncing the tab back (a redirect), not as the user asking for plain HTTP.
const BOUNCE_WINDOW: Duration = Duration::from_secs(10);

/// What to do with one top-level navigation.
#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Let it through as it is.
    Pass,
    /// Cancel it and open this `https://` address instead.
    Upgrade(String),
    /// Cancel it: the site just sent the tab from `https://` back to `http://`.
    Block,
}

/// Remembers the last upgrade of one tab. A site that answers the `https://` address with a
/// redirect back to `http://` is blocked (no silent downgrade, no loop). Only when the user
/// asks for the same `http://` address again, after the window, does it open as typed.
#[derive(Debug, Default)]
pub struct Upgrader {
    last: Option<(String, Instant)>,
}

impl Upgrader {
    pub fn decide(&mut self, next: &str) -> Verdict {
        self.decide_at(next, Instant::now())
    }

    fn decide_at(&mut self, next: &str, now: Instant) -> Verdict {
        let Some(target) = https_for(next) else { return Verdict::Pass };
        if let Some((address, at)) = &self.last {
            if address == next {
                if now.duration_since(*at) < BOUNCE_WINDOW {
                    return Verdict::Block;
                }
                self.last = None;
                return Verdict::Pass;
            }
        }
        self.last = Some((next.to_string(), now));
        Verdict::Upgrade(target)
    }
}

/// `next` with its scheme changed to `https`, when it is an `http://` address on the open web.
pub fn https_for(next: &str) -> Option<String> {
    if !(next.len() >= 7 && next.as_bytes()[..7].eq_ignore_ascii_case(b"http://")) {
        return None;
    }
    let mut url = Url::parse(next).ok()?;
    if url.scheme() != "http" || url.port().is_some() || is_local(url.host()?) {
        return None;
    }
    url.set_scheme("https").ok()?;
    Some(url.into())
}

fn is_local(host: Host<&str>) -> bool {
    match host {
        Host::Ipv4(ip) => is_private_v4(ip),
        Host::Ipv6(ip) => ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local() || ip.to_ipv4_mapped().is_some_and(is_private_v4),
        Host::Domain(name) => {
            let name = name.trim_end_matches('.').to_ascii_lowercase();
            !name.contains('.') || name.ends_with(".localhost") || name.ends_with(".local") || name.ends_with(".lan") || name.ends_with(".internal") || name.ends_with(".home.arpa") || name.parse::<IpAddr>().is_ok()
        }
    }
}

fn is_private_v4(ip: Ipv4Addr) -> bool {
    ip.is_loopback() || ip.is_private() || ip.is_link_local() || ip.is_unspecified()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_http_on_the_open_web_is_upgraded() {
        assert_eq!(https_for("http://example.com/a?b=1#c").as_deref(), Some("https://example.com/a?b=1#c"));
        assert_eq!(https_for("http://www.Example.com").as_deref(), Some("https://www.example.com/"));
        assert_eq!(https_for("http://8.8.8.8/").as_deref(), Some("https://8.8.8.8/"));
    }

    #[test]
    fn other_schemes_are_left_alone() {
        for url in ["https://example.com/", "godri://start", "file:///C:/x.html", "about:blank", "data:text/html,hi", "javascript:alert(1)", "ftp://example.com/", "not a url", ""] {
            assert_eq!(https_for(url), None, "{url}");
        }
    }

    #[test]
    fn local_and_private_addresses_are_left_alone() {
        for url in [
            "http://localhost/", "http://localhost:3000/", "http://app.localhost/", "http://127.0.0.1/", "http://127.1.2.3/", "http://[::1]/",
            "http://192.168.0.1/", "http://10.0.0.5/", "http://172.16.4.4/", "http://169.254.1.1/", "http://[fd00::1]/", "http://[fe80::1]/",
            "http://nas/", "http://printer.local/", "http://router.lan/", "http://0.0.0.0/",
        ] {
            assert_eq!(https_for(url), None, "{url}");
        }
        assert_eq!(https_for("http://172.32.0.1/").as_deref(), Some("https://172.32.0.1/"));
    }

    #[test]
    fn an_explicit_port_is_left_alone() {
        assert_eq!(https_for("http://example.com:8080/"), None);
        assert_eq!(https_for("http://example.com:80/").as_deref(), Some("https://example.com/"));
    }

    #[test]
    fn a_redirect_back_to_http_is_blocked_not_let_through() {
        let mut up = Upgrader::default();
        let t0 = Instant::now();
        assert_eq!(up.decide_at("http://example.com/", t0), Verdict::Upgrade("https://example.com/".into()));
        assert_eq!(up.decide_at("https://example.com/", t0), Verdict::Pass);
        for secs in [1, 3, 9] {
            assert_eq!(up.decide_at("http://example.com/", t0 + Duration::from_secs(secs)), Verdict::Block, "{secs}s");
        }
    }

    #[test]
    fn asking_again_later_opens_the_address_as_typed() {
        let mut up = Upgrader::default();
        let t0 = Instant::now();
        assert!(matches!(up.decide_at("http://example.com/", t0), Verdict::Upgrade(_)));
        assert_eq!(up.decide_at("http://example.com/", t0 + Duration::from_secs(30)), Verdict::Pass);
        assert!(matches!(up.decide_at("http://example.com/", t0 + Duration::from_secs(31)), Verdict::Upgrade(_)), "back to upgrading");
    }

    #[test]
    fn a_different_address_is_upgraded_again() {
        let mut up = Upgrader::default();
        assert!(matches!(up.decide("http://a.example/"), Verdict::Upgrade(_)));
        assert!(matches!(up.decide("http://b.example/"), Verdict::Upgrade(_)));
        assert_eq!(up.decide("https://b.example/"), Verdict::Pass);
    }

    #[test]
    fn odd_hosts_are_classified_correctly() {
        for url in ["http://localhost./", "http://LOCALHOST/", "http://2130706433/", "http://0x7f.0.0.1/", "http://[::ffff:192.168.1.1]/", "http://[::ffff:7f00:1]/", "http://3232235777/"] {
            assert_eq!(https_for(url), None, "{url}");
        }
        assert_eq!(https_for("http://example.com./").as_deref(), Some("https://example.com./"));
    }
}
