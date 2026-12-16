//! Deterministic property tests for net_guard, URL normalization, IPC gate, proxy and pipe caps (#119).

use std::io::Cursor;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::{Duration, Instant};

use crate::agent::pipe::{idle_expired, read_line_capped, Conn, Line, MAX_REQUEST};
use crate::agent::proto::{parse_envelope, Cmd};
use crate::agent::rules::{allows_navigation, is_blocked_url};
use crate::agent::token;
use crate::feeds;
use crate::https_only;
use crate::ipc_gate;
use crate::net_guard::{is_public_ip, resolve_public, FakeResolver, Refusal};
use crate::net_proxy::{NetProxy, Proxy};
use crate::proptest::{check, check_string};
use crate::protocol::ui_origin_ok;

fn ipv4_is_special_non_public(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || ip.is_multicast()
        || ip.is_documentation()
        || a == 0
        || (a == 100 && (64..128).contains(&b))
        || (a == 192 && b == 0 && c == 0)
        || (a == 192 && b == 88 && c == 99)
        || (a == 198 && (18..20).contains(&b))
        || a >= 240
}

#[test]
fn prop_net_guard_ipv4_and_ipv6_consistency() {
    check("net_guard_ip_invariants", 0x119_0001, 2000, |rng| {
        let v4 = rng.gen_ipv4();
        let expected_v4 = !ipv4_is_special_non_public(v4);
        if is_public_ip(IpAddr::V4(v4)) != expected_v4 {
            return Err(format!("is_public_ip({v4}) != {expected_v4}"));
        }

        // IPv4-mapped ::ffff:a.b.c.d must match IPv4 classification.
        let mapped = IpAddr::V6(v4.to_ipv6_mapped());
        if is_public_ip(mapped) != expected_v4 {
            return Err(format!("IPv4-mapped {mapped} disagreed with {v4}"));
        }

        // NAT64 well-known prefix 64:ff9b::/96 embeds IPv4 in last 32 bits.
        let [a, b, c, d] = v4.octets();
        let nat64 = Ipv6Addr::new(0x0064, 0xff9b, 0, 0, 0, 0, u16::from_be_bytes([a, b]), u16::from_be_bytes([c, d]));
        if is_public_ip(IpAddr::V6(nat64)) != expected_v4 {
            return Err(format!("NAT64 {nat64} disagreed with {v4}"));
        }

        // NAT64 local-use 64:ff9b:1::/48 is never public.
        let nat64_local = Ipv6Addr::new(0x0064, 0xff9b, 1, 0, 0, 0, u16::from_be_bytes([a, b]), u16::from_be_bytes([c, d]));
        if is_public_ip(IpAddr::V6(nat64_local)) {
            return Err(format!("NAT64 local-use {nat64_local} accepted"));
        }

        // 6to4 embeds IPv4 in segments 1..3.
        let six_to_four = Ipv6Addr::new(0x2002, u16::from_be_bytes([a, b]), u16::from_be_bytes([c, d]), 0, 0, 0, 0, 1);
        if is_public_ip(IpAddr::V6(six_to_four)) != expected_v4 {
            return Err(format!("6to4 {six_to_four} disagreed with {v4}"));
        }

        // IPv4-translated ::ffff:0:a.b.c.d and ::/96 must always be refused.
        let translated = Ipv6Addr::new(0, 0, 0, 0, 0xffff, 0, u16::from_be_bytes([a, b]), u16::from_be_bytes([c, d]));
        let compat = Ipv6Addr::new(0, 0, 0, 0, 0, 0, u16::from_be_bytes([a, b]), u16::from_be_bytes([c, d]));
        if is_public_ip(IpAddr::V6(translated)) || is_public_ip(IpAddr::V6(compat)) {
            return Err("IPv4-translated or ::/96 accepted".into());
        }

        // General IPv6 special ranges.
        let v6 = rng.gen_ipv6();
        let s = v6.segments();
        let is_bad_v6 = v6.is_loopback()
            || v6.is_unspecified()
            || v6.is_multicast()
            || (s[0] & 0xfe00) == 0xfc00
            || (s[0] & 0xffc0) == 0xfe80
            || (s[0] & 0xffc0) == 0xfec0
            || (s[0] == 0x2001 && (s[1] == 0x0db8 || (s[1] == 0x0002 && s[2] == 0) || s[1] == 0))
            || (s[0] & 0xfff0) == 0x3ff0
            || (s[0] == 0x0100 && s[1..4] == [0, 0, 0]);
        if is_bad_v6 && is_public_ip(IpAddr::V6(v6)) {
            return Err(format!("non-public IPv6 {v6} was accepted"));
        }
        Ok(())
    });
}

