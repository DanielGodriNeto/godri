//! Opt-in, local-only import from other browsers (Vivaldi, Chrome, Edge, Brave).
//!
//! Nothing here uses the network. Profile detection is read-only; every read of preferences,
//! extensions, passwords or cookies goes through an explicit consent gate (`confirmed`), and
//! sensitive values are never logged, printed, returned in reports or sent to the UI. Passwords
//! go to the Windows Credential Manager (DPAPI-protected) through `secret_store`, never plain
//! text. Cookies protected by App-Bound Encryption (`v20`) are never decrypted: the caller gets
//! a clear "sign in again" warning instead.
//!
//! The pure helpers take an injectable `local_app_data` root so tests use disposable fixtures.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::Value;

use crate::secret_store::Secret;

const BROWSERS: &[(&str, &[&str])] = &[
    ("vivaldi", &["Vivaldi", "User Data"]),
    ("chrome", &["Google", "Chrome", "User Data"]),
    ("edge", &["Microsoft", "Edge", "User Data"]),
    ("brave", &["BraveSoftware", "Brave-Browser", "User Data"]),
];

const MAX_PREFS_BYTES: u64 = 2 * 1024 * 1024;
const MAX_CSV_BYTES: usize = 4 * 1024 * 1024;
const MAX_CSV_ROWS: usize = 5_000;
const MAX_COOKIE_BYTES: usize = 1024 * 1024;
const MAX_COOKIES: usize = 500;
const MAX_PACKAGE_BYTES: usize = 64 * 1024 * 1024;
const MAX_EXTENSIONS: usize = 200;

/// Safe preference keys copied from Chromium's `Preferences`. Everything else (passwords,
/// cookies, extensions, proxy, content settings, autofill…) is ignored.
pub const PREF_ALLOWLIST: &[&str] = &[
    "homepage",
    "browser.show_home_button",
    "browser.show_bookmarks_bar",
    "intl.accept_languages",
    "webkit.webprefs.default_font_size",
    "webkit.webprefs.default_fixed_font_size",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportError {
    ConsentRequired,
    BadBrowser,
    BadProfile,
    MissingProfile,
    Io,
    TooBig,
    BadFormat,
    BadPackage,
    Storage,
}

impl ImportError {
    /// UI text only: never includes a path, a password, a cookie or any file content.
    pub fn message(&self) -> &'static str {
        match self {
            Self::ConsentRequired => "Importação cancelada: é preciso confirmar antes de ler os dados.",
            Self::BadBrowser => "Navegador de origem não reconhecido.",
            Self::BadProfile => "Perfil de origem inválido.",
            Self::MissingProfile => "Perfil de origem não encontrado.",
            Self::Io => "Não consegui ler o arquivo de origem.",
            Self::TooBig => "O arquivo de origem é grande demais.",
            Self::BadFormat => "Formato de origem inválido.",
            Self::BadPackage => "O pacote da extensão é inválido ou inseguro.",
            Self::Storage => "Não consegui gravar no perfil do Godri.",
        }
    }
}

/// Commands from the browser-import section of Settings.
#[derive(Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum ImportCommand {
    ImportBrowsers,
    ImportPreferences { browser: String, profile: String, confirm: bool },
    ImportExtensions { browser: String, profile: String, confirm: bool },
    ImportPasswords { csv: String, confirm: bool },
    ImportCookies { data: String, confirm: bool },
}

impl ImportCommand {
    pub fn parse(body: &str) -> Option<Self> {
        serde_json::from_str(body).ok()
    }

    /// Importing reads local browser data: only the embedded UI may ask for it.
    pub fn foreign_origin_may_send(&self) -> bool {
        match self {
            Self::ImportBrowsers
            | Self::ImportPreferences { .. }
            | Self::ImportExtensions { .. }
            | Self::ImportPasswords { .. }
            | Self::ImportCookies { .. } => false,
        }
    }
}

/// `%LOCALAPPDATA%`, where Chromium browsers keep their profiles.
pub fn local_app_data() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()).map(PathBuf::from)
}

fn browser_root(local_app_data: &Path, browser: &str) -> Option<PathBuf> {
    let (_, parts) = BROWSERS.iter().find(|(name, _)| *name == browser)?;
    Some(parts.iter().fold(local_app_data.to_path_buf(), |p, part| p.join(part)))
}

fn valid_profile_name(name: &str) -> bool {
    name == "Default" || name.strip_prefix("Profile ").is_some_and(|n| !n.is_empty() && n.len() <= 4 && n.bytes().all(|b| b.is_ascii_digit()))
}

/// A profile found on disk: only the browser and profile folder names, no path or content.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct BrowserProfile {
    pub browser: String,
    pub profile: String,
}

