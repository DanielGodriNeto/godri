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

