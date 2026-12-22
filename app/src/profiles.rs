//! Perfis (opcao A): raizes de dados separadas por slug, registro local em
//! `%APPDATA%\Godri\profiles.json` e avatar deterministico (iniciais + cor).
//! O perfil padrao continua usando `%APPDATA%\Godri` sem migracao.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

use serde::{Deserialize, Serialize};

use crate::store;

pub const DEFAULT_SLUG: &str = "default";
pub const DEFAULT_NAME: &str = "Padrão";
pub const DEFAULT_COLOR: &str = "#6f9fd8";
pub const PROFILE_COLORS: &[&str] = &[
    "#ef7d42", "#4fa3a5", "#6f9fd8", "#8fb36a", "#d9a441", "#c9788a", "#c27a5a", "#4d7cfe",
];
const NAME_MAX: usize = 40;
const SLUG_MAX: usize = 32;
/// How long a registry operation waits for another Godri process. The mutex is
/// held only for small file operations, but a slow antivirus or disk can delay it.
const LOCK_TIMEOUT_MS: u32 = 15_000;
/// The only files copied from the default profile when the user asks for it:
/// bookmarks, history and settings. Never passwords, cookies, keys or sessions.
pub const COPY_FILES: &[&str] = &["bookmarks.json", "history.json", "settings.json"];
const RESERVED_SLUGS: &[&str] = &[
    "default", "agent", "con", "prn", "aux", "nul",
    "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8", "com9",
    "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

static ACTIVE: RwLock<Option<String>> = RwLock::new(None);

/// Metadados de um perfil nomeado, como ficam em `profiles.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub slug: String,
    pub name: String,
    pub color: String,
    pub created: i64,
}

/// O que a UI/estado ve de um perfil (ativo ou da lista).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileView {
    pub slug: String,
    pub name: String,
    pub initials: String,
    pub color: String,
    pub is_default: bool,
    pub active: bool,
}

impl Default for ProfileView {
    fn default() -> Self {
        default_view(true)
    }
}

pub fn default_view(active: bool) -> ProfileView {
    ProfileView {
        slug: DEFAULT_SLUG.to_string(),
        name: DEFAULT_NAME.to_string(),
        initials: initials(DEFAULT_NAME),
        color: DEFAULT_COLOR.to_string(),
        is_default: true,
        active,
    }
}

fn view_of(profile: &Profile, active: bool) -> ProfileView {
    ProfileView {
        slug: profile.slug.clone(),
        name: profile.name.clone(),
        initials: initials(&profile.name),
        color: profile.color.clone(),
        is_default: false,
        active,
    }
}

pub fn validate_slug(slug: &str) -> Result<(), &'static str> {
    if slug.is_empty() || slug.len() > SLUG_MAX {
        return Err("Use de 1 a 32 caracteres no slug do perfil.");
    }
    let bytes = slug.as_bytes();
    if !bytes[0].is_ascii_alphanumeric() || !bytes[bytes.len() - 1].is_ascii_alphanumeric() {
        return Err("O slug deve comecar e terminar por letra ou digito.");
    }
    if !bytes.iter().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-') {
        return Err("Use apenas minusculas, digitos e hifen no slug.");
    }
    if RESERVED_SLUGS.iter().any(|r| r.eq_ignore_ascii_case(slug)) {
        return Err("Esse nome de perfil e reservado.");
    }
    Ok(())
}

pub fn valid_color(color: &str) -> bool {
    color.len() == 7
        && color.starts_with('#')
        && color[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn validate_name(name: &str) -> Result<String, &'static str> {
    let clean = name.trim();
    if clean.is_empty() || clean.chars().count() > NAME_MAX {
        return Err("Use um nome de 1 a 40 caracteres.");
    }
    if clean.chars().any(|c| c.is_control()) {
        return Err("O nome do perfil tem caracteres invalidos.");
    }
    Ok(clean.to_string())
}

/// Iniciais do avatar: primeira letra de ate duas palavras (ou o primeiro
/// caractere util), em maiusculas. Deterministico a partir do nome.
pub fn initials(name: &str) -> String {
    let mut out = String::new();
    for word in name.split_whitespace() {
        if let Some(c) = word.chars().find(|c| c.is_alphanumeric()) {
            if out.chars().count() < 2 {
                out.extend(c.to_uppercase());
            }
        }
    }
    if out.is_empty() {
        if let Some(c) = name.trim().chars().find(|c| c.is_alphanumeric()) {
            out.extend(c.to_uppercase());
        }
    }
    if out.is_empty() {
        out.push('?');
    }
    out
}

pub fn palette_color(index: usize) -> &'static str {
    PROFILE_COLORS[index % PROFILE_COLORS.len()]
}

