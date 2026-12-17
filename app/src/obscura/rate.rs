//! Speed limit per site. The research agent spaces its requests to one site, so a bulk task
//! never hammers somebody else's server. Sites are counted by registrable domain: `a.example.com`
//! and `b.example.com` share one budget, so a subdomain cannot be used to dodge the limit.

use std::collections::HashMap;
use std::time::{Duration, Instant};

/// The least time between two requests to the same site.
pub const MIN_GAP: Duration = Duration::from_secs(3);

/// The budget key of `host`: its registrable domain, or the host itself (an IP, or a name
/// the public suffix list does not know).
pub fn site_key(host: &str) -> String {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host.parse::<std::net::IpAddr>().is_ok() || host.starts_with('[') {
        return host;
    }
    psl::domain(host.as_bytes()).and_then(|d| std::str::from_utf8(d.as_bytes()).ok().map(str::to_string)).unwrap_or(host)
}

pub struct DomainLimiter {
    gap: Duration,
    next_free: HashMap<String, Instant>,
}

impl DomainLimiter {
    pub fn new(gap: Duration) -> Self {
        Self { gap, next_free: HashMap::new() }
    }

    /// How long to wait before a request to `host` made at `now`. The request is booked: the
    /// next one for the same site is due `gap` after this one actually goes out.
    pub fn book(&mut self, host: &str, now: Instant) -> Duration {
        let key = site_key(host);
        let due = self.next_free.get(&key).copied().filter(|t| *t > now);
        let wait = due.map_or(Duration::ZERO, |t| t - now);
        self.next_free.insert(key, now + wait + self.gap);
        wait
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subdomains_share_one_budget() {
        assert_eq!(site_key("a.example.com"), "example.com");
        assert_eq!(site_key("EXAMPLE.com."), "example.com");
        assert_eq!(site_key("b.example.co.uk"), "example.co.uk");
        assert_eq!(site_key("93.184.216.34"), "93.184.216.34");
    }

    #[test]
    fn the_first_request_is_free_and_the_next_waits_the_gap() {
        let mut limiter = DomainLimiter::new(Duration::from_secs(3));
        let t0 = Instant::now();
        assert_eq!(limiter.book("example.com", t0), Duration::ZERO);
        assert_eq!(limiter.book("www.example.com", t0), Duration::from_secs(3));
        assert_eq!(limiter.book("example.com", t0), Duration::from_secs(6), "bookings queue up");
    }

    #[test]
    fn other_sites_are_not_slowed_and_time_passing_pays_the_debt() {
        let mut limiter = DomainLimiter::new(Duration::from_secs(3));
        let t0 = Instant::now();
        limiter.book("example.com", t0);
        assert_eq!(limiter.book("other.org", t0), Duration::ZERO);
        assert_eq!(limiter.book("example.com", t0 + Duration::from_secs(5)), Duration::ZERO);
        assert_eq!(limiter.book("example.com", t0 + Duration::from_secs(6)), Duration::from_secs(2));
    }

    #[test]
    fn prop_domain_limiter_spaces_subdomains_by_registrable_domain() {
        crate::proptest::check("obscura_rate_limiter", 0x119_0011, 300, |rng| {
            let gap = Duration::from_secs(3);
            let mut limiter = DomainLimiter::new(gap);
            let t0 = Instant::now();
            let base = rng.gen_public_domain();
            let sub_a = format!("{}.{base}", rng.gen_label());
            let sub_b = format!("{}.{base}.", rng.gen_label()).to_ascii_uppercase();
            if site_key(&sub_a) != site_key(&sub_b) {
                return Err(format!("site_key diverged for {sub_a} vs {sub_b}"));
            }
            let w1 = limiter.book(&sub_a, t0);
            let delta = Duration::from_millis(rng.gen_range_u64(0, 2999));
            let w2 = limiter.book(&sub_b, t0 + delta);
            if w1 != Duration::ZERO {
                return Err("first booking must have zero wait".into());
            }
            if delta + w2 < gap {
                return Err(format!("second booking waited too little: delta={delta:?}, wait={w2:?}"));
            }
            Ok(())
        });
    }
}
