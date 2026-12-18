//! Active blocker rules and their background rebuild.
//!
//! The active set is an `Arc<Engine>` inside a `RwLock`: readers clone the arc
//! under a short read lock, and a rebuild replaces the whole set under the write
//! lock, so an old engine is never mutated and no half-built rules are visible.

use std::path::Path;
use std::sync::{Arc, RwLock};

use adblock::Engine;

use crate::blocker::{self, Mode};
use crate::blocker_cache;
use crate::filter_lists;

/// The compiled rules currently serving the blocker, swapped atomically.
#[derive(Default)]
pub struct ActiveRules {
    current: RwLock<Option<(Mode, Arc<Engine>)>>,
}

impl ActiveRules {
    pub fn new() -> Self {
        Self::default()
    }

    /// Rules for `mode`, if the active set was built for it.
    pub fn get(&self, mode: Mode) -> Option<Arc<Engine>> {
        let guard = self.current.read().ok()?;
        let (built, engine) = guard.as_ref()?;
        (*built == mode).then(|| Arc::clone(engine))
    }

    /// True when the active set already holds rules for `mode`.
    pub fn matches(&self, mode: Mode) -> bool {
        self.current.read().is_ok_and(|guard| guard.as_ref().is_some_and(|(built, _)| *built == mode))
    }

    /// Replaces the active rules as a whole.
    pub fn swap(&self, mode: Mode, engine: Arc<Engine>) {
        if let Ok(mut guard) = self.current.write() {
            *guard = Some((mode, engine));
        }
    }
}

/// Rules compiled only from the bundled fallback list. Cheap enough to use at
/// startup while the full rules are rebuilt.
pub fn embedded_engine(mode: Mode) -> Option<Engine> {
    if mode == Mode::Off {
        return None;
    }
    let lists = blocker::Lists { fallback: filter_lists::FALLBACK.to_string(), ..blocker::Lists::default() };
    blocker::build_engine(mode, &lists)
}

/// Rules ready at startup: the verified cache when its header matches the lists,
/// otherwise the embedded rules. The bool is true when a rebuild is needed.
pub fn startup(mode: Mode) -> Option<(Engine, bool)> {
    if mode == Mode::Off {
        return None;
    }
    let file = filter_lists::engine_cache_path(mode);
    let key = filter_lists::cache_key(mode);
    startup_from(file.as_deref(), key, mode)
}

/// Works on an explicit cache path so tests do not touch `%APPDATA%`.
pub(crate) fn startup_from(file: Option<&Path>, key: u64, mode: Mode) -> Option<(Engine, bool)> {
    if mode == Mode::Off {
        return None;
    }
    if let Some(engine) = file.and_then(|file| blocker_cache::read(file, key, mode)) {
        return Some((engine, false));
    }
    Some((embedded_engine(mode)?, true))
}

/// Rebuilds the rules from the cached lists (or the embedded fallback) and writes
/// the verified cache. Slow: call it off the UI thread.
pub fn rebuild(mode: Mode) -> Option<Engine> {
    if mode == Mode::Off {
        return None;
    }
    let engine = blocker::build_engine(mode, &filter_lists::load_cached())?;
    if let Some(file) = filter_lists::engine_cache_path(mode) {
        blocker_cache::write(&file, filter_lists::cache_key(mode), mode, &engine);
    }
    Some(engine)
}

/// Runs the background rebuild stages on a worker thread and calls `install` as
/// each engine finishes, so the caller keeps serving the active set meanwhile.
fn spawn_stages<B, R, I>(needs_rebuild: bool, build: B, refresh: R, install: I) -> std::thread::JoinHandle<()>
where
    B: Fn() -> Option<Engine> + Send + 'static,
    R: FnOnce() -> usize + Send + 'static,
    I: Fn(Engine) + Send + 'static,
{
    std::thread::spawn(move || {
        if needs_rebuild {
            if let Some(engine) = build() {
                install(engine);
            }
        }
        if refresh() > 0 {
            if let Some(engine) = build() {
                install(engine);
            }
        }
    })
}

