//! Minimal deterministic property-testing and adversarial fuzzing harness in pure stdlib.
//! Uses SplitMix64 with fixed seeds so every run is 100% reproducible without external crates.

#![allow(dead_code)]

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Deterministic 64-bit PRNG (SplitMix64).
#[derive(Clone, Debug)]
pub struct Rng {
    state: u64,
}

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    pub fn next_u32(&mut self) -> u32 {
        (self.next_u64() >> 32) as u32
    }

    pub fn next_u16(&mut self) -> u16 {
        (self.next_u64() >> 48) as u16
    }

    pub fn next_u8(&mut self) -> u8 {
        (self.next_u64() >> 56) as u8
    }

    pub fn gen_bool(&mut self) -> bool {
        (self.next_u64() & 1) == 1
    }

    pub fn gen_range(&mut self, upper: usize) -> usize {
        if upper <= 1 {
            return 0;
        }
        (self.next_u64() % (upper as u64)) as usize
    }

    pub fn gen_range_u64(&mut self, lo: u64, hi_inclusive: u64) -> u64 {
        if hi_inclusive <= lo {
            return lo;
        }
        match (hi_inclusive - lo).checked_add(1) {
            Some(span) => lo + (self.next_u64() % span),
            None => self.next_u64(),
        }
    }

    pub fn choose<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.gen_range(items.len())]
    }

    pub fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            let j = self.gen_range(i + 1);
            items.swap(i, j);
        }
    }

    /// Generates an arbitrary ASCII string of length up to `max_len`, mixing
    /// alphanumeric, punctuation, whitespace and control characters.
    pub fn gen_adversarial_str(&mut self, max_len: usize) -> String {
        const CORPUS: &[u8] =
            b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789.-_:/?#[]@!$&'()*+,;=%\"'\\ \t\r\n\0";
        let len = self.gen_range(max_len + 1);
        let mut out = String::with_capacity(len);
        for _ in 0..len {
            if self.gen_range(16) == 0 {
                let extra = *self.choose(&['\u{00e3}', '\u{00e9}', '\u{00f1}', '\u{0303}', '\u{202e}', '\u{043e}', '\u{200b}', '\u{feff}']);
                out.push(extra);
            } else {
                out.push(*self.choose(CORPUS) as char);
            }
        }
        out
    }

    /// Generates a valid-looking lowercase DNS label (`1..=12` chars).
    pub fn gen_label(&mut self) -> String {
        const CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
        let len = 1 + self.gen_range(12);
        let mut s = String::with_capacity(len);
        for i in 0..len {
            if i > 0 && i + 1 < len && self.gen_range(8) == 0 {
                s.push('-');
            } else {
                s.push(*self.choose(CHARS) as char);
            }
        }
        s
    }

    /// Generates a multi-label domain name with a random TLD (including PSL suffixes).
    pub fn gen_public_domain(&mut self) -> String {
        const TLDS: &[&str] = &["com", "org", "net", "edu", "com.br", "co.uk", "github.io", "pages.dev", "example", "ne.jp"];
        let sub_count = self.gen_range(3);
        let mut parts: Vec<String> = (0..=sub_count).map(|_| self.gen_label()).collect();
        parts.push((*self.choose(TLDS)).to_string());
        parts.join(".")
    }

    /// Generates an arbitrary IPv4 address, biased toward boundary/reserved/private ranges.
    pub fn gen_ipv4(&mut self) -> Ipv4Addr {
        match self.gen_range(12) {
            0 => Ipv4Addr::new(127, self.next_u8(), self.next_u8(), self.next_u8()),
            1 => Ipv4Addr::new(10, self.next_u8(), self.next_u8(), self.next_u8()),
            2 => Ipv4Addr::new(172, 16 + (self.next_u8() % 16), self.next_u8(), self.next_u8()),
            3 => Ipv4Addr::new(192, 168, self.next_u8(), self.next_u8()),
            4 => Ipv4Addr::new(169, 254, self.next_u8(), self.next_u8()),
            5 => Ipv4Addr::new(100, 64 + (self.next_u8() % 64), self.next_u8(), self.next_u8()),
            6 => Ipv4Addr::new(0, self.next_u8(), self.next_u8(), self.next_u8()),
            7 => Ipv4Addr::new(198, 18 + (self.next_u8() % 2), self.next_u8(), self.next_u8()),
            8 => Ipv4Addr::new(224 + (self.next_u8() % 32), self.next_u8(), self.next_u8(), self.next_u8()),
            _ => Ipv4Addr::from(self.next_u32()),
        }
    }

    /// Generates an arbitrary IPv6 address, biased toward mapped/NAT64/6to4/ULA/link-local/special prefixes.
    pub fn gen_ipv6(&mut self) -> Ipv6Addr {
        match self.gen_range(12) {
            0 => Ipv6Addr::LOCALHOST,
            1 => Ipv6Addr::UNSPECIFIED,
            2 => {
                let [a, b, c, d] = self.gen_ipv4().octets();
                Ipv6Addr::new(0, 0, 0, 0, 0, 0xffff, u16::from_be_bytes([a, b]), u16::from_be_bytes([c, d]))
            }
            3 => {
                let [a, b, c, d] = self.gen_ipv4().octets();
                Ipv6Addr::new(0x0064, 0xff9b, 0, 0, 0, 0, u16::from_be_bytes([a, b]), u16::from_be_bytes([c, d]))
            }
            4 => {
                let [a, b, c, d] = self.gen_ipv4().octets();
                Ipv6Addr::new(0x2002, u16::from_be_bytes([a, b]), u16::from_be_bytes([c, d]), self.next_u16(), self.next_u16(), self.next_u16(), self.next_u16(), self.next_u16())
            }
            5 => Ipv6Addr::new(0xfc00 | (self.next_u16() & 0x01ff), self.next_u16(), self.next_u16(), self.next_u16(), self.next_u16(), self.next_u16(), self.next_u16(), self.next_u16()),
            6 => Ipv6Addr::new(0xfe80 | (self.next_u16() & 0x003f), self.next_u16(), self.next_u16(), self.next_u16(), self.next_u16(), self.next_u16(), self.next_u16(), self.next_u16()),
            7 => Ipv6Addr::new(0x2001, 0x0db8, self.next_u16(), self.next_u16(), self.next_u16(), self.next_u16(), self.next_u16(), self.next_u16()),
            8 => Ipv6Addr::new(0x2001, 0x0000, self.next_u16(), self.next_u16(), self.next_u16(), self.next_u16(), self.next_u16(), self.next_u16()),
            9 => Ipv6Addr::new(0xff00 | (self.next_u16() & 0x00ff), self.next_u16(), self.next_u16(), self.next_u16(), self.next_u16(), self.next_u16(), self.next_u16(), self.next_u16()),
            _ => Ipv6Addr::from([
                self.next_u16(), self.next_u16(), self.next_u16(), self.next_u16(),
                self.next_u16(), self.next_u16(), self.next_u16(), self.next_u16(),
            ]),
        }
    }

    pub fn gen_ip(&mut self) -> IpAddr {
        if self.gen_bool() {
            IpAddr::V4(self.gen_ipv4())
        } else {
            IpAddr::V6(self.gen_ipv6())
        }
    }
}

