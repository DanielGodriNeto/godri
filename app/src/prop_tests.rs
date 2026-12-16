//! Property tests built from real historical Godri bugs.
//!
//! Everything here is deterministic and dependency-free: a SplitMix64 PRNG with a fixed seed,
//! at least `CASES` (>= 200) generated cases per property, and only the standard library plus
//! crates already in the workspace.

use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::{Path, PathBuf};

/// Fixed seed: every run, on every machine, generates the same cases.
const SEED: u64 = 0x474F_4452_495F_3132;
/// Cases per property (issue #128 asks for at least 200).
const CASES: usize = 200;

/// Small SplitMix64 generator: pure, deterministic, no external dependency.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u64) -> u64 {
        assert!(n > 0);
        self.next_u64() % n
    }

    fn index(&mut self, n: usize) -> usize {
        assert!(n > 0);
        (self.next_u64() % n as u64) as usize
    }

    fn bool(&mut self) -> bool {
        self.next_u64() & 1 == 1
    }

    fn pick<'a, T>(&mut self, xs: &'a [T]) -> &'a T {
        &xs[self.index(xs.len())]
    }
}

// ---------------------------------------------------------------------------
// Bug 9958c0f: net_guard refused IPv4-translated and discard IPv6 ranges.
// ---------------------------------------------------------------------------

#[test]
fn prop_net_guard_ipv6_embeds_v4_and_refuses_special_ranges() {
    use crate::net_guard::is_public_ip;

    let mut rng = Rng::new(SEED ^ 0x101);
    let mut saw_public_v4 = false;
    let mut saw_reserved_v4 = false;
    for _ in 0..CASES {
        let raw = rng.next_u64() as u32;
        let v4 = Ipv4Addr::from(raw);
        let hi = (raw >> 16) as u16;
        let lo = raw as u16;
        let v4_public = is_public_ip(IpAddr::V4(v4));
        saw_public_v4 |= v4_public;
        saw_reserved_v4 |= !v4_public;

        // IPv4-mapped ::ffff:a.b.c.d follows the embedded IPv4 verdict.
        let mapped = Ipv6Addr::new(0, 0, 0, 0, 0, 0xffff, hi, lo);
        assert_eq!(is_public_ip(IpAddr::V6(mapped)), v4_public, "mapped {v4}");

        // IPv4-translated ::ffff:0:a.b.c.d must always be refused (bug 9958c0f).
        let translated = Ipv6Addr::new(0, 0, 0, 0, 0xffff, 0, hi, lo);
        assert!(!is_public_ip(IpAddr::V6(translated)), "translated {v4}");

        // Deprecated IPv4-compatible ::a.b.c.d and the rest of ::/96 are refused.
        let compatible = Ipv6Addr::new(0, 0, 0, 0, 0, 0, hi, lo);
        assert!(!is_public_ip(IpAddr::V6(compatible)), "compatible {v4}");

        // NAT64 well-known 64:ff9b::/96 and 6to4 2002::/16 follow the embedded IPv4.
        let nat64 = Ipv6Addr::new(0x64, 0xff9b, 0, 0, 0, 0, hi, lo);
        assert_eq!(is_public_ip(IpAddr::V6(nat64)), v4_public, "nat64 {v4}");
        let six_to_four = Ipv6Addr::new(0x2002, hi, lo, 0, 0, 0, 0, 0);
        assert_eq!(is_public_ip(IpAddr::V6(six_to_four)), v4_public, "6to4 {v4}");

        // Discard-only 100::/64 is refused whatever the low bits are.
        let discard = Ipv6Addr::new(0x0100, 0, 0, 0, hi, lo, hi, lo);
        assert!(!is_public_ip(IpAddr::V6(discard)), "discard {v4}");

        // Reserved IPv4 classes are never public.
        let reserved = [
            Ipv4Addr::new(10, hi as u8, lo as u8, raw as u8),
            Ipv4Addr::new(172, 16 + (raw % 16) as u8, hi as u8, lo as u8),
            Ipv4Addr::new(192, 168, hi as u8, lo as u8),
            Ipv4Addr::new(169, 254, hi as u8, lo as u8),
            Ipv4Addr::new(100, 64 + (raw % 64) as u8, hi as u8, lo as u8),
            Ipv4Addr::new(127, hi as u8, lo as u8, raw as u8),
            Ipv4Addr::new(0, hi as u8, lo as u8, raw as u8),
            Ipv4Addr::new(224 + (raw % 16) as u8, hi as u8, lo as u8, raw as u8),
            Ipv4Addr::new(240 + (raw % 16) as u8, hi as u8, lo as u8, raw as u8),
            Ipv4Addr::new(192, 0, 2, hi as u8),
            Ipv4Addr::new(198, 51, 100, hi as u8),
            Ipv4Addr::new(203, 0, 113, hi as u8),
        ];
        for ip in reserved {
            assert!(!is_public_ip(IpAddr::V4(ip)), "reserved v4 {ip}");
        }
    }
    assert!(saw_public_v4 && saw_reserved_v4, "generator must cover both verdicts");
}

