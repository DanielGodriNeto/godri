//! Local aggregates over the browse history: visits per day and per site.
//! Private tabs never write to the history, so their visits never reach these counts.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

use crate::library::HistoryEntry;

/// Seconds in a UTC day.
pub const DAY: i64 = 86_400;

/// Visits on one day, keyed by Unix day number (`time / 86400`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DayVisits {
    pub day: i64,
    pub count: u32,
}

/// Visits to one site (host without `www.`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiteVisits {
    pub site: String,
    pub count: u32,
}

/// The aggregate snapshot sent to the history screen.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryStats {
    pub total: u32,
    /// Newest day first.
    pub days: Vec<DayVisits>,
    /// Most visited first, ties by site name.
    pub sites: Vec<SiteVisits>,
}

/// Host of `url` without `www.`; `None` when the address has no host.
pub fn site_of(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    let host = parsed.host_str()?.trim_start_matches("www.");
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

/// Aggregates `entries` by UTC day and by site. Pure; nothing leaves the computer.
pub fn stats<'a>(entries: impl IntoIterator<Item = &'a HistoryEntry>) -> HistoryStats {
    let mut total = 0u32;
    let mut days: BTreeMap<i64, u32> = BTreeMap::new();
    let mut sites: HashMap<String, u32> = HashMap::new();
    for entry in entries {
        total = total.saturating_add(1);
        *days.entry(entry.time.div_euclid(DAY)).or_default() += 1;
        if let Some(site) = site_of(&entry.url) {
            *sites.entry(site).or_default() += 1;
        }
    }
    let days = days.into_iter().rev().map(|(day, count)| DayVisits { day, count }).collect();
    let mut sites: Vec<SiteVisits> = sites.into_iter().map(|(site, count)| SiteVisits { site, count }).collect();
    sites.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.site.cmp(&b.site)));
    HistoryStats { total, days, sites }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::{HistoryEntry, Library};

    fn entry(url: &str, time: i64) -> HistoryEntry {
        HistoryEntry { id: 1, url: url.into(), title: "t".into(), time, typed_count: 0 }
    }

    #[test]
    fn counts_visits_per_day_newest_first() {
        let entries = vec![
            entry("https://a.test/", 2 * DAY + 10),
            entry("https://b.test/", 2 * DAY + 20),
            entry("https://c.test/", DAY + 5),
        ];
        let stats = stats(&entries);
        assert_eq!(stats.total, 3);
        assert_eq!(stats.days, vec![DayVisits { day: 2, count: 2 }, DayVisits { day: 1, count: 1 }]);
    }

    #[test]
    fn counts_visits_per_site_without_www_and_sorted_by_count() {
        let entries = vec![
            entry("https://www.a.test/x", 10),
            entry("https://a.test/y", 11),
            entry("https://sub.a.test/z", 12),
            entry("https://b.test/", 13),
            entry("https://b.test/2", 14),
        ];
        let stats = stats(&entries);
        assert_eq!(
            stats.sites,
            vec![
                SiteVisits { site: "a.test".into(), count: 2 },
                SiteVisits { site: "b.test".into(), count: 2 },
                SiteVisits { site: "sub.a.test".into(), count: 1 },
            ]
        );
    }

    #[test]
    fn empty_history_has_empty_stats() {
        let lib = Library::default();
        let stats = stats(&lib.history);
        assert_eq!(stats.total, 0);
        assert!(stats.days.is_empty());
        assert!(stats.sites.is_empty());
    }

    #[test]
    fn stats_never_include_blank_or_internal_pages() {
        let mut lib = Library::default();
        assert!(!lib.record_visit("about:blank", "", 1));
        assert!(!lib.record_visit("godri://start", "Nova aba", DAY));
        lib.record_visit("https://www.a.test/", "A", DAY + 1);
        let stats = stats(&lib.history);
        assert_eq!(stats.total, 1);
        assert_eq!(stats.days, vec![DayVisits { day: 1, count: 1 }]);
        assert_eq!(stats.sites, vec![SiteVisits { site: "a.test".into(), count: 1 }]);
    }
}