/// Read-only detection of Chromium profiles under the standard per-user roots.
pub fn detect_browsers(local_app_data: &Path) -> Vec<BrowserProfile> {
    let mut out = Vec::new();
    for (browser, parts) in BROWSERS {
        let root = parts.iter().fold(local_app_data.to_path_buf(), |p, part| p.join(part));
        let Ok(entries) = std::fs::read_dir(&root) else { continue };
        let mut names: Vec<String> = entries
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                (valid_profile_name(&name) && entry.path().join("Preferences").is_file()).then_some(name)
            })
            .collect();
        names.sort();
        for profile in names {
            out.push(BrowserProfile { browser: (*browser).to_string(), profile });
        }
    }
    out
}

/// Resolves a validated browser/profile pair to its folder. Only known browsers and
/// `Default`/`Profile <n>` are accepted, so the UI can never point this at another path.
pub fn profile_dir(local_app_data: &Path, browser: &str, profile: &str) -> Result<PathBuf, ImportError> {
    let root = browser_root(local_app_data, browser).ok_or(ImportError::BadBrowser)?;
    if !valid_profile_name(profile) {
        return Err(ImportError::BadProfile);
    }
    let dir = root.join(profile);
    dir.is_dir().then_some(dir).ok_or(ImportError::MissingProfile)
}

fn nested<'a>(value: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.').try_fold(value, |current, key| current.get(key))
}

fn home_page_ok(text: &str) -> bool {
    text == "godri://start"
        || url::Url::parse(text).is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some())
}

/// The allowlisted preferences present in a Chromium `Preferences` object, plus the safe
/// Godri settings they map to.
#[derive(Debug, Default)]
pub struct ImportedPreferences {
    pub values: BTreeMap<String, Value>,
    pub settings: serde_json::Map<String, Value>,
}

/// Picks only allowlisted prefs. Nested/unknown keys are ignored; URLs outside http(s) are
/// dropped, so a pasted or edited Preferences file cannot inject `javascript:` into settings.
pub fn pick_preferences(value: &Value) -> ImportedPreferences {
    let mut out = ImportedPreferences::default();
    for key in PREF_ALLOWLIST {
        let Some(found) = nested(value, key) else { continue };
        let safe = match found {
            Value::Bool(_) => Some(found.clone()),
            Value::Number(n) if n.as_f64().is_some_and(|f| f.is_finite()) => Some(found.clone()),
            Value::String(s) if s.len() <= 512 => Some(found.clone()),
            _ => None,
        };
        let Some(safe) = safe else { continue };
        match *key {
            "homepage" => {
                if let Some(url) = safe.as_str().filter(|u| home_page_ok(u)) {
                    out.settings.insert("homePage".into(), Value::String(url.to_string()));
                }
            }
            "browser.show_home_button" => {
                if let Some(flag) = safe.as_bool() {
                    out.settings.insert("showHomeButton".into(), Value::Bool(flag));
                }
            }
            _ => {}
        }
        out.values.insert((*key).to_string(), safe);
    }
    out
}

fn read_preferences_file(path: &Path) -> Result<ImportedPreferences, ImportError> {
    let meta = std::fs::metadata(path).map_err(|_| ImportError::Io)?;
    if !meta.is_file() {
        return Err(ImportError::Io);
    }
    if meta.len() > MAX_PREFS_BYTES {
        return Err(ImportError::TooBig);
    }
    let text = std::fs::read_to_string(path).map_err(|_| ImportError::Io)?;
    let value: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|_| ImportError::BadFormat)?;
    value.is_object().then(|| pick_preferences(&value)).ok_or(ImportError::BadFormat)
}

/// Reads a `Preferences` file after the consent gate. Nothing is opened when unconfirmed.
pub fn read_preferences(path: &Path, confirmed: bool) -> Result<ImportedPreferences, ImportError> {
    if !confirmed {
        return Err(ImportError::ConsentRequired);
    }
    read_preferences_file(path)
}

/// Resolves a detected browser/profile and reads its allowlisted preferences, after consent.
pub fn read_preferences_from(local_app_data: &Path, browser: &str, profile: &str, confirmed: bool) -> Result<ImportedPreferences, ImportError> {
    if !confirmed {
        return Err(ImportError::ConsentRequired);
    }
    let dir = profile_dir(local_app_data, browser, profile)?;
    read_preferences_file(&dir.join("Preferences"))
}

/// Where passwords go: the real implementation is the Credential Manager (`secret_store`).
pub trait PasswordSink {
    fn store(&self, account: &str, secret: &Secret) -> Result<(), ()>;
}