// ---------------------------------------------------------------------------
// Bug 9958c0f / issue #1 net_guard: refusal contract of resolve_public.
// ---------------------------------------------------------------------------

#[test]
fn prop_net_guard_resolve_public_refuses_mixed_or_empty_answers() {
    use crate::net_guard::{is_public_ip, resolve_public, FakeResolver, Refusal};

    let mut rng = Rng::new(SEED ^ 0x102);
    for i in 0..CASES {
        let host = format!("h{i}.example");
        let count = rng.index(6);
        let mut ips: Vec<IpAddr> = Vec::new();
        for _ in 0..count {
            let ip: IpAddr = match rng.index(8) {
                0 => format!("8.8.8.{}", rng.below(250) + 1).parse().unwrap(),
                1 => format!("93.184.216.{}", rng.below(250) + 1).parse().unwrap(),
                2 => format!("127.{}.{}.{}", rng.below(255), rng.below(255), rng.below(255)).parse().unwrap(),
                3 => format!("10.{}.{}.{}", rng.below(255), rng.below(255), rng.below(255)).parse().unwrap(),
                4 => format!("192.168.{}.{}", rng.below(255), rng.below(255)).parse().unwrap(),
                5 => format!("2606:4700:4700::{:x}", rng.below(0xffff) + 1).parse().unwrap(),
                6 => "::1".parse().unwrap(),
                _ => format!("::ffff:10.{}.{}.{}", rng.below(255), rng.below(255), rng.below(255)).parse().unwrap(),
            };
            ips.push(ip);
        }
        let texts: Vec<String> = ips.iter().map(ToString::to_string).collect();
        let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
        let resolver = FakeResolver::default().with(&host, &refs);
        let got = resolve_public(&resolver, &host);
        let expected = if ips.is_empty() {
            Err(Refusal::Unresolved(host.clone()))
        } else if ips.iter().any(|ip| !is_public_ip(*ip)) {
            Err(Refusal::NotPublic(host.clone()))
        } else {
            Ok(ips.clone())
        };
        assert_eq!(got, expected, "ips={ips:?}");
    }
}

// ---------------------------------------------------------------------------
// Bug 4f1c489: grouping rescales groups.json saved with the legacy user weight.
// ---------------------------------------------------------------------------

fn legacy_migrated_count(count: u64, is_seed: bool) -> u64 {
    let seed_part = if is_seed { count.min(20) } else { 0 };
    let user_part = (count - seed_part + 2) / 3;
    seed_part + user_part
}

