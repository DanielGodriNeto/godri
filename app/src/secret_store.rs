//! API keys live only in the Windows Credential Manager (the I/O edge for secrets).
//! A key is never written to `settings.json`, logs, traces or IPC: the UI gets `hint()` only.

#[cfg(test)]
use std::collections::HashMap;
#[cfg(test)]
use std::sync::Mutex;

use windows::core::{HSTRING, PWSTR};
use windows::Win32::Security::Credentials::{
    CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_FLAGS, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
};

/// Credential Manager's own limit for a blob.
const MAX_SECRET_BYTES: usize = 2560;
const TARGET_PREFIX: &str = "Godri/ai/";
/// Imported passwords live under their own namespace, never mixed with AI keys.
const IMPORT_PREFIX: &str = "Godri/import/";
/// Where keys were stored before the rename; read once, then moved to `TARGET_PREFIX`.
const LEGACY_TARGET_PREFIX: &str = "Tandem/ai/";

/// A secret that cannot be printed by accident: `Debug` hides it and it has no `Serialize`.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    /// `None` when empty, over the Credential Manager limit, or not printable ASCII (a key with
    /// a line break would let it forge HTTP headers).
    pub fn new(text: &str) -> Option<Self> {
        let text = text.trim();
        let printable = text.chars().all(|c| c.is_ascii_graphic());
        (!text.is_empty() && text.len() <= MAX_SECRET_BYTES && printable).then(|| Self(text.to_string()))
    }

    /// A password imported from another browser (or a CSV export): keeps spaces and
    /// symbols as-is, but refuses empty, oversized or NUL-containing text. Never printed.
    pub fn new_password(text: &str) -> Option<Self> {
        (!text.is_empty() && text.len() <= MAX_SECRET_BYTES && !text.contains('\0')).then(|| Self(text.to_string()))
    }

    /// The raw text. Call it only where the key goes out in an `Authorization` header.
    pub fn expose(&self) -> &str {
        &self.0
    }

    /// What the UI may show: `••••1234` (last four characters), or `••••` for short keys.
    pub fn hint(&self) -> String {
        let chars: Vec<char> = self.0.chars().collect();
        if chars.len() < 12 {
            return "••••".into();
        }
        format!("••••{}", chars[chars.len() - 4..].iter().collect::<String>())
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(<hidden>)")
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        zero_string(&mut self.0);
    }
}