#[test]
fn prop_resolve_public_accepts_only_when_every_ip_is_public() {
    check("resolve_public_all_or_nothing", 0x119_0002, 500, |rng| {
        let count = rng.gen_range(6);
        let ips: Vec<IpAddr> = (0..count).map(|_| rng.gen_ip()).collect();
        let ip_strs: Vec<String> = ips.iter().map(|ip| ip.to_string()).collect();
        let ip_refs: Vec<&str> = ip_strs.iter().map(String::as_str).collect();

        let resolver = FakeResolver::default().with("target.example", &ip_refs);
        let res = resolve_public(&resolver, "target.example");
        let all_public = !ips.is_empty() && ips.iter().all(|ip| is_public_ip(*ip));

        match (res, all_public) {
            (Ok(got), true) if got == ips => Ok(()),
            (Err(Refusal::Unresolved(_)), false) if ips.is_empty() => Ok(()),
            (Err(Refusal::NotPublic(_)), false) if !ips.is_empty() => Ok(()),
            (other, _) => Err(format!("unexpected result {other:?} for ips {ips:?}")),
        }
    });
}

#[test]
fn prop_url_guards_refuse_ssrf_schemes_userinfo_and_local_hosts() {
    const TRICKY_HOSTS: &[&str] = &[
        "127.0.0.1", "127.1", "2130706433", "0x7f.0.0.1", "0177.0.0.1", "127.0.0.1.",
        "10.0.0.1", "172.16.0.1", "192.168.1.1", "192.168.1.1.", "169.254.169.254",
        "100.64.0.1", "0.0.0.0", "[::1]", "[::ffff:127.0.0.1]", "[::ffff:7f00:1]",
        "[fe80::1]", "[fd00::1]", "[64:ff9b::7f00:1]", "localhost", "LOCALHOST.",
        "app.localhost", "printer.local", "nas.lan", "db.internal", "router",
    ];
    const BAD_SCHEMES: &[&str] = &[
        "file:///C:/Windows/win.ini", "data:text/html,<script>1</script>", "javascript:alert(1)",
        "blob:https://example.com/1", "godri://settings", "tandem://settings",
        "edge://settings", "chrome://settings", "ftp://example.com/a", "vbscript:msgbox(1)",
    ];

    check("url_guards_ssrf_and_schemes", 0x119_0003, 500, |rng| {
        let host = *rng.choose(TRICKY_HOSTS);
        let scheme = if rng.gen_bool() { "http" } else { "https" };
        let userinfo = if rng.gen_bool() { "user:pass@" } else { "" };
        let port = match rng.gen_range(4) {
            0 => String::new(),
            1 => ":8080".to_string(),
            2 => ":0".to_string(),
            _ => format!(":{}", 1 + rng.gen_range(65535)),
        };
        let url = format!("{scheme}://{userinfo}{host}{port}/path?q=1#frag");

        if !is_blocked_url(&url) {
            return Err(format!("is_blocked_url missed {url}"));
        }
        if allows_navigation(&url) {
            return Err(format!("allows_navigation allowed {url}"));
        }
        let open_line = serde_json::json!({"token": "t", "cmd": "open", "args": {"url": url}}).to_string();
        if parse_envelope(&open_line).and_then(|e| e.into_cmd()).is_ok() {
            return Err(format!("proto::into_cmd accepted blocked open {url}"));
        }
        if feeds::check_url(&url).is_ok() {
            return Err(format!("feeds::check_url accepted blocked/non-https {url}"));
        }

        // Dangerous schemes must be refused by allows_navigation, proto, feeds, and https_only.
        let bad_scheme_url = *rng.choose(BAD_SCHEMES);
        if allows_navigation(bad_scheme_url) {
            return Err(format!("allows_navigation allowed bad scheme {bad_scheme_url}"));
        }
        let goto_line = serde_json::json!({"token": "t", "cmd": "goto", "args": {"id": 1, "url": bad_scheme_url}}).to_string();
        if parse_envelope(&goto_line).and_then(|e| e.into_cmd()).is_ok() {
            return Err(format!("proto accepted bad scheme {bad_scheme_url}"));
        }
        if feeds::check_url(bad_scheme_url).is_ok() || https_only::https_for(bad_scheme_url).is_some() {
            return Err(format!("feeds or https_only accepted {bad_scheme_url}"));
        }

        // Arbitrary fuzz input must never panic in any URL validator or parser.
        let fuzz = rng.gen_adversarial_str(120);
        let _ = is_blocked_url(&fuzz);
        let _ = allows_navigation(&fuzz);
        let _ = feeds::check_url(&fuzz);
        let _ = https_only::https_for(&fuzz);
        let _ = parse_envelope(&fuzz).and_then(|e| e.into_cmd());
        let _ = Cmd::Tabs {}.name();
        Ok(())
    });
}