impl PasswordSink for crate::secret_store::CredentialManager {
    fn store(&self, account: &str, secret: &Secret) -> Result<(), ()> {
        self.set_imported(account, secret).map_err(|_| ())
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct PasswordReport {
    pub imported: usize,
    pub skipped: usize,
    pub failed: usize,
}

fn parse_csv(text: &str) -> Result<Vec<Vec<String>>, ImportError> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut field_started = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(c);
            }
            continue;
        }
        match c {
            '"' if !field_started => {
                in_quotes = true;
                field_started = true;
            }
            ',' => {
                row.push(std::mem::take(&mut field));
                field_started = false;
            }
            '\r' | '\n' => {
                if c == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                if field_started || !row.is_empty() {
                    row.push(std::mem::take(&mut field));
                    rows.push(std::mem::take(&mut row));
                }
                field_started = false;
            }
            _ => {
                field.push(c);
                field_started = true;
            }
        }
    }
    if in_quotes {
        return Err(ImportError::BadFormat);
    }
    if field_started || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    Ok(rows)
}

struct Columns {
    url: usize,
    username: usize,
    password: usize,
}

fn header_indices(header: &[String]) -> Option<Columns> {
    let col = |name: &str| {
        header
            .iter()
            .position(|h| h.trim().trim_start_matches('\u{feff}').eq_ignore_ascii_case(name))
    };
    Some(Columns { url: col("url")?, username: col("username")?, password: col("password")? })
}

fn fnv1a(bytes: &[u8], seed: u64) -> u64 {
    let mut hash = seed;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x1000_0000_01b3);
    }
    hash
}

/// Opaque account id for the Credential Manager: derived from url+username, never contains
/// them or the password.
fn password_account(url: &str, username: &str) -> String {
    let input = format!("{url}\0{username}");
    match crate::sha256::hash(input.as_bytes()) {
        Some(hash) => hash.iter().take(16).map(|b| format!("{b:02x}")).collect(),
        None => format!("{:016x}{:016x}", fnv1a(input.as_bytes(), 0xcbf2_9ce4_8422_2325), fnv1a(input.as_bytes(), 0x8422_2325_cbf2_9ce4)),
    }
}

/// Imports passwords from a Chrome/Vivaldi/Edge or Firefox CSV export into `sink` as protected
/// secrets. The gate runs before parsing; reports carry counts only, never rows or values.
pub fn import_passwords(csv: &str, confirmed: bool, sink: &dyn PasswordSink) -> Result<PasswordReport, ImportError> {
    if !confirmed {
        return Err(ImportError::ConsentRequired);
    }
    if csv.len() > MAX_CSV_BYTES {
        return Err(ImportError::TooBig);
    }
    let rows = parse_csv(csv)?;
    let mut iter = rows.into_iter();
    let Some(header) = iter.next() else { return Err(ImportError::BadFormat) };
    let cols = header_indices(&header).ok_or(ImportError::BadFormat)?;
    let mut report = PasswordReport::default();
    for (index, row) in iter.enumerate() {
        if index >= MAX_CSV_ROWS {
            report.skipped += 1;
            continue;
        }
        let (Some(raw_url), Some(username), Some(password)) = (
            row.get(cols.url).map(String::as_str),
            row.get(cols.username).map(String::as_str),
            row.get(cols.password).map(String::as_str),
        ) else {
            report.skipped += 1;
            continue;
        };
        let url_text = raw_url.trim();
        let parsed = url::Url::parse(url_text);
        let valid_url = parsed.is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some());
        if !valid_url || username.is_empty() || password.is_empty() {
            report.skipped += 1;
            continue;
        }
        let Some(secret) = Secret::new_password(password) else {
            report.skipped += 1;
            continue;
        };
        let account = password_account(url_text, username);
        match sink.store(&account, &secret) {
            Ok(()) => report.imported += 1,
            Err(()) => report.failed += 1,
        }
    }
    Ok(report)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SameSite {
    Strict,
    Lax,
    Unrestricted,
}

/// One cookie ready for `ICoreWebView2CookieManager`. `value` stays private and `Debug` hides it.
pub struct ReadyCookie {
    name: String,
    value: String,
    domain: String,
    path: String,
    secure: bool,
    http_only: bool,
    same_site: Option<SameSite>,
    expires: Option<f64>,
}

impl std::fmt::Debug for ReadyCookie {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ReadyCookie({} @ {}, value <hidden>)", self.name, self.domain)
    }
}

#[derive(Debug, Default)]
pub struct CookiePlan {
    pub importable: Vec<ReadyCookie>,
    pub app_bound: usize,
    pub encrypted: usize,
    pub skipped: usize,
}

