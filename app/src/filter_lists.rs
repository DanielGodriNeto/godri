//! Filter lists for the blocker: where they are cached, the download over
//! HTTPS, and the checks a list must pass before it replaces the cached copy.
//! Files live in `%APPDATA%\Godri\filters\`.
//!
//! The compiled-rules `.dat` snapshot format and its loader come from
//! `brave/adblock-rust` (MPL-2.0): `adblock::Engine::serialize()` is the raw
//! `.dat` writer (called `serialize_raw` in older releases) and
//! `Engine::deserialize()` reads it back. When the snapshot is missing, stale
//! or corrupt we recompile from the filter list texts.

use std::hash::{Hash, Hasher};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use adblock::Engine;

use crate::blocker::{self, Lists, Mode};
use crate::store;

/// Largest list accepted, in bytes (EasyList is about 2.5 MB).
pub const MAX_BYTES: u64 = 12 * 1024 * 1024;
/// A cached list older than this is downloaded again.
pub const MAX_AGE: Duration = Duration::from_secs(7 * 24 * 3600);
/// How often the app checks whether the cached lists are due for a new download.
pub const RECHECK: Duration = Duration::from_secs(24 * 3600);
/// Fewest rules a real list has; a smaller file is an error page or a truncated download.
const MIN_RULES: usize = 200;
const DOWNLOAD_SECONDS: &str = "60";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const FALLBACK: &str = include_str!("../assets/filters/fallback.txt");

/// A list we download: cache name and its fixed HTTPS address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Source {
    pub file: &'static str,
    pub url: &'static str,
}

pub const ADS: Source = Source { file: "easylist.txt", url: "https://easylist.to/easylist/easylist.txt" };
pub const PRIVACY: Source = Source { file: "easyprivacy.txt", url: "https://easylist.to/easylist/easyprivacy.txt" };

/// uBlock Origin's own lists (GPL-3, never stored in this repo): the only source of scriptlet rules.
pub const UBO: Source = Source { file: "ublock-filters.txt", url: "https://ublockorigin.github.io/uAssets/filters/filters.min.txt" };
pub const UBO_QUICK: Source = Source { file: "ublock-quick-fixes.txt", url: "https://ublockorigin.github.io/uAssets/filters/quick-fixes.min.txt" };

/// The lists a mode uses.
pub fn needed(mode: Mode) -> Vec<Source> {
    match mode {
        Mode::Off => Vec::new(),
        Mode::Trackers => vec![PRIVACY],
        Mode::Ads => vec![ADS, PRIVACY, UBO, UBO_QUICK],
    }
}

/// True when `text` looks like a real filter list: right size, a list header
/// and enough rules, and not an HTML page.
pub fn is_valid(text: &str) -> bool {
    if text.len() as u64 > MAX_BYTES {
        return false;
    }
    let head: String = text.chars().take(300).collect();
    let head_ok = head.trim_start().starts_with("[Adblock") || head.contains("! Title:");
    if !head_ok || head.to_ascii_lowercase().contains("<html") {
        return false;
    }
    let rules = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('!') && !l.starts_with('[')).count();
    rules >= MIN_RULES
}

/// True when the file is missing or older than `MAX_AGE`.
pub fn is_stale(modified: Option<SystemTime>, now: SystemTime) -> bool {
    modified.and_then(|m| now.duration_since(m).ok()).is_none_or(|age| age > MAX_AGE)
}

/// True when the last check of the lists is unknown or at least `RECHECK` ago.
pub fn recheck_due(last: Option<Instant>, now: Instant) -> bool {
    last.is_none_or(|t| now.duration_since(t) >= RECHECK)
}

/// `curl` arguments for a safe download: HTTPS only, at most 3 redirects, size and time capped.
pub fn curl_args(url: &str, out: &Path) -> Vec<String> {
    let mut args: Vec<String> = ["-q", "--silent", "--show-error", "--fail", "--location", "--proto", "=https", "--proto-redir", "=https", "--tlsv1.2", "--max-redirs", "3"]
        .into_iter()
        .map(String::from)
        .collect();
    args.extend(crate::net_proxy::current().curl_args());
    args.extend(["--max-filesize".into(), MAX_BYTES.to_string(), "--max-time".into(), DOWNLOAD_SECONDS.into(), "--output".into(), out.to_string_lossy().into_owned(), url.into()]);
    args
}