#[test]
fn prop_grouping_legacy_migration_is_formula_based_and_idempotent() {
    use crate::grouping::GroupModel;
    use serde_json::{json, Value};

    const DEV_SEEDS: &[&str] = &["github", "gitlab", "stackoverflow", "rust", "docs", "crates", "code"];
    let mut rng = Rng::new(SEED ^ 0x103);
    for i in 0..CASES {
        let group_name = if rng.bool() { "Dev".to_string() } else { format!("Grupo{}", rng.below(7)) };
        let seed_like_count = rng.below(600);
        let user_count = rng.below(600);
        let user_token = format!("zq{:x}", rng.next_u64() as u32);
        let mut counts = serde_json::Map::new();
        counts.insert("github".to_string(), json!(seed_like_count));
        counts.insert(user_token.clone(), json!(user_count));
        let mut groups = serde_json::Map::new();
        groups.insert(group_name.clone(), json!({ "counts": counts, "total": rng.below(50_000) }));
        let legacy = json!({ "groups": Value::Object(groups) });
        // no "version": saved by the legacy build
        let model = GroupModel::from_json(&legacy.to_string());
        let migrated: Value = serde_json::from_str(&model.to_json()).unwrap();
        assert_eq!(migrated["version"], 1, "case {i}");

        let group = &migrated["groups"][&group_name];
        let out = group["counts"].as_object().unwrap();
        let dev = group_name == "Dev";
        let expected_github = legacy_migrated_count(seed_like_count, dev && DEV_SEEDS.contains(&"github"));
        let expected_user = legacy_migrated_count(user_count, dev && DEV_SEEDS.contains(&user_token.as_str()));
        assert_eq!(out.get("github").and_then(Value::as_u64), Some(expected_github), "case {i}");
        assert_eq!(out.get(&user_token).and_then(Value::as_u64), Some(expected_user), "case {i}");
        let total: u64 = out.values().filter_map(Value::as_u64).sum();
        assert_eq!(group["total"].as_u64(), Some(total), "case {i}");

        // Running the migration again on the already-versioned file changes nothing.
        let again = GroupModel::from_json(&model.to_json());
        let again_value: Value = serde_json::from_str(&again.to_json()).unwrap();
        assert_eq!(again_value, migrated, "case {i} not idempotent");
    }
}

// ---------------------------------------------------------------------------
// Bug a489e3d: feed entity decoding bounded and never quadratic on '&'.
// ---------------------------------------------------------------------------

#[test]
fn prop_feed_decode_entities_is_bounded_and_exact() {
    use crate::feed_parse::decode_entities;

    const PIECES: &[(&str, &str)] = &[
        ("abc", "abc"),
        ("Ol\u{e1}", "Ol\u{e1}"),
        ("&amp;", "&"),
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&apos;", "'"),
        ("&nbsp;", " "),
        ("&#65;", "A"),
        ("&#x41;", "A"),
        ("&#x1F600;", "\u{1F600}"),
        ("&bogus;", "&bogus;"),
        ("&#x0;", "&#x0;"),
        ("&", "&"),
        (";", ";"),
        ("&&", "&&"),
    ];
    let mut rng = Rng::new(SEED ^ 0x104);
    for _ in 0..CASES {
        let pieces = 1 + rng.index(12);
        let mut input = String::new();
        let mut expected = String::new();
        for _ in 0..pieces {
            let (raw, decoded) = *rng.pick(PIECES);
            input.push_str(raw);
            expected.push_str(decoded);
        }
        let got = decode_entities(&input);
        assert_eq!(got, expected, "input={input:?}");
        assert!(got.chars().count() <= input.chars().count(), "decoding never grows the text");
    }

    // Adversarial pattern from the bug: millions of '&' with no ';' must stay linear and intact.
    let amps = "&".repeat(200_000);
    assert_eq!(decode_entities(&amps), amps);
}

// ---------------------------------------------------------------------------
// Bug a489e3d: feed parser caps raw fields and sanitizes title/summary.
// ---------------------------------------------------------------------------

fn has_invisible_or_control(text: &str) -> bool {
    text.chars().any(|c| {
        c.is_control()
            || matches!(
                c,
                '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}'
            )
    })
}

