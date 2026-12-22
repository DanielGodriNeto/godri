//! How likely the user is to come back to a site's tab, learned on this machine only.
//!
//! Privacy limits, all enforced here:
//! - only the registrable domain (`example.com`) is kept, never a URL, path or query;
//! - only two counters and a day number per site, no list of visits;
//! - at most `MAX_HOSTS` sites; the least recently seen are dropped first;
//! - the file is read only up to `MAX_FILE_BYTES`; a bad or oversized file means an empty state;
//! - nothing here logs, and `Reuse` has no `Debug`, so a site name cannot reach a trace by accident.
//!
//! Pure data plus a thin load/save/erase edge under `%APPDATA%\Godri\`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::store;

pub(crate) const FILE_NAME: &str = "site-reuse.json";
/// Most sites kept.
pub const MAX_HOSTS: usize = 500;
/// A file bigger than this is not ours (500 sites need about 40 KB).
const MAX_FILE_BYTES: u64 = 256 * 1024;
const MAX_HOST_LEN: usize = 100;
/// When a counter passes this, both are halved, so old habits fade.
const COUNT_CAP: u32 = 1000;
/// Chance (per thousand) assumed for a site never seen.
pub const NEUTRAL: u32 = 500;

#[derive(Clone, Copy, Default, Serialize, Deserialize)]
struct SiteStat {
    /// Times a tab of this site was left for another one.
    left: u32,
    /// Times a tab of this site was brought back to the front.
    returned: u32,
    /// Day (since 1970) the site was last seen; only used to drop old sites.
    day: u32,
}

#[derive(Default, Serialize, Deserialize)]
pub struct Reuse {
    hosts: BTreeMap<String, SiteStat>,
    #[serde(skip)]
    dirty: bool,
}

/// The registrable domain of an http(s) address; `None` for anything else (internal pages,
/// IP addresses, `localhost`, names without a public suffix).
pub fn site_of(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    let url::Host::Domain(name) = parsed.host()? else { return None };
    let host = name.trim_end_matches('.').to_ascii_lowercase();
    let domain = psl::domain(host.as_bytes())?;
    let site = std::str::from_utf8(domain.as_bytes()).ok()?;
    (site.len() <= MAX_HOST_LEN).then(|| site.to_string())
}

impl Reuse {
    /// A tab of `url`'s site stopped being the front one. `private` tabs write nothing.
    pub fn note_left(&mut self, url: &str, today: u32, private: bool) {
        self.bump(url, today, private, |s| s.left = s.left.saturating_add(1));
    }

    /// A tab of `url`'s site was brought back to the front. `private` tabs write nothing.
    pub fn note_returned(&mut self, url: &str, today: u32, private: bool) {
        self.bump(url, today, private, |s| s.returned = s.returned.saturating_add(1));
    }

    fn bump(&mut self, url: &str, today: u32, private: bool, change: impl FnOnce(&mut SiteStat)) {
        if private {
            return;
        }
        let Some(site) = site_of(url) else { return };
        let stat = self.hosts.entry(site).or_default();
        change(stat);
        stat.day = today;
        if stat.left > COUNT_CAP || stat.returned > COUNT_CAP {
            stat.left /= 2;
            stat.returned /= 2;
        }
        self.dirty = true;
        self.prune();
    }

    /// Drops the least recently seen sites (then the least used) beyond `MAX_HOSTS`.
    fn prune(&mut self) {
        while self.hosts.len() > MAX_HOSTS {
            let oldest = self
                .hosts
                .iter()
                .min_by_key(|(_, s)| (s.day, s.left.saturating_add(s.returned)))
                .map(|(site, _)| site.clone());
            match oldest {
                Some(site) => self.hosts.remove(&site),
                None => break,
            };
        }
    }

    /// Chance, per thousand, that the user comes back to a tab of this address's site.
    /// A site never seen gets `NEUTRAL`; few samples stay close to it.
    pub fn probability(&self, url: &str) -> u32 {
        let Some(stat) = site_of(url).and_then(|site| self.hosts.get(&site).copied()) else { return NEUTRAL };
        let returned = u64::from(stat.returned.min(stat.left));
        let left = u64::from(stat.left);
        ((returned + 1) * 1000 / (left + 2)) as u32
    }

    /// Forgets the site of `url` (its history entry was deleted). True when it was known.
    pub fn forget(&mut self, url: &str) -> bool {
        let known = site_of(url).is_some_and(|site| self.hosts.remove(&site).is_some());
        self.dirty |= known;
        known
    }