/// Downloads the parallel way first (WinHTTP, segmented + resume); if that fails, the
/// system's own `curl.exe` is the fallback. Returns whether `part` holds the file.
fn fetch(source: Source, part: &Path) -> bool {
    if crate::download_accel::download(source.url, part).is_ok() {
        return true;
    }
    let system32 = Path::new(&std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into())).join("System32");
    // Fixed working directory: curl must not pick up a certificate bundle from wherever Godri was started.
    let status = Command::new(system32.join("curl.exe")).current_dir(&system32).args(curl_args(source.url, part)).creation_flags(CREATE_NO_WINDOW).status();
    matches!(status, Ok(s) if s.success())
}

/// Downloads `source` (parallel segmented when the server supports ranges and the
/// file is large enough, simple otherwise) and keeps it only if it is a valid list.
pub fn download(source: Source) -> Result<(), &'static str> {
    let target = store::path(&format!("filters/{}", source.file)).ok_or("no_data_dir")?;
    let dir = target.parent().ok_or("no_data_dir")?;
    std::fs::create_dir_all(dir).map_err(|_| "no_data_dir")?;
    let part = target.with_extension("txt.part");
    let outcome = if fetch(source, &part) { accept(&part, &target) } else { Err("download_failed") };
    let _ = std::fs::remove_file(&part);
    let mut state = part.as_os_str().to_owned();
    state.push(".godri-dl.json");
    let _ = std::fs::remove_file(std::path::PathBuf::from(state));
    outcome
}

/// Moves a downloaded file over the cached list when it passes `is_valid`.
fn accept(part: &Path, target: &Path) -> Result<(), &'static str> {
    let bytes = std::fs::read(part).map_err(|_| "read_failed")?;
    let text = String::from_utf8(bytes).map_err(|_| "not_text")?;
    if !is_valid(&text) {
        return Err("invalid_list");
    }
    store::write_atomic(target, text.as_bytes()).map_err(|_| "write_failed")
}

fn cached(source: Source) -> Option<String> {
    let text = std::fs::read_to_string(store::path(&format!("filters/{}", source.file))?).ok()?;
    is_valid(&text).then_some(text)
}

fn modified(source: Source) -> Option<SystemTime> {
    std::fs::metadata(store::path(&format!("filters/{}", source.file))?).ok()?.modified().ok()
}

/// Cached lists plus the bundled fallback, for the lists `mode` needs.
pub fn load_cached() -> Lists {
    Lists {
        ads: cached(ADS),
        privacy: cached(PRIVACY),
        ubo: [UBO, UBO_QUICK].into_iter().filter_map(cached).collect(),
        user: crate::user_lists::load().texts(),
        fallback: FALLBACK.to_string(),
    }
}

/// Largest engine cache read into memory (a real one is a few MB); a bigger file is deleted unread.
const MAX_ENGINE_CACHE_BYTES: u64 = 128 * 1024 * 1024;

fn engine_cache_path(mode: Mode) -> Option<std::path::PathBuf> {
    store::path(&format!("filters/engine-{}.dat", mode.name()))
}

/// Fingerprint of what the compiled rules depend on: this app version, the bundled
/// fallback and the size and age of every cached list the mode uses. Any change
/// (a list was downloaded, the app was updated) makes the old cache stale.
pub fn cache_key(mode: Mode) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    env!("CARGO_PKG_VERSION").hash(&mut hasher);
    FALLBACK.hash(&mut hasher);
    for source in needed(mode) {
        let meta = store::path(&format!("filters/{}", source.file)).and_then(|p| std::fs::metadata(p).ok());
        let stamp = meta.as_ref().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok());
        (source.file, meta.map(|m| m.len()), stamp).hash(&mut hasher);
    }
    for text in crate::user_lists::load().texts() {
        text.hash(&mut hasher);
    }
    hasher.finish()
}

