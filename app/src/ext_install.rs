//! Getting an extension ready to install: from the Chrome Web Store (download the CRX3, check
//! id and signature, vet the zip, unpack into a staging folder) or from an unpacked folder.
//! Nothing here installs: it returns a `Prepared` for the user to confirm first. Run `prepare_*`
//! on a worker thread; they block on the network and on `tar.exe`.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};

use crate::ext_manifest::{self, Manifest};

const DOWNLOAD_HOST: &str = "clients2.google.com";
const MAX_DOWNLOAD: usize = 64 * 1024 * 1024;
const MAX_MANIFEST: u64 = 1024 * 1024;
const FALLBACK_VERSION: &str = "131.0.0.0";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, PartialEq, Eq)]
pub enum InstallError {
    BadId,
    Download,
    NotSigned,
    BadArchive,
    BadManifest,
    Disk,
}

impl InstallError {
    pub fn message(&self) -> &'static str {
        match self {
            Self::BadId => "Não reconheci esse ID ou link da Chrome Web Store.",
            Self::Download => "Não consegui baixar a extensão da Chrome Web Store.",
            Self::NotSigned => "A assinatura da extensão não confere. Nada foi instalado.",
            Self::BadArchive => "O pacote da extensão é inválido ou inseguro. Nada foi instalado.",
            Self::BadManifest => "A pasta ou o pacote não tem um manifest.json válido.",
            Self::Disk => "Não consegui gravar a extensão no disco.",
        }
    }
}

/// Where an extension waits for the user's answer.
#[derive(Debug)]
pub enum Source {
    /// Unpacked by us under the staging folder; becomes `extensions\<id>\<version>`.
    Staged { id: String, dir: PathBuf },
    /// A folder the user picked; used where it is.
    Folder(PathBuf),
}

#[derive(Debug)]
pub struct Prepared {
    pub name: String,
    pub version: String,
    pub lines: Vec<String>,
    pub source: Source,
}

/// An extension id from what the user typed: the id itself or a Web Store address.
pub fn parse_input(text: &str) -> Option<String> {
    let text = text.trim();
    if crate::crx::is_extension_id(text) {
        return Some(text.to_string());
    }
    let rest = text.strip_prefix("https://")?;
    let (host, path) = rest.split_once('/')?;
    if host != "chromewebstore.google.com" && host != "chrome.google.com" {
        return None;
    }
    let path = path.split(['?', '#']).next().unwrap_or("");
    path.split('/').find(|segment| crate::crx::is_extension_id(segment)).map(str::to_string)
}

/// Path and query of the update service request that answers with the CRX.
pub fn download_path(id: &str, product_version: &str) -> String {
    format!("/service/update2/crx?response=redirect&prodversion={product_version}&acceptformat=crx2,crx3&x=id%3D{id}%26uc")
}

fn runtime_version() -> String {
    let mut raw = windows::core::PWSTR::null();
    // SAFETY: `raw` receives a string that `take_pwstr` frees.
    let read = unsafe { webview2_com::Microsoft::Web::WebView2::Win32::GetAvailableCoreWebView2BrowserVersionString(windows::core::PCWSTR::null(), &mut raw) };
    let text = read.is_ok().then(|| webview2_com::take_pwstr(raw)).unwrap_or_default();
    let version = text.split(' ').next().unwrap_or("").to_string();
    if !version.is_empty() && version.bytes().all(|b| b.is_ascii_digit() || b == b'.') { version } else { FALLBACK_VERSION.to_string() }
}

fn root() -> Option<PathBuf> {
    crate::profiles::extensions_dir()
}

fn staging_dir(root: &Path) -> PathBuf {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    root.join(".staging").join(format!("{}-{nanos}", std::process::id()))
}

/// How often the watchdog measures the staging folder while `tar.exe` runs.
const POLL: std::time::Duration = std::time::Duration::from_millis(50);