/// Runs `cases` iterations of `prop`, starting from `seed`.
pub fn check(name: &str, seed: u64, cases: usize, mut prop: impl FnMut(&mut Rng) -> Result<(), String>) {
    let mut rng = Rng::new(seed);
    for case in 0..cases {
        let case_seed = rng.next_u64();
        let mut case_rng = Rng::new(case_seed);
        if let Err(msg) = prop(&mut case_rng) {
            panic!("property '{name}' failed at case {case}/{cases} (seed={seed:#x}, case_seed={case_seed:#x}): {msg}");
        }
    }
}

/// Runs `cases` iterations of `gen` + `pred`, shrinking a failing `String` counterexample
/// to a minimal failing substring before panicking.
pub fn check_string(
    name: &str,
    seed: u64,
    cases: usize,
    mut gen: impl FnMut(&mut Rng) -> String,
    mut pred: impl FnMut(&str) -> Result<(), String>,
) {
    let mut rng = Rng::new(seed);
    for case in 0..cases {
        let input = gen(&mut rng);
        if let Err(err) = pred(&input) {
            let minimal = shrink_string(&input, |cand| pred(cand).is_err());
            let final_err = pred(&minimal).err().unwrap_or(err);
            panic!(
                "property '{name}' failed at case {case}/{cases} (seed={seed:#x}):\n  original={input:?}\n  minimal ={minimal:?}\n  reason  ={final_err}"
            );
        }
    }
}

/// Greedy delta-debugging shrinker for strings: halves chunks, then drops single chars.
pub fn shrink_string(input: &str, mut fails: impl FnMut(&str) -> bool) -> String {
    let mut chars: Vec<char> = input.chars().collect();
    let mut chunk = chars.len() / 2;
    while chunk > 0 {
        let mut i = 0;
        while i < chars.len() && chars.len() > 1 {
            let end = (i + chunk).min(chars.len());
            let cand: String = chars[..i].iter().chain(&chars[end..]).collect();
            if fails(&cand) {
                chars = cand.chars().collect();
            } else {
                i += chunk;
            }
        }
        chunk /= 2;
    }
    // Final single-char pass.
    let mut i = 0;
    while i < chars.len() {
        let cand: String = chars[..i].iter().chain(&chars[i + 1..]).collect();
        if fails(&cand) {
            chars = cand.chars().collect();
        } else {
            i += 1;
        }
    }
    chars.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splitmix64_is_deterministic() {
        let mut a = Rng::new(0xdead_beef);
        let mut b = Rng::new(0xdead_beef);
        for _ in 0..100 {
            assert_eq!(a.next_u64(), b.next_u64());
        }
    }

    #[test]
    fn shrink_string_reduces_to_minimal_trigger() {
        let input = "aaaaabbbbbMATCHcccccddddd";
        let min = shrink_string(input, |s| s.contains("MATCH"));
        assert_eq!(min, "MATCH");
    }

    #[test]
    fn check_passes_valid_property() {
        check("xor_involution", 1, 200, |rng| {
            let x = rng.next_u64();
            let k = rng.next_u64();
            if ((x ^ k) ^ k) == x { Ok(()) } else { Err("not involutive".into()) }
        });
    }
}