#[test]
fn prop_feed_parse_sanitizes_and_caps_untrusted_item_fields() {
    use crate::feed_parse::{parse, MAX_ITEMS};

    const FRAGMENTS: &[&str] = &[
        "plain text",
        "Ol\u{e1}",
        "a &lt; b",
        "3 &gt; 2",
        "&amp;",
        "&lt;b&gt;",
        "&bogus;",
        "<b>bold</b>",
        "<i>it</i>",
        "<p>para</p>",
        "<div>div</div>",
        "<br/>",
        "<script>zqxSCRIPT</script>",
        "<style>zqxSTYLE</style>",
        "<!-- comment -->",
        "\u{200b}",
        "\u{202e}",
        "\u{feff}",
        "\u{0001}",
        "\u{1F600}",
        "  ",
        "\n",
    ];
    let mut rng = Rng::new(SEED ^ 0x105);
    for case in 0..CASES {
        let mut feed_title = String::new();
        for _ in 0..1 + rng.index(4) {
            feed_title.push_str(*rng.pick(FRAGMENTS));
        }
        let mut items = String::new();
        if case % 32 == 0 {
            for n in 0..70 {
                items.push_str(&format!("<item><title>t{n}</title><link>/p/{n}</link></item>"));
            }
        } else {
            for n in 0..1 + rng.index(3) {
                let mut title = String::new();
                for _ in 0..1 + rng.index(5) {
                    title.push_str(*rng.pick(FRAGMENTS));
                }
                let mut description = String::new();
                if case % 16 == 1 {
                    let repeats = 25_000 + rng.below(5_000) as usize;
                    description.push_str(&"\u{e9}&amp;".repeat(repeats));
                } else {
                    for _ in 0..1 + rng.index(8) {
                        description.push_str(*rng.pick(FRAGMENTS));
                    }
                }
                let link = match rng.index(4) {
                    0 => format!("/post/{case}-{n}"),
                    1 => format!("https://other.example/{case}/{n}"),
                    2 => "javascript:alert(1)".to_string(),
                    _ => format!("/post/{case}-{n}?q=1"),
                };
                items.push_str(&format!(
                    "<item><title><![CDATA[{title}]]></title><link>{link}</link><description><![CDATA[{description}]]></description></item>"
                ));
            }
        }
        let xml = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><rss version=\"2.0\"><channel><title><![CDATA[{feed_title}]]></title>{items}</channel></rss>"
        );
        let feed = parse(xml.as_bytes(), "https://example.com/feed.xml").expect("well-formed feed");
        assert!(feed.title.chars().count() <= 120, "case {case} feed title too long");
        assert!(feed.items.len() <= MAX_ITEMS, "case {case} too many items");
        assert!(!has_invisible_or_control(&feed.title), "case {case} title={:?}", feed.title);
        for item in &feed.items {
            assert!(item.title.chars().count() <= 300, "case {case} item title too long");
            assert!(item.summary.chars().count() <= 400, "case {case} summary too long");
            assert_eq!(item.key.len(), 16, "case {case} key={:?}", item.key);
            assert!(!has_invisible_or_control(&item.title), "case {case} title={:?}", item.title);
            assert!(!has_invisible_or_control(&item.summary), "case {case} summary={:?}", item.summary);
            assert!(!item.title.contains("zqxSCRIPT") && !item.title.contains("zqxSTYLE"), "case {case}");
            assert!(!item.summary.contains("zqxSCRIPT") && !item.summary.contains("zqxSTYLE"), "case {case}");
            assert!(
                item.url.is_empty() || ((item.url.starts_with("https://") || item.url.starts_with("http://")) && item.url.len() <= 2_048),
                "case {case} url={:?}",
                item.url
            );
            assert!(!item.url.contains("javascript:"), "case {case}");
        }
    }
}

// ---------------------------------------------------------------------------
// Bug ee61a51: redirects are checked like subscriptions before being followed.
// ---------------------------------------------------------------------------

