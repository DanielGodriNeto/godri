//! Picks an engine for a URL and turns address-bar text into a URL.

use crate::engine::EngineKind;
use crate::rules::Rules;
use crate::settings::EnginePolicy;

/// Sites known to need Chromium, each with the reason. `Measured` entries point to the
/// Servo x Chromium matrix (`docs/COMPAT-SERVO.md`, `scripts/compat.ps1`): a host that turns
/// green there is a candidate to leave the list. `Reasoned` entries have not been measured
/// yet; they stay for a technical reason (DRM, WebRTC, heavy web app) until the matrix covers them.
const CHROMIUM_HOSTS: &[(&str, Basis, &str)] = &[
    ("web.whatsapp.com", Basis::Measured, "matriz: tela do QR vermelha, o site recusa o navegador (pede Firefox 115+)"),
    ("youtube.com", Basis::Measured, "matriz: início e busca vermelhos (esqueleto ou branco); /watch vermelho (player diz que não toca o vídeo)"),
    ("youtu.be", Basis::Reasoned, "atalho de vídeo do YouTube; o destino é o mesmo player reprovado no Servo"),
    ("youtube-nocookie.com", Basis::Reasoned, "embeds do YouTube; o player é o mesmo reprovado no Servo"),
    ("docs.google.com", Basis::Reasoned, "editor pesado; não medido"),
    ("mail.google.com", Basis::Reasoned, "app pesado; não medido"),
    ("drive.google.com", Basis::Reasoned, "app pesado; não medido"),
    ("accounts.google.com", Basis::Reasoned, "login do Google recusa navegadores desconhecidos; não medido"),
    ("netflix.com", Basis::Reasoned, "DRM (Widevine); não medido"),
    ("open.spotify.com", Basis::Reasoned, "DRM (Widevine); não medido"),
    ("discord.com", Basis::Reasoned, "WebRTC e app pesado; não medido"),
    ("meet.google.com", Basis::Reasoned, "WebRTC; não medido"),
    ("figma.com", Basis::Reasoned, "WebGL e WebAssembly pesados; não medido"),
];

/// Whether the matrix has measured a host on the built-in list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Basis {
    Measured,
    Reasoned,
}

/// Chooses the engine for `url` under the user's policy.
/// Auto: learned rules, then the built-in list, else Servo.
/// Servo: always Servo, except sites known to be broken there (the built-in
/// list and sites learned as needing Chromium). Chromium: always Chromium.
/// Downshifts a Servo pick to Chromium when the run's manual proxy cannot be used by Servo for
/// `url` (unsupported scheme, or a plain http:// page through an HTTP proxy).
pub fn proxy_engine(url: &str, picked: EngineKind, proxy: &crate::net_proxy::ProxySpec) -> EngineKind {
    if picked == EngineKind::Servo && !proxy.servo_supports_url(url) {
        EngineKind::Chromium
    } else {
        picked
    }
}

pub fn pick_engine(url: &str, rules: &Rules, policy: EnginePolicy) -> EngineKind {
    if policy == EnginePolicy::Chromium {
        return EngineKind::Chromium;
    }
    let Some(engine) = crate::rules::with_host_lower(url, |host| {
        let learned = if rules.is_empty() {
            None
        } else {
            rules.get_host(crate::rules::strip_www(host))
        };
        match policy {
            EnginePolicy::Chromium => EngineKind::Chromium,
            EnginePolicy::Auto => learned.unwrap_or_else(|| {
                if is_chromium_host(host) { EngineKind::Chromium } else { EngineKind::Servo }
            }),
            EnginePolicy::Servo => {
                if learned == Some(EngineKind::Chromium) || is_chromium_host(host) {
                    EngineKind::Chromium
                } else {
                    EngineKind::Servo
                }
            }
        }
    }) else {
        return EngineKind::Servo;
    };
    engine
}

#[inline]
fn host_matches(host: &str, suffix: &str) -> bool {
    host == suffix
        || (host.len() > suffix.len()
            && host.as_bytes()[host.len() - suffix.len() - 1] == b'.'
            && host.ends_with(suffix))
}

