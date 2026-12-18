//! On-disk cache of the compiled blocker rules, with an integrity header.
//!
//! Layout (little-endian): magic `TEC2` (4 bytes), version (u32), SHA-256 of the
//! rules payload (32 bytes), list fingerprint `key` (u64), mode byte (u8), then
//! the serialized rules. A cache with a foreign magic/version, another key or
//! mode, a wrong digest or a corrupt payload is refused and deleted, so the
//! caller falls back to the embedded rules and recompiles from the lists.

use std::path::Path;

use adblock::Engine;

use crate::blocker::Mode;
use crate::sha256;

/// Identifies the current binary header layout; the old `TEC1` cache is refused.
pub const MAGIC: &[u8; 4] = b"TEC2";
/// Header version; bump whenever the layout or the rules encoding changes.
pub const VERSION: u32 = 2;
/// magic + version + sha256 + key + mode.
const HEADER: usize = 4 + 4 + 32 + 8 + 1;
/// Largest engine cache read into memory (a real one is a few MB); a bigger file is deleted unread.
pub const MAX_BYTES: u64 = 128 * 1024 * 1024;

fn mode_byte(mode: Mode) -> u8 {
    match mode {
        Mode::Off => 0,
        Mode::Trackers => 1,
        Mode::Ads => 2,
    }
}

/// Wraps compiled rules with the header carrying the format version, the SHA-256
/// of the rules payload, the list fingerprint and the mode they came from.
pub fn pack(key: u64, mode: Mode, engine: &Engine) -> Vec<u8> {
    let payload = engine.serialize();
    let digest = sha256::hash(&payload).unwrap_or([0; 32]);
    let mut out = Vec::with_capacity(HEADER + payload.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&VERSION.to_le_bytes());
    out.extend_from_slice(&digest);
    out.extend_from_slice(&key.to_le_bytes());
    out.push(mode_byte(mode));
    out.extend_from_slice(&payload);
    out
}

/// Rebuilds the rules from `pack` bytes. `None` for a foreign, old-version,
/// stale (other `key` or mode), tampered, truncated or corrupt file: the caller
/// then compiles from the lists or uses the embedded rules.
pub fn unpack(bytes: &[u8], key: u64, mode: Mode) -> Option<Engine> {
    let (head, payload) = bytes.split_at_checked(HEADER)?;
    if &head[..4] != MAGIC || u32::from_le_bytes(head[4..8].try_into().ok()?) != VERSION {
        return None;
    }
    let want: [u8; 32] = head[8..40].try_into().ok()?;
    if head[40..48] != key.to_le_bytes() || head[48] != mode_byte(mode) || mode == Mode::Off {
        return None;
    }
    if sha256::hash(payload)? != want {
        return None;
    }
    let mut engine = Engine::default();
    engine.deserialize(payload).ok()?;
    if mode == Mode::Ads {
        engine.use_resources(crate::scriptlets::resources());
    }
    Some(engine)
}

/// Reads the verified cache from `file`; a missing, stale, corrupt or tampered
/// file gives `None` and an existing invalid file is deleted.
pub fn read(file: &Path, key: u64, mode: Mode) -> Option<Engine> {
    if std::fs::metadata(file).ok()?.len() > MAX_BYTES {
        let _ = std::fs::remove_file(file);
        return None;
    }
    let bytes = std::fs::read(file).ok()?;
    let engine = unpack(&bytes, key, mode);
    if engine.is_none() {
        let _ = std::fs::remove_file(file);
    }
    engine
}