/// Unpacks with the `tar.exe` that ships with Windows (it reads zip). The archive was vetted
/// first, a watchdog stops the unpacking when the real size passes the cap, and the result is
/// checked again afterwards.
fn unpack(zip: &[u8], dir: &Path) -> Result<(), InstallError> {
    let archive = dir.with_extension("zip");
    std::fs::create_dir_all(dir).map_err(|_| InstallError::Disk)?;
    std::fs::write(&archive, zip).map_err(|_| InstallError::Disk)?;
    let tar = Path::new(&std::env::var_os("SystemRoot").unwrap_or_default()).join("System32").join("tar.exe");
    let mut command = std::process::Command::new(tar);
    command.arg("-xf").arg(&archive).arg("-C").arg(dir).creation_flags(CREATE_NO_WINDOW);
    let outcome = run_capped(command, dir, crate::zip_check::MAX_UNPACKED);
    let _ = std::fs::remove_file(&archive);
    if outcome != Run::Done || !tree_is_plain(dir, crate::zip_check::MAX_UNPACKED) {
        let _ = std::fs::remove_dir_all(dir);
        return Err(InstallError::BadArchive);
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
enum Run {
    Done,
    Failed,
    TooBig,
}

/// Runs `command` and kills it as soon as the files under `dir` add up to more than `cap`
/// bytes. The central directory of a zip can lie about sizes; this measures what lands on disk.
fn run_capped(mut command: std::process::Command, dir: &Path, cap: u64) -> Run {
    let Ok(mut child) = command.spawn() else { return Run::Failed };
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return if status.success() { Run::Done } else { Run::Failed },
            Ok(None) if folder_bytes(dir) > cap => {
                let _ = child.kill();
                let _ = child.wait();
                return Run::TooBig;
            }
            Ok(None) => std::thread::sleep(POLL),
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return Run::Failed;
            }
        }
    }
}

/// Bytes of regular files under `dir`; links and unreadable folders count as zero.
fn folder_bytes(dir: &Path) -> u64 {
    let (mut pending, mut total) = (vec![dir.to_path_buf()], 0u64);
    while let Some(folder) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else { continue };
        for entry in entries.flatten() {
            let Ok(meta) = entry.path().symlink_metadata() else { continue };
            if meta.is_dir() {
                pending.push(entry.path());
            } else if meta.is_file() {
                total += meta.len();
            }
        }
    }
    total
}

/// True when the folder holds only regular files and folders (no links) within the size cap.
fn tree_is_plain(dir: &Path, cap: u64) -> bool {
    let (mut pending, mut total) = (vec![dir.to_path_buf()], 0u64);
    while let Some(folder) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else { return false };
        for entry in entries.flatten() {
            let Ok(meta) = entry.path().symlink_metadata() else { return false };
            if meta.is_dir() && !meta.file_type().is_symlink() {
                pending.push(entry.path());
            } else if meta.is_file() {
                total += meta.len();
            } else {
                return false;
            }
        }
        if total > cap {
            return false;
        }
    }
    true
}

fn read_limited(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    let text = (meta.is_file() && meta.len() <= MAX_MANIFEST).then(|| std::fs::read_to_string(path).ok()).flatten()?;
    Some(text.trim_start_matches('\u{feff}').to_string())
}

/// The manifest of the extension unpacked in `dir`.
fn read_manifest(dir: &Path) -> Result<Manifest, InstallError> {
    let json = read_limited(&dir.join("manifest.json")).ok_or(InstallError::BadManifest)?;
    let messages = ext_manifest::default_locale(&json).and_then(|locale| read_limited(&dir.join("_locales").join(locale).join("messages.json")));
    ext_manifest::parse(&json, messages.as_deref()).ok_or(InstallError::BadManifest)
}

fn prepared(manifest: Manifest, source: Source) -> Prepared {
    Prepared { lines: ext_manifest::summary(&manifest), name: manifest.name, version: manifest.version, source }
}

/// Downloads extension `id`, checks it and unpacks it into a staging folder.
pub fn prepare_store(id: &str) -> Result<Prepared, InstallError> {
    let bytes = crate::http_get::get(DOWNLOAD_HOST, &download_path(id, &runtime_version()), MAX_DOWNLOAD).map_err(|_| InstallError::Download)?;
    let crx = crate::crx::parse(&bytes).map_err(|_| InstallError::NotSigned)?;
    let proof = crate::crx::check_id(&crx, id).map_err(|_| InstallError::NotSigned)?;
    if !crate::crx_sig::verify(&crx, proof) {
        return Err(InstallError::NotSigned);
    }
    crate::zip_check::check(crx.zip).map_err(|_| InstallError::BadArchive)?;
    let dir = staging_dir(&root().ok_or(InstallError::Disk)?);
    let result = unpack(crx.zip, &dir).and_then(|()| read_manifest(&dir));
    match result {
        Ok(manifest) => Ok(prepared(manifest, Source::Staged { id: id.to_string(), dir })),
        Err(error) => {
            let _ = std::fs::remove_dir_all(&dir);
            Err(error)
        }
    }
}