    /// Forgets everything. True when there was something.
    pub fn clear(&mut self) -> bool {
        let had = !self.hosts.is_empty();
        self.hosts.clear();
        had
    }

    /// True once after a change; the caller saves then.
    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    pub fn len(&self) -> usize {
        self.hosts.len()
    }

    /// Parses a saved file; anything unreadable, oversized or out of bounds gives an empty state.
    pub fn from_json(text: &str) -> Self {
        if text.len() as u64 > MAX_FILE_BYTES {
            return Self::default();
        }
        let mut reuse: Self = serde_json::from_str(text).unwrap_or_default();
        reuse.hosts.retain(|site, _| !site.is_empty() && site.len() <= MAX_HOST_LEN && !site.contains(['/', '?', '#', ':', ' ']));
        reuse.prune();
        reuse
    }
}

// ---- persistence (I/O edge) ----

/// Loads the saved state; missing or unreadable means empty (an unreadable file is set aside).
pub fn load() -> Reuse {
    let Some(file) = store::path(FILE_NAME) else { return Reuse::default() };
    let too_big = std::fs::metadata(&file).is_ok_and(|m| m.len() > MAX_FILE_BYTES);
    if too_big {
        store::set_aside(&file);
        return Reuse::default();
    }
    let Some(text) = store::read_text(&file) else { return Reuse::default() };
    let parsed = serde_json::from_str::<Reuse>(&text).is_ok();
    if !parsed {
        store::set_aside(&file);
    }
    Reuse::from_json(&text)
}

pub fn save(reuse: &Reuse) {
    store::save(FILE_NAME, reuse);
}

/// Today as days since 1970 (UTC); 0 if the clock is before that.
pub fn today() -> u32 {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    (secs / 86_400) as u32
}

/// Deletes the saved file and its leftovers (the "clear history" action).
pub fn erase() {
    if let Some(file) = store::path(FILE_NAME) {
        let path = file.clone();
        crate::writer::delete(&file, move |ok| {
            if !ok {
                crate::writer::log_failure(&path, true);
            }
        });
    }
}

/// Removes `file` plus the `.corrupt` copy (set aside by `load`) and the `.tmp` copies (left by a
/// crash mid-save); all can hold site names. Says whether every copy is gone (a copy that never
/// existed counts as gone). A save still queued for it is dropped first.
pub(crate) fn erase_at_checked(file: &std::path::Path) -> bool {
    let idle = crate::writer::forget(file);
    erase_copies(file) && idle
}

/// The disk part of `erase_at_checked`, which the writer thread uses.
pub(crate) fn erase_copies(file: &std::path::Path) -> bool {
    let main = gone(file);
    remove_copies(file) && main
}

pub(crate) fn gone(path: &std::path::Path) -> bool {
    match std::fs::remove_file(path) {
        Ok(()) => true,
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    }
}

/// Removes every set-aside (`.corrupt`, `.corrupt.N`) and temp (`.tmp`, `.*.tmp`) copy of
/// `file`. True when none remains.
pub(crate) fn remove_copies(file: &std::path::Path) -> bool {
    let (Some(dir), Some(name)) = (file.parent(), file.file_name().and_then(|n| n.to_str())) else { return false };
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => return e.kind() == std::io::ErrorKind::NotFound,
    };
    let mut all = true;
    for entry in entries {
        let Ok(entry) = entry else {
            all = false;
            continue;
        };
        let found = entry.file_name();
        let rest = found.to_str().and_then(|f| f.strip_prefix(name));
        if rest.is_some_and(is_copy) {
            all &= gone(&entry.path());
        }
    }
    all
}

/// Whether `<file><rest>` is a copy of `<file>`.
fn is_copy(rest: &str) -> bool {
    let numbered = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
    (rest.starts_with('.') && rest.ends_with(".tmp")) || rest == ".corrupt" || rest.strip_prefix(".corrupt.").is_some_and(numbered)
}

pub(crate) fn remove_tmps(file: &std::path::Path) -> bool {
    remove_copies(file)
}