/// Overwrites a `String`'s buffer with zeros using volatile writes before clearing it.
pub(crate) fn zero_string(s: &mut String) {
    // SAFETY: writing 0u8 over the allocated buffer keeps valid UTF-8 (all NULs),
    // and compiler_fence prevents the compiler from eliding the dead store before drop.
    unsafe {
        let bytes = s.as_bytes_mut();
        for b in bytes.iter_mut() {
            std::ptr::write_volatile(b, 0);
        }
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    s.clear();
}

#[derive(Debug, PartialEq, Eq)]
pub struct SecretError;

/// Where keys are kept, by account name (one per provider).
pub trait SecretStore {
    fn get(&self, account: &str) -> Option<Secret>;
    fn set(&self, account: &str, secret: &Secret) -> Result<(), SecretError>;
    fn delete(&self, account: &str) -> bool;
}

/// Raw access to credentials by full target name: the Windows API in production, a map in tests.
trait Raw {
    fn read(&self, target: &str) -> Option<Secret>;
    fn write(&self, target: &str, secret: &Secret) -> Result<(), SecretError>;
    fn remove(&self, target: &str) -> bool;
}

/// Reads `account`. When the new entry is missing but the pre-rename one exists, copies it to the
/// new name and deletes the old one, but only after the new one reads back identical, so a failed
/// write never loses the key. A new entry is never overwritten.
fn get_migrating(raw: &dyn Raw, account: &str) -> Option<Secret> {
    let (new, old) = (format!("{TARGET_PREFIX}{account}"), format!("{LEGACY_TARGET_PREFIX}{account}"));
    if let Some(found) = raw.read(&new) {
        return Some(found);
    }
    let legacy = raw.read(&old)?;
    if raw.write(&new, &legacy).is_ok() && raw.read(&new).as_ref() == Some(&legacy) {
        raw.remove(&old);
    }
    Some(legacy)
}

/// Deletes both the new entry and any pre-rename one, so "forget key" really forgets it.
fn delete_both(raw: &dyn Raw, account: &str) -> bool {
    let new = raw.remove(&format!("{TARGET_PREFIX}{account}"));
    let old = raw.remove(&format!("{LEGACY_TARGET_PREFIX}{account}"));
    new || old
}

/// The Windows Credential Manager, per user, local machine only.
pub struct CredentialManager;

struct WinCred;

impl WinCred {
    /// Raw UTF-8 blob of `target` from the Credential Manager; no validation yet.
    fn read_text(target: &str) -> Option<String> {
        let name = HSTRING::from(target);
        let mut found: *mut CREDENTIALW = std::ptr::null_mut();
        // SAFETY: `name` outlives the call; on success `found` points to a block we free below.
        unsafe { CredReadW(&name, CRED_TYPE_GENERIC, None, &mut found) }.ok()?;
        // SAFETY: CredReadW succeeded, so `found` is valid and its blob has `CredentialBlobSize` bytes.
        unsafe {
            let cred = &*found;
            let empty = cred.CredentialBlob.is_null() || cred.CredentialBlobSize == 0;
            let text = if empty {
                None
            } else {
                String::from_utf8(std::slice::from_raw_parts(cred.CredentialBlob, cred.CredentialBlobSize as usize).to_vec()).ok()
            };
            CredFree(found.cast());
            text
        }
    }
}

impl Raw for WinCred {
    fn read(&self, target: &str) -> Option<Secret> {
        Secret::new(&WinCred::read_text(target)?)
    }

    fn write(&self, target: &str, secret: &Secret) -> Result<(), SecretError> {
        let mut name = target.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let mut blob = secret.expose().as_bytes().to_vec();
        let cred = CREDENTIALW {
            Flags: CRED_FLAGS(0),
            Type: CRED_TYPE_GENERIC,
            TargetName: PWSTR(name.as_mut_ptr()),
            CredentialBlobSize: blob.len() as u32,
            CredentialBlob: blob.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            ..Default::default()
        };
        // SAFETY: `cred` points at `name` and `blob`, both alive for the call; the API copies them.
        let written = unsafe { CredWriteW(&cred, 0) };
        blob.fill(0);
        written.map_err(|_| SecretError)
    }

    fn remove(&self, target: &str) -> bool {
        // SAFETY: plain call with an owned string.
        unsafe { CredDeleteW(&HSTRING::from(target), CRED_TYPE_GENERIC, None) }.is_ok()
    }
}

impl CredentialManager {
    /// Stores an imported password under `Godri/import/<account>`; the WebView2/Chromium
    /// credential vault is Windows Credential Manager (DPAPI-protected), never plain disk text.
    pub fn set_imported(&self, account: &str, secret: &Secret) -> Result<(), SecretError> {
        WinCred.write(&format!("{IMPORT_PREFIX}{account}"), secret)
    }

    /// Reads back an imported password (keeps spaces/symbols; API keys keep `Secret::new`).
    pub fn get_imported(&self, account: &str) -> Option<Secret> {
        Secret::new_password(&WinCred::read_text(&format!("{IMPORT_PREFIX}{account}"))?)
    }

    /// Removes an imported password (used by tests and a future "forget" action).
    pub fn delete_imported(&self, account: &str) -> bool {
        WinCred.remove(&format!("{IMPORT_PREFIX}{account}"))
    }
}

impl SecretStore for CredentialManager {
    fn get(&self, account: &str) -> Option<Secret> {
        get_migrating(&WinCred, account)
    }

    fn set(&self, account: &str, secret: &Secret) -> Result<(), SecretError> {
        WinCred.write(&format!("{TARGET_PREFIX}{account}"), secret)
    }

    fn delete(&self, account: &str) -> bool {
        delete_both(&WinCred, account)
    }
}

/// An in-memory store for tests of the code above it.
#[cfg(test)]
#[derive(Default)]
pub struct MemoryStore(Mutex<HashMap<String, Secret>>);

#[cfg(test)]
impl SecretStore for MemoryStore {
    fn get(&self, account: &str) -> Option<Secret> {
        self.0.lock().ok()?.get(account).cloned()
    }

    fn set(&self, account: &str, secret: &Secret) -> Result<(), SecretError> {
        self.0.lock().map_err(|_| SecretError)?.insert(account.into(), secret.clone());
        Ok(())
    }

    fn delete(&self, account: &str) -> bool {
        self.0.lock().map(|mut m| m.remove(account).is_some()).unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_never_shows_the_key() {
        let secret = Secret::new("sk-live-abcdef123456").unwrap();
        assert!(!format!("{secret:?}").contains("abcdef"));
        assert!(!format!("{:?}", Some(&secret)).contains("abcdef"));
    }

    #[test]
    fn hint_shows_only_the_last_four_of_a_long_key() {
        assert_eq!(Secret::new("sk-live-abcdef123456").unwrap().hint(), "••••3456");
        assert_eq!(Secret::new("short").unwrap().hint(), "••••");
    }

    #[test]
    fn empty_and_oversized_keys_are_refused() {
        assert!(Secret::new("   ").is_none());
        assert!(Secret::new(&"a".repeat(MAX_SECRET_BYTES + 1)).is_none());
        assert!(Secret::new("sk-abc\r\nX-Evil: 1").is_none());
        assert!(Secret::new("sk with space").is_none());
    }

    #[test]
    fn memory_store_round_trips() {
        let store = MemoryStore::default();
        let secret = Secret::new("sk-live-abcdef123456").unwrap();
        store.set("openai", &secret).unwrap();
        assert_eq!(store.get("openai"), Some(secret));
        assert!(store.delete("openai"));
        assert!(store.get("openai").is_none());
    }

    #[test]
    fn password_keeps_spaces_but_still_hides_in_debug() {
        let secret = Secret::new_password("p@ss word,with \"quotes\"").unwrap();
        assert_eq!(secret.expose(), "p@ss word,with \"quotes\"");
        assert!(!format!("{secret:?}").contains("word"));
        assert!(Secret::new_password("").is_none());
        assert!(Secret::new_password("a\0b").is_none());
        assert!(Secret::new_password(&"a".repeat(MAX_SECRET_BYTES + 1)).is_none());
    }

    #[test]
    fn imported_password_round_trips_and_cleans_up() {
        let (store, account) = (CredentialManager, "unit-test-import-only");
        let _ = store.delete_imported(account); // leftover from an interrupted run
        let secret = Secret::new_password("senha de teste 0042").unwrap();
        assert!(store.get_imported(account).is_none());
        store.set_imported(account, &secret).unwrap();
        assert_eq!(store.get_imported(account), Some(secret));
        assert!(store.delete_imported(account));
        assert!(store.get_imported(account).is_none());
    }

    #[test]
    fn credential_manager_round_trips_and_cleans_up() {
        let (store, account) = (CredentialManager, "unit-test-only");
        let secret = Secret::new("test-key-not-real-0042").unwrap();
        store.set(account, &secret).unwrap();
        assert_eq!(store.get(account), Some(secret));
        assert!(store.delete(account));
        assert!(store.get(account).is_none());
    }

    /// A map of target name to secret, with a switch to make every write fail.
    #[derive(Default)]
    struct Map {
        entries: Mutex<HashMap<String, Secret>>,
        fail_writes: bool,
    }

    impl Raw for Map {
        fn read(&self, target: &str) -> Option<Secret> {
            self.entries.lock().unwrap().get(target).cloned()
        }
        fn write(&self, target: &str, secret: &Secret) -> Result<(), SecretError> {
            if self.fail_writes {
                return Err(SecretError);
            }
            self.entries.lock().unwrap().insert(target.into(), secret.clone());
            Ok(())
        }
        fn remove(&self, target: &str) -> bool {
            self.entries.lock().unwrap().remove(target).is_some()
        }
    }

    fn key(text: &str) -> Secret {
        Secret::new(text).unwrap()
    }

    #[test]
    fn a_pre_rename_key_is_moved_to_the_new_name_on_first_read() {
        let raw = Map::default();
        raw.write("Tandem/ai/openai", &key("sk-old-key-0001")).unwrap();
        assert_eq!(get_migrating(&raw, "openai"), Some(key("sk-old-key-0001")));
        assert_eq!(raw.read("Godri/ai/openai"), Some(key("sk-old-key-0001")));
        assert!(raw.read("Tandem/ai/openai").is_none(), "the old entry is deleted after the copy");
    }

    #[test]
    fn an_existing_new_key_is_never_overwritten_by_the_old_one() {
        let raw = Map::default();
        raw.write("Tandem/ai/openai", &key("sk-old-key-0001")).unwrap();
        raw.write("Godri/ai/openai", &key("sk-new-key-0002")).unwrap();
        assert_eq!(get_migrating(&raw, "openai"), Some(key("sk-new-key-0002")));
        assert_eq!(raw.read("Tandem/ai/openai"), Some(key("sk-old-key-0001")), "untouched");
    }

    #[test]
    fn a_failed_write_keeps_the_old_key_and_still_returns_it() {
        let raw = Map { fail_writes: true, ..Map::default() };
        raw.entries.lock().unwrap().insert("Tandem/ai/openai".into(), key("sk-old-key-0001"));
        assert_eq!(get_migrating(&raw, "openai"), Some(key("sk-old-key-0001")));
        assert_eq!(raw.read("Tandem/ai/openai"), Some(key("sk-old-key-0001")), "never delete before the copy is confirmed");
        assert!(raw.read("Godri/ai/openai").is_none());
    }

    #[test]
    fn no_key_anywhere_reads_as_none_and_forget_removes_both_names() {
        let raw = Map::default();
        assert!(get_migrating(&raw, "openai").is_none());
        raw.write("Tandem/ai/openai", &key("sk-old-key-0001")).unwrap();
        raw.write("Godri/ai/openai", &key("sk-new-key-0002")).unwrap();
        assert!(delete_both(&raw, "openai"));
        assert!(raw.read("Tandem/ai/openai").is_none() && raw.read("Godri/ai/openai").is_none());
        assert!(!delete_both(&raw, "openai"));
    }

    #[test]
    fn zero_string_overwrites_buffer_with_zeros() {
        let mut s = String::from("sk-super-secret-key-1234567890");
        let ptr = s.as_ptr();
        let len = s.len();
        zero_string(&mut s);
        assert!(s.is_empty());
        // SAFETY: `s` is still alive and its allocation has capacity >= `len`.
        let cleared = unsafe { std::slice::from_raw_parts(ptr, len) };
        assert!(cleared.iter().all(|&b| b == 0));
    }
}
