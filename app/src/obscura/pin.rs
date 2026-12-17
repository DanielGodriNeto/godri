//! The pinned Obscura install. `pin.json` is compiled into Godri and lists the SHA-256 of every
//! file that may load into the helper process (`obscura.exe` and the DLLs beside it). A file that
//! is missing or differs means the helper does not start. The verified files stay open without
//! write sharing for as long as the `Verified` value lives, so nothing can swap them between the
//! check and the end of the helper process.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Component, Path, PathBuf};

use serde::Deserialize;

const EMBEDDED: &str = include_str!("pin.json");
/// The one executable the user points at.
pub const EXE_NAME: &str = "obscura.exe";
/// A pinned file larger than this is refused unread.
const MAX_FILE_BYTES: u64 = 400 * 1024 * 1024;
/// `FILE_SHARE_READ`: others may read the file but not write, rename or delete it.
const SHARE_READ_ONLY: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PinError {
    /// `pin.json` is not valid (a bug in the build, never user input).
    Malformed,
    /// The pin lists no file hashes yet (`scripts/obscura-pin.ps1` fills them in).
    NotPinned,
    /// No usable path to the executable.
    NoBinary,
    /// A pinned file is missing or cannot be read; holds its name.
    Unreadable(String),
    /// A pinned file's hash differs; holds its name.
    Mismatch(String),
    /// The install folder holds code the pin does not list (`.exe`, `.dll`, `.node`...); holds
    /// its name. The Windows loader looks beside the executable first, so it would run.
    Unexpected(String),
    /// The verified copy could not be made or does not match; holds the file name, if any.
    CopyFailed(String),
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pin {
    #[cfg(test)]
    pub archive: String,
    pub archive_sha256: String,
    pub files: BTreeMap<String, String>,
}

impl Pin {
    /// The pin compiled into this build.
    pub fn embedded() -> Result<Self, PinError> {
        Self::parse(EMBEDDED)
    }

    pub fn parse(text: &str) -> Result<Self, PinError> {
        let pin: Self = serde_json::from_str(text).map_err(|_| PinError::Malformed)?;
        let archive_ok = parse_hex32(&pin.archive_sha256).is_some();
        let files_ok = pin.files.iter().all(|(name, hash)| plain_file_name(name) && parse_hex32(hash).is_some());
        if archive_ok && files_ok { Ok(pin) } else { Err(PinError::Malformed) }
    }

    /// True once the executable itself has a pinned hash.
    pub fn is_pinned(&self) -> bool {
        self.files.keys().any(|name| name.eq_ignore_ascii_case(EXE_NAME))
    }
}

/// A name with no folder part, so a pin entry can never point outside the install folder.
fn plain_file_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 100 && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')) && !name.starts_with('.')
}

fn parse_hex32(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 || !text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

/// The executable to use: the user's `configured` path, else `default_dir\obscura.exe`.
/// Only an absolute local path to a file called `obscura.exe` is accepted (no `..`, no network
/// share, no device path), so the setting cannot name some other program.
pub fn resolve_binary(configured: Option<&str>, default_dir: Option<&Path>) -> Result<PathBuf, PinError> {
    let candidate = match configured.map(str::trim).filter(|s| !s.is_empty()) {
        Some(text) => PathBuf::from(text),
        None => default_dir.ok_or(PinError::NoBinary)?.join(EXE_NAME),
    };
    let named_right = candidate.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.eq_ignore_ascii_case(EXE_NAME));
    let mut components = candidate.components();
    let local_drive = matches!(components.next(), Some(Component::Prefix(p)) if matches!(p.kind(), std::path::Prefix::Disk(_)));
    let plain = candidate.is_absolute() && components.all(|c| matches!(c, Component::RootDir | Component::Normal(_)));
    if named_right && local_drive && plain { Ok(candidate) } else { Err(PinError::NoBinary) }
}

/// `%LOCALAPPDATA%\Godri\obscura`, the folder where the install is looked for by default.
pub fn default_dir() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(crate::store::DIR).join("obscura"))
}

/// A verified install. Keeps every file open (read-only sharing) until dropped.
#[derive(Debug)]
pub struct Verified {
    exe: PathBuf,
    _held: Vec<File>,
}

impl Verified {
    pub fn exe(&self) -> &Path {
        &self.exe
    }
}

