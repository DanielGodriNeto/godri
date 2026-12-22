//! Local privacy report: blocked tracker requests counted per tracker host and day, kept for
//! 30 days and shown per week. Only aggregated host counters live here; no URLs, page titles
//! or visit log are stored.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// File in the Godri data folder.
pub const FILE: &str = "stats.json";
/// Days of history kept (today included).
pub const RETENTION_DAYS: i64 = 30;
/// Cap of distinct hosts per day, so the file stays small.
pub const MAX_HOSTS_PER_DAY: usize = 200;

pub fn today() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| (d.as_secs() / 86_400) as i64)
        .unwrap_or(0)
}

/// Monday-based week start of a Unix day number (1970-01-01 was a Thursday).
pub fn week_start(day: i64) -> i64 {
    day - (day + 3).rem_euclid(7)
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostCount {
    pub host: String,
    pub count: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WeekView {
    /// Unix day number of the Monday that starts the week.
    pub start_day: i64,
    pub total: u64,
    pub hosts: Vec<HostCount>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub total: u64,
    /// Newest week first.
    pub weeks: Vec<WeekView>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Stats {
    days: BTreeMap<i64, BTreeMap<String, u64>>,
    #[serde(skip)]
    dirty: bool,
}

impl Stats {
    pub fn record(&mut self, day: i64, host: &str) {
        let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
        if host.is_empty() || host.len() > 253 {
            return;
        }
        self.prune(day);
        let hosts = self.days.entry(day).or_default();
        if let Some(n) = hosts.get_mut(&host) {
            *n = n.saturating_add(1);
        } else if hosts.len() < MAX_HOSTS_PER_DAY {
            hosts.insert(host, 1);
        } else {
            return;
        }
        self.dirty = true;
    }

    /// Counts a blocked request by its tracker host unless it came from a private tab.
    pub fn record_block(&mut self, day: i64, url: &str, private: bool) -> bool {
        if private {
            return false;
        }
        let Some(host) = crate::blocker::host_of(url) else { return false };
        self.record(day, &host);
        true
    }

    /// Drops days older than the retention window.
    pub fn prune(&mut self, today: i64) {
        let cutoff = today.saturating_sub(RETENTION_DAYS - 1);
        let before = self.days.len();
        self.days.retain(|&day, _| day >= cutoff);
        if self.days.len() != before {
            self.dirty = true;
        }
    }

    pub fn clear(&mut self) {
        self.days.clear();
        self.dirty = true;
    }

    pub fn is_empty(&self) -> bool {
        self.days.is_empty()
    }

    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    pub fn weeks(&self, today: i64) -> Vec<WeekView> {
        let cutoff = today.saturating_sub(RETENTION_DAYS - 1);
        let mut by_week: BTreeMap<i64, BTreeMap<String, u64>> = BTreeMap::new();
        for (&day, hosts) in &self.days {
            if day < cutoff {
                continue;
            }
            let week = by_week.entry(week_start(day)).or_default();
            for (host, &count) in hosts {
                *week.entry(host.clone()).or_default() += count;
            }
        }
        let mut out: Vec<WeekView> = by_week
            .into_iter()
            .map(|(start_day, hosts)| {
                let total = hosts.values().copied().sum();
                let mut hosts: Vec<HostCount> = hosts.into_iter().map(|(host, count)| HostCount { host, count }).collect();
                hosts.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.host.cmp(&b.host)));
                WeekView { start_day, total, hosts }
            })
            .collect();
        out.reverse();
        out
    }

    pub fn report(&self, today: i64) -> Report {
        let weeks = self.weeks(today);
        let total = weeks.iter().map(|w| w.total).sum();
        Report { total, weeks }
    }
}

pub fn load_from(dir: &Path) -> Stats {
    crate::store::load_from(dir, FILE).unwrap_or_default()
}

pub fn save_to(dir: &Path, stats: &Stats) {
    crate::store::save_to(dir, FILE, stats);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counters_group_by_host_day_and_week() {
        let mut s = Stats::default();
        s.record(10, "track.example");
        s.record(10, "TRACK.example");
        s.record(11, "other.example");
        let r = s.report(11);
        assert_eq!(r.total, 3);
        assert_eq!(r.weeks.len(), 1);
        assert_eq!(r.weeks[0].start_day, week_start(10));
        assert_eq!(r.weeks[0].hosts.iter().find(|h| h.host == "track.example").unwrap().count, 2);
        assert_eq!(r.weeks[0].hosts.iter().find(|h| h.host == "other.example").unwrap().count, 1);
        // Sorted by count, highest first.
        assert_eq!(r.weeks[0].hosts[0].host, "track.example");
        // Two different weeks stay apart, newest first.
        s.record(20, "later.example");
        let r = s.report(20);
        assert_eq!(r.weeks.len(), 2);
        assert!(r.weeks[0].start_day > r.weeks[1].start_day);
    }

    #[test]
    fn retention_keeps_only_thirty_days() {
        let mut s = Stats::default();
        s.record(100, "old.example");
        s.record(101, "kept.example");
        s.prune(130);
        let r = s.report(130);
        assert_eq!(r.total, 1);
        assert_eq!(r.weeks[0].hosts[0].host, "kept.example");
        // Recording on a new day also prunes the past.
        s.record(131, "fresh.example");
        let r = s.report(131);
        assert!(!r.weeks.iter().flat_map(|w| &w.hosts).any(|h| h.host == "old.example"));
        assert!(!r.weeks.iter().flat_map(|w| &w.hosts).any(|h| h.host == "kept.example"));
        assert_eq!(r.total, 1);
    }

    #[test]
    fn private_tabs_and_bad_urls_do_not_count() {
        let mut s = Stats::default();
        assert!(!s.record_block(5, "https://track.example/a.js", true));
        assert!(s.is_empty());
        assert!(s.record_block(5, "https://track.example/a.js", false));
        assert_eq!(s.report(5).total, 1);
        assert!(!s.record_block(5, "godri://start", false));
        assert!(!s.record_block(5, "data:text/html,x", false));
        assert_eq!(s.report(5).total, 1);
    }

    #[test]
    fn clear_erases_everything_and_save_roundtrips() {
        let mut s = Stats::default();
        s.record(5, "track.example");
        assert!(s.take_dirty());
        assert!(!s.take_dirty());
        let dir = std::env::temp_dir().join(format!("godri-stats-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        save_to(&dir, &s);
        let loaded = load_from(&dir);
        assert_eq!(loaded.report(5).total, 1);
        assert_eq!(loaded.report(5).weeks[0].hosts[0].host, "track.example");
        s.clear();
        assert!(s.is_empty());
        assert_eq!(s.report(5).total, 0);
        assert!(s.take_dirty());
        let _ = std::fs::remove_dir_all(&dir);
        // Missing or corrupt file means an empty report.
        assert!(load_from(Path::new("Z:/does-not-exist-godri")).is_empty());
    }
}