/// Writes the verified cache atomically.
pub fn write(file: &Path, key: u64, mode: Mode, engine: &Engine) {
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = crate::store::write_atomic(file, &pack(key, mode, engine));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blocker::{build_engine, Lists};

    fn engine(rule: &str) -> Engine {
        let lists = Lists { ads: Some(format!("{rule}\n")), fallback: String::new(), ..Lists::default() };
        build_engine(Mode::Ads, &lists).unwrap()
    }

    fn temp_file(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("godri-blocker-cache-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("engine-ads.dat")
    }

    fn blocks_host(engine: &Engine, host: &str) -> bool {
        let url = format!("https://{host}/ad.js");
        let request = adblock::request::Request::new(&url, "https://news.example/", "script", "GET").unwrap();
        engine.check_network_request(&request).should_block()
    }

    #[test]
    fn the_header_carries_version_digest_and_rules() {
        let bytes = pack(7, Mode::Ads, &engine("||ads.example^"));
        assert_eq!(&bytes[..4], MAGIC);
        assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()), VERSION);
        let payload = &bytes[HEADER..];
        assert_eq!(bytes[8..40], sha256::hash(payload).unwrap());
        assert_eq!(&bytes[40..48], &7u64.to_le_bytes());
        assert_eq!(bytes[48], mode_byte(Mode::Ads));
        assert!(payload.len() > HEADER);
    }

    #[test]
    fn a_verified_cache_round_trips() {
        let bytes = pack(7, Mode::Ads, &engine("||ads.example^"));
        let restored = unpack(&bytes, 7, Mode::Ads).expect("valid cache must load");
        assert!(blocks_host(&restored, "ads.example"));
        assert!(!blocks_host(&restored, "good.example"));
    }

    #[test]
    fn a_corrupt_payload_is_refused() {
        let mut bytes = pack(7, Mode::Ads, &engine("||ads.example^"));
        assert!(unpack(&bytes, 7, Mode::Ads).is_some());
        let mid = bytes.len() / 2;
        bytes[mid] ^= 0x01;
        assert!(unpack(&bytes, 7, Mode::Ads).is_none(), "corrupted rules must be refused");
    }

    #[test]
    fn an_old_version_is_refused() {
        let mut bytes = pack(7, Mode::Ads, &engine("||ads.example^"));
        bytes[4..8].copy_from_slice(&1u32.to_le_bytes());
        assert!(unpack(&bytes, 7, Mode::Ads).is_none(), "an older header version must be refused");
        // The previous cache layout (`TEC1` + key + mode + payload) has no digest.
        let old = pack(7, Mode::Ads, &engine("||ads.example^"));
        let mut legacy = Vec::new();
        legacy.extend_from_slice(b"TEC1");
        legacy.extend_from_slice(&7u64.to_le_bytes());
        legacy.push(mode_byte(Mode::Ads));
        legacy.extend_from_slice(&old[HEADER..]);
        assert!(unpack(&legacy, 7, Mode::Ads).is_none(), "a cache without the header seal must be refused");
    }

    #[test]
    fn a_wrong_hash_is_refused() {
        let mut bytes = pack(7, Mode::Ads, &engine("||ads.example^"));
        bytes[8] ^= 0x01;
        assert!(unpack(&bytes, 7, Mode::Ads).is_none(), "a tampered digest must be refused");
        // Rules replaced while the old digest is kept.
        let mut tampered = pack(7, Mode::Ads, &engine("||ads.example^"));
        let other = pack(7, Mode::Ads, &engine("||other.example^"));
        tampered.truncate(HEADER);
        tampered.extend_from_slice(&other[HEADER..]);
        assert!(unpack(&tampered, 7, Mode::Ads).is_none(), "rules changed under the same digest must be refused");
    }

    #[test]
    fn a_cache_for_other_lists_or_mode_is_refused() {
        let bytes = pack(7, Mode::Ads, &engine("||ads.example^"));
        assert!(unpack(&bytes, 8, Mode::Ads).is_none(), "lists changed");
        assert!(unpack(&bytes, 7, Mode::Trackers).is_none(), "mode changed");
        assert!(unpack(&bytes, 7, Mode::Off).is_none());
    }

    #[test]
    fn empty_truncated_and_garbage_caches_are_refused() {
        let bytes = pack(7, Mode::Ads, &engine("||ads.example^"));
        assert!(unpack(&[], 7, Mode::Ads).is_none());
        assert!(unpack(&bytes[..5], 7, Mode::Ads).is_none());
        assert!(unpack(&bytes[..HEADER], 7, Mode::Ads).is_none());
        assert!(unpack(&bytes[..bytes.len() / 2], 7, Mode::Ads).is_none());
        assert!(unpack(b"garbage garbage garbage", 7, Mode::Ads).is_none());
    }

    #[test]
    fn a_corrupt_file_is_deleted_on_read() {
        let file = temp_file("corrupt");
        write(&file, 5, Mode::Ads, &engine("||ads.example^"));
        assert!(read(&file, 5, Mode::Ads).is_some());
        let mut bytes = std::fs::read(&file).unwrap();
        bytes[8] ^= 0x01;
        std::fs::write(&file, bytes).unwrap();
        assert!(read(&file, 5, Mode::Ads).is_none());
        assert!(!file.exists(), "an unusable cache must be removed");
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn an_oversized_file_is_deleted_unread() {
        let file = temp_file("oversized");
        let handle = std::fs::File::create(&file).unwrap();
        handle.set_len(MAX_BYTES + 1).unwrap();
        drop(handle);
        assert!(read(&file, 5, Mode::Ads).is_none());
        assert!(!file.exists());
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }
}