/// Slug seguro derivado do nome de exibicao (usado pela criacao na UI/CLI).
pub fn slug_from_name(name: &str) -> String {
    let mut slug = String::new();
    let mut dash = false;
    for c in name.trim().chars() {
        let c = c.to_ascii_lowercase();
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            if dash && !slug.is_empty() && slug.len() < SLUG_MAX {
                slug.push('-');
            }
            dash = false;
            if slug.len() < SLUG_MAX {
                slug.push(c);
            }
        } else if c.is_whitespace() || c == '-' || c == '_' || c == '.' {
            dash = true;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    if slug.is_empty() {
        slug.push_str("perfil");
    }
    if validate_slug(&slug).is_err() {
        if RESERVED_SLUGS.iter().any(|r| r.eq_ignore_ascii_case(&slug)) {
            let cut = SLUG_MAX.saturating_sub(7);
            slug.truncate(cut.min(slug.len()));
            slug.push_str("-perfil");
            while slug.len() > SLUG_MAX {
                slug.pop();
            }
        } else {
            slug = format!("p{}", slug.chars().take(SLUG_MAX - 1).collect::<String>());
        }
    }
    slug
}

fn display_name_for_slug(slug: &str) -> String {
    let words: Vec<String> = slug
        .split('-')
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut chars = w.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect();
    let joined = words.join(" ");
    if joined.is_empty() || joined.chars().count() > NAME_MAX {
        slug.chars().take(NAME_MAX).collect()
    } else {
        joined
    }
}

// ---- registro local ----

pub fn registry_path_in(roaming: &Path) -> PathBuf {
    store::resolve_dir(roaming).join("profiles.json")
}

/// Le o registro; arquivo ausente ou corrompido vira lista vazia (o corrompido
/// vai para `.corrupt`, como os demais arquivos).
pub fn load_registry_in(roaming: &Path) -> Vec<Profile> {
    let file = registry_path_in(roaming);
    let Some(text) = store::read_text(&file) else {
        return Vec::new();
    };
    let Ok(mut list) = serde_json::from_str::<Vec<Profile>>(&text) else {
        store::set_aside(&file);
        return Vec::new();
    };
    let mut seen = std::collections::HashSet::new();
    list.retain_mut(|p| {
        if validate_slug(&p.slug).is_err() || !seen.insert(p.slug.clone()) {
            return false;
        }
        if let Ok(clean) = validate_name(&p.name) {
            p.name = clean;
        } else {
            p.name = display_name_for_slug(&p.slug);
        }
        if !valid_color(&p.color) {
            p.color = DEFAULT_COLOR.to_string();
        }
        true
    });
    list
}

pub fn save_registry_in(roaming: &Path, list: &[Profile]) -> io::Result<()> {
    let file = registry_path_in(roaming);
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let bytes = serde_json::to_vec(list).map_err(io::Error::other)?;
    store::write_atomic(&file, &bytes)
}

/// Serializes registry read-modify-write across Godri processes (two profiles
/// starting together must both land in `profiles.json`). The OS releases the
/// named mutex automatically if a process dies.
struct RegistryLock(windows::Win32::Foundation::HANDLE);

impl Drop for RegistryLock {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::System::Threading::ReleaseMutex(self.0);
            let _ = windows::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

/// True when the wait granted ownership, either normally or after a writer
/// process died holding the mutex (WaitForSingleObject reports WAIT_ABANDONED).
fn lock_acquired(wait: windows::Win32::Foundation::WAIT_EVENT) -> bool {
    wait == windows::Win32::Foundation::WAIT_OBJECT_0 || wait == windows::Win32::Foundation::WAIT_ABANDONED
}

fn lock_registry() -> Result<RegistryLock, &'static str> {
    use windows::core::HSTRING;
    use windows::Win32::System::Threading::{CreateMutexW, WaitForSingleObject};
    let name = HSTRING::from("Local\\Godri.ProfilesRegistry");
    // SAFETY: plain named mutex; the handle is closed in `RegistryLock::drop`.
    let handle = unsafe { CreateMutexW(None, false, &name) }
        .map_err(|_| "Nao foi possivel acessar o registro de perfis.")?;
    // SAFETY: `handle` is a valid mutex handle until CloseHandle in Drop.
    let wait = unsafe { WaitForSingleObject(handle, LOCK_TIMEOUT_MS) };
    if !lock_acquired(wait) {
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(handle);
        }
        return Err("Nao foi possivel acessar o registro de perfis.");
    }
    Ok(RegistryLock(handle))
}

fn unique_slug_in(list: &[Profile], base: &str, on_disk: impl Fn(&str) -> bool) -> String {
    let taken = |slug: &str| list.iter().any(|p| p.slug == slug) || on_disk(slug);
    if validate_slug(base).is_ok() && !taken(base) {
        return base.to_string();
    }
    for n in 2..1000 {
        let suffix = format!("-{n}");
        let cut = SLUG_MAX.saturating_sub(suffix.len()).min(base.len());
        let mut candidate = base.chars().take(cut).collect::<String>();
        while candidate.ends_with('-') {
            candidate.pop();
        }
        candidate.push_str(&suffix);
        if validate_slug(&candidate).is_ok() && !taken(&candidate) {
            return candidate;
        }
    }
    format!("perfil-{}", list.len() + 1)
}

/// Cria um perfil nomeado: valida, cria as pastas (dados + local) e so entao
/// grava o registro. Falha no registro remove as pastas recem-criadas.
pub fn create_profile_in(
    roaming: &Path,
    local: &Path,
    slug: &str,
    name: &str,
    color: &str,
    now: i64,
) -> Result<Profile, &'static str> {
    let _lock = lock_registry()?;
    create_profile_locked(roaming, local, slug, name, color, now, false)
}

/// Copies the allowlisted default-profile files into a new profile folder.
/// Only `COPY_FILES` are read; everything else (cookies, passwords, keys,
/// sessions, extensions, WebView2, Servo) stays behind.
fn copy_default_data(roaming: &Path, dest: &Path) -> io::Result<()> {
    let source = store::resolve_dir(roaming);
    for name in COPY_FILES {
        let file = source.join(name);
        // A save still queued is newer than the disk; taking it from memory never waits.
        let bytes = match crate::writer::queued(&file) {
            Some(Some(bytes)) => bytes,
            Some(None) => continue,
            None => {
                let Ok(meta) = std::fs::symlink_metadata(&file) else { continue };
                if !meta.file_type().is_file() || meta.file_type().is_symlink() {
                    continue;
                }
                std::fs::read(&file)?
            }
        };
        store::write_atomic(&dest.join(name), &bytes)?;
    }
    Ok(())
}

/// Whether `dir` holds anything; one that cannot be listed counts as holding something.
fn has_content(dir: &Path) -> bool {
    match std::fs::read_dir(dir) {
        Ok(mut entries) => entries.next().is_some(),
        Err(e) => e.kind() != std::io::ErrorKind::NotFound,
    }
}

fn create_profile_locked(
    roaming: &Path,
    local: &Path,
    slug: &str,
    name: &str,
    color: &str,
    now: i64,
    copy_default: bool,
) -> Result<Profile, &'static str> {
    validate_slug(slug)?;
    let name = validate_name(name)?;
    if !valid_color(color) {
        return Err("Cor de perfil invalida.");
    }
    let mut list = load_registry_in(roaming);
    // Without the list, the folders of an existing profile could be taken for a new one.
    if crate::writer::is_sealed(&registry_path_in(roaming)) {
        return Err("Nao foi possivel ler o registro de perfis.");
    }
    if list.iter().any(|p| p.slug == slug) {
        return Err("Ja existe um perfil com esse slug.");
    }
    let data = data_root_for(roaming, slug);
    let local_root = local_root_for(local, slug);
    let data_existed = data.exists();
    let local_existed = local_root.exists();
    let cleanup = || {
        if !data_existed {
            let _ = std::fs::remove_dir_all(&data);
        }
        if !local_existed {
            let _ = std::fs::remove_dir_all(&local_root);
        }
    };
    if copy_default && has_content(&data) {
        return Err("A pasta desse perfil ja tem dados.");
    }
    if std::fs::create_dir_all(&data).is_err() {
        cleanup();
        return Err("Nao foi possivel criar a pasta do perfil.");
    }
    if std::fs::create_dir_all(webview_dir_for(local, slug)).is_err()
        || std::fs::create_dir_all(local_root.join("extensions")).is_err()
    {
        cleanup();
        return Err("Nao foi possivel criar a pasta local do perfil.");
    }
    if copy_default && copy_default_data(roaming, &data).is_err() {
        cleanup();
        return Err("Nao foi possivel copiar os dados do perfil padrao.");
    }
    let profile = Profile { slug: slug.to_string(), name, color: color.to_string(), created: now };
    list.push(profile.clone());
    if save_registry_in(roaming, &list).is_err() {
        cleanup();
        return Err("Nao foi possivel registrar o perfil.");
    }
    Ok(profile)
}