impl CookiePlan {
    /// Clear re-login warning when the source protected cookies (`v20` App-Bound or `v10`).
    pub fn warning(&self) -> Option<String> {
        if self.app_bound > 0 {
            Some(format!(
                "{} cookie(s) usam App-Bound Encryption (v20) e não foram lidos; faça login de novo no site de origem.",
                self.app_bound
            ))
        } else if self.encrypted > 0 {
            Some(format!("{} cookie(s) estão cifrados pelo navegador de origem e exigem novo login.", self.encrypted))
        } else {
            None
        }
    }
}

fn valid_cookie_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 256
        && name.bytes().all(|b| b.is_ascii_graphic() && !matches!(b, b';' | b',' | b'='))
}

fn valid_cookie_value(value: &str) -> bool {
    value.len() <= 4096 && !value.chars().any(|c| c.is_control() || c == ';')
}

fn valid_cookie_path(path: &str) -> bool {
    path.starts_with('/') && path.len() <= 1024 && !path.chars().any(|c| c.is_control() || c == ';')
}

fn raw_cookie(name: &str, value: &str, domain: &str, path: &str, secure: bool, http_only: bool, same_site: Option<SameSite>) -> String {
    let mut out = format!("{name}={value}; Domain={domain}; Path={path}");
    if secure {
        out.push_str("; Secure");
    }
    if http_only {
        out.push_str("; HttpOnly");
    }
    if let Some(kind) = same_site {
        out.push_str(match kind {
            SameSite::Strict => "; SameSite=Strict",
            SameSite::Lax => "; SameSite=Lax",
            SameSite::Unrestricted => "; SameSite=None",
        });
    }
    out
}

/// Classifies cookie JSON from an export. `v20` (App-Bound Encryption) and `v10` (browser
/// DPAPI blob) are counted and skipped, never decrypted; plain cookies pass through
/// `cookie_transfer::scoped_for` so a cookie can never be widened past its own host.
pub fn plan_cookies(input: &str, confirmed: bool) -> Result<CookiePlan, ImportError> {
    if !confirmed {
        return Err(ImportError::ConsentRequired);
    }
    if input.len() > MAX_COOKIE_BYTES {
        return Err(ImportError::TooBig);
    }
    let value: Value = serde_json::from_str(input).map_err(|_| ImportError::BadFormat)?;
    let items = value.as_array().ok_or(ImportError::BadFormat)?;
    let mut plan = CookiePlan::default();
    for (index, item) in items.iter().enumerate() {
        if index >= MAX_COOKIES {
            plan.skipped += items.len() - index;
            break;
        }
        let Some(obj) = item.as_object() else {
            plan.skipped += 1;
            continue;
        };
        let Some(raw_value) = obj.get("value").and_then(Value::as_str) else {
            plan.skipped += 1;
            continue;
        };
        if raw_value.starts_with("v20") {
            plan.app_bound += 1;
            continue;
        }
        if raw_value.starts_with("v10") {
            plan.encrypted += 1;
            continue;
        }
        let Some(name) = obj.get("name").and_then(Value::as_str).filter(|n| valid_cookie_name(n)) else {
            plan.skipped += 1;
            continue;
        };
        let Some(domain) = obj.get("domain").and_then(Value::as_str).map(str::trim).map(str::to_ascii_lowercase) else {
            plan.skipped += 1;
            continue;
        };
        let had_dot = domain.starts_with('.');
        let bare = if had_dot { &domain[1..] } else { domain.as_str() };
        if !crate::settings::is_host_name(bare) || !valid_cookie_value(raw_value) {
            plan.skipped += 1;
            continue;
        }
        let path = obj.get("path").and_then(Value::as_str).unwrap_or("/");
        if !valid_cookie_path(path) {
            plan.skipped += 1;
            continue;
        }
        let secure = obj.get("secure").and_then(Value::as_bool).unwrap_or(false);
        let http_only = obj.get("httpOnly").and_then(Value::as_bool).unwrap_or(false);
        let same_site = match obj.get("sameSite").and_then(Value::as_str).map(|s| s.to_ascii_lowercase()).as_deref() {
            Some("strict") => Some(SameSite::Strict),
            Some("lax") => Some(SameSite::Lax),
            Some("none") => Some(SameSite::Unrestricted),
            Some(_) => {
                plan.skipped += 1;
                continue;
            }
            None => None,
        };
        let expires = match obj.get("expirationDate") {
            None | Some(Value::Null) => None,
            Some(v) => match v.as_f64().filter(|f| f.is_finite() && *f > 0.0) {
                Some(f) => Some(f),
                None => {
                    plan.skipped += 1;
                    continue;
                }
            },
        };
        let raw = raw_cookie(name, raw_value, &domain, path, secure, http_only, same_site);
        let url = format!("https://{bare}/");
        if crate::cookie_transfer::scoped_for(&url, &[raw]).is_empty() {
            plan.skipped += 1;
            continue;
        }
        let scoped_domain = if had_dot { format!(".{bare}") } else { bare.to_string() };
        plan.importable.push(ReadyCookie {
            name: name.to_string(),
            value: raw_value.to_string(),
            domain: scoped_domain,
            path: path.to_string(),
            secure,
            http_only,
            same_site,
            expires,
        });
    }
    Ok(plan)
}