#[inline]
fn is_chromium_host(host: &str) -> bool {
    CHROMIUM_HOSTS.iter().any(|(h, _, _)| host_matches(host, h))
}

/// Search page and query parameter for a settings engine name.
fn search_page(engine: &str) -> (&'static str, &'static str) {
    match engine {
        "google" => ("https://www.google.com/search", "q"),
        "bing" => ("https://www.bing.com/search", "q"),
        "brave" => ("https://search.brave.com/search", "q"),
        "startpage" => ("https://www.startpage.com/sp/search", "query"),
        _ => ("https://duckduckgo.com/", "q"),
    }
}

/// Turns address-bar text into a URL; plain text becomes a search on `search_engine`.
pub fn to_url(text: &str, search_engine: &str) -> String {
    let text = text.trim();
    const SCHEMES: &[&str] = &["http://", "https://", "about:", "data:", "file:", "godri://", "tandem://"];
    if SCHEMES.iter().any(|s| text.starts_with(s)) {
        return crate::tab_meta::canonical_internal(text).into_owned();
    }
    let looks_like_host = !text.contains(' ') && text.contains('.');
    if looks_like_host {
        return format!("https://{text}");
    }
    search_url(text, search_engine)
}

/// A search on `search_engine` for `text`, whatever the text looks like (never an address).
pub fn search_url(text: &str, search_engine: &str) -> String {
    let (page, param) = search_page(search_engine);
    let mut search = url::Url::parse(page).expect("static url");
    search.query_pairs_mut().append_pair(param, text);
    search.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pick(url: &str) -> EngineKind {
        pick_engine(url, &Rules::default(), EnginePolicy::Auto)
    }

    #[test]
    fn search_url_never_treats_text_as_an_address() {
        for text in ["javascript:alert(1)", "file:///C:/x", "example.com", "https://a.com"] {
            let url = search_url(text, "duckduckgo");
            assert!(url.starts_with("https://duckduckgo.com/?q="), "{url}");
            assert!(!url.contains("javascript:alert"), "{url}");
        }
        assert!(search_url("a b", "google").starts_with("https://www.google.com/search?q=a+b"));
    }

    #[test]
    fn routes_known_hosts_to_chromium() {
        assert_eq!(pick("https://www.youtube.com/watch"), EngineKind::Chromium);
        assert_eq!(pick("https://youtu.be/abc"), EngineKind::Chromium);
        assert_eq!(pick("https://www.youtube-nocookie.com/embed/abc"), EngineKind::Chromium);
        assert_eq!(pick("https://docs.google.com/x"), EngineKind::Chromium);
    }

    #[test]
    fn every_listed_host_says_why_and_measured_ones_cite_the_matrix() {
        for (host, basis, why) in CHROMIUM_HOSTS {
            assert!(why.len() > 12, "{host} needs a reason");
            assert_eq!(why.starts_with("matriz:"), *basis == Basis::Measured, "{host}: the reason and the basis disagree");
        }
        let mut hosts: Vec<_> = CHROMIUM_HOSTS.iter().map(|(h, _, _)| *h).collect();
        hosts.sort_unstable();
        hosts.dedup();
        assert_eq!(hosts.len(), CHROMIUM_HOSTS.len(), "a host is listed twice");
    }

    #[test]
    fn github_stays_on_servo_because_the_matrix_has_no_green_page() {
        // docs/COMPAT-SERVO.md: every GitHub page is yellow or worse. Move it only with a green row.
        for url in ["https://github.com/", "https://github.com/login", "https://github.com/a/b/pull/1/files"] {
            assert_eq!(pick(url), EngineKind::Servo, "{url}");
        }
    }

    #[test]
    fn defaults_to_servo() {
        assert_eq!(pick("https://servo.org/"), EngineKind::Servo);
        assert_eq!(pick("not a url"), EngineKind::Servo);
    }

    #[test]
    fn does_not_match_lookalike_hosts() {
        assert_eq!(pick("https://notyoutube.com/"), EngineKind::Servo);
    }

    #[test]
    fn learned_rules_override_defaults() {
        let mut rules = Rules::default();
        rules.remember("https://www.youtube.com/", EngineKind::Servo);
        rules.remember("https://servo.org/", EngineKind::Chromium);
        assert_eq!(pick_engine("https://youtube.com/watch", &rules, EnginePolicy::Auto), EngineKind::Servo);
        assert_eq!(pick_engine("https://servo.org/x", &rules, EnginePolicy::Auto), EngineKind::Chromium);
    }

    #[test]
    fn servo_policy_sticks_to_servo_except_known_broken_sites() {
        let rules = Rules::default();
        let servo = |u| pick_engine(u, &rules, EnginePolicy::Servo);
        assert_eq!(servo("https://servo.org/"), EngineKind::Servo);
        assert_eq!(servo("https://www.youtube.com/"), EngineKind::Chromium);
        let mut learned = Rules::default();
        learned.remember("https://a.com/", EngineKind::Chromium);
        assert_eq!(pick_engine("https://a.com/", &learned, EnginePolicy::Servo), EngineKind::Chromium);
    }

    #[test]
    fn chromium_policy_always_chromium() {
        let mut rules = Rules::default();
        rules.remember("https://servo.org/", EngineKind::Servo);
        assert_eq!(pick_engine("https://servo.org/", &rules, EnginePolicy::Chromium), EngineKind::Chromium);
    }

    #[test]
    fn manual_proxy_sends_what_servo_cannot_load_to_chromium() {
        use crate::net_proxy::ProxySpec;
        let http = ProxySpec::from_settings(Some("manual"), Some("http://p.example:8080"));
        assert_eq!(proxy_engine("https://site.example/", EngineKind::Servo, &http), EngineKind::Servo);
        assert_eq!(proxy_engine("http://site.example/", EngineKind::Servo, &http), EngineKind::Chromium);
        assert_eq!(proxy_engine("http://site.example/", EngineKind::Chromium, &http), EngineKind::Chromium);
        let https = ProxySpec::from_settings(Some("manual"), Some("https://p.example:443"));
        assert_eq!(proxy_engine("https://site.example/", EngineKind::Servo, &https), EngineKind::Chromium);
        let socks = ProxySpec::from_settings(Some("manual"), Some("socks5://p.example:1080"));
        assert_eq!(proxy_engine("https://site.example/", EngineKind::Servo, &socks), EngineKind::Chromium);
        assert_eq!(proxy_engine("https://site.example/", EngineKind::Servo, &ProxySpec::System), EngineKind::Servo);
        assert_eq!(proxy_engine("http://site.example/", EngineKind::Servo, &ProxySpec::Direct), EngineKind::Servo);
    }

    #[test]
    fn turns_text_into_urls() {
        assert_eq!(to_url("servo.org", "duckduckgo"), "https://servo.org");
        assert_eq!(to_url("https://a.b/c", "duckduckgo"), "https://a.b/c");
        assert_eq!(to_url("godri://settings", "google"), "godri://settings");
        assert_eq!(to_url("tandem://settings", "google"), "godri://settings", "the old name is redirected");
        assert!(to_url("rust ownership", "duckduckgo").starts_with("https://duckduckgo.com/?q=rust+ownership"));
    }

    #[test]
    fn search_uses_the_chosen_engine() {
        assert!(to_url("a b", "google").starts_with("https://www.google.com/search?q=a+b"));
        assert!(to_url("a b", "bing").starts_with("https://www.bing.com/search?q=a+b"));
        assert!(to_url("a b", "brave").starts_with("https://search.brave.com/search?q=a+b"));
        assert!(to_url("a b", "startpage").contains("startpage.com/sp/search?query=a+b"));
        assert!(to_url("a b", "unknown").starts_with("https://duckduckgo.com/"));
    }
}
