//! Destination checks for code that fetches URLs on behalf of untrusted input.
//! One place decides which addresses are public.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

fn public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || ip.is_multicast()
        || ip.is_documentation()
        || a == 0
        || (a == 100 && (64..128).contains(&b)) // CGNAT 100.64.0.0/10
        || (a == 192 && b == 0 && c == 0) // IETF protocol assignments
        || (a == 192 && b == 88 && c == 99) // 6to4 relay anycast
        || (a == 198 && (18..20).contains(&b)) // benchmarking
        || a >= 240) // reserved
}

fn v4_from_segments(hi: u16, lo: u16) -> Ipv4Addr {
    let [a, b] = hi.to_be_bytes();
    let [c, d] = lo.to_be_bytes();
    Ipv4Addr::new(a, b, c, d)
}

fn public_v6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return public_v4(v4);
    }
    let s = ip.segments();
    let first = s[0];
    if ip.is_loopback() || ip.is_unspecified() || ip.is_multicast() {
        return false;
    }
    if (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80 || (first & 0xffc0) == 0xfec0 {
        return false; // ULA, link-local, deprecated site-local
    }
    if first == 0x2001 && (s[1] == 0x0db8 || (s[1] == 0x0002 && s[2] == 0x0000)) {
        return false; // documentation (2001:db8::/32) and benchmarking (2001:2::/48)
    }
    if (first & 0xfff0) == 0x3ff0 {
        return false; // documentation (3fff::/20, RFC 9637)
    }
    if first == 0x2001 && s[1] == 0x0000 {
        return false; // Teredo tunnels, the v4 inside is obfuscated
    }
    if first == 0x0064 && s[1] == 0xff9b {
        // NAT64: the well-known prefix embeds a v4; the local-use prefix is not public.
        return s[2..6] == [0, 0, 0, 0] && public_v4(v4_from_segments(s[6], s[7]));
    }
    if first == 0x2002 {
        return public_v4(v4_from_segments(s[1], s[2])); // 6to4
    }
    if s[..4] == [0, 0, 0, 0] && s[4] == 0xffff {
        return false; // IPv4-translated ::ffff:0:a.b.c.d
    }
    if first == 0x0100 && s[1..4] == [0, 0, 0] {
        return false; // discard-only 100::/64
    }
    if s[..6] == [0, 0, 0, 0, 0, 0] {
        return false; // IPv4-compatible (deprecated) and the rest of ::/96
    }
    true
}

/// True only for addresses that are routable on the public internet.
pub fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => public_v4(v4),
        IpAddr::V6(v6) => public_v6(v6),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    #[test]
    fn non_public_addresses_are_refused() {
        for text in [
            "127.0.0.1", "127.1.2.3", "10.0.0.1", "172.16.0.1", "172.31.255.255", "192.168.1.1", "169.254.169.254",
            "100.64.0.1", "100.127.255.255", "0.0.0.0", "0.1.2.3", "224.0.0.1", "239.255.255.250", "255.255.255.255",
            "192.0.2.1", "198.51.100.7", "203.0.113.9", "192.0.0.8", "198.18.0.1", "240.0.0.1",
            "::1", "::", "fe80::1", "fc00::1", "fd12:3456::1", "fec0::1", "ff02::1", "2001:db8::1", "2001::1",
            "::ffff:10.0.0.1", "::ffff:127.0.0.1", "::10.0.0.1", "64:ff9b::7f00:1", "64:ff9b::a00:1",
            "64:ff9b:1::1", "::ffff:0:a00:1", "100::1", "2002:7f00:1::", "2002:a00:1::", "2002:c0a8:101::",
            "2001:2::1", "2001:2:0:ffff::1", "3fff::1", "3fff:0fff:ffff::1",
        ] {
            assert!(!is_public_ip(ip(text)), "{text} must be refused");
        }
    }

    #[test]
    fn public_addresses_are_accepted() {
        for text in [
            "8.8.8.8", "93.184.216.34", "172.32.0.1", "100.128.0.1", "2606:4700:4700::1111", "::ffff:8.8.8.8",
            "64:ff9b::808:808", "2002:808:808::1",
        ] {
            assert!(is_public_ip(ip(text)), "{text} must be accepted");
        }
    }
}