/// Adds the planned cookies to Godri's own WebView2 profile. Gate re-checked here; values are
/// never logged on failure.
pub fn apply_cookies(view: &wry::WebView, plan: &CookiePlan, confirmed: bool) -> Result<usize, ImportError> {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_2, COREWEBVIEW2_COOKIE_SAME_SITE_KIND_LAX, COREWEBVIEW2_COOKIE_SAME_SITE_KIND_NONE,
        COREWEBVIEW2_COOKIE_SAME_SITE_KIND_STRICT,
    };
    use windows::core::{HSTRING, Interface};
    use wry::WebViewExtWindows;

    if !confirmed {
        return Err(ImportError::ConsentRequired);
    }
    let core = view.webview().cast::<ICoreWebView2_2>().map_err(|_| ImportError::Storage)?;
    // SAFETY: interface query on the view's own WebView2; strings live through each call.
    let manager = unsafe { core.CookieManager() }.map_err(|_| ImportError::Storage)?;
    let mut added = 0usize;
    for item in &plan.importable {
        let (name, value, domain, path) = (
            HSTRING::from(item.name.as_str()),
            HSTRING::from(item.value.as_str()),
            HSTRING::from(item.domain.as_str()),
            HSTRING::from(item.path.as_str()),
        );
        // SAFETY: all four strings outlive the call; the manager creates a new cookie object.
        let Ok(cookie) = (unsafe { manager.CreateCookie(&name, &value, &domain, &path) }) else { continue };
        // SAFETY: setters on the freshly created cookie; failure is counted as skipped.
        unsafe {
            let _ = cookie.SetIsSecure(item.secure);
            let _ = cookie.SetIsHttpOnly(item.http_only);
            if let Some(kind) = item.same_site {
                let kind = match kind {
                    SameSite::Strict => COREWEBVIEW2_COOKIE_SAME_SITE_KIND_STRICT,
                    SameSite::Lax => COREWEBVIEW2_COOKIE_SAME_SITE_KIND_LAX,
                    SameSite::Unrestricted => COREWEBVIEW2_COOKIE_SAME_SITE_KIND_NONE,
                };
                let _ = cookie.SetSameSite(kind);
            }
            if let Some(expires) = item.expires {
                let _ = cookie.SetExpires(expires);
            }
            if manager.AddOrUpdateCookie(&cookie).is_ok() {
                added += 1;
            }
        }
    }
    Ok(added)
}