/// Cria o proximo perfil (nome digitado ou "Perfil N"), com slug unico e a
/// proxima cor da paleta.
pub fn create_next_profile_in(
    roaming: &Path,
    local: &Path,
    requested_name: Option<&str>,
    now: i64,
) -> Result<Profile, &'static str> {
    create_next_profile_with_copy_in(roaming, local, requested_name, false, now)
}

/// Creates the next profile, optionally copying bookmarks, history and settings
/// from the default profile (never cookies, passwords or keys).
pub fn create_next_profile_with_copy_in(
    roaming: &Path,
    local: &Path,
    requested_name: Option<&str>,
    copy_default: bool,
    now: i64,
) -> Result<Profile, &'static str> {
    let _lock = lock_registry()?;
    let list = load_registry_in(roaming);
    let name = match requested_name.map(str::trim).filter(|s| !s.is_empty()) {
        Some(name) => validate_name(name)?,
        None => {
            let mut n = list.len() + 1;
            loop {
                let candidate = format!("Perfil {n}");
                if !list.iter().any(|p| p.name.eq_ignore_ascii_case(&candidate)) {
                    break candidate;
                }
                n += 1;
            }
        }
    };
    let base = slug_from_name(&name);
    // A folder left by a lost registry entry belongs to someone else: it is skipped.
    let slug = unique_slug_in(&list, &base, |slug| data_root_for(roaming, slug).exists() || local_root_for(local, slug).exists());
    let color = palette_color(list.len());
    create_profile_locked(roaming, local, &slug, &name, color, now, copy_default)
}

/// Registra o perfil na primeira vez que um slug e usado na linha de comando.
pub fn ensure_registered_in(
    roaming: &Path,
    local: &Path,
    slug: &str,
    now: i64,
) -> Result<Profile, &'static str> {
    validate_slug(slug)?;
    let _lock = lock_registry()?;
    let list = load_registry_in(roaming);
    if let Some(profile) = list.iter().find(|p| p.slug == slug) {
        let _ = std::fs::create_dir_all(data_root_for(roaming, slug));
        let _ = std::fs::create_dir_all(local_root_for(local, slug));
        return Ok(profile.clone());
    }
    let name = display_name_for_slug(slug);
    let color = palette_color(list.len());
    create_profile_locked(roaming, local, slug, &name, color, now, false)
}

/// Renames a named profile: the display name and avatar initials change, while
/// the slug, folders, color and creation time stay exactly the same.
pub fn rename_profile_in(roaming: &Path, slug: &str, new_name: &str) -> Result<Profile, &'static str> {
    if slug == DEFAULT_SLUG {
        return Err("O perfil padrao nao pode ser renomeado.");
    }
    validate_slug(slug)?;
    let name = validate_name(new_name)?;
    let _lock = lock_registry()?;
    let mut list = load_registry_in(roaming);
    let profile = list
        .iter_mut()
        .find(|p| p.slug == slug)
        .ok_or("Perfil nao encontrado.")?;
    profile.name = name;
    let out = profile.clone();
    save_registry_in(roaming, &list).map_err(|_| "Nao foi possivel salvar o perfil.")?;
    Ok(out)
}

/// Moves a profile folder aside while the registry commit happens, so a failed
/// registry write restores both folders untouched.
fn stage_dir(path: &Path, stage: &Path) -> io::Result<bool> {
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
        Ok(meta) if meta.file_type().is_symlink() || !meta.is_dir() => Err(io::Error::other("not a profile folder")),
        Ok(_) => {
            if std::fs::symlink_metadata(stage).is_ok() {
                std::fs::remove_dir_all(stage)?;
            }
            std::fs::rename(path, stage)?;
            Ok(true)
        }
    }
}

fn unstage_dir(path: &Path, stage: &Path, moved: bool) {
    if moved {
        let _ = std::fs::rename(stage, path);
    }
}

/// Removes a named profile: never the default, never the active one. The
/// folders are moved aside first, the registry entry is removed atomically and
/// only then are the staged folders deleted; any failure before the commit
/// restores the folders and keeps the registry intact.
pub fn remove_profile_in(
    roaming: &Path,
    local: &Path,
    slug: &str,
    active: Option<&str>,
) -> Result<Profile, &'static str> {
    if slug == DEFAULT_SLUG {
        return Err("O perfil padrao nao pode ser removido.");
    }
    validate_slug(slug)?;
    if active == Some(slug) {
        return Err("Feche este perfil antes de remover.");
    }
    let _lock = lock_registry()?;
    let list = load_registry_in(roaming);
    let pos = list.iter().position(|p| p.slug == slug).ok_or("Perfil nao encontrado.")?;
    let removed = list[pos].clone();
    let next: Vec<Profile> = list.into_iter().filter(|p| p.slug != slug).collect();
    let data = data_root_for(roaming, slug);
    let local_root = local_root_for(local, slug);
    let data_stage = data.with_file_name(format!(".removing-{slug}-data"));
    let local_stage = local_root.with_file_name(format!(".removing-{slug}-local"));
    let data_moved = stage_dir(&data, &data_stage).map_err(|_| "Nao foi possivel remover as pastas do perfil.")?;
    let local_moved = match stage_dir(&local_root, &local_stage) {
        Ok(moved) => moved,
        Err(_) => {
            unstage_dir(&data, &data_stage, data_moved);
            return Err("Nao foi possivel remover as pastas do perfil.");
        }
    };
    if save_registry_in(roaming, &next).is_err() {
        unstage_dir(&data, &data_stage, data_moved);
        unstage_dir(&local_root, &local_stage, local_moved);
        return Err("Nao foi possivel remover o perfil.");
    }
    let mut deleted = true;
    for (stage, moved) in [(&data_stage, data_moved), (&local_stage, local_moved)] {
        if moved && std::fs::remove_dir_all(stage).is_err() {
            deleted = false;
        }
    }
    if !deleted {
        return Err("Perfil removido do registro, mas nao foi possivel apagar todas as pastas.");
    }
    Ok(removed)
}

pub fn update_color_in(roaming: &Path, slug: &str, color: &str) -> Result<Profile, &'static str> {
    let _lock = lock_registry()?;
    update_color_locked(roaming, slug, color)
}

fn update_color_locked(roaming: &Path, slug: &str, color: &str) -> Result<Profile, &'static str> {
    if !valid_color(color) {
        return Err("Cor de perfil invalida.");
    }
    let mut list = load_registry_in(roaming);
    let profile = list
        .iter_mut()
        .find(|p| p.slug == slug)
        .ok_or("Perfil nao encontrado.")?;
    profile.color = color.to_string();
    let out = profile.clone();
    save_registry_in(roaming, &list).map_err(|_| "Nao foi possivel salvar o perfil.")?;
    Ok(out)
}