#[test]
fn prop_ipc_gate_refuses_all_foreign_origins_and_ui_origin_is_strict() {
    const REAL_COMMANDS: &[&str] = &[
        r#"{"cmd":"ai_provider_set","kind":"ollama","model":"m"}"#,
        r#"{"cmd":"ai_key_set","kind":"openai","key":"sk-secret"}"#,
        r#"{"cmd":"settings_set","settings":{}}"#,
        r#"{"cmd":"obscura_stealth","on":true}"#,
        r#"{"cmd":"permission_answer","id":1,"allow":true}"#,
        r#"{"cmd":"ext_install","text":"x"}"#,
        r#"{"cmd":"window_close"}"#,
        r#"{"cmd":"agent_stop"}"#,
    ];

    check("ipc_gate_foreign_deny", 0x119_0004, 500, |rng| {
        let cmd = *rng.choose(REAL_COMMANDS);
        if ipc_gate::admit(cmd, false) {
            return Err(format!("foreign origin admitted real command {cmd}"));
        }
        if !ipc_gate::admit(cmd, true) {
            return Err(format!("UI origin refused real command {cmd}"));
        }

        // Arbitrary fuzz body from foreign origin must always be refused.
        let fuzz = rng.gen_adversarial_str(160);
        if ipc_gate::admit(&fuzz, false) {
            return Err(format!("foreign origin admitted fuzz body {fuzz:?}"));
        }

        // Only exact http://tandem.localhost[:80] without userinfo passes ui_origin_ok.
        let suffix = rng.gen_adversarial_str(24);
        for candidate in [
            format!("https://tandem.localhost/{suffix}"),
            format!("http://user@tandem.localhost/{suffix}"),
            format!("http://user%40tandem.localhost/{suffix}"),
            format!("http://tandem.localhost@evil.com/{suffix}"),
            format!("http://evil.tandem.localhost/{suffix}"),
            format!("http://tandem.localhost.evil/{suffix}"),
            format!("http://tandem.localhost:8080/{suffix}"),
            format!("http://tandem.localhost./{suffix}"),
            format!("tandem://localhost/{suffix}"),
        ] {
            if candidate.parse::<wry::http::Uri>().is_ok_and(|u| ui_origin_ok(&u)) {
                return Err(format!("ui_origin_ok accepted {candidate:?}"));
            }
        }
        Ok(())
    });
}

