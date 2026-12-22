//! Engine choices learned per site: from automatic fallbacks and manual swaps.

use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::engine::EngineKind;

#[derive(Default)]
pub struct Rules {
    hosts: BTreeMap<String, EngineKind>,
}

/// Fast zero-allocation extraction of the lowercase host from `url`, falling back to `url::Url::parse`
/// for non-http(s), non-ASCII, IPv6, userinfo, or edge-case inputs.
pub(crate) fn with_host_lower<R>(url: &str, f: impl FnOnce(&str) -> R) -> Option<R> {
    if let Some(host) = ascii_http_host(url) {
        if !host.bytes().any(|b| b.is_ascii_uppercase()) {
            return Some(f(host));
        }
        if host.len() <= 253 {
            let mut buf = [0u8; 253];
            for (dst, &src) in buf[..host.len()].iter_mut().zip(host.as_bytes()) {
                *dst = src.to_ascii_lowercase();
            }
            // SAFETY: `ascii_http_host` guarantees valid ASCII bytes.
            let lower = unsafe { std::str::from_utf8_unchecked(&buf[..host.len()]) };
            return Some(f(lower));
        }
    }
    let parsed = url::Url::parse(url).ok()?;
    let host = parsed.host_str()?;
    if host.is_ascii() && host.len() <= 253 {
        let mut buf = [0u8; 253];
        for (dst, &src) in buf[..host.len()].iter_mut().zip(host.as_bytes()) {
            *dst = src.to_ascii_lowercase();
        }
        // SAFETY: `host.is_ascii()` guarantees valid ASCII bytes.
        let lower = unsafe { std::str::from_utf8_unchecked(&buf[..host.len()]) };
        Some(f(lower))
    } else {
        Some(f(&host.to_ascii_lowercase()))
    }
}

/// Returns the raw ASCII host slice of a simple `http://` or `https://` URL when no special
/// URL parsing (userinfo, IPv6 brackets, percent-encoding, backslashes, non-ASCII) is needed.
pub(crate) fn ascii_http_host(url: &str) -> Option<&str> {
    let bytes = url.as_bytes();
    let rest = if bytes.len() >= 8 && bytes[..8].eq_ignore_ascii_case(b"https://") {
        &url[8..]
    } else if bytes.len() >= 7 && bytes[..7].eq_ignore_ascii_case(b"http://") {
        &url[7..]
    } else {
        return None;
    };
    let rb = rest.as_bytes();
    let mut auth_end = rb.len();
    let mut colon = None;
    for (i, &b) in rb.iter().enumerate() {
        match b {
            b'/' | b'?' | b'#' => {
                auth_end = i;
                break;
            }
            b':' => {
                if colon.is_none() {
                    colon = Some(i);
                } else {
                    return None;
                }
            }
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'.' | b'-' => {}
            _ => return None,
        }
    }
    let host_end = match colon {
        Some(c) => {
            let port = &rb[c + 1..auth_end];
            if !port.is_empty() && (port.len() > 5 || !port.iter().all(u8::is_ascii_digit) || std::str::from_utf8(port).ok().and_then(|p| p.parse::<u16>().ok()).is_none()) {
                return None;
            }
            c
        }
        None => auth_end,
    };
    if host_end == 0 || rb[host_end - 1] == b'.' || rb[0] == b'.' || rb[..host_end].windows(2).any(|w| w == b"..") {
        return None;
    }
    Some(&rest[..host_end])
}

pub(crate) fn strip_www(mut host: &str) -> &str {
    while let Some(rest) = host.strip_prefix("www.") {
        host = rest;
    }
    host
}

pub fn host_of(url: &str) -> Option<String> {
    with_host_lower(url, |h| strip_www(h).to_string())
}

impl Rules {
    pub fn is_empty(&self) -> bool {
        self.hosts.is_empty()
    }

    pub fn get_host(&self, normalized_host: &str) -> Option<EngineKind> {
        if self.hosts.is_empty() {
            return None;
        }
        self.hosts.get(normalized_host).copied()
    }

    pub fn get(&self, url: &str) -> Option<EngineKind> {
        if self.hosts.is_empty() {
            return None;
        }
        with_host_lower(url, |h| self.hosts.get(strip_www(h)).copied()).flatten()
    }

    /// Records the choice; true when it changed something.
    pub fn remember(&mut self, url: &str, kind: EngineKind) -> bool {
        let Some(host) = host_of(url) else { return false };
        self.hosts.insert(host, kind) != Some(kind)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(&self.hosts).unwrap_or_else(|_| "{}".into())
    }

    pub fn from_json(text: &str) -> Self {
        let hosts = serde_json::from_str(text).unwrap_or_default();
        Self { hosts }
    }
}

// ---- persistence (I/O edge) ----

pub(crate) const FILE: &str = "engine-rules.json";

fn rules_path() -> Option<PathBuf> {
    crate::store::path(FILE)
}

pub fn load() -> Rules {
    rules_path().map(|p| load_from(&p)).unwrap_or_default()
}

fn load_from(file: &std::path::Path) -> Rules {
    let Some(text) = crate::store::read_text(file) else { return Rules::default() };
    match serde_json::from_str(&text) {
        Ok(hosts) => Rules { hosts },
        // Set aside before a save can replace it.
        Err(_) => {
            crate::store::set_aside(file);
            Rules::default()
        }
    }
}

pub fn save(rules: &Rules) {
    crate::store::save_bytes(FILE, rules.to_json().as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_www_and_case() {
        assert_eq!(host_of("https://WWW.Example.com/a").as_deref(), Some("example.com"));
        assert_eq!(host_of("not a url"), None);
    }

    #[test]
    fn remembers_and_reports_changes() {
        let mut r = Rules::default();
        assert!(r.remember("https://a.com/x", EngineKind::Chromium));
        assert!(!r.remember("https://www.a.com/y", EngineKind::Chromium));
        assert_eq!(r.get("https://a.com/z"), Some(EngineKind::Chromium));
        assert!(r.remember("https://a.com/", EngineKind::Servo));
    }

    #[test]
    fn round_trips_json_and_survives_garbage() {
        let mut r = Rules::default();
        r.remember("https://a.com/", EngineKind::Servo);
        assert_eq!(Rules::from_json(&r.to_json()).get("https://a.com/"), Some(EngineKind::Servo));
        assert_eq!(Rules::from_json("garbage").get("https://a.com/"), None);
    }

    #[test]
    fn fast_host_matches_url_parse_across_edge_cases() {
        let cases = [
            "https://www.youtube.com/watch?v=1",
            "HTTPS://WWW.YOUTUBE.COM:443/watch",
            "http://example.com:8080/a#b",
            "https://example.com:/",
            "https://example.com:99999/",
            "https://a..b/",
            "https://user@example.com/",
            "https://[::1]/",
            "https://www.www.example.com/",
            "godri://start",
            "not a url",
            "https://",
        ];
        for url in cases {
            let expected = url::Url::parse(url)
                .ok()
                .and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_ascii_lowercase()));
            assert_eq!(host_of(url), expected, "{url}");
        }
    }

    #[test]
    fn a_broken_rules_file_is_set_aside_before_anything_can_save_over_it() {
        let dir = std::env::temp_dir().join(format!("godri-rules-broken-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(FILE);
        std::fs::write(&file, "{broken").unwrap();
        load_from(&file);
        assert!(!file.exists());
        assert_eq!(std::fs::read(dir.join("engine-rules.json.corrupt")).unwrap(), b"{broken");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