/// Extensions of files the loader (or the helper) may run or load.
const CODE_EXTENSIONS: &[&str] = &["exe", "dll", "node", "sys", "ocx", "cpl", "scr", "com", "bat", "cmd", "ps1", "vbs", "js", "msi", "lnk"];

/// The first file in `dir` that may run code and that the pin does not list.
fn unexpected_code(pin: &Pin, dir: &Path) -> Result<Option<String>, PinError> {
    let entries = std::fs::read_dir(dir).map_err(|_| PinError::NoBinary)?;
    let mut names: Vec<String> = entries.flatten().filter(|e| !e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    Ok(names.into_iter().find(|name| {
        let code = Path::new(name).extension().and_then(|e| e.to_str()).is_some_and(|e| CODE_EXTENSIONS.iter().any(|c| e.eq_ignore_ascii_case(c)));
        code && !pin.files.keys().any(|pinned| pinned.eq_ignore_ascii_case(name))
    }))
}

/// Checks every file of `pin` in the folder of `exe` against its hash, and that the folder
/// holds no other program or library.
pub fn verify(pin: &Pin, exe: &Path) -> Result<Verified, PinError> {
    if !pin.is_pinned() {
        return Err(PinError::NotPinned);
    }
    let dir = exe.parent().ok_or(PinError::NoBinary)?;
    if let Some(extra) = unexpected_code(pin, dir)? {
        return Err(PinError::Unexpected(extra));
    }
    let mut held = Vec::with_capacity(pin.files.len());
    for (name, want) in &pin.files {
        held.push(check_file(&dir.join(name), name, want)?);
    }
    Ok(Verified { exe: dir.join(pin_exe_name(pin)), _held: held })
}

/// A fresh copy of the verified files in a folder of its own, so nothing beside the user's
/// install folder is ever on the helper's DLL search path. Its files stay open (no write
/// sharing) and the folder goes away on drop.
#[derive(Debug)]
pub struct Installed {
    exe: PathBuf,
    // Fields drop in order: the files are released before the folder is removed.
    _held: Vec<File>,
    _dir: super::process::Profile,
}

impl Installed {
    pub fn exe(&self) -> &Path {
        &self.exe
    }
}

impl Verified {
    /// Copies the pinned files into a new folder under `base` (the user's temp folder, which
    /// only they can write) and checks the copy against the pin again. The source files are
    /// still held, so what is copied is what was verified.
    pub fn install_copy(&self, pin: &Pin, base: &Path) -> Result<Installed, PinError> {
        let src = self.exe.parent().ok_or(PinError::NoBinary)?;
        let dir = super::process::Profile::create_in(base).map_err(|_| PinError::CopyFailed(String::new()))?;
        let failed = |name: &str| PinError::CopyFailed(name.to_string());
        for name in pin.files.keys() {
            std::fs::copy(src.join(name), dir.path().join(name)).map_err(|_| failed(name))?;
        }
        let mut held = Vec::with_capacity(pin.files.len());
        for (name, want) in &pin.files {
            held.push(check_file(&dir.path().join(name), name, want).map_err(|_| failed(name))?);
        }
        Ok(Installed { exe: dir.path().join(pin_exe_name(pin)), _held: held, _dir: dir })
    }
}

/// The pinned spelling of the executable's name.
fn pin_exe_name(pin: &Pin) -> &str {
    pin.files.keys().find(|n| n.eq_ignore_ascii_case(EXE_NAME)).map_or(EXE_NAME, String::as_str)
}

fn check_file(path: &Path, name: &str, want_hex: &str) -> Result<File, PinError> {
    let bad = || PinError::Unreadable(name.to_string());
    let mut file = std::fs::OpenOptions::new().read(true).share_mode(SHARE_READ_ONLY).open(path).map_err(|_| bad())?;
    let meta = file.metadata().map_err(|_| bad())?;
    if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
        return Err(bad());
    }
    let mut data = Vec::with_capacity(meta.len() as usize);
    file.read_to_end(&mut data).map_err(|_| bad())?;
    let got = crate::sha256::hash(&data).ok_or_else(bad)?;
    let want = parse_hex32(want_hex).ok_or(PinError::Malformed)?;
    if got == want { Ok(file) } else { Err(PinError::Mismatch(name.to_string())) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    fn pin_with(files: &[(&str, &str)]) -> Pin {
        let list: Vec<String> = files.iter().map(|(n, h)| format!("\"{n}\":\"{h}\"")).collect();
        let text = format!(r#"{{"version":"0.2.9","archive":"a.zip","archiveSha256":"{ABC}","files":{{{}}}}}"#, list.join(","));
        Pin::parse(&text).expect("valid pin")
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("godri-pin-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_embedded_pin_parses_and_names_the_published_archive() {
        let pin = Pin::embedded().expect("embedded pin");
        assert_eq!(pin.archive, "obscura-x86_64-windows-stealth.zip");
        assert_eq!(pin.archive_sha256.len(), 64);
    }

    #[test]
    fn a_pin_with_bad_hashes_or_paths_is_malformed() {
        let bad_hash = format!(r#"{{"version":"1","archive":"a","archiveSha256":"{ABC}","files":{{"obscura.exe":"ABC"}}}}"#);
        assert_eq!(Pin::parse(&bad_hash).unwrap_err(), PinError::Malformed);
        for name in ["..\\evil.exe", "a/b.dll", "", ".hidden"] {
            let text = format!(r#"{{"version":"1","archive":"a","archiveSha256":"{ABC}","files":{{"{}":"{ABC}"}}}}"#, name.replace('\\', "\\\\"));
            assert_eq!(Pin::parse(&text).unwrap_err(), PinError::Malformed, "{name}");
        }
        assert_eq!(Pin::parse("not json").unwrap_err(), PinError::Malformed);
    }

    #[test]
    fn without_a_pinned_exe_nothing_runs() {
        let dir = temp_dir("unpinned");
        std::fs::write(dir.join(EXE_NAME), b"abc").unwrap();
        let empty = pin_with(&[]);
        assert!(!empty.is_pinned());
        assert_eq!(verify(&empty, &dir.join(EXE_NAME)).unwrap_err(), PinError::NotPinned);
        let only_dll = pin_with(&[("x.dll", ABC)]);
        assert_eq!(verify(&only_dll, &dir.join(EXE_NAME)).unwrap_err(), PinError::NotPinned);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_matching_install_verifies_and_a_changed_file_is_refused() {
        let dir = temp_dir("match");
        std::fs::write(dir.join(EXE_NAME), b"abc").unwrap();
        std::fs::write(dir.join("v8.dll"), b"abc").unwrap();
        let pin = pin_with(&[(EXE_NAME, ABC), ("v8.dll", ABC)]);
        let ok = verify(&pin, &dir.join(EXE_NAME)).expect("verified");
        assert_eq!(ok.exe(), dir.join(EXE_NAME));
        drop(ok);
        std::fs::write(dir.join("v8.dll"), b"abd").unwrap();
        assert_eq!(verify(&pin, &dir.join(EXE_NAME)).unwrap_err(), PinError::Mismatch("v8.dll".into()));
        std::fs::write(dir.join(EXE_NAME), b"changed").unwrap();
        assert_eq!(verify(&pin, &dir.join(EXE_NAME)).unwrap_err(), PinError::Mismatch(EXE_NAME.into()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn extra_code_beside_the_exe_stops_the_start() {
        let pin = pin_with(&[(EXE_NAME, ABC)]);
        for extra in ["evil.dll", "EVIL.DLL", "helper.exe", "addon.node", "run.bat"] {
            let dir = temp_dir(&format!("extra-{extra}"));
            std::fs::write(dir.join(EXE_NAME), b"abc").unwrap();
            std::fs::write(dir.join(extra), b"x").unwrap();
            assert_eq!(verify(&pin, &dir.join(EXE_NAME)).unwrap_err(), PinError::Unexpected(extra.into()), "{extra}");
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }

    #[test]
    fn files_that_hold_no_code_and_pinned_files_in_any_case_do_not_block() {
        let dir = temp_dir("harmless");
        std::fs::write(dir.join("OBSCURA.EXE"), b"abc").unwrap();
        std::fs::write(dir.join("README.txt"), b"x").unwrap();
        std::fs::create_dir(dir.join("sub.dll")).unwrap();
        let pin = pin_with(&[(EXE_NAME, ABC)]);
        assert!(verify(&pin, &dir.join(EXE_NAME)).is_ok());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_copy_has_the_pinned_hashes_nothing_else_and_goes_away_on_drop() {
        let (src, base) = (temp_dir("copy-src"), temp_dir("copy-base"));
        std::fs::write(src.join(EXE_NAME), b"abc").unwrap();
        std::fs::write(src.join("v8.dll"), b"abc").unwrap();
        std::fs::write(src.join("notes.txt"), b"x").unwrap();
        let pin = pin_with(&[(EXE_NAME, ABC), ("v8.dll", ABC)]);
        let verified = verify(&pin, &src.join(EXE_NAME)).unwrap();
        let copy = verified.install_copy(&pin, &base).expect("copy");
        let folder = copy.exe().parent().unwrap().to_path_buf();
        assert_ne!(folder, src);
        assert_eq!(std::fs::read(copy.exe()).unwrap(), b"abc");
        let mut names: Vec<String> = std::fs::read_dir(&folder).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        assert_eq!(names, ["obscura.exe", "v8.dll"]);
        assert!(std::fs::write(copy.exe(), b"evil").is_err(), "the copy is held against writes");
        drop(copy);
        assert!(!folder.exists(), "the copy folder is removed");
        drop(verified);
        std::fs::remove_dir_all(&src).unwrap();
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn a_missing_pinned_file_is_refused() {
        let dir = temp_dir("missing");
        std::fs::write(dir.join(EXE_NAME), b"abc").unwrap();
        let pin = pin_with(&[(EXE_NAME, ABC), ("v8.dll", ABC)]);
        assert_eq!(verify(&pin, &dir.join(EXE_NAME)).unwrap_err(), PinError::Unreadable("v8.dll".into()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn verified_files_cannot_be_swapped_while_held() {
        let dir = temp_dir("held");
        std::fs::write(dir.join(EXE_NAME), b"abc").unwrap();
        let pin = pin_with(&[(EXE_NAME, ABC)]);
        let held = verify(&pin, &dir.join(EXE_NAME)).expect("verified");
        assert!(std::fs::write(dir.join(EXE_NAME), b"evil").is_err(), "writing must fail while held");
        assert!(std::fs::remove_file(dir.join(EXE_NAME)).is_err(), "deleting must fail while held");
        drop(held);
        assert!(std::fs::write(dir.join(EXE_NAME), b"later").is_ok());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_path_must_be_a_local_absolute_obscura_exe() {
        let dir = Path::new("C:\\Tools\\obscura");
        assert_eq!(resolve_binary(None, Some(dir)).unwrap(), dir.join(EXE_NAME));
        assert_eq!(resolve_binary(Some("  "), Some(dir)).unwrap(), dir.join(EXE_NAME));
        assert!(resolve_binary(Some("D:\\x\\obscura.exe"), None).is_ok());
        for bad in ["obscura.exe", "C:\\x\\..\\y\\obscura.exe", "\\\\server\\share\\obscura.exe", "\\\\?\\C:\\x\\obscura.exe", "C:\\x\\cmd.exe", "C:\\x\\obscura.exe.bat", "C:\\x\\"] {
            assert_eq!(resolve_binary(Some(bad), Some(dir)).unwrap_err(), PinError::NoBinary, "{bad}");
        }
        assert_eq!(resolve_binary(None, None).unwrap_err(), PinError::NoBinary);
    }

    #[test]
    fn prop_pin_and_resolve_binary_reject_hostile_names_and_paths() {
        crate::proptest::check("obscura_pin_paths", 0x119_0012, 300, |rng| {
            let s = rng.gen_adversarial_str(64);
            let bad_name = format!("..\\{s}");
            let text = serde_json::json!({
                "version": "1",
                "archive": "a.zip",
                "archiveSha256": ABC,
                "files": { bad_name: ABC }
            })
            .to_string();
            if !matches!(Pin::parse(&text), Err(PinError::Malformed)) {
                return Err("Pin::parse accepted traversal filename".into());
            }
            for candidate in [
                format!("\\\\server\\share\\{EXE_NAME}"),
                format!("\\\\?\\C:\\{s}\\{EXE_NAME}"),
                format!("C:\\a\\..\\b\\{EXE_NAME}"),
                format!("C:\\tools\\{s}.bat"),
            ] {
                if resolve_binary(Some(&candidate), None) != Err(PinError::NoBinary) {
                    return Err(format!("resolve_binary accepted hostile path {candidate:?}"));
                }
            }
            Ok(())
        });
    }
}