/// Installs the rules available now (verified cache or embedded fallback) and
/// rebuilds the full rules from the lists on a worker thread, swapping them in
/// atomically. Returns without waiting for the rebuild.
pub fn load_async(mode: Mode, refresh: impl FnOnce() -> usize + Send + 'static, install: impl Fn(Engine) + Send + 'static) {
    let needs_rebuild = match startup(mode) {
        Some((engine, needs_rebuild)) => {
            install(engine);
            needs_rebuild
        }
        None => false,
    };
    if mode == Mode::Off {
        return;
    }
    let _ = spawn_stages(needs_rebuild, move || rebuild(mode), refresh, install);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blocker::Lists;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    fn blocks_host(engine: &Engine, host: &str) -> bool {
        let url = format!("https://{host}/ad.js");
        let request = adblock::request::Request::new(&url, "https://news.example/", "script", "GET").unwrap();
        engine.check_network_request(&request).should_block()
    }

    fn small_engine(rule: &str) -> Engine {
        let lists = Lists { ads: Some(format!("{rule}\n")), fallback: String::new(), ..Lists::default() };
        blocker::build_engine(Mode::Ads, &lists).unwrap()
    }

    fn temp_cache(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("godri-blocker-lists-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("engine-ads.dat")
    }

    #[test]
    fn a_valid_cache_is_used_without_rebuilding() {
        let file = temp_cache("valid");
        blocker_cache::write(&file, 9, Mode::Ads, &small_engine("||ads.example^"));
        let (engine, needs_rebuild) = startup_from(Some(&file), 9, Mode::Ads).unwrap();
        assert!(!needs_rebuild, "a verified cache must be used as is");
        assert!(blocks_host(&engine, "ads.example"));
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_corrupt_cache_falls_back_to_the_embedded_rules() {
        let file = temp_cache("corrupt");
        blocker_cache::write(&file, 9, Mode::Ads, &small_engine("||ads.example^"));
        let mut bytes = std::fs::read(&file).unwrap();
        let mid = bytes.len() / 2;
        bytes[mid] ^= 0xFF;
        std::fs::write(&file, bytes).unwrap();
        let (engine, needs_rebuild) = startup_from(Some(&file), 9, Mode::Ads).unwrap();
        assert!(needs_rebuild, "a corrupt cache must trigger a rebuild");
        assert!(!blocks_host(&engine, "ads.example"));
        assert!(blocks_host(&engine, "doubleclick.net"), "embedded rules are active");
        assert!(!file.exists(), "the corrupt cache is removed");
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn an_old_version_cache_falls_back_to_the_embedded_rules() {
        let file = temp_cache("old-version");
        blocker_cache::write(&file, 9, Mode::Ads, &small_engine("||ads.example^"));
        let mut bytes = std::fs::read(&file).unwrap();
        bytes[4..8].copy_from_slice(&1u32.to_le_bytes());
        std::fs::write(&file, bytes).unwrap();
        let (engine, needs_rebuild) = startup_from(Some(&file), 9, Mode::Ads).unwrap();
        assert!(needs_rebuild);
        assert!(!blocks_host(&engine, "ads.example"));
        assert!(blocks_host(&engine, "doubleclick.net"));
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_wrong_hash_cache_falls_back_to_the_embedded_rules() {
        let file = temp_cache("wrong-hash");
        blocker_cache::write(&file, 9, Mode::Ads, &small_engine("||ads.example^"));
        let mut bytes = std::fs::read(&file).unwrap();
        bytes[8] ^= 0x01;
        std::fs::write(&file, bytes).unwrap();
        let (engine, needs_rebuild) = startup_from(Some(&file), 9, Mode::Ads).unwrap();
        assert!(needs_rebuild);
        assert!(!blocks_host(&engine, "ads.example"));
        assert!(blocks_host(&engine, "doubleclick.net"));
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn startup_does_not_wait_for_the_rebuild() {
        let active = Arc::new(ActiveRules::new());
        active.swap(Mode::Ads, Arc::new(embedded_engine(Mode::Ads).unwrap()));
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let (done_tx, done_rx) = mpsc::channel::<()>();
        let changed = active.clone();
        let install = move |engine: Engine| {
            changed.swap(Mode::Ads, Arc::new(engine));
            let _ = done_tx.send(());
        };

        let started = Instant::now();
        let handle = spawn_stages(
            true,
            move || {
                release_rx.recv_timeout(Duration::from_secs(5)).ok()?;
                Some(small_engine("||slow.example^"))
            },
            || 0,
            install,
        );
        assert!(started.elapsed() < Duration::from_secs(1), "startup must not wait for the rebuild");
        assert!(done_rx.try_recv().is_err(), "the rebuild is still running");
        let current = active.get(Mode::Ads).unwrap();
        assert!(blocks_host(&current, "doubleclick.net"), "embedded rules serve while rebuilding");
        assert!(!blocks_host(&current, "slow.example"));

        release_tx.send(()).unwrap();
        done_rx.recv_timeout(Duration::from_secs(5)).expect("rebuild should finish");
        handle.join().unwrap();
        let current = active.get(Mode::Ads).unwrap();
        assert!(blocks_host(&current, "slow.example"), "the rebuilt rules were swapped in");
        assert!(!blocks_host(&current, "doubleclick.net"));
    }
}