fn next_color(current: &str) -> &'static str {
    let index = PROFILE_COLORS
        .iter()
        .position(|c| c.eq_ignore_ascii_case(current))
        .map(|i| i + 1)
        .unwrap_or(0);
    palette_color(index)
}

/// Cicla a cor do perfil ativo (so perfis nomeados).
pub fn cycle_active_color_in(roaming: &Path, active: &str) -> Result<Profile, &'static str> {
    if active == DEFAULT_SLUG || validate_slug(active).is_err() {
        return Err("O perfil padrao nao tem cor propria.");
    }
    let _lock = lock_registry()?;
    let list = load_registry_in(roaming);
    let current = list
        .iter()
        .find(|p| p.slug == active)
        .ok_or("Perfil nao encontrado.")?;
    let next = next_color(&current.color);
    update_color_locked(roaming, active, next)
}

// ---- caminhos por perfil ----

/// Dados proprios do perfil (`%APPDATA%\Godri\profiles\<slug>`). Named profiles
/// never use the legacy Tandem fallback: their data is always under `Godri`.
pub fn data_root_for(roaming: &Path, slug: &str) -> PathBuf {
    roaming.join(store::DIR).join("profiles").join(slug)
}

/// Raiz local do perfil (`%LOCALAPPDATA%\Godri\profiles\<slug>`).
pub fn local_root_for(local: &Path, slug: &str) -> PathBuf {
    local.join(store::DIR).join("profiles").join(slug)
}

/// Pasta do perfil WebView2 do perfil nomeado.
pub fn webview_dir_for(local: &Path, slug: &str) -> PathBuf {
    local_root_for(local, slug).join("webview2")
}

/// Origem das extensoes descompactadas: compartilhada no padrao (como hoje),
/// por perfil nos nomeados.
pub fn extensions_dir_for(local: &Path, slug: Option<&str>) -> PathBuf {
    match slug {
        Some(slug) => local_root_for(local, slug).join("extensions"),
        None => store::resolve_dir(local).join("extensions"),
    }
}

/// `config_dir` do Servo para perfis nomeados; o padrao segue sem (memoria).
pub fn servo_dir_for(local: &Path, slug: Option<&str>) -> Option<PathBuf> {
    slug.map(|slug| local_root_for(local, slug).join("servo"))
}

// ---- ativacao no processo ----

fn validate_profile_arg(value: &str) -> Result<(), String> {
    if value == DEFAULT_SLUG {
        return Ok(());
    }
    validate_slug(value).map_err(|e| format!("Perfil invalido: {e}"))
}

pub fn parse_startup_args(args: &[String]) -> Result<StartupArgs, String> {
    let mut out = StartupArgs::default();
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        if arg == "--profile" {
            i += 1;
            let Some(value) = args.get(i) else {
                return Err("--profile precisa de um slug.".into());
            };
            validate_profile_arg(value)?;
            out.profile = Some(value.clone());
        } else if let Some(value) = arg.strip_prefix("--profile=") {
            validate_profile_arg(value)?;
            out.profile = Some(value.to_string());
        } else if arg == "--profiles" || arg == "--list-profiles" {
            out.list_profiles = true;
        } else {
            out.rest.push(arg.clone());
        }
        i += 1;
    }
    Ok(out)
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct StartupArgs {
    pub profile: Option<String>,
    pub list_profiles: bool,
    pub rest: Vec<String>,
}

fn set_active(slug: Option<&str>) {
    if let Ok(mut guard) = ACTIVE.write() {
        *guard = slug.map(str::to_string);
    }
}

pub fn active_slug() -> Option<String> {
    ACTIVE.read().ok().and_then(|g| g.clone())
}

fn roaming_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(PathBuf::from)
}

fn local_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// Resolve o perfil na primeira linha do `main`: valida o slug, cria/registra o
/// perfil nomeado, fixa `WEBVIEW2_USER_DATA_FOLDER` e a raiz de dados do store.
/// Sem slug (ou `default`), o perfil padrao segue intocado.
pub fn activate(slug: Option<&str>) -> Result<ProfileView, String> {
    let slug = match slug {
        Some(slug) if slug != DEFAULT_SLUG => Some(slug),
        _ => None,
    };
    let Some(slug) = slug else {
        set_active(None);
        store::set_root(None);
        return Ok(default_view(true));
    };
    validate_slug(slug).map_err(str::to_string)?;
    let roaming = roaming_dir().ok_or("APPDATA nao definido.")?;
    let local = local_dir().ok_or("LOCALAPPDATA nao definido.")?;
    let profile = ensure_registered_in(&roaming, &local, slug, unix_now()).map_err(str::to_string)?;
    std::fs::create_dir_all(data_root_for(&roaming, slug))
        .map_err(|_| "Nao foi possivel criar a pasta do perfil.".to_string())?;
    let webview = webview_dir_for(&local, slug);
    std::fs::create_dir_all(&webview)
        .map_err(|_| "Nao foi possivel criar a pasta local do perfil.".to_string())?;
    let _ = std::fs::create_dir_all(local_root_for(&local, slug).join("extensions"));
    std::env::set_var("WEBVIEW2_USER_DATA_FOLDER", &webview);
    store::set_root(Some(data_root_for(&roaming, slug)));
    set_active(Some(slug));
    Ok(view_of(&profile, true))
}

pub fn views_in(roaming: &Path, active: Option<&str>) -> Vec<ProfileView> {
    let mut out = vec![default_view(active.is_none())];
    for profile in load_registry_in(roaming) {
        let is_active = active == Some(profile.slug.as_str());
        out.push(view_of(&profile, is_active));
    }
    if let Some(slug) = active {
        if !out.iter().any(|view| view.slug == slug) {
            let synthetic = Profile {
                slug: slug.to_string(),
                name: display_name_for_slug(slug),
                color: DEFAULT_COLOR.to_string(),
                created: 0,
            };
            out.push(view_of(&synthetic, true));
        }
    }
    out
}

pub fn current_profile() -> ProfileView {
    let active = active_slug();
    let Some(slug) = active.clone() else {
        return default_view(true);
    };
    let registry = roaming_dir().map(|r| load_registry_in(&r)).unwrap_or_default();
    match registry.into_iter().find(|p| p.slug == slug) {
        Some(profile) => view_of(&profile, true),
        None => view_of(
            &Profile {
                slug: slug.clone(),
                name: display_name_for_slug(&slug),
                color: DEFAULT_COLOR.to_string(),
                created: 0,
            },
            true,
        ),
    }
}