/// Reads the rules compiled earlier, if the file exists and matches `key`.
/// A missing, stale or corrupt file gives `None` (a corrupt one is deleted).
fn read_engine_cache(file: &Path, key: u64, mode: Mode) -> Option<Engine> {
    if std::fs::metadata(file).ok()?.len() > MAX_ENGINE_CACHE_BYTES {
        let _ = std::fs::remove_file(file);
        return None;
    }
    let bytes = std::fs::read(file).ok()?;
    let engine = blocker::unpack_cache(&bytes, key, mode);
    if engine.is_none() {
        let _ = std::fs::remove_file(file);
    }
    engine
}

fn write_engine_cache(file: &Path, key: u64, mode: Mode, engine: &Engine) {
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = store::write_atomic(file, &blocker::pack_cache(key, mode, engine));
}

/// Rules for `mode`: from the serialized cache when it is current (fast), otherwise
/// compiled from the cached lists and saved for the next start. Slow when it compiles.
pub fn load_engine(mode: Mode) -> Option<Engine> {
    let file = engine_cache_path(mode);
    let key = cache_key(mode);
    if let Some(engine) = file.as_deref().and_then(|f| read_engine_cache(f, key, mode)) {
        return Some(engine);
    }
    let engine = blocker::build_engine(mode, &load_cached())?;
    if let Some(f) = file.as_deref() {
        write_engine_cache(f, key, mode, &engine);
    }
    Some(engine)
}

/// One refresh at a time: two of them would share the same `.part` and `.tmp` files.
static REFRESHING: Mutex<()> = Mutex::new(());

fn refresh_lock() -> MutexGuard<'static, ()> {
    REFRESHING.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Downloads the lists `mode` needs that are missing or stale. Blocks; run it off the UI thread.