fn safe_component(name: &str, max: usize) -> bool {
    !name.is_empty() && name.len() <= max && !matches!(name, "." | "..") && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// Extension folders found in a Chromium profile (`Extensions/<id>/<version>/manifest.json`).
/// Read-only; ids and versions are validated so nothing outside the profile is followed.
pub fn detect_extension_folders(profile_dir: &Path) -> Vec<PathBuf> {
    let extensions = profile_dir.join("Extensions");
    let Ok(ids) = std::fs::read_dir(&extensions) else { return Vec::new() };
    let mut out = Vec::new();
    for id in ids.flatten() {
        let Some(id_text) = id.file_name().into_string().ok() else { continue };
        if !crate::crx::is_extension_id(&id_text) || !id.path().is_dir() {
            continue;
        }
        let Ok(versions) = std::fs::read_dir(id.path()) else { continue };
        for version in versions.flatten() {
            let Some(version_text) = version.file_name().into_string().ok() else { continue };
            let dir = version.path();
            if safe_component(&version_text, 32) && dir.join("manifest.json").is_file() {
                out.push(dir);
                if out.len() >= MAX_EXTENSIONS {
                    out.sort();
                    return out;
                }
            }
        }
    }
    out.sort();
    out
}

/// Finds extension folders after the consent gate. The folders still go through the normal
/// extension confirmation (permissions listed, explicit yes) before anything is installed.
pub fn import_extension_folders(local_app_data: &Path, browser: &str, profile: &str, confirmed: bool) -> Result<Vec<PathBuf>, ImportError> {
    if !confirmed {
        return Err(ImportError::ConsentRequired);
    }
    let dir = profile_dir(local_app_data, browser, profile)?;
    Ok(detect_extension_folders(&dir))
}

/// Vets a local extension archive (zip/CRX payload) with `zip_check` before anything is
/// written. No download happens here.
pub fn check_extension_archive(bytes: &[u8], confirmed: bool) -> Result<usize, ImportError> {
    if !confirmed {
        return Err(ImportError::ConsentRequired);
    }
    if bytes.is_empty() || bytes.len() > MAX_PACKAGE_BYTES {
        return Err(ImportError::BadPackage);
    }
    crate::zip_check::check(bytes).map_err(|_| ImportError::BadPackage)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("godri-import-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn make_profile(base: &Path, parts: &[&str], profile: &str, prefs: &str) {
        let dir = parts.iter().fold(base.to_path_buf(), |p, part| p.join(part)).join(profile);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Preferences"), prefs).unwrap();
    }

    #[test]
    fn profiles_are_detected_under_fake_roots_read_only() {
        let base = scratch("detect");
        make_profile(&base, &["Vivaldi", "User Data"], "Default", "{}");
        make_profile(&base, &["Google", "Chrome", "User Data"], "Profile 1", "{}");
        make_profile(&base, &["BraveSoftware", "Brave-Browser", "User Data"], "Default", "{}");
        // Not profiles: no Preferences file and an unknown folder name.
        std::fs::create_dir_all(base.join("Microsoft").join("Edge").join("User Data").join("Default")).unwrap();
        std::fs::create_dir_all(base.join("Google").join("Chrome").join("User Data").join("Guest Profile")).unwrap();
        let found = detect_browsers(&base);
        let pairs: Vec<(&str, &str)> = found.iter().map(|p| (p.browser.as_str(), p.profile.as_str())).collect();
        assert_eq!(pairs, [("vivaldi", "Default"), ("chrome", "Profile 1"), ("brave", "Default")]);
        assert_eq!(profile_dir(&base, "chrome", "Profile 1").unwrap(), base.join("Google").join("Chrome").join("User Data").join("Profile 1"));
        assert_eq!(profile_dir(&base, "chrome", "../evil"), Err(ImportError::BadProfile));
        assert_eq!(profile_dir(&base, "firefox", "Default"), Err(ImportError::BadBrowser));
        assert_eq!(profile_dir(&base, "edge", "Profile 9"), Err(ImportError::MissingProfile));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn preferences_allowlist_keeps_only_safe_keys_and_rejects_unsafe_urls() {
        let base = scratch("prefs");
        make_profile(
            &base,
            &["Google", "Chrome", "User Data"],
            "Default",
            r#"{
                "homepage": "https://example.com/inicio",
                "browser": {"show_home_button": true, "show_bookmarks_bar": false, "window_placement": {"x": 1}},
                "credentials_enable_service": true,
                "profile": {"password_manager_enabled": true},
                "proxy": {"server": "http://user:pass@proxy:8080"},
                "extensions": {"settings": {"id": {"path": "C:/x"}}},
                "intl": {"accept_languages": "pt-BR"},
                "webkit": {"webprefs": {"default_font_size": 16}}
            }"#,
        );
        let prefs = read_preferences_from(&base, "chrome", "Default", true).unwrap();
        let keys: Vec<&str> = prefs.values.keys().map(String::as_str).collect();
        assert_eq!(
            keys,
            ["browser.show_bookmarks_bar", "browser.show_home_button", "homepage", "intl.accept_languages", "webkit.webprefs.default_font_size"]
        );
        assert_eq!(prefs.settings.get("homePage").and_then(Value::as_str), Some("https://example.com/inicio"));
        assert_eq!(prefs.settings.get("showHomeButton").and_then(Value::as_bool), Some(true));
        for hidden in ["credentials_enable_service", "password_manager_enabled", "proxy", "extensions"] {
            assert!(!prefs.values.keys().any(|k| k.contains(hidden)), "{hidden} must not be imported");
        }
        let unsafe_prefs = pick_preferences(&serde_json::json!({"homepage": "javascript:alert(1)", "browser": {"show_home_button": true}}));
        assert!(!unsafe_prefs.settings.contains_key("homePage"));
        assert_eq!(unsafe_prefs.settings.get("showHomeButton").and_then(Value::as_bool), Some(true));
        let _ = std::fs::remove_dir_all(&base);
    }

    struct Collector(RefCell<Vec<(String, Secret)>>);
    impl PasswordSink for Collector {
        fn store(&self, account: &str, secret: &Secret) -> Result<(), ()> {
            self.0.borrow_mut().push((account.to_string(), secret.clone()));
            Ok(())
        }
    }

    #[test]
    fn password_csv_handles_formats_quotes_escapes_and_skips_invalid_rows_without_leaking() {
        let chrome = "\u{feff}name,url,username,password,note\r\n\
            Exemplo,\"https://example.com/login\",alice,\"pa\"\"ss,word\",\r\n\
            Quebra,https://a.example.com, bob ,\"linha1\nlinha2\",x\n\
            Curto,https://short.example.com,alice\n\
            Vazio,https://empty.example.com,alice,\n\
            App,android://hash@com.example/,alice,segredo123\n\
            Esquema,javascript:alert(1),alice,outro\n";
        let collector = Collector(RefCell::new(Vec::new()));
        let report = import_passwords(chrome, true, &collector).unwrap();
        assert_eq!(report, PasswordReport { imported: 2, skipped: 4, failed: 0 });
        let stored = collector.0.borrow();
        assert_eq!(stored.len(), 2);
        assert_eq!(stored[0].1.expose(), "pa\"ss,word");
        assert_eq!(stored[1].1.expose(), "linha1\nlinha2");
        assert!(stored.iter().all(|(account, _)| account.len() == 32 && account.bytes().all(|b| b.is_ascii_hexdigit())));
        assert_ne!(stored[0].0, stored[1].0);
        assert!(!stored[0].0.contains("alice") && !stored[0].0.contains("example"));
        let debug = format!("{report:?}");
        for secret in ["pa\"ss", "linha1", "segredo123", "outro"] {
            assert!(!debug.contains(secret));
        }
        assert_eq!(collector.0.borrow().len(), 2);

        let firefox = "url,username,password,httpRealm,formActionOrigin,guid,timeCreated,timeLastUsed,timePasswordChanged\n\
            https://mozilla.example/login,carol,\"s3nha,com,virgulas\",,,\"{guid}\",1,2,3\n";
        let collector = Collector(RefCell::new(Vec::new()));
        let report = import_passwords(firefox, true, &collector).unwrap();
        assert_eq!(report, PasswordReport { imported: 1, skipped: 0, failed: 0 });
        assert_eq!(collector.0.borrow()[0].1.expose(), "s3nha,com,virgulas");

        assert_eq!(import_passwords("name,user,pass\nx,y,z\n", true, &Collector(RefCell::new(Vec::new()))), Err(ImportError::BadFormat));
        assert_eq!(import_passwords("", true, &Collector(RefCell::new(Vec::new()))), Err(ImportError::BadFormat));
        assert_eq!(import_passwords("\"unterminated,url,user,pass\n", true, &Collector(RefCell::new(Vec::new()))), Err(ImportError::BadFormat));
    }

    #[test]
    fn consent_gate_blocks_every_read_and_import_before_touching_files() {
        let base = scratch("consent");
        make_profile(&base, &["Google", "Chrome", "User Data"], "Default", r#"{"homepage":"https://example.com"}"#);
        let ext_dir = base.join("Google").join("Chrome").join("User Data").join("Default").join("Extensions").join("ddkjiahejlhfcafbddmgiahcphecmpfh").join("1.0.0_0");
        std::fs::create_dir_all(&ext_dir).unwrap();
        std::fs::write(ext_dir.join("manifest.json"), r#"{"name":"T","version":"1.0"}"#).unwrap();

        let prefs_path = base.join("Google").join("Chrome").join("User Data").join("Default").join("Preferences");
        assert_eq!(read_preferences(&prefs_path, false).unwrap_err(), ImportError::ConsentRequired);
        assert_eq!(read_preferences(&base.join("does-not-exist"), false).unwrap_err(), ImportError::ConsentRequired);
        assert_eq!(read_preferences_from(&base, "chrome", "Default", false).unwrap_err(), ImportError::ConsentRequired);
        assert_eq!(import_extension_folders(&base, "chrome", "Default", false).unwrap_err(), ImportError::ConsentRequired);
        assert_eq!(check_extension_archive(b"anything", false).unwrap_err(), ImportError::ConsentRequired);

        let collector = Collector(RefCell::new(Vec::new()));
        let csv = "name,url,username,password\nx,https://example.com,a,b\n";
        assert_eq!(import_passwords(csv, false, &collector).unwrap_err(), ImportError::ConsentRequired);
        assert!(collector.0.borrow().is_empty(), "nothing may be stored without consent");
        let cookie_json = r#"[{"name":"sid","value":"secret","domain":".example.com"}]"#;
        assert_eq!(plan_cookies(cookie_json, false).unwrap_err(), ImportError::ConsentRequired);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn cookies_importable_vs_encrypted_and_debug_never_shows_values() {
        let input = r#"[
            {"name":"sid","value":"secret-cookie-value","domain":".example.com","path":"/","secure":true,"httpOnly":true,"sameSite":"Lax","expirationDate":1900000000},
            {"name":"host","value":"abc","domain":"app.example.com","path":"/","sameSite":"Strict"},
            {"name":"ab","value":"v20ABCDEF-secret","domain":".example.com"},
            {"name":"old","value":"v10ABCDEF-secret","domain":".example.com"},
            {"name":"bad;name","value":"x","domain":".example.com"},
            {"name":"bad-domain","value":"x","domain":"..example.com"},
            {"name":"bad-url","value":"x","domain":"exa_mple.com"},
            {"value":"x","domain":".example.com"}
        ]"#;
        let plan = plan_cookies(input, true).unwrap();
        assert_eq!(plan.importable.len(), 2);
        assert_eq!(plan.app_bound, 1);
        assert_eq!(plan.encrypted, 1);
        assert_eq!(plan.skipped, 4);
        assert_eq!(plan.importable[0].domain, ".example.com");
        assert_eq!(plan.importable[1].domain, "app.example.com");
        assert!(plan.importable[0].value == "secret-cookie-value");
        let warning = plan.warning().unwrap();
        assert!(warning.contains("App-Bound Encryption") && warning.contains("login de novo"));
        assert!(!warning.contains("secret"));
        let debug = format!("{plan:?}");
        assert!(!debug.contains("secret-cookie-value") && !debug.contains("v20ABCDEF") && !debug.contains("v10ABCDEF"));
        let only_plain = plan_cookies(r#"[{"name":"a","value":"b","domain":"example.com"}]"#, true).unwrap();
        assert!(only_plain.warning().is_none());
        assert_eq!(plan_cookies("{}", true).unwrap_err(), ImportError::BadFormat);
        assert_eq!(plan_cookies("not json", true).unwrap_err(), ImportError::BadFormat);
    }

    fn zip_of(entries: &[(&str, u32)]) -> Vec<u8> {
        let mut cd = Vec::new();
        for (name, size) in entries {
            let mut e = vec![0u8; 46];
            e[..4].copy_from_slice(&0x0201_4b50u32.to_le_bytes());
            e[24..28].copy_from_slice(&size.to_le_bytes());
            e[28..30].copy_from_slice(&(name.len() as u16).to_le_bytes());
            e.extend_from_slice(name.as_bytes());
            cd.extend(e);
        }
        let mut eocd = vec![0u8; 22];
        eocd[..4].copy_from_slice(&0x0605_4b50u32.to_le_bytes());
        eocd[10..12].copy_from_slice(&(entries.len() as u16).to_le_bytes());
        eocd[12..16].copy_from_slice(&(cd.len() as u32).to_le_bytes());
        [cd, eocd].concat()
    }

    #[test]
    fn local_extension_archive_and_profile_folders_are_validated() {
        let base = scratch("ext");
        make_profile(&base, &["Google", "Chrome", "User Data"], "Default", "{}");
        let ext_root = base.join("Google").join("Chrome").join("User Data").join("Default").join("Extensions");
        let good = ext_root.join("ddkjiahejlhfcafbddmgiahcphecmpfh").join("1.2.3_0");
        std::fs::create_dir_all(&good).unwrap();
        std::fs::write(good.join("manifest.json"), r#"{"name":"T","version":"1.2.3"}"#).unwrap();
        std::fs::create_dir_all(ext_root.join("not-an-id").join("1.0")).unwrap();
        std::fs::write(ext_root.join("not-an-id").join("1.0").join("manifest.json"), "{}").unwrap();
        let folders = import_extension_folders(&base, "chrome", "Default", true).unwrap();
        assert_eq!(folders, [good]);
        let good_zip = zip_of(&[("manifest.json", 100), ("icons/", 0)]);
        assert_eq!(check_extension_archive(&good_zip, true), Ok(2));
        let bad_zip = zip_of(&[("../evil.dll", 1)]);
        assert_eq!(check_extension_archive(&bad_zip, true), Err(ImportError::BadPackage));
        assert_eq!(check_extension_archive(b"nope", true), Err(ImportError::BadPackage));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn import_code_has_no_network_client_and_no_logging() {
        let source = include_str!("import_browser.rs");
        let code = source.split("#[cfg(test)]").next().unwrap_or(source);
        for forbidden in ["http_get", "reqwest", "prepare_store", "winhttp", "TcpStream", "WinHttp", "println!", "eprintln!", "dbg!", "urlopen", "curl"] {
            assert!(!code.contains(forbidden), "import_browser must stay local and silent, found: {forbidden}");
        }
    }
}