pub fn all_profiles() -> Vec<ProfileView> {
    match roaming_dir() {
        Some(roaming) => views_in(&roaming, active_slug().as_deref()),
        None => vec![default_view(active_slug().is_none())],
    }
}

pub fn list_lines() -> Vec<String> {
    all_profiles()
        .into_iter()
        .map(|p| format!("{}\t{}\t{}", p.slug, p.name, p.color))
        .collect()
}

/// Window title: plain "Godri" on the default profile, with the profile name otherwise.
pub fn window_title_for(profile: &ProfileView) -> String {
    if profile.is_default {
        "Godri".to_string()
    } else {
        format!("Godri - {}", profile.name)
    }
}

pub fn window_title() -> String {
    window_title_for(&current_profile())
}

pub fn extensions_dir() -> Option<PathBuf> {
    let local = local_dir()?;
    Some(extensions_dir_for(&local, active_slug().as_deref()))
}

pub fn servo_config_dir() -> Option<PathBuf> {
    let local = local_dir()?;
    servo_dir_for(&local, active_slug().as_deref())
}

/// Cria o proximo perfil usando as pastas de ambiente do processo.
pub fn create_next_profile(requested_name: Option<&str>) -> Result<Profile, &'static str> {
    create_next_profile_with_copy(requested_name, false)
}

pub fn create_next_profile_with_copy(
    requested_name: Option<&str>,
    copy_default: bool,
) -> Result<Profile, &'static str> {
    let roaming = roaming_dir().ok_or("APPDATA nao definido.")?;
    let local = local_dir().ok_or("LOCALAPPDATA nao definido.")?;
    create_next_profile_with_copy_in(&roaming, &local, requested_name, copy_default, unix_now())
}

pub fn rename_profile(slug: &str, new_name: &str) -> Result<Profile, &'static str> {
    let roaming = roaming_dir().ok_or("APPDATA nao definido.")?;
    rename_profile_in(&roaming, slug, new_name)
}

pub fn remove_profile(slug: &str) -> Result<Profile, &'static str> {
    let roaming = roaming_dir().ok_or("APPDATA nao definido.")?;
    let local = local_dir().ok_or("LOCALAPPDATA nao definido.")?;
    remove_profile_in(&roaming, &local, slug, active_slug().as_deref())
}

pub fn cycle_active_color() -> Result<ProfileView, &'static str> {
    let active = active_slug().ok_or("O perfil padrao nao tem cor propria.")?;
    let roaming = roaming_dir().ok_or("APPDATA nao definido.")?;
    let profile = cycle_active_color_in(&roaming, &active)?;
    Ok(view_of(&profile, true))
}

/// True when `slug` is the profile this process is running on (`None` is the default profile).
pub fn is_active_profile(active: Option<&str>, slug: &str) -> bool {
    active.unwrap_or(DEFAULT_SLUG) == slug
}

/// True only for the default slug or a named profile already in the registry.
pub fn validate_open_profile_in(roaming: &Path, slug: &str) -> Result<(), String> {
    if slug == DEFAULT_SLUG {
        return Ok(());
    }
    validate_slug(slug).map_err(str::to_string)?;
    if load_registry_in(roaming).iter().any(|p| p.slug == slug) {
        Ok(())
    } else {
        Err("Perfil nao encontrado.".to_string())
    }
}

/// Abre outro perfil em uma janela/processo novo; a janela atual continua.
pub fn open_profile_process(slug: &str) -> Result<(), String> {
    let roaming = roaming_dir().ok_or("APPDATA nao definido.")?;
    validate_open_profile_in(&roaming, slug)?;
    let exe = std::env::current_exe().map_err(|_| "Nao encontrei o executavel do Godri.".to_string())?;
    let mut cmd = profile_command(&exe, slug);
    cmd.spawn().map(crate::memory::exclude_from_tree).map_err(|_| "Nao foi possivel abrir o perfil.".to_string())
}