/// Removes the temp files that interrupted saves left in `dir`. Only call while no other
/// process uses the folder: it would take a temp file that is being written.
#[allow(dead_code)] // wired by the shutdown work
pub(crate) fn sweep_tmp(dir: &std::path::Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        if entry.file_name().to_str().is_some_and(is_orphan_tmp) && entry.file_type().is_ok_and(|t| t.is_file()) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// `<data file>.tmp` (old builds) or `<data file>.<pid>.<seq>.tmp`.
fn is_orphan_tmp(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".tmp") else { return false };
    let number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let mut parts = stem.rsplitn(3, '.');
    let target = match (parts.next(), parts.next(), parts.next()) {
        (Some(seq), Some(pid), Some(target)) if number(seq) && number(pid) => target,
        _ => stem,
    };
    [".json", ".jsonl", ".bin"].iter().any(|ext| target.ends_with(ext))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY1: u32 = 20_000;

    fn learned() -> Reuse {
        let mut r = Reuse::default();
        for _ in 0..4 {
            r.note_left("https://mail.alpha-example.com/inbox?q=1", DAY1, false);
            r.note_returned("https://mail.alpha-example.com/inbox", DAY1, false);
        }
        for _ in 0..4 {
            r.note_left("https://news.beta-example.org/a/b", DAY1, false);
        }
        r
    }

    #[test]
    fn a_site_that_comes_back_scores_high_and_one_that_never_does_scores_low() {
        let r = learned();
        assert!(r.probability("https://alpha-example.com/") > 700);
        assert!(r.probability("https://beta-example.org/") < 300);
        assert_eq!(r.probability("https://never-seen-example.net/"), NEUTRAL);
    }

    #[test]
    fn subdomains_share_the_registrable_domain() {
        let r = learned();
        assert_eq!(r.probability("https://www.alpha-example.com/x"), r.probability("https://drive.alpha-example.com/"));
    }

    #[test]
    fn only_the_site_is_written_never_a_url_path_or_query() {
        let mut r = Reuse::default();
        r.note_left("https://user:pw@mail.alpha-example.com:8443/secret/path?token=abc#frag", DAY1, false);
        let json = serde_json::to_string(&r).unwrap();
        assert!(json.contains("alpha-example.com"));
        for leak in ["secret", "path", "token", "abc", "frag", "user", "pw", "8443", "https", "mail."] {
            assert!(!json.contains(leak), "the file holds `{leak}`: {json}");
        }
    }

    #[test]
    fn the_file_holds_counters_and_a_day_only() {
        let json = serde_json::to_string(&learned()).unwrap();
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        for stat in value["hosts"].as_object().unwrap().values() {
            let mut keys: Vec<_> = stat.as_object().unwrap().keys().cloned().collect();
            keys.sort();
            assert_eq!(keys, ["day", "left", "returned"]);
        }
    }

    #[test]
    fn private_tabs_write_nothing() {
        let mut r = Reuse::default();
        r.note_left("https://alpha-example.com/", DAY1, true);
        r.note_returned("https://alpha-example.com/", DAY1, true);
        assert_eq!(r.len(), 0);
        assert!(!r.take_dirty());
    }

    #[test]
    fn internal_pages_ips_and_localhost_are_not_recorded() {
        let mut r = Reuse::default();
        for url in ["godri://start", "about:blank", "file:///c:/a.txt", "http://127.0.0.1:3000/", "http://localhost/", "http://intranet/", "not a url"] {
            r.note_left(url, DAY1, false);
        }
        assert_eq!(r.len(), 0);
    }

    #[test]
    fn a_corrupt_or_empty_file_gives_an_empty_state() {
        for text in ["", "{", "[1,2]", "{\"hosts\": 5}", "\u{0}\u{0}"] {
            assert_eq!(Reuse::from_json(text).len(), 0, "{text:?}");
        }
        assert_eq!(Reuse::from_json("{}").len(), 0);
    }

    #[test]
    fn an_oversized_file_gives_an_empty_state() {
        let big = format!("{{\"hosts\":{{}},\"pad\":\"{}\"}}", "x".repeat(MAX_FILE_BYTES as usize));
        assert_eq!(Reuse::from_json(&big).len(), 0);
    }

    #[test]
    fn the_host_list_is_capped_and_the_oldest_sites_go_first() {
        let mut r = Reuse::default();
        for i in 0..(MAX_HOSTS + 20) {
            r.note_left(&format!("https://site{i}-example.com/"), DAY1 + i as u32, false);
        }
        assert_eq!(r.len(), MAX_HOSTS);
        assert_eq!(r.probability("https://site0-example.com/"), NEUTRAL, "oldest was dropped");
        assert_ne!(r.probability(&format!("https://site{}-example.com/", MAX_HOSTS + 19)), NEUTRAL, "newest kept");
    }

    #[test]
    fn a_hand_edited_file_with_urls_or_too_many_hosts_is_cut_down() {
        let mut hosts = String::new();
        for i in 0..(MAX_HOSTS + 50) {
            hosts.push_str(&format!("\"h{i}.example.com\":{{\"left\":1,\"returned\":0,\"day\":{i}}},"));
        }
        hosts.push_str("\"https://leak.example.com/path\":{\"left\":1,\"returned\":0,\"day\":9}");
        let r = Reuse::from_json(&format!("{{\"hosts\":{{{hosts}}}}}"));
        assert_eq!(r.len(), MAX_HOSTS);
        assert!(!serde_json::to_string(&r).unwrap().contains("leak"));
    }

    #[test]
    fn counters_fade_instead_of_overflowing() {
        let mut r = Reuse::default();
        for _ in 0..(COUNT_CAP + 5) {
            r.note_left("https://alpha-example.com/", DAY1, false);
        }
        let p = r.probability("https://alpha-example.com/");
        assert!(p < 10, "{p}");
        assert!(serde_json::to_string(&r).unwrap().contains("\"left\":"));
    }

    #[test]
    fn forgetting_a_url_drops_its_whole_site_and_marks_the_file_dirty() {
        let mut r = learned();
        r.take_dirty();
        assert!(!r.forget("https://never-seen-example.net/x"));
        assert!(!r.take_dirty());
        assert!(r.forget("https://www.alpha-example.com/some/page?q=1"));
        assert!(r.take_dirty());
        assert_eq!(r.probability("https://alpha-example.com/"), NEUTRAL);
        assert_ne!(r.probability("https://beta-example.org/"), NEUTRAL, "other sites stay");
        assert!(!r.forget("godri://start"));
    }

    #[test]
    fn clearing_forgets_everything() {
        let mut r = learned();
        assert!(r.clear());
        assert_eq!(r.len(), 0);
        assert!(!r.clear());
        assert_eq!(r.probability("https://alpha-example.com/"), NEUTRAL);
    }

    #[test]
    fn a_round_trip_keeps_the_scores_and_dirty_is_reported_once() {
        let mut r = learned();
        assert!(r.take_dirty());
        assert!(!r.take_dirty());
        let back = Reuse::from_json(&serde_json::to_string(&r).unwrap());
        assert_eq!(back.probability("https://alpha-example.com/"), r.probability("https://alpha-example.com/"));
    }

    #[test]
    fn the_registrable_domain_follows_the_public_suffix_list() {
        assert_eq!(site_of("https://www.bbc.co.uk/news").as_deref(), Some("bbc.co.uk"));
        assert_eq!(site_of("https://a.b.gov.br/x").as_deref(), Some("b.gov.br"));
        assert_eq!(site_of("https://loja.empresa.com.br/").as_deref(), Some("empresa.com.br"));
        assert_eq!(site_of("https://Example.COM./").as_deref(), Some("example.com"));
        assert_eq!(site_of("https://co.uk/"), None);
        assert_eq!(site_of("http://[::1]/"), None);
        assert_eq!(site_of("http://192.168.0.1/"), None);
    }

    #[test]
    fn erasing_removes_the_file_and_its_leftovers() {
        let dir = std::env::temp_dir().join(format!("godri-reuse-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(FILE_NAME);
        for name in [FILE_NAME, "site-reuse.json.corrupt", "site-reuse.json.tmp"] {
            std::fs::write(dir.join(name), "{}").unwrap();
        }
        assert!(erase_at_checked(&file));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn scratch(tag: &str, files: &[&str]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("godri-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for name in files {
            std::fs::write(dir.join(name), "{}").unwrap();
        }
        dir
    }

    fn names(dir: &std::path::Path) -> Vec<String> {
        let mut out: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        out.sort();
        out
    }

    #[test]
    fn erase_removes_orphan_unique_tmp() {
        let dir = scratch("erase-tmp", &[FILE_NAME, "site-reuse.json.12.0.tmp", "site-reuse.json.99.7.tmp", "other.json", "other.json.1.0.tmp"]);
        assert!(erase_at_checked(&dir.join(FILE_NAME)));
        assert_eq!(names(&dir), ["other.json", "other.json.1.0.tmp"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn sweep_keeps_real_files() {
        let real = ["history.json", "history.jsonl", "semantic.bin", "site-reuse.json.corrupt", "notes.tmp", "agent.log.1"];
        let orphans = ["history.json.12.3.tmp", "session.json.tmp", "history.jsonl.tmp", "semantic.bin.4.0.tmp"];
        let dir = scratch("sweep", &[&real[..], &orphans[..]].concat());
        std::fs::create_dir_all(dir.join("folder.json.tmp")).unwrap();
        sweep_tmp(&dir);
        let mut expected: Vec<String> = real.iter().map(|s| s.to_string()).chain(["folder.json.tmp".to_string()]).collect();
        expected.sort();
        assert_eq!(names(&dir), expected);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
