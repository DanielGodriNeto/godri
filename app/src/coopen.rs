//! Co-open signal for tab grouping: tracks host pairs opened within a 10-minute window.

use std::collections::HashMap;

pub const WINDOW_SECS: u64 = 600;
pub const MAX_PAIRS: usize = 5000;
const DECAY_THRESHOLD: f64 = 0.01;

#[derive(Debug, Default)]
pub struct CoOpenMatrix {
    pairs: HashMap<(String, String), f64>,
    recent: Vec<(String, u64)>,
}

impl CoOpenMatrix {
    pub fn new() -> Self {
        Self::default()
    }

    fn canonical_pair(a: &str, b: &str) -> Option<(String, String)> {
        let a = a.trim().to_ascii_lowercase();
        let b = b.trim().to_ascii_lowercase();
        if a.is_empty() || b.is_empty() || a == b {
            return None;
        }
        if a < b {
            Some((a, b))
        } else {
            Some((b, a))
        }
    }

    /// Records a host open at `now_secs`. Private tabs are never recorded.
    pub fn record(&mut self, host: &str, now_secs: u64, private: bool) {
        if private {
            return;
        }
        let norm = host.trim().to_ascii_lowercase();
        if norm.is_empty() {
            return;
        }
        let cutoff = now_secs.saturating_sub(WINDOW_SECS);
        self.recent.retain(|(_, ts)| *ts >= cutoff);

        for (other, _) in &self.recent {
            if let Some(pair) = Self::canonical_pair(&norm, other) {
                if self.pairs.len() < MAX_PAIRS || self.pairs.contains_key(&pair) {
                    *self.pairs.entry(pair).or_insert(0.0) += 1.0;
                }
            }
        }
        self.recent.push((norm, now_secs));
    }

    /// Returns the co-open weight between two hosts.
    pub fn score(&self, a: &str, b: &str) -> f64 {
        Self::canonical_pair(a, b)
            .and_then(|pair| self.pairs.get(&pair).copied())
            .unwrap_or(0.0)
    }

    /// Decays all pair weights by `factor` (e.g. 0.9) and prunes negligible entries.
    pub fn decay(&mut self, factor: f64) {
        let factor = factor.clamp(0.0, 1.0);
        self.pairs.retain(|_, w| {
            *w *= factor;
            *w >= DECAY_THRESHOLD
        });
    }

    pub fn len(&self) -> usize {
        self.pairs.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_pairs_within_window_and_ignores_outside() {
        let mut m = CoOpenMatrix::new();
        m.record("github.com", 100, false);
        m.record("docs.rs", 200, false);
        m.record("crates.io", 900, false); // 900 - 200 = 700 > 600

        assert_eq!(m.score("github.com", "docs.rs"), 1.0);
        assert_eq!(m.score("docs.rs", "github.com"), 1.0);
        assert_eq!(m.score("docs.rs", "crates.io"), 0.0);
    }

    #[test]
    fn ignores_private_tabs() {
        let mut m = CoOpenMatrix::new();
        m.record("github.com", 100, false);
        m.record("secret.example", 110, true);
        assert_eq!(m.score("github.com", "secret.example"), 0.0);
        assert_eq!(m.len(), 0);
    }

    #[test]
    fn enforces_max_pairs_and_decay() {
        let mut m = CoOpenMatrix::new();
        m.record("anchor.example", 1000, false);
        for i in 0..(MAX_PAIRS + 50) {
            m.record(&format!("h{i}.example"), 1000, false);
        }
        assert_eq!(m.len(), MAX_PAIRS);

        m.decay(0.5);
        assert_eq!(m.score("anchor.example", "h0.example"), 0.5);
        m.decay(0.01);
        assert_eq!(m.len(), 0);
    }
}