/// Command for a new profile process. The child must not inherit the parent's
/// `WEBVIEW2_USER_DATA_FOLDER`: the default profile would then open on the parent's
/// named-profile folder before `activate` runs.
pub fn profile_command(exe: &Path, slug: &str) -> std::process::Command {
    let mut cmd = std::process::Command::new(exe);
    cmd.env_remove("WEBVIEW2_USER_DATA_FOLDER");
    if slug != DEFAULT_SLUG {
        cmd.arg("--profile").arg(slug);
    }
    cmd
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unreadable_registry_is_never_overwritten_nor_built_upon() {
        let (roam, local) = (temp("held-roam"), temp("held-local"));
        create_profile_in(&roam, &local, "casa", "Casa", DEFAULT_COLOR, 1).unwrap();
        let file = registry_path_in(&roam);
        let before = std::fs::read(&file).unwrap();
        let held = crate::store::hold(&file, 0);
        assert!(load_registry_in(&roam).is_empty());
        drop(held);
        assert!(save_registry_in(&roam, &[]).is_err());
        assert!(create_profile_in(&roam, &local, "novo", "Novo", DEFAULT_COLOR, 2).is_err());
        assert!(!data_root_for(&roam, "novo").exists(), "no folder is touched");
        assert_eq!(std::fs::read(&file).unwrap(), before);
        let _ = std::fs::remove_dir_all(&roam);
        let _ = std::fs::remove_dir_all(&local);
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("godri-prof-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Keeps a save queued by refusing the rename onto an open file. It starts the process-wide
    /// writer thread, so it runs in a child test process of its own.
    #[cfg(windows)]
    #[test]
    fn new_profile_copies_the_queued_value_not_the_stale_file() {
        use std::os::windows::fs::OpenOptionsExt;
        const CHILD: &str = "GODRI_TEST_QUEUED_COPY";
        if std::env::var_os(CHILD).is_none() {
            // The refused save is logged to `app.log`: keep that out of the real data folder.
            let appdata = temp("queued-appdata");
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["new_profile_copies_the_queued_value", "--test-threads=1"])
                .env(CHILD, "1")
                .env("APPDATA", &appdata)
                .status()
                .unwrap();
            let _ = std::fs::remove_dir_all(&appdata);
            assert!(status.success());
            return;
        }
        let roaming = temp("queued-src");
        let dest = temp("queued-dest");
        let source = store::resolve_dir(&roaming);
        std::fs::create_dir_all(&source).unwrap();
        let file = source.join(COPY_FILES[0]);
        std::fs::write(&file, "old").unwrap();
        // Read and write sharing only: nobody may replace the file while it is open.
        let held = std::fs::OpenOptions::new().read(true).share_mode(1 | 2).open(&file).unwrap();
        assert!(crate::writer::init(|_, _| {}));
        assert!(crate::writer::write(&file, b"new".to_vec()));
        copy_default_data(&roaming, &dest).unwrap();
        assert_eq!(std::fs::read(dest.join(COPY_FILES[0])).unwrap(), b"new");
        drop(held);
        let _ = std::fs::remove_dir_all(&roaming);
        let _ = std::fs::remove_dir_all(&dest);
    }

    #[test]
    fn slug_accepts_safe_names_and_rejects_escapes_reserved_and_bad_chars() {
        for good in ["a", "trabalho", "work-1", "a-b-c", "0perfil", &"a".repeat(32)] {
            assert!(validate_slug(good).is_ok(), "{good}");
        }
        for bad in [
            "", "A", "Meu", "a b", "-a", "a-", "a_b", "a/b", "a\\b", "a:b", "..", "a.b",
            "perfilá", "default", "DEFAULT", "agent", "con", "PRN", "com1", "lpt9",
            &"a".repeat(33),
        ] {
            assert!(validate_slug(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn avatar_initials_are_deterministic_and_colors_cycle() {
        assert_eq!(initials("Trabalho"), "T");
        assert_eq!(initials("Perfil 2"), "P2");
        assert_eq!(initials("  meu  perfil "), "MP");
        assert_eq!(initials(""), "?");
        assert_eq!(palette_color(0), PROFILE_COLORS[0]);
        assert_eq!(palette_color(PROFILE_COLORS.len()), PROFILE_COLORS[0]);
        assert_eq!(slug_from_name("Meu Perfil 2"), "meu-perfil-2");
        assert_eq!(slug_from_name("***"), "perfil");
        assert!(validate_slug(&slug_from_name("con")).is_ok());
    }

    #[test]
    fn startup_args_consume_profile_flag_and_list_flag_without_touching_urls() {
        let args = ["--profile", "trabalho", "https://a.test/", "--new-tab"]
            .iter()
            .map(|s| s.to_string())
            .collect::<Vec<_>>();
        let parsed = parse_startup_args(&args).unwrap();
        assert_eq!(parsed.profile.as_deref(), Some("trabalho"));
        assert!(!parsed.list_profiles);
        assert_eq!(parsed.rest, vec!["https://a.test/", "--new-tab"]);

        let eq = parse_startup_args(&["--profile=work-1".into(), "--profiles".into()]).unwrap();
        assert_eq!(eq.profile.as_deref(), Some("work-1"));
        assert!(eq.list_profiles);
        assert!(eq.rest.is_empty());

        assert!(parse_startup_args(&["--profile".into()]).is_err());
        assert!(parse_startup_args(&["--profile".into(), "bad/slug".into()]).is_err());

        let explicit_default = parse_startup_args(&["--profile".into(), "default".into(), "https://a.test/".into()]).unwrap();
        assert_eq!(explicit_default.profile.as_deref(), Some("default"));
        assert_eq!(explicit_default.rest, vec!["https://a.test/"]);
        let inline_default = parse_startup_args(&["--profile=default".into()]).unwrap();
        assert_eq!(inline_default.profile.as_deref(), Some("default"));
        assert_eq!(inline_default.rest.len(), 0);
    }

    #[test]
    fn roots_for_a_profile_are_separate_from_default_and_from_each_other() {
        let roaming = Path::new("C:\\Users\\x\\AppData\\Roaming");
        let local = Path::new("C:\\Users\\x\\AppData\\Local");
        let a = data_root_for(roaming, "a");
        let b = data_root_for(roaming, "b");
        assert_ne!(a, b);
        assert!(a.ends_with(Path::new("Godri").join("profiles").join("a")));
        assert!(webview_dir_for(local, "a").ends_with(Path::new("profiles").join("a").join("webview2")));
        assert_ne!(webview_dir_for(local, "a"), webview_dir_for(local, "b"));
        assert_eq!(extensions_dir_for(local, Some("a")), local_root_for(local, "a").join("extensions"));
        assert_eq!(extensions_dir_for(local, None), local.join("Godri").join("extensions"));
        assert_eq!(servo_dir_for(local, Some("a")), Some(local_root_for(local, "a").join("servo")));
        assert_eq!(servo_dir_for(local, None), None);
    }

    #[test]
    fn named_roots_stay_under_godri_even_when_only_a_legacy_tandem_folder_exists() {
        let root = temp("legacy");
        let (roam, local) = (root.join("roaming"), root.join("local"));
        std::fs::create_dir_all(roam.join("Tandem")).unwrap();
        std::fs::create_dir_all(local.join("Tandem")).unwrap();
        assert_eq!(data_root_for(&roam, "a"), roam.join("Godri").join("profiles").join("a"));
        assert_eq!(local_root_for(&local, "a"), local.join("Godri").join("profiles").join("a"));
        assert_eq!(extensions_dir_for(&local, Some("a")), local.join("Godri").join("profiles").join("a").join("extensions"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn registry_lock_accepts_an_abandoned_mutex_from_a_crashed_writer() {
        use windows::Win32::Foundation::{WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT};
        assert!(lock_acquired(WAIT_OBJECT_0));
        assert!(lock_acquired(WAIT_ABANDONED));
        assert!(!lock_acquired(WAIT_TIMEOUT));
    }

    #[test]
    fn registry_round_trips_filters_invalid_and_sets_corrupt_aside() {
        let roam = temp("reg");
        assert!(load_registry_in(&roam).is_empty());
        let p = create_profile_in(&roam, &roam.join("local"), "trabalho", "Trabalho", "#ef7d42", 10).unwrap();
        assert_eq!(p.slug, "trabalho");
        let list = load_registry_in(&roam);
        assert_eq!(list, vec![p.clone()]);
        assert!(registry_path_in(&roam).exists());
        assert!(create_profile_in(&roam, &roam.join("local"), "trabalho", "Outro", "#4fa3a5", 11).is_err());

        std::fs::write(registry_path_in(&roam), b"{not json").unwrap();
        assert!(load_registry_in(&roam).is_empty());
        assert!(registry_path_in(&roam).with_extension("json.corrupt").exists());

        let views = views_in(&roam, Some("trabalho"));
        assert_eq!(views[0].slug, DEFAULT_SLUG);
        assert!(views[0].is_default && !views[0].active);
        assert_eq!(views[1].name, "Trabalho");
        assert_eq!(views[1].initials, "T");
        assert!(views[1].active);
        let _ = std::fs::remove_dir_all(&roam);
    }

    #[test]
    fn profile_views_serialize_camel_case_and_title_names_named_profiles() {
        let default = default_view(true);
        assert_eq!(window_title_for(&default), "Godri");
        let json = serde_json::to_value(&default).unwrap();
        assert_eq!(json["slug"], "default");
        assert_eq!(json["name"], DEFAULT_NAME);
        assert_eq!(json["initials"], "P");
        assert_eq!(json["color"], DEFAULT_COLOR);
        assert_eq!(json["isDefault"], true);
        assert_eq!(json["active"], true);
        let mut named = default.clone();
        named.slug = "trabalho".into();
        named.name = "Trabalho".into();
        named.initials = initials(&named.name);
        named.is_default = false;
        assert_eq!(named.initials, "T");
        assert_eq!(window_title_for(&named), "Godri - Trabalho");
    }

    #[test]
    fn history_and_cookie_files_of_one_profile_are_invisible_in_the_other() {
        let root = temp("isolate");
        let (roam, local) = (root.join("roaming"), root.join("local"));
        create_profile_in(&roam, &local, "trabalho", "Trabalho", "#ef7d42", 1).unwrap();
        create_profile_in(&roam, &local, "pessoal", "Pessoal", "#4fa3a5", 2).unwrap();
        let (a, b) = (data_root_for(&roam, "trabalho"), data_root_for(&roam, "pessoal"));
        crate::store::save_to(&a, "history.json", &serde_json::json!([{"url": "https://a.test/"}]));
        assert!(crate::store::load_from::<serde_json::Value>(&a, "history.json").is_some());
        assert!(crate::store::load_from::<serde_json::Value>(&b, "history.json").is_none());

        let (wa, wb) = (webview_dir_for(&local, "trabalho"), webview_dir_for(&local, "pessoal"));
        std::fs::create_dir_all(wa.join("EBWebView").join("Default")).unwrap();
        std::fs::write(wa.join("EBWebView").join("Default").join("Cookies"), b"cookie-a").unwrap();
        assert!(!wb.join("EBWebView").join("Default").join("Cookies").exists());

        let sa = servo_dir_for(&local, Some("trabalho")).unwrap();
        let sb = servo_dir_for(&local, Some("pessoal")).unwrap();
        std::fs::create_dir_all(&sa).unwrap();
        std::fs::write(sa.join("cookie_jar.json"), b"{\"a.test\":[]}").unwrap();
        assert!(!sb.join("cookie_jar.json").exists());
        assert_ne!(sa, sb);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn concurrent_registrations_keep_both_profiles_in_the_registry() {
        let root = temp("concurrent");
        let (roam, local) = (root.join("roaming"), root.join("local"));
        let a = {
            let (roam, local) = (roam.clone(), local.clone());
            std::thread::spawn(move || ensure_registered_in(&roam, &local, "trabalho", 1))
        };
        let b = {
            let (roam, local) = (roam.clone(), local.clone());
            std::thread::spawn(move || ensure_registered_in(&roam, &local, "pessoal", 2))
        };
        assert!(a.join().unwrap().is_ok());
        assert!(b.join().unwrap().is_ok());
        let mut slugs: Vec<String> = load_registry_in(&roam).into_iter().map(|p| p.slug).collect();
        slugs.sort();
        assert_eq!(slugs, vec!["pessoal".to_string(), "trabalho".to_string()]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn default_profile_is_active_when_no_slug_is_set() {
        assert!(is_active_profile(None, DEFAULT_SLUG));
        assert!(!is_active_profile(None, "trabalho"));
        assert!(is_active_profile(Some("trabalho"), "trabalho"));
        assert!(!is_active_profile(Some("trabalho"), DEFAULT_SLUG));
    }

    #[test]
    fn profile_commands_do_not_inherit_the_parent_webview_folder() {
        let exe = Path::new(r"C:\Godri\godri.exe");
        let default = profile_command(exe, DEFAULT_SLUG);
        let envs: Vec<_> = default.get_envs().collect();
        assert!(envs.iter().any(|(k, v)| k.to_string_lossy() == "WEBVIEW2_USER_DATA_FOLDER" && v.is_none()));
        assert_eq!(default.get_args().count(), 0);
        let named = profile_command(exe, "trabalho");
        let args: Vec<_> = named.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(args, vec!["--profile", "trabalho"]);
        assert!(named.get_envs().any(|(k, v)| k.to_string_lossy() == "WEBVIEW2_USER_DATA_FOLDER" && v.is_none()));
    }

    #[test]
    fn creating_profiles_uses_next_color_unique_slug_and_rolls_back_nothing_on_duplicate() {
        let root = temp("create");
        let (roam, local) = (root.join("roaming"), root.join("local"));
        let p1 = create_next_profile_in(&roam, &local, Some("Trabalho"), 1).unwrap();
        assert_eq!((p1.slug.as_str(), p1.color.as_str()), ("trabalho", PROFILE_COLORS[0]));
        assert!(data_root_for(&roam, "trabalho").is_dir());
        assert!(webview_dir_for(&local, "trabalho").is_dir());
        let p2 = create_next_profile_in(&roam, &local, Some("Trabalho"), 2).unwrap();
        assert_eq!(p2.slug, "trabalho-2");
        assert_eq!(p2.color, PROFILE_COLORS[1]);
        let p3 = create_next_profile_in(&roam, &local, None, 3).unwrap();
        assert_eq!(p3.name, "Perfil 3");
        assert_eq!(p3.slug, "perfil-3");
        assert!(ensure_registered_in(&roam, &local, "trabalho", 4).is_ok());
        assert_eq!(load_registry_in(&roam).len(), 3, "ensure does not duplicate");
        assert!(update_color_in(&roam, "trabalho", "#4d7cfe").is_ok());
        assert_eq!(load_registry_in(&roam)[0].color, "#4d7cfe");
        assert!(cycle_active_color_in(&roam, "trabalho").is_ok());
        assert_ne!(load_registry_in(&roam)[0].color, "#4d7cfe");
        assert!(cycle_active_color_in(&roam, DEFAULT_SLUG).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn rename_changes_display_name_and_initials_but_keeps_the_slug_and_folders() {
        let root = temp("rename");
        let (roam, local) = (root.join("roaming"), root.join("local"));
        let p = create_profile_in(&roam, &local, "trabalho", "Trabalho", "#ef7d42", 1).unwrap();
        let renamed = rename_profile_in(&roam, "trabalho", "  Meu Perfil  ").unwrap();
        assert_eq!(renamed.slug, "trabalho");
        assert_eq!(renamed.name, "Meu Perfil");
        assert_eq!(renamed.color, p.color);
        assert_eq!(renamed.created, p.created);
        assert_eq!(load_registry_in(&roam), vec![renamed]);
        let views = views_in(&roam, Some("trabalho"));
        assert_eq!(views[1].name, "Meu Perfil");
        assert_eq!(views[1].initials, "MP");
        assert!(data_root_for(&roam, "trabalho").is_dir());
        assert!(local_root_for(&local, "trabalho").is_dir());
        assert!(rename_profile_in(&roam, DEFAULT_SLUG, "Outro").is_err());
        assert!(rename_profile_in(&roam, "trabalho", "   ").is_err());
        assert!(rename_profile_in(&roam, "nao-existe", "X").is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn remove_deletes_both_folders_and_entry_never_default_or_active() {
        let root = temp("remove");
        let (roam, local) = (root.join("roaming"), root.join("local"));
        create_profile_in(&roam, &local, "a", "A", "#ef7d42", 1).unwrap();
        create_profile_in(&roam, &local, "b", "B", "#4fa3a5", 2).unwrap();
        std::fs::write(data_root_for(&roam, "a").join("bookmarks.json"), b"[]").unwrap();
        std::fs::write(local_root_for(&local, "a").join("webview2").join("x"), b"x").unwrap();

        assert!(remove_profile_in(&roam, &local, DEFAULT_SLUG, Some("b")).is_err());
        assert!(remove_profile_in(&roam, &local, "a", Some("a")).is_err());
        assert!(data_root_for(&roam, "a").is_dir());
        assert!(remove_profile_in(&roam, &local, "a", Some("b")).is_ok());
        assert!(!data_root_for(&roam, "a").exists());
        assert!(!local_root_for(&local, "a").exists());
        assert_eq!(load_registry_in(&roam).iter().map(|p| p.slug.as_str()).collect::<Vec<_>>(), vec!["b"]);
        assert!(data_root_for(&roam, "b").is_dir());
        assert!(local_root_for(&local, "b").is_dir());
        assert!(remove_profile_in(&roam, &local, "a", Some("b")).is_err());
        assert!(remove_profile_in(&roam, &local, "nao-existe", Some("b")).is_err());
        assert_eq!(load_registry_in(&roam).len(), 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn create_with_copy_copies_only_bookmarks_history_and_settings_from_default() {
        let root = temp("copy");
        let (roam, local) = (root.join("roaming"), root.join("local"));
        let default_dir = store::resolve_dir(&roam);
        std::fs::create_dir_all(&default_dir).unwrap();
        for name in COPY_FILES {
            std::fs::write(default_dir.join(name), format!("{{\"file\":\"{name}\"}}")).unwrap();
        }
        for forbidden in ["passwords.json", "cookies.json", "cookie_jar.json", "api-keys.json", "session.json", "ai-keys.json"] {
            std::fs::write(default_dir.join(forbidden), b"secret").unwrap();
        }
        std::fs::create_dir_all(default_dir.join("webview2").join("Default")).unwrap();
        std::fs::write(default_dir.join("webview2").join("Default").join("Cookies"), b"cookie").unwrap();

        let copied = create_next_profile_with_copy_in(&roam, &local, Some("Copia"), true, 1).unwrap();
        let dest = data_root_for(&roam, &copied.slug);
        for name in COPY_FILES {
            assert_eq!(std::fs::read(dest.join(name)).unwrap(), std::fs::read(default_dir.join(name)).unwrap(), "{name}");
        }
        for forbidden in ["passwords.json", "cookies.json", "cookie_jar.json", "api-keys.json", "session.json", "ai-keys.json", "webview2"] {
            assert!(!dest.join(forbidden).exists(), "{forbidden} must never be copied");
        }
        assert!(!webview_dir_for(&local, &copied.slug).join("Default").join("Cookies").exists());
        assert!(default_dir.join("bookmarks.json").is_file(), "default profile stays untouched");

        let plain = create_next_profile_with_copy_in(&roam, &local, Some("Sem Copia"), false, 2).unwrap();
        assert!(!data_root_for(&roam, &plain.slug).join("bookmarks.json").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    #[ignore = "uses the real APPDATA/LOCALAPPDATA; run with isolated environment vars"]
    fn real_env_two_profiles_are_created_renamed_and_removed() {
        let roaming = PathBuf::from(std::env::var_os("APPDATA").expect("APPDATA"));
        let local = PathBuf::from(std::env::var_os("LOCALAPPDATA").expect("LOCALAPPDATA"));
        let a = create_next_profile_with_copy(Some("Prova A"), true).unwrap();
        let b = create_next_profile_with_copy(Some("Prova B"), true).unwrap();
        assert_ne!(a.slug, b.slug);
        let a2 = rename_profile(&a.slug, "Prova A Renomeada").unwrap();
        let b2 = rename_profile(&b.slug, "Prova B Renomeada").unwrap();
        assert_eq!(a2.slug, a.slug);
        assert_eq!(b2.slug, b.slug);
        assert_eq!(initials(&a2.name), "PA");
        assert_eq!(initials(&b2.name), "PB");
        assert!(data_root_for(&roaming, &a.slug).is_dir());
        assert!(local_root_for(&local, &b.slug).is_dir());
        assert!(remove_profile(&a.slug).is_ok());
        assert!(remove_profile(&b.slug).is_ok());
        assert!(!data_root_for(&roaming, &a.slug).exists());
        assert!(!local_root_for(&local, &a.slug).exists());
        assert!(!data_root_for(&roaming, &b.slug).exists());
        assert!(!local_root_for(&local, &b.slug).exists());
        assert!(!load_registry_in(&roaming).iter().any(|p| p.slug == a.slug || p.slug == b.slug));
    }

    #[test]
    fn open_profile_accepts_only_registered_slugs_and_the_default() {
        let root = temp("open");
        let roam = root.join("roaming");
        create_profile_in(&roam, &root.join("local"), "trabalho", "Trabalho", "#ef7d42", 1).unwrap();
        assert!(validate_open_profile_in(&roam, DEFAULT_SLUG).is_ok());
        assert!(validate_open_profile_in(&roam, "trabalho").is_ok());
        assert!(validate_open_profile_in(&roam, "fantasma").is_err());
        assert!(validate_open_profile_in(&roam, "CON").is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_new_profile_never_takes_over_a_folder_that_has_data() {
        let base = temp("folder-with-data");
        let (roam, local) = (base.join("roaming"), base.join("local"));
        let source = roam.join(store::DIR);
        std::fs::create_dir_all(&source).unwrap();
        std::fs::write(source.join("bookmarks.json"), "[]").unwrap();
        let old = data_root_for(&roam, "copia");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("bookmarks.json"), "[1]").unwrap();
        std::fs::create_dir_all(local_root_for(&local, "copia-2")).unwrap();

        // The automatic name skips both folders, the data one and the local one.
        let made = create_next_profile_with_copy_in(&roam, &local, Some("Copia"), true, 1).unwrap();
        assert_eq!(made.slug, "copia-3");
        assert!(create_profile_locked(&roam, &local, "copia", "Copia", &palette_color(0), 2, true).is_err());
        assert_eq!(std::fs::read(old.join("bookmarks.json")).unwrap(), b"[1]");
        // Registering an existing folder from the command line still works.
        assert!(ensure_registered_in(&roam, &local, "copia", 3).is_ok());
        let _ = std::fs::remove_dir_all(&base);
    }
}