#[test]
fn prop_proxy_parse_never_emits_injectable_cli_arguments() {
    check_string(
        "proxy_parse_safety",
        0x119_0005,
        1000,
        |rng| {
            if rng.gen_bool() {
                let host = rng.gen_public_domain();
                let port = 1 + rng.gen_range(65535);
                if rng.gen_bool() {
                    format!("http://{host}:{port}")
                } else {
                    format!("{host}:{port}")
                }
            } else {
                rng.gen_adversarial_str(80)
            }
        },
        |raw| {
            if let Some(proxy) = Proxy::parse(raw) {
                let uri = proxy.uri();
                let win = proxy.winhttp_name();
                if !uri.starts_with("http://") || uri.contains('@') || uri.chars().any(|c| c.is_whitespace() || c.is_control()) {
                    return Err(format!("unsafe proxy uri {uri:?}"));
                }
                if win.chars().any(|c| !c.is_ascii_alphanumeric() && !matches!(c, '.' | '-' | ':')) {
                    return Err(format!("unsafe winhttp name {win:?}"));
                }
                if Proxy::parse(&uri).as_ref() != Some(&proxy) {
                    return Err(format!("Proxy::parse not idempotent on {uri:?}"));
                }
                let manual = NetProxy::Manual(proxy);
                if let Some(arg) = manual.chromium_arg() {
                    if arg.chars().any(|c| c.is_whitespace() || c.is_control() || c == '"' || c == '\'') {
                        return Err(format!("unsafe chromium arg {arg:?}"));
                    }
                }
                if manual.curl_args().len() != 2 {
                    return Err("manual curl_args must have 2 elements".into());
                }
            }
            Ok(())
        },
    );
}

#[test]
fn prop_pipe_caps_strikes_idle_and_token_ct_eq() {
    check("pipe_and_token_invariants", 0x119_0006, 400, |rng| {
        // Line cap invariant on random bytes (valid + invalid UTF-8, CR, LF).
        let cap = 16 + rng.gen_range(64);
        let len = rng.gen_range(cap * 2 + 4);
        let mut raw: Vec<u8> = (0..len)
            .map(|_| match rng.gen_range(20) {
                0 => b'\r',
                1 => 0xff,
                _ => b'a' + (rng.next_u8() % 26),
            })
            .collect();
        if rng.gen_bool() {
            raw.push(b'\n');
        }
        let line = read_line_capped(&mut Cursor::new(raw.clone()), cap).unwrap();
        let before_lf = raw.split(|b| *b == b'\n').next().unwrap_or(&[]);
        if before_lf.len() > cap {
            if line != Line::TooLong {
                return Err(format!("expected TooLong for len {} > cap {cap}, got {line:?}", before_lf.len()));
            }
        } else if before_lf.is_empty() && raw.first() != Some(&b'\n') {
            if line != Line::End {
                return Err(format!("expected End, got {line:?}"));
            }
        } else if matches!(line, Line::TooLong) && before_lf.len() < cap {
            return Err("unexpected TooLong for short line".into());
        }

        // Strike closes on 3rd strike, idle never expires while busy (u64::MAX).
        let mut conn = Conn::default();
        conn.strike();
        conn.strike();
        if conn.close {
            return Err("closed before 3rd strike".into());
        }
        conn.strike();
        if !conn.close {
            return Err("did not close on 3rd strike".into());
        }
        let now_ms = rng.next_u64();
        if idle_expired(u64::MAX, now_ms, Duration::from_secs(60)) {
            return Err("busy connection marked idle".into());
        }
        let _ = MAX_REQUEST;

        // Token constant-time comparison and well-formedness.
        let expected = rng.gen_adversarial_str(70);
        let offered = rng.gen_adversarial_str(70);
        if token::accepts(&expected, &offered) != (token::is_well_formed(&expected) && expected == offered) {
            return Err("token::accepts mismatch".into());
        }
        let valid_hex: String = (0..64).map(|_| *rng.choose(b"0123456789abcdef") as char).collect();
        if !token::accepts(&valid_hex, &valid_hex) {
            return Err("valid 64-hex token rejected".into());
        }
        if token::accepts(&valid_hex, &format!("{valid_hex}0")) {
            return Err("longer token accepted".into());
        }
        let _ = Instant::now();
        Ok(())
    });
}