/// Reads the unpacked extension in `folder`, which stays where it is.
pub fn prepare_folder(folder: &Path) -> Result<Prepared, InstallError> {
    let manifest = read_manifest(folder)?;
    Ok(prepared(manifest, Source::Folder(folder.to_path_buf())))
}

/// Moves a staged extension to `extensions\<id>\<version>` and returns that folder.
pub fn commit(prepared: &Prepared) -> Result<PathBuf, InstallError> {
    match &prepared.source {
        Source::Folder(path) => Ok(path.clone()),
        Source::Staged { id, dir } => {
            let target = root().ok_or(InstallError::Disk)?.join(id).join(&prepared.version);
            let _ = std::fs::remove_dir_all(&target);
            std::fs::create_dir_all(target.parent().ok_or(InstallError::Disk)?).map_err(|_| InstallError::Disk)?;
            std::fs::rename(dir, &target).map_err(|_| InstallError::Disk)?;
            Ok(target)
        }
    }
}

/// Throws a staged extension away (the user said no, or the install failed).
pub fn discard(prepared: &Prepared) {
    if let Source::Staged { dir, .. } = &prepared.source {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Deletes the files we unpacked for extension `id`; extensions loaded from the user's own
/// folders are never touched. The remembered folder (if any) is forgotten too.
pub fn delete_files(id: &str) {
    if crate::crx::is_extension_id(id) {
        crate::extensions::forget_folder(id);
    }
    if let (true, Some(root)) = (crate::crx::is_extension_id(id), root()) {
        let _ = std::fs::remove_dir_all(root.join(id));
    }
}

/// The text of the confirmation box.
pub fn question(prepared: &Prepared, agent_mode: bool) -> String {
    let access = if prepared.lines.is_empty() { "Nenhuma permissão especial.".to_string() } else { prepared.lines.iter().map(|l| format!("  - {l}")).collect::<Vec<_>>().join("\n") };
    let agent = if agent_mode { "\n\nO modo agente está ligado: a extensão também roda nas abas que o agente controla." } else { "" };
    format!("Instalar a extensão \"{}\" (versão {})?\n\nEla poderá:\n{access}\n\nExtensões são código de terceiros que roda no navegador.{agent}", prepared.name, prepared.version)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "ddkjiahejlhfcafbddmgiahcphecmpfh";

    #[test]
    fn the_id_comes_from_a_bare_id_or_a_store_address() {
        assert_eq!(parse_input(ID).as_deref(), Some(ID));
        assert_eq!(parse_input(&format!("  {ID}\n")).as_deref(), Some(ID));
        assert_eq!(parse_input(&format!("https://chromewebstore.google.com/detail/ublock-origin-lite/{ID}?hl=pt-BR")).as_deref(), Some(ID));
        assert_eq!(parse_input(&format!("https://chrome.google.com/webstore/detail/{ID}#x")).as_deref(), Some(ID));
    }

    #[test]
    fn other_hosts_and_junk_are_not_ids() {
        for bad in ["", "hello", "https://evil.example/detail/ddkjiahejlhfcafbddmgiahcphecmpfh", "http://chromewebstore.google.com/detail/x/ddkjiahejlhfcafbddmgiahcphecmpfh", "https://chromewebstore.google.com.evil.com/ddkjiahejlhfcafbddmgiahcphecmpfh", "https://chromewebstore.google.com/detail/short"] {
            assert_eq!(parse_input(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_download_request_names_the_id_and_formats() {
        let path = download_path(ID, "131.0.0.0");
        assert!(path.starts_with("/service/update2/crx?response=redirect&prodversion=131.0.0.0&acceptformat=crx2,crx3&x=id%3D"));
        assert!(path.ends_with(&format!("{ID}%26uc")));
    }

    #[test]
    fn the_question_lists_name_version_and_every_permission() {
        let prepared = Prepared { name: "Dark Reader".into(), version: "4.9".into(), lines: vec!["Ver abas".into(), "Rodar código".into()], source: Source::Folder(PathBuf::from("x")) };
        let text = question(&prepared, false);
        assert!(!text.contains("agente"));
        assert!(question(&prepared, true).contains("abas que o agente controla"));
        assert!(text.contains("\"Dark Reader\"") && text.contains("4.9") && text.contains("  - Ver abas") && text.contains("  - Rodar código"));
        let none = Prepared { lines: vec![], ..prepared };
        assert!(question(&none, false).contains("Nenhuma permissão especial"));
    }

    #[test]
    fn a_folder_with_a_manifest_is_read_and_one_without_is_refused() {
        let dir = std::env::temp_dir().join(format!("godri-ext-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(prepare_folder(&dir).err(), Some(InstallError::BadManifest));
        std::fs::write(dir.join("manifest.json"), "\u{feff}{\"name\":\"T\",\"version\":\"1.0\",\"permissions\":[\"tabs\"]}").unwrap();
        let ok = prepare_folder(&dir).expect("prepared");
        assert_eq!((ok.name.as_str(), ok.version.as_str()), ("T", "1.0"));
        assert_eq!(ok.lines.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_tree_with_only_plain_files_is_accepted() {
        let dir = std::env::temp_dir().join(format!("godri-tree-test-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub").join("a.js"), "1").unwrap();
        assert!(tree_is_plain(&dir, 10));
        assert!(!tree_is_plain(&dir, 0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("godri-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_watchdog_kills_a_process_that_writes_past_the_cap() {
        let dir = scratch("cap-kill");
        let mut command = std::process::Command::new("powershell");
        let script = format!("[IO.File]::WriteAllBytes('{}', (New-Object byte[] 2000000)); Start-Sleep 60", dir.join("big.bin").display());
        command.args(["-NoProfile", "-Command", &script]).creation_flags(CREATE_NO_WINDOW);
        let started = std::time::Instant::now();
        assert_eq!(run_capped(command, &dir, 1_000_000), Run::TooBig);
        assert!(started.elapsed() < std::time::Duration::from_secs(30), "the process was not killed");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_process_under_the_cap_finishes_normally_and_a_failing_one_is_reported() {
        let dir = scratch("cap-ok");
        let quick = |code: &str| {
            let mut command = std::process::Command::new("cmd");
            command.args(["/c", code]).creation_flags(CREATE_NO_WINDOW);
            command
        };
        assert_eq!(run_capped(quick("exit 0"), &dir, 1_000_000), Run::Done);
        assert_eq!(run_capped(quick("exit 3"), &dir, 1_000_000), Run::Failed);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_zip_that_inflates_past_the_cap_is_refused() {
        let work = scratch("bomb");
        std::fs::write(work.join("zeros.bin"), vec![0u8; 3_000_000]).unwrap();
        let tar = Path::new(&std::env::var_os("SystemRoot").unwrap_or_default()).join("System32").join("tar.exe");
        let made = std::process::Command::new(&tar).args(["-a", "-cf", "bomb.zip", "zeros.bin"]).current_dir(&work).creation_flags(CREATE_NO_WINDOW).status();
        assert!(made.is_ok_and(|s| s.success()));
        assert!(std::fs::metadata(work.join("bomb.zip")).unwrap().len() < 100_000, "the test zip should be tiny");
        let dir = work.join("out");
        std::fs::create_dir_all(&dir).unwrap();
        let mut command = std::process::Command::new(&tar);
        command.arg("-xf").arg(work.join("bomb.zip")).arg("-C").arg(&dir).creation_flags(CREATE_NO_WINDOW);
        let outcome = run_capped(command, &dir, 1_000_000);
        assert!(outcome == Run::TooBig || !tree_is_plain(&dir, 1_000_000), "{outcome:?}");
        let _ = std::fs::remove_dir_all(&work);
    }

    /// Needs the network: `cargo test -- --ignored store_package`. Real download, id, signature,
    /// zip vetting and unpack of uBlock Origin Lite, without installing it.
    #[test]
    #[ignore]
    fn store_package_is_downloaded_verified_and_unpacked() {
        let prepared = prepare_store(ID).expect("prepared");
        assert!(prepared.name.to_lowercase().contains("ublock"), "{}", prepared.name);
        assert!(!prepared.lines.is_empty());
        discard(&prepared);
    }
}