/// A failed download keeps the older copy (or the fallback). Returns how many were fetched.
pub fn refresh(mode: Mode) -> usize {
    let _one_at_a_time = refresh_lock();
    let now = SystemTime::now();
    needed(mode).into_iter().filter(|s| is_stale(modified(*s), now)).filter(|s| download(*s).is_ok()).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(rules: usize) -> String {
        let body: String = (0..rules).map(|i| format!("||host{i}.example^\n")).collect();
        format!("[Adblock Plus 2.0]\n! Title: Test\n{body}")
    }

    #[test]
    fn a_real_looking_list_is_valid() {
        assert!(is_valid(&list(MIN_RULES)));
        assert!(is_valid(&format!("! Title: X\n{}", "||a.example^\n".repeat(MIN_RULES))));
    }

    #[test]
    fn short_html_empty_and_headerless_files_are_refused() {
        assert!(!is_valid(&list(MIN_RULES - 1)));
        assert!(!is_valid(""));
        assert!(!is_valid(&format!("<html>\n{}", "||a.example^\n".repeat(500))));
        assert!(!is_valid(&"||a.example^\n".repeat(500)));
        assert!(!is_valid(&format!("[Adblock Plus 2.0]\n<HTML>{}", "||a.example^\n".repeat(500))));
    }

    #[test]
    fn a_list_over_the_cap_is_refused() {
        let huge = format!("[Adblock Plus 2.0]\n{}", "||aaaaaaaaaaaaaaaa.example^\n".repeat(MAX_BYTES as usize / 20));
        assert!(huge.len() as u64 > MAX_BYTES);
        assert!(!is_valid(&huge));
    }

    #[test]
    fn staleness_follows_the_file_age() {
        let now = SystemTime::now();
        assert!(is_stale(None, now));
        assert!(!is_stale(Some(now - Duration::from_secs(3600)), now));
        assert!(is_stale(Some(now - MAX_AGE - Duration::from_secs(1)), now));
        assert!(is_stale(Some(now + Duration::from_secs(60)), now), "a file from the future is suspect");
    }

    #[test]
    fn lists_are_rechecked_daily() {
        let now = Instant::now();
        assert!(recheck_due(None, now));
        assert!(!recheck_due(Some(now), now));
        assert!(recheck_due(Some(now), now + RECHECK));
    }

    #[test]
    fn modes_need_the_right_lists() {
        assert!(needed(Mode::Off).is_empty());
        assert_eq!(needed(Mode::Trackers), vec![PRIVACY]);
        assert_eq!(needed(Mode::Ads), vec![ADS, PRIVACY, UBO, UBO_QUICK]);
    }

    #[test]
    fn every_source_is_https_with_its_own_cache_file() {
        let all = [ADS, PRIVACY, UBO, UBO_QUICK];
        for source in all {
            assert!(source.url.starts_with("https://"), "{}", source.url);
            assert!(source.file.ends_with(".txt") && !source.file.contains(['/', '\\']), "{}", source.file);
        }
        let mut files: Vec<_> = all.iter().map(|s| s.file).collect();
        files.sort_unstable();
        files.dedup();
        assert_eq!(files.len(), all.len(), "two sources share a cache file");
    }

    #[test]
    fn download_is_https_only_and_capped() {
        let args = curl_args(ADS.url, Path::new("x.part"));
        let joined = args.join(" ");
        assert_eq!(args.first().map(String::as_str), Some("-q"), "-q must come first or curl reads .curlrc");
        assert!(joined.contains("--proto =https") && joined.contains("--proto-redir =https"));
        assert!(joined.contains("--max-filesize 12582912") && joined.contains("--max-redirs 3"));
        assert_eq!(args.last().map(String::as_str), Some(ADS.url));
        assert!(ADS.url.starts_with("https://") && PRIVACY.url.starts_with("https://"));
    }

    #[test]
    fn refreshes_wait_for_each_other() {
        let first = refresh_lock();
        assert!(REFRESHING.try_lock().is_err(), "a second refresh must wait");
        drop(first);
        assert!(REFRESHING.try_lock().is_ok());
    }

    #[test]
    fn the_bundled_fallback_is_a_valid_rule_file() {
        assert!(FALLBACK.starts_with("[Adblock"));
        assert!(FALLBACK.lines().filter(|l| l.starts_with("||")).count() >= 20);
    }
    fn temp_cache(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("godri-engine-cache-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("filters").join("engine-ads.dat")
    }

    fn small_engine() -> Engine {
        let lists = Lists { ads: Some("||ads.example.com^\n".into()), fallback: String::new(), ..Lists::default() };
        blocker::build_engine(Mode::Ads, &lists).unwrap()
    }

    #[test]
    fn a_saved_engine_cache_is_read_back() {
        let file = temp_cache("happy");
        write_engine_cache(&file, 5, Mode::Ads, &small_engine());
        let engine = read_engine_cache(&file, 5, Mode::Ads).expect("cache should load");
        let request = adblock::request::Request::new("https://ads.example.com/a.js", "https://news.example/", "script", "GET").unwrap();
        assert!(engine.check_network_request(&request).should_block());
        std::fs::remove_dir_all(file.parent().unwrap().parent().unwrap()).unwrap();
    }

    #[test]
    fn a_missing_engine_cache_is_not_an_error() {
        let file = temp_cache("missing");
        assert!(read_engine_cache(&file, 5, Mode::Ads).is_none());
    }

    #[test]
    fn an_empty_or_corrupt_engine_cache_is_discarded() {
        let file = temp_cache("corrupt");
        write_engine_cache(&file, 5, Mode::Ads, &small_engine());
        std::fs::write(&file, b"").unwrap();
        assert!(read_engine_cache(&file, 5, Mode::Ads).is_none());
        assert!(!file.exists(), "an unusable cache must be removed");
        write_engine_cache(&file, 5, Mode::Ads, &small_engine());
        let mut bytes = std::fs::read(&file).unwrap();
        let mid = bytes.len() / 2;
        bytes[mid] ^= 0xFF;
        std::fs::write(&file, bytes).unwrap();
        assert!(read_engine_cache(&file, 5, Mode::Ads).is_none());
        assert!(read_engine_cache(&file, 6, Mode::Ads).is_none(), "already removed or stale");
        std::fs::remove_dir_all(file.parent().unwrap().parent().unwrap()).unwrap();
    }

    #[test]
    fn an_oversized_engine_cache_is_deleted_unread() {
        let file = temp_cache("oversized");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let handle = std::fs::File::create(&file).unwrap();
        handle.set_len(MAX_ENGINE_CACHE_BYTES + 1).unwrap();
        drop(handle);
        assert!(read_engine_cache(&file, 5, Mode::Ads).is_none());
        assert!(!file.exists());
        std::fs::remove_dir_all(file.parent().unwrap().parent().unwrap()).unwrap();
    }

    #[test]
    fn the_cache_key_changes_with_the_mode() {
        assert_ne!(cache_key(Mode::Trackers), cache_key(Mode::Ads));
        assert_eq!(cache_key(Mode::Ads), cache_key(Mode::Ads));
    }

    #[test]
    fn a_corrupt_dat_snapshot_falls_back_to_compiling_the_lists() {
        let file = temp_cache("dat-fallback");
        write_engine_cache(&file, 5, Mode::Ads, &small_engine());
        assert!(file.extension().is_some_and(|e| e == "dat"));
        let mut bytes = std::fs::read(&file).unwrap();
        let mid = bytes.len() / 2;
        bytes[mid] ^= 0xFF;
        std::fs::write(&file, bytes).unwrap();
        assert!(read_engine_cache(&file, 5, Mode::Ads).is_none(), "corrupt snapshot must be refused");
        assert!(!file.exists(), "corrupt snapshot must be deleted so the next boot recompiles");
        let fallback = small_engine();
        let request = adblock::request::Request::new("https://ads.example.com/a.js", "https://news.example/", "script", "GET").unwrap();
        assert!(fallback.check_network_request(&request).should_block(), "textual fallback still works");
        std::fs::remove_dir_all(file.parent().unwrap().parent().unwrap()).unwrap();
    }

    #[test]
    fn dat_snapshot_load_beats_recompiling_the_lists() {
        let rules: String = (0..60_000)
            .map(|i| {
                if i % 10 == 0 {
                    let tracker = i % 97;
                    format!("||ad{i}.tracker{tracker}.example^$third-party,script\n")
                } else {
                    format!("||host{i}.example^\n")
                }
            })
            .collect();
        let lists = Lists { ads: Some(rules), privacy: None, fallback: String::new(), ..Lists::default() };
        let started = Instant::now();
        let compiled = blocker::build_engine(Mode::Ads, &lists).unwrap();
        let compile_ms = started.elapsed().as_secs_f64() * 1000.0;
        let file = temp_cache("dat-timing");
        write_engine_cache(&file, 9, Mode::Ads, &compiled);
        let started = Instant::now();
        let restored = read_engine_cache(&file, 9, Mode::Ads).expect("dat snapshot should load");
        let load_ms = started.elapsed().as_secs_f64() * 1000.0;
        let request = adblock::request::Request::new("https://ad0.tracker0.example/a.js", "https://news.example/", "script", "GET").unwrap();
        assert!(restored.check_network_request(&request).should_block(), "restored snapshot keeps rules");
        println!("dat snapshot: compile {compile_ms:.1} ms, load {load_ms:.1} ms, {:.1}x faster", compile_ms / load_ms.max(0.001));
        assert!(load_ms < compile_ms, "snapshot load must be faster than textual compile ({load_ms:.1} vs {compile_ms:.1} ms)");
        std::fs::remove_dir_all(file.parent().unwrap().parent().unwrap()).unwrap();
    }

    /// Run by hand with GODRI_BENCH_LISTS set to a folder holding the four list files, using the ignored-tests and nocapture flags.
    #[test]
    #[ignore]
    fn engine_cache_timing() {
        let file = temp_cache("timing");
        let started = Instant::now();
        let dir = std::path::PathBuf::from(std::env::var_os("GODRI_BENCH_LISTS").expect("set GODRI_BENCH_LISTS"));
        let read = |s: Source| std::fs::read_to_string(dir.join(s.file)).unwrap();
        let lists = Lists { ads: Some(read(ADS)), privacy: Some(read(PRIVACY)), ubo: vec![read(UBO), read(UBO_QUICK)], user: Vec::new(), fallback: String::new() };
        let engine = blocker::build_engine(Mode::Ads, &lists).unwrap();
        let compile = started.elapsed();
        write_engine_cache(&file, 1, Mode::Ads, &engine);
        let started = Instant::now();
        assert!(read_engine_cache(&file, 1, Mode::Ads).is_some());
        println!("compile {compile:?}, cache load {:?}, file {} bytes", started.elapsed(), std::fs::metadata(&file).unwrap().len());
        std::fs::remove_dir_all(file.parent().unwrap().parent().unwrap()).unwrap();
    }
}