#[test]
fn prop_feeds_redirect_hops_stay_public_https_only() {
    use crate::feeds::next_hop;

    let base = "https://feeds.example.com/rss.xml";
    let mut rng = Rng::new(SEED ^ 0x106);
    for i in 0..CASES {
        match rng.index(3) {
            0 => {
                let path = format!("posts/{i}.xml?x={}", rng.below(10_000));
                let target = next_hop(base, &path).unwrap_or_else(|| panic!("relative {path} must be allowed"));
                assert_eq!(target.host, "feeds.example.com");
                assert!(target.url.starts_with("https://feeds.example.com/posts/"), "url={}", target.url);
                assert!(target.url.contains(&format!("?x={}", path.rsplit("x=").next().unwrap())));
                assert!(!target.url.contains('#'));
            }
            1 => {
                let host = format!("feed{}.example.org", rng.below(100_000));
                let location = format!("https://{host}/atom.xml");
                let target = next_hop(base, &location).unwrap_or_else(|| panic!("{location} must be allowed"));
                assert_eq!(target.host, host);
                assert!(target.url.starts_with(&format!("https://{host}/atom.xml")));
            }
            _ => {
                let ok_host = format!("public{}.example.org", rng.below(10_000));
                let bad = match rng.index(13) {
                    0 => format!("http://{ok_host}/f"),
                    1 => format!("https://192.168.{}.{}/f", rng.below(256), rng.below(256)),
                    2 => format!("https://10.{}.{}.{}/f", rng.below(256), rng.below(256), rng.below(256)),
                    3 => "https://localhost/f".to_string(),
                    4 => "https://x.localhost/f".to_string(),
                    5 => "https://nas.local/f".to_string(),
                    6 => "https://intranet/f".to_string(),
                    7 => format!("https://u:p@{ok_host}/f"),
                    8 => format!("https://{ok_host}:8443/f"),
                    9 => format!("//127.0.0.1/f?i={i}"),
                    10 => "file:///c:/x".to_string(),
                    11 => "https://[::1]/f".to_string(),
                    _ => "data:text/plain,hello".to_string(),
                };
                assert!(next_hop(base, &bad).is_none(), "case {i} location={bad} must be refused");
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Bug b1a6f2b: plain HTTP only to a loopback IP or the exact name localhost.
// ---------------------------------------------------------------------------

fn loopback_host_name(host: &str) -> bool {
    let trimmed = host.trim_matches(['[', ']']);
    trimmed.eq_ignore_ascii_case("localhost")
        || trimmed.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

#[test]
fn prop_ai_provider_endpoint_allows_http_only_on_loopback() {
    use crate::ai_provider::{parse_endpoint, Kind};

    const KINDS: [Kind; 4] = [Kind::Ollama, Kind::LmStudio, Kind::OpenAi, Kind::Anthropic];
    const SCHEMES: [&str; 6] = ["https", "http", "ftp", "ws", "file", "javascript"];
    const PATHS: [&str; 5] = ["", "/", "/v1", "/v1/", "/api/v1/"];
    const PORTS: [u16; 5] = [80, 443, 11434, 8080, 8443];

    let mut rng = Rng::new(SEED ^ 0x107);
    for i in 0..CASES {
        let kind = *rng.pick(&KINDS);
        let host = match rng.index(10) {
            0 => "localhost".to_string(),
            1 => "LOCALHOST".to_string(),
            2 => "LocalHost".to_string(),
            3 => "127.0.0.1".to_string(),
            4 => format!("127.{}.{}.{}", rng.below(255), rng.below(255), rng.below(255) + 1),
            5 => "[::1]".to_string(),
            6 => format!("api{}.example.com", rng.below(1000)),
            7 => "localhost.evil.com".to_string(),
            8 => "x.localhost".to_string(),
            _ => format!("[::ffff:8.8.8.{}]", rng.below(200) + 1),
        };
        let scheme = *rng.pick(&SCHEMES);
        let userinfo = match rng.index(6) {
            0 => "user@",
            1 => "u:p@",
            _ => "",
        };
        let port = if rng.bool() { Some(*rng.pick(&PORTS)) } else { None };
        let path = *rng.pick(&PATHS);
        let query = if rng.index(5) == 0 { "?k=v" } else { "" };
        let fragment = if rng.index(6) == 0 { "#frag" } else { "" };
        let port_text = port.map(|p| format!(":{p}")).unwrap_or_default();
        let text = format!("{scheme}://{userinfo}{host}{port_text}{path}{query}{fragment}");
        let is_loop = loopback_host_name(&host);
        let local_kind = matches!(kind, Kind::Ollama | Kind::LmStudio);
        let clean = userinfo.is_empty() && query.is_empty() && fragment.is_empty();
        let expected_ok = match scheme {
            "http" => clean && is_loop,
            "https" => clean && !(local_kind && !is_loop),
            _ => false,
        };
        let got = parse_endpoint(&text, kind);
        assert_eq!(got.is_ok(), expected_ok, "case {i} url={text} kind={kind:?}");
        if let Ok(endpoint) = got {
            assert_eq!(endpoint.https, scheme == "https", "case {i} url={text}");
            assert!(endpoint.https || is_loop, "case {i} plain http must be loopback: {text}");
            if local_kind {
                assert!(is_loop, "case {i} local kind must stay loopback: {text}");
            }
            assert!(!endpoint.host.contains('[') && !endpoint.host.contains(']'), "case {i} host={}", endpoint.host);
            assert!(!endpoint.base_path.ends_with('/'), "case {i} base_path={}", endpoint.base_path);
            assert!(endpoint.port > 0, "case {i}");
        }
    }
}

#[test]
fn prop_ai_provider_pick_loopback_requires_all_answers_loopback() {
    use crate::ai_provider::pick_loopback;

    let mut rng = Rng::new(SEED ^ 0x108);
    for _ in 0..CASES {
        let count = rng.index(6);
        let mut addrs: Vec<IpAddr> = Vec::new();
        for _ in 0..count {
            let ip: IpAddr = match rng.index(7) {
                0 => "127.0.0.1".parse().unwrap(),
                1 => format!("127.{}.{}.{}", rng.below(255), rng.below(255), rng.below(255)).parse().unwrap(),
                2 => "::1".parse().unwrap(),
                3 => format!("10.{}.{}.{}", rng.below(255), rng.below(255), rng.below(255)).parse().unwrap(),
                4 => format!("192.168.{}.{}", rng.below(255), rng.below(255)).parse().unwrap(),
                5 => format!("2001:db8::{:x}", rng.below(0xffff)).parse().unwrap(),
                _ => "8.8.8.8".parse().unwrap(),
            };
            addrs.push(ip);
        }
        let all_loopback = !addrs.is_empty() && addrs.iter().all(|ip| ip.is_loopback());
        let expected = if all_loopback {
            Some(addrs.iter().find(|ip| ip.is_ipv4()).copied().unwrap_or(addrs[0]))
        } else {
            None
        };
        let got = pick_loopback(&addrs);
        assert_eq!(got, expected, "addrs={addrs:?}");
        if let Some(ip) = got {
            assert!(ip.is_loopback());
            if addrs.iter().any(|a| a.is_ipv4()) {
                assert!(ip.is_ipv4(), "IPv4 is preferred when present");
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Bug 45fc958: invisible characters written out in the agent eval box.
// ---------------------------------------------------------------------------

#[test]
fn prop_agent_eval_question_writes_out_invisible_characters() {
    use crate::agent::guard::eval_question;

    const BAD: &[char] = &[
        '\u{0001}', '\u{0007}', '\u{001b}', '\u{007f}', '\u{00ad}', '\u{034f}', '\u{061c}', '\u{115f}', '\u{1160}',
        '\u{180e}', '\u{200b}', '\u{200c}', '\u{200d}', '\u{200e}', '\u{200f}', '\u{202a}', '\u{202e}', '\u{2060}',
        '\u{2062}', '\u{2064}', '\u{2066}', '\u{2069}', '\u{2800}', '\u{3164}', '\u{fe0f}', '\u{feff}', '\u{ffa0}',
        '\u{e0041}',
    ];
    const ALNUM: &[char] = &['a', 'k', 'q', 'x', 'z', '0', '3', '7', '9'];
    let mut rng = Rng::new(SEED ^ 0x109);
    for case in 0..CASES {
        let mut js = String::new();
        let mut hidden = Vec::new();
        let mut plain = Vec::new();
        for _ in 0..1 + rng.index(5) {
            if rng.index(2) == 0 {
                let c = *rng.pick(BAD);
                if !c.is_whitespace() {
                    js.push(c);
                    hidden.push(c);
                }
            } else {
                let token: String = (0..3).map(|_| *rng.pick(ALNUM)).collect();
                js.push_str(&token);
                plain.push(token);
            }
        }
        let out = eval_question("a.example", &js);
        for c in hidden {
            assert!(!out.contains(c), "case {case} raw U+{:X} leaked: {js:?}", c as u32);
            assert!(out.contains(&format!("\\u{{{:x}}}", c as u32)), "case {case} U+{:X} not written out", c as u32);
        }
        for token in plain {
            assert!(out.contains(&token), "case {case} plain token {token} lost");
        }
    }
}

#[test]
fn prop_agent_clean_title_strips_controls_and_is_idempotent() {
    use crate::agent::guard::clean_title;

    const BAD: &[char] = &['\u{0000}', '\u{0007}', '\u{001b}', '\u{007f}', '\u{200e}', '\u{202e}', '\u{2066}', '\u{2069}'];
    let mut rng = Rng::new(SEED ^ 0x10a);
    for _ in 0..CASES {
        let mut title = String::new();
        for _ in 0..rng.index(40) + 1 {
            match rng.index(4) {
                0 => title.push(*rng.pick(BAD)),
                1 => title.push(*rng.pick(&['a', 'Z', '9', ' ', '.'])),
                2 => title.push(*rng.pick(&['\u{e1}', '\u{1F600}', '\u{202e}'])),
                _ => title.push_str(&"x".repeat(rng.index(30) + 1)),
            }
        }
        let once = clean_title(&title);
        assert!(once.chars().count() <= 200, "title too long");
        assert!(once.chars().all(|c| !c.is_control()), "control leaked in {once:?}");
        assert!(!once.chars().any(|c| matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')));
        assert_eq!(once.trim(), once, "must be trimmed");
        assert_eq!(clean_title(&once), once, "must be idempotent");
    }
}

// ---------------------------------------------------------------------------
// Bugs 24d20e7 and 5343d89: clear-on-close history takes session, rules and agent logs.
// ---------------------------------------------------------------------------

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("godri-prop-clear-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn prop_clear_on_close_erases_exactly_the_planned_files_and_copies() {
    use crate::clear_on_close::{erase_files_in, Plan};

    const HISTORY: &[&str] = &[
        "history.json",
        "feed-items.json",
        "site-reuse.json",
        "session.json",
        "engine-rules.json",
        "agent.log",
        "agent.log.1",
        "obscura-audit.log",
        "obscura-audit.log.1",
    ];
    const PERMISSIONS: &[&str] = &["permissions.json"];
    const KEPT: &[&str] = &[
        "feeds.json",
        "bookmarks.json",
        "notes.json",
        "reading.json",
        "sessions.json",
        "tilelayouts.json",
        "webpanels.json",
        "site_prefs.json",
        "groups.json",
        "settings.json",
    ];
    const SUFFIXES: &[&str] = &["", ".corrupt", ".tmp"];

    let mut rng = Rng::new(SEED ^ 0x10b);
    for case in 0..CASES {
        let plan = Plan { cookies: rng.bool(), cache: rng.bool(), history: rng.bool(), site_data: rng.bool(), permissions: rng.bool() };
        let dir = TempDir::new(&case.to_string());
        let mut written: Vec<(String, bool)> = Vec::new();
        for base in HISTORY.iter().chain(PERMISSIONS).chain(KEPT) {
            for suffix in SUFFIXES {
                if rng.index(4) == 0 {
                    continue;
                }
                let name = format!("{base}{suffix}");
                std::fs::write(dir.path().join(&name), b"https://secret.example/").unwrap();
                let gone = (plan.history && HISTORY.contains(base)) || (plan.permissions && PERMISSIONS.contains(base));
                written.push((name, gone));
            }
        }
        let ok = erase_files_in(dir.path(), &plan);
        assert!(ok, "case {case} plan={plan:?} should erase every planned file");
        for (name, gone) in &written {
            let exists = dir.path().join(name).exists();
            assert_eq!(!exists, *gone, "case {case} plan={plan:?} file={name}");
        }
    }
}

// ---------------------------------------------------------------------------
// Bug 0464ef4: IPC accepts messages from the embedded UI origin only.
// ---------------------------------------------------------------------------

#[test]
fn prop_ipc_ui_origin_gate_accepts_only_tandem_localhost_http() {
    use crate::protocol::ui_origin_ok;
    use wry::http::Uri;

    const SCHEMES: &[&str] = &["http", "https", "ftp", "ws", "tandem"];
    const GOOD_HOSTS: &[&str] = &["tandem.localhost", "TANDEM.LOCALHOST", "Tandem.LocalHost"];
    const BAD_HOSTS: &[&str] = &[
        "tandem.localhost.evil.com",
        "evil.tandem.localhost",
        "tandem.localhost.",
        "tandem.localhostx",
        "xtandem.localhost",
        "evil.com",
        "localhost",
    ];
    const PATHS: &[&str] = &["", "/", "/index.html", "/css/app.css?x=1"];
    let mut rng = Rng::new(SEED ^ 0x10c);
    for case in 0..CASES {
        let scheme = *rng.pick(SCHEMES);
        let host = if rng.bool() {
            (*rng.pick(GOOD_HOSTS)).to_string()
        } else {
            match rng.index(4) {
                0 => format!("host{}.example.com", rng.below(10_000)),
                1 => format!("tandem.localhost{}", rng.index(9) + 1),
                _ => (*rng.pick(BAD_HOSTS)).to_string(),
            }
        };
        let userinfo = if rng.index(6) == 0 {
            if rng.bool() { "user@" } else { "user:pass@" }
        } else {
            ""
        };
        let port = match rng.index(4) {
            0 => Some(80u16),
            1 => Some(443),
            2 => Some(8080),
            3 => Some((rng.below(60_000) + 1) as u16),
            _ => None,
        };
        let path = *rng.pick(PATHS);
        let port_text = port.map(|p| format!(":{p}")).unwrap_or_default();
        let text = format!("{scheme}://{userinfo}{host}{port_text}{path}");
        let uri: Uri = text.parse().unwrap_or_else(|_| panic!("case {case} invalid URI {text}"));
        let expected = scheme == "http"
            && userinfo.is_empty()
            && host.eq_ignore_ascii_case("tandem.localhost")
            && matches!(port, None | Some(80));
        assert_eq!(ui_origin_ok(&uri), expected, "case {case} uri={text}");
    }
}

// ---------------------------------------------------------------------------
// Bug c16fb15: scrub keeps only the three provider fields and drops keys.
// ---------------------------------------------------------------------------

#[test]
fn prop_ai_provider_scrub_keeps_only_allowlisted_fields() {
    use crate::ai_provider::scrub;
    use serde_json::{json, Map, Value};

    const ALLOWED: &[&str] = &["kind", "baseUrl", "model"];
    const EXTRA: &[&str] = &["apiKey", "Authorization", "token", "secret", "nested"];
    let mut rng = Rng::new(SEED ^ 0x10d);
    for case in 0..CASES {
        let mut settings = Map::new();
        settings.insert("theme".to_string(), json!("dark"));
        let mode = rng.index(4);
        if mode == 0 {
            // no aiProvider block at all
        } else if mode == 1 {
            settings.insert("aiProvider".to_string(), json!(format!("sk-secret-{case}")));
        } else {
            let mut block = Map::new();
            for field in ALLOWED.iter().chain(EXTRA) {
                if rng.index(3) != 0 {
                    block.insert((*field).to_string(), json!(format!("{field}-value-{case}")));
                }
            }
            settings.insert("aiProvider".to_string(), Value::Object(block));
        }
        let mut value = Value::Object(settings.clone());
        scrub(&mut value);
        assert_eq!(value.get("theme"), Some(&json!("dark")), "unrelated setting must survive");
        if !settings.contains_key("aiProvider") {
            assert!(value.get("aiProvider").is_none());
        } else if !settings.get("aiProvider").is_some_and(Value::is_object) {
            assert!(value.get("aiProvider").is_none(), "non-object aiProvider removed");
        } else {
            let before = settings.get("aiProvider").unwrap().as_object().unwrap();
            let after = value["aiProvider"].as_object().unwrap();
            let keys: BTreeSet<&str> = after.keys().map(String::as_str).collect();
            assert!(keys.iter().all(|k| ALLOWED.contains(k)), "case {case} keys={keys:?}");
            for field in ALLOWED {
                assert_eq!(after.get(*field), before.get(*field), "case {case} field {field}");
            }
            assert!(!value.to_string().contains("sk-secret"), "case {case}");
        }
    }
}
