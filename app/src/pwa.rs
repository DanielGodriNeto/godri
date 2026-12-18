//! Install the active site as a web app (PG-39). The page script reads `<link rel="manifest">`
//! and fetches the manifest; this module validates it, writes a real Windows shortcut
//! (`webapps/<slug>.lnk`) in the profile data folder and keeps `webapps.json`.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use url::Url;
use windows::core::{Interface, HSTRING};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

pub const NO_TAB: &str = "Abra uma página http:// ou https:// para instalar como app.";
pub const INTERNAL: &str = "Páginas internas não podem ser instaladas como app.";
pub const PRIVATE: &str = "Não é possível instalar sites a partir de abas privadas.";
pub const AGENT: &str = "Não é possível instalar sites a partir de abas de agente.";
pub const HIBERNATED: &str = "A aba está hibernada; abra a página para instalar como app.";
pub const NOT_WEB: &str = "Só é possível instalar sites http:// ou https:// como app.";
pub const BAD_PAGE: &str = "Não foi possível ler a página para instalar o app.";
pub const BAD_MANIFEST: &str = "O manifesto do site é inválido.";
pub const MANIFEST_FETCH: &str = "Não foi possível baixar o manifesto do site.";
pub const NO_DATA_DIR: &str = "Não foi possível localizar a pasta de dados do Godri.";
pub const NO_FOLDER: &str = "Não foi possível criar a pasta dos apps.";
pub const NO_SHORTCUT: &str = "Não foi possível criar o atalho do app.";
pub const NO_REGISTRY: &str = "Não foi possível salvar a lista de apps.";
pub const NO_EXE: &str = "Não foi possível localizar o executável do Godri.";
pub const FILE: &str = "webapps.json";
pub const DIR: &str = "webapps";
pub const MAX_MANIFEST: usize = 64 * 1024;
const MAX_NAME: usize = 80;
const MAX_URL: usize = 2_000;
const MAX_SLUG: usize = 40;
const RESERVED: &[&str] = &["con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8", "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9"];

/// The active tab as the gate sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TabFacts {
    pub internal: bool,
    pub agent: bool,
    pub private: bool,
    pub hibernated: bool,
    pub has_engine: bool,
    pub web: bool,
}

/// Why the tab cannot be installed as an app, or `None` when it can.
pub fn refusal(tab: Option<TabFacts>) -> Option<&'static str> {
    let Some(tab) = tab else { return Some(NO_TAB) };
    if tab.internal {
        return Some(INTERNAL);
    }
    if tab.private {
        return Some(PRIVATE);
    }
    if tab.agent {
        return Some(AGENT);
    }
    if tab.hibernated || !tab.has_engine {
        return Some(HIBERNATED);
    }
    if !tab.web {
        return Some(NOT_WEB);
    }
    None
}

/// Script run in the page: reads the manifest link, fetches it synchronously (same-origin,
/// capped) and returns the page URL, title and manifest text.
pub const SCRIPT: &str = r#"(function(){try{
var out={url:String(location.href||''),title:String(document.title||''),href:'',manifest_url:'',manifest:'',error:''};
try{
var l=document.querySelector('link[rel~="manifest"][href]');
if(l&&l.href){
out.href=String(l.href);
try{
var x=new XMLHttpRequest();
x.open('GET',l.href,false);
x.send(null);
out.manifest_url=String(l.href);
if((x.status>=200&&x.status<300)||x.status===0){out.manifest=String(x.responseText||'').slice(0,65536);}else{out.error='http_'+x.status;}
}catch(e){out.error=String(e&&e.name||e);}
}
}catch(e){out.error=String(e&&e.name||e);}
return out;
}catch(e){return {url:'',title:'',href:'',manifest_url:'',manifest:'',error:'page'};}})()"#;

/// What the page script answered, with every field capped.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PageData {
    pub url: String,
    pub title: String,
    pub href: String,
    pub manifest_url: String,
    pub manifest: String,
    pub error: String,
}

/// The validated app data ready to become a shortcut.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Spec {
    pub name: String,
    pub start_url: String,
    pub display: String,
    pub theme_color: Option<String>,
    pub icon: Option<String>,
}

/// One installed web app in `webapps.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebApp {
    pub name: String,
    pub start_url: String,
    pub shortcut: String,
}

/// What `install_in` wrote.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Installed {
    pub name: String,
    pub start_url: String,
    pub shortcut: String,
    pub path: String,
    pub display: String,
    pub theme_color: Option<String>,
    pub icon: Option<String>,
}

#[derive(Deserialize)]
struct RawPage {
    #[serde(default)]
    url: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    href: String,
    #[serde(default)]
    manifest_url: String,
    #[serde(default)]
    manifest: String,
    #[serde(default)]
    error: String,
}

fn capped(raw: &str, max: usize) -> String { raw.chars().take(max).collect() }

pub fn parse_page(json: &str) -> Option<PageData> {
    let raw: RawPage = serde_json::from_str(json).ok()?;
    Some(PageData {
        url: capped(raw.url.trim(), MAX_URL),
        title: capped(&raw.title, 300),
        href: capped(raw.href.trim(), MAX_URL),
        manifest_url: capped(raw.manifest_url.trim(), MAX_URL),
        manifest: raw.manifest.chars().take(MAX_MANIFEST).collect(),
        error: capped(raw.error.trim(), 60),
    })
}

fn clean_text(raw: &str, max: usize) -> String {
    let mut out = String::new();
    let mut pending_space = false;
    for c in raw.chars() {
        if c.is_control() || c.is_whitespace() {
            if !out.is_empty() {
                pending_space = true;
            }
            continue;
        }
        if pending_space {
            if out.chars().count() >= max {
                break;
            }
            out.push(' ');
            pending_space = false;
        }
        if out.chars().count() >= max {
            break;
        }
        out.push(c);
    }
    out.trim().to_string()
}

fn is_web(url: &Url) -> bool { matches!(url.scheme(), "http" | "https") && url.host_str().is_some() }

fn effective_display(raw: Option<&str>) -> String {
    match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("standalone") => "standalone".into(),
        Some("minimal-ui") => "minimal-ui".into(),
        Some("fullscreen") => "fullscreen".into(),
        Some("window-controls-overlay") => "window-controls-overlay".into(),
        _ => "standalone".into(),
    }
}

fn clean_color(raw: Option<&str>) -> Option<String> {
    let text = raw?.trim().to_ascii_lowercase();
    let hex = text.strip_prefix('#')?;
    let ok = matches!(hex.len(), 3 | 4 | 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit());
    ok.then(|| format!("#{hex}"))
}

fn clean_icon(manifest: &serde_json::Value, base: &Url) -> Option<String> {
    let icons = manifest.get("icons")?.as_array()?;
    for icon in icons {
        let Some(src) = icon.get("src").and_then(|v| v.as_str()) else { continue };
        let src = src.trim();
        if src.is_empty() || src.len() > MAX_URL {
            continue;
        }
        let Ok(joined) = base.join(src) else { continue };
        if !is_web(&joined) {
            continue;
        }
        let text = joined.to_string();
        if text.len() <= MAX_URL {
            return Some(text);
        }
    }
    None
}

pub fn resolve(page: &PageData) -> Result<Spec, &'static str> {
    let page_url = Url::parse(&page.url).ok().filter(is_web).ok_or(NOT_WEB)?;
    let manifest_base = Url::parse(&page.manifest_url).ok().filter(is_web).unwrap_or_else(|| page_url.clone());
    let mut start = page_url.clone();
    start.set_fragment(None);

    let manifest_value = if page.href.is_empty() {
        None
    } else if page.manifest.trim().is_empty() {
        return Err(MANIFEST_FETCH);
    } else {
        let text = page.manifest.trim_start_matches('\u{feff}').trim();
        let value: serde_json::Value = serde_json::from_str(text).map_err(|_| BAD_MANIFEST)?;
        if !value.is_object() {
            return Err(BAD_MANIFEST);
        }
        Some(value)
    };

    let mut display = "standalone".to_string();
    let mut theme_color = None;
    let mut icon = None;
    let mut manifest_name = String::new();
    if let Some(manifest) = &manifest_value {
        if let Some(raw) = manifest.get("start_url").and_then(|v| v.as_str()) {
            if let Ok(joined) = manifest_base.join(raw.trim()) {
                let same_origin = joined.origin() == page_url.origin();
                let no_creds = joined.username().is_empty() && joined.password().is_none();
                if is_web(&joined) && same_origin && no_creds {
                    start = joined;
                    start.set_fragment(None);
                }
            }
        }
        display = effective_display(manifest.get("display").and_then(|v| v.as_str()));
        theme_color = clean_color(manifest.get("theme_color").and_then(|v| v.as_str()));
        icon = clean_icon(manifest, &manifest_base);
        for field in ["name", "short_name"] {
            let text = clean_text(manifest.get(field).and_then(|v| v.as_str()).unwrap_or(""), MAX_NAME);
            if !text.is_empty() {
                manifest_name = text;
                break;
            }
        }
    }

    let mut name = manifest_name;
    if name.is_empty() {
        name = clean_text(&page.title, MAX_NAME);
    }
    if name.is_empty() {
        name = start.host_str().unwrap_or("app").chars().take(MAX_NAME).collect();
    }

    Ok(Spec { name, start_url: start.to_string(), display, theme_color, icon })
}

fn slugify(text: &str) -> String {
    let mut out = String::new();
    let mut pending_dash = false;
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            if pending_dash && !out.is_empty() && out.len() < MAX_SLUG {
                out.push('-');
            }
            pending_dash = false;
            if out.len() >= MAX_SLUG {
                break;
            }
            out.push(c.to_ascii_lowercase());
        } else {
            pending_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

pub fn slug(name: &str, url: &str) -> String {
    let mut base = slugify(name);
    if base.is_empty() {
        if let Ok(parsed) = Url::parse(url) {
            base = slugify(parsed.host_str().unwrap_or(""));
        }
    }
    if base.is_empty() {
        base = "app".into();
    }
    if RESERVED.contains(&base.as_str()) {
        base = format!("app-{base}");
    }
    base
}

pub fn shortcut_args(start_url: &str) -> String {
    shortcut_args_for(start_url, None)
}

pub fn shortcut_args_for(start_url: &str, profile: Option<&str>) -> String {
    let start = format!("--app --new-window \"{}\"", start_url.replace('"', "%22"));
    match profile {
        Some(slug) if slug != crate::profiles::DEFAULT_SLUG => format!("--profile {slug} {start}"),
        _ => start,
    }
}

/// `%ROAMING%\Microsoft\Windows\Start Menu\Programs\Godri`.
fn start_menu_root_for(roaming: &Path) -> PathBuf {
    roaming
        .join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs")
        .join("Godri")
}

fn start_menu_root() -> Option<PathBuf> {
    let roaming = std::env::var_os("APPDATA").filter(|v| !v.is_empty())?;
    Some(start_menu_root_for(Path::new(&roaming)))
}

fn save_link(exe: &Path, args: &str, description: &str, lnk: &Path) -> bool {
    let exe = exe.to_string_lossy().into_owned();
    let args = args.to_string();
    let description = description.to_string();
    let lnk_path = lnk.to_string_lossy().into_owned();
    std::thread::spawn(move || unsafe {
        if CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_err() {
            return false;
        }
        let ok = (|| -> windows::core::Result<()> {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.SetPath(&HSTRING::from(&exe))?;
            link.SetArguments(&HSTRING::from(&args))?;
            link.SetDescription(&HSTRING::from(&description))?;
            link.SetIconLocation(&HSTRING::from(&exe), 0)?;
            if let Some(dir) = Path::new(&exe).parent() {
                let _ = link.SetWorkingDirectory(&HSTRING::from(dir.to_string_lossy().into_owned()));
            }
            let file: IPersistFile = link.cast()?;
            file.Save(&HSTRING::from(&lnk_path), true)?;
            Ok(())
        })()
        .is_ok();
        CoUninitialize();
        ok
    })
    .join()
    .unwrap_or(false)
}

fn valid_shortcut(rel: &str) -> bool {
    let Some(rest) = rel.strip_prefix("webapps/") else { return false };
    let Some(name) = rest.strip_suffix(".lnk") else { return false };
    !name.is_empty() && !name.contains(['/', '\\']) && name != "." && name != ".."
}

fn load_registry(data_dir: &Path) -> Vec<WebApp> {
    let Ok(text) = std::fs::read_to_string(data_dir.join(FILE)) else { return Vec::new() };
    let Ok(list) = serde_json::from_str::<Vec<WebApp>>(&text) else { return Vec::new() };
    list.into_iter()
        .filter(|w| valid_shortcut(&w.shortcut) && Url::parse(&w.start_url).ok().is_some_and(|u| is_web(&u)))
        .collect()
}

pub fn install_in(data_dir: &Path, spec: &Spec, exe: &Path) -> Result<Installed, &'static str> {
    install_in_for(data_dir, spec, exe, None)
}

pub fn install_in_for(data_dir: &Path, spec: &Spec, exe: &Path, profile: Option<&str>) -> Result<Installed, &'static str> {
    install_in_at(data_dir, spec, exe, profile, None)
}

fn install_in_at(
    data_dir: &Path,
    spec: &Spec,
    exe: &Path,
    profile: Option<&str>,
    start_menu_override: Option<&Path>,
) -> Result<Installed, &'static str> {
    let parsed = Url::parse(&spec.start_url).map_err(|_| NOT_WEB)?;
    if !is_web(&parsed) {
        return Err(NOT_WEB);
    }
    if spec.name.trim().is_empty() {
        return Err(BAD_MANIFEST);
    }
    let dir = data_dir.join(DIR);
    std::fs::create_dir_all(&dir).map_err(|_| NO_FOLDER)?;
    let mut list = load_registry(data_dir);
    let owned = list.iter().find(|w| w.start_url == spec.start_url).map(|w| w.shortcut.clone());
    let base = slug(&spec.name, &spec.start_url);
    let mut candidate = base.clone();
    let mut n = 2u32;
    let rel;
    loop {
        let target = format!("{DIR}/{candidate}.lnk");
        let taken_by_other = list.iter().any(|w| w.shortcut == target && w.start_url != spec.start_url);
        let owned_same = owned.as_deref() == Some(target.as_str());
        let file_exists = dir.join(format!("{candidate}.lnk")).exists() && !owned_same;
        if !taken_by_other && !file_exists {
            rel = target;
            break;
        }
        if n > 100 {
            return Err(NO_SHORTCUT);
        }
        candidate = format!("{base}-{n}");
        n += 1;
    }
    let slug_name = &rel[DIR.len() + 1..rel.len() - 4];
    let lnk = dir.join(format!("{slug_name}.lnk"));
    let args = shortcut_args_for(&spec.start_url, profile);
    if !save_link(exe, &args, &spec.name, &lnk) {
        return Err(NO_SHORTCUT);
    }
    let menu_root = match start_menu_override {
        Some(root) => root.to_path_buf(),
        None => start_menu_root().ok_or(NO_SHORTCUT)?,
    };
    let profile_slug = profile.filter(|p| *p != crate::profiles::DEFAULT_SLUG).unwrap_or(crate::profiles::DEFAULT_SLUG);
    let menu_dir = menu_root.join(profile_slug);
    std::fs::create_dir_all(&menu_dir).map_err(|_| NO_FOLDER)?;
    let menu_lnk = menu_dir.join(format!("{slug_name}.lnk"));
    if !save_link(exe, &args, &spec.name, &menu_lnk) {
        let _ = std::fs::remove_file(&lnk);
        return Err(NO_SHORTCUT);
    }
    let entry = WebApp { name: spec.name.clone(), start_url: spec.start_url.clone(), shortcut: rel.clone() };
    if let Some(slot) = list.iter_mut().find(|w| w.start_url == spec.start_url) {
        *slot = entry;
    } else {
        list.push(entry);
    }
    if let Some(old) = owned {
        if old != rel && !list.iter().any(|w| w.shortcut == old) {
            if let Some(name) = old.strip_prefix("webapps/").and_then(|n| n.strip_suffix(".lnk")) {
                let _ = std::fs::remove_file(dir.join(format!("{name}.lnk")));
                let _ = std::fs::remove_file(menu_dir.join(format!("{name}.lnk")));
            }
        }
    }
    let bytes = serde_json::to_vec(&list).map_err(|_| NO_REGISTRY)?;
    crate::store::write_atomic(&data_dir.join(FILE), &bytes).map_err(|_| NO_REGISTRY)?;
    Ok(Installed {
        name: spec.name.clone(),
        start_url: spec.start_url.clone(),
        shortcut: rel,
        path: lnk.to_string_lossy().into_owned(),
        display: spec.display.clone(),
        theme_color: spec.theme_color.clone(),
        icon: spec.icon.clone(),
    })
}

pub fn install_from_page(json: &str) -> Result<Installed, &'static str> {
    let page = parse_page(json).ok_or(BAD_PAGE)?;
    let spec = resolve(&page)?;
    let data_dir = crate::store::data_dir().ok_or(NO_DATA_DIR)?;
    let exe = std::env::current_exe().map_err(|_| NO_EXE)?;
    install_in_for(&data_dir, &spec, &exe, crate::profiles::active_slug().as_deref())
}

pub fn ok_json(installed: &Installed) -> String {
    serde_json::json!({
        "status": "ok",
        "name": installed.name,
        "start_url": installed.start_url,
        "shortcut": installed.shortcut,
        "path": installed.path,
        "display": installed.display,
        "theme_color": installed.theme_color,
        "icon": installed.icon,
        "message": format!("App \"{}\" instalado: atalho em {}.", installed.name, installed.shortcut),
    })
    .to_string()
}

pub fn error_json(message: &str) -> String { serde_json::json!({"status": "error", "message": message}).to_string() }

#[cfg(test)]
mod tests {
    use super::*;

    fn page(url: &str, title: &str, manifest: Option<&str>) -> PageData {
        match manifest {
            Some(m) => PageData {
                url: url.into(),
                title: title.into(),
                href: "https://app.example/manifest.webmanifest".into(),
                manifest_url: "https://app.example/manifest.webmanifest".into(),
                manifest: m.into(),
                error: String::new(),
            },
            None => PageData { url: url.into(), title: title.into(), ..Default::default() },
        }
    }

    #[test]
    fn refusal_matrix_covers_private_internal_and_non_web() {
        let web = TabFacts { internal: false, agent: false, private: false, hibernated: false, has_engine: true, web: true };
        assert_eq!(refusal(Some(web)), None);
        assert!(refusal(None).unwrap().contains("http"));
        assert!(refusal(Some(TabFacts { internal: true, ..web })).unwrap().contains("internas"));
        assert!(refusal(Some(TabFacts { private: true, ..web })).unwrap().contains("privadas"));
        assert!(refusal(Some(TabFacts { agent: true, ..web })).unwrap().contains("agente"));
        assert!(refusal(Some(TabFacts { hibernated: true, ..web })).unwrap().contains("hibernada"));
        assert!(refusal(Some(TabFacts { has_engine: false, ..web })).unwrap().contains("hibernada"));
        assert!(refusal(Some(TabFacts { web: false, ..web })).unwrap().contains("http"));
    }

    #[test]
    fn script_reads_the_manifest_link_and_fetches_it() {
        assert!(SCRIPT.contains("rel~=\"manifest\""), "{SCRIPT}");
        assert!(SCRIPT.contains("XMLHttpRequest"), "{SCRIPT}");
        assert!(SCRIPT.contains("manifest_url"), "{SCRIPT}");
        assert!(SCRIPT.contains("65536"), "manifest text is capped in the page");
        assert!(!SCRIPT.contains("</script"));
    }

    #[test]
    fn parses_page_data_and_caps_fields() {
        let data = parse_page(r#"{"url":"https://a.example/","title":"App","href":"https://a.example/m.webmanifest","manifest_url":"https://a.example/m.webmanifest","manifest":"{}","error":""}"#).unwrap();
        assert_eq!(data.url, "https://a.example/");
        assert_eq!(data.manifest, "{}");
        assert!(parse_page("not json").is_none());
        let big = format!(r#"{{"url":"https://a.example/","manifest":"{}"}}"#, "x".repeat(MAX_MANIFEST * 2));
        assert_eq!(parse_page(&big).unwrap().manifest.len(), MAX_MANIFEST);
    }

    #[test]
    fn resolves_a_full_manifest_and_sanitizes_it() {
        let manifest = r##"{"name":"  Meu   App\u0000  ","short_name":"Curto","start_url":"/app/","display":"standalone","theme_color":"#AABBCC","icons":[{"src":"/icon.png","sizes":"192x192"}]}"##;
        let spec = resolve(&page("https://app.example/home", "Titulo", Some(manifest))).unwrap();
        assert_eq!(spec.name, "Meu App");
        assert_eq!(spec.start_url, "https://app.example/app/");
        assert_eq!(spec.display, "standalone");
        assert_eq!(spec.theme_color.as_deref(), Some("#aabbcc"));
        assert_eq!(spec.icon.as_deref(), Some("https://app.example/icon.png"));
    }

    #[test]
    fn falls_back_to_title_and_url_without_a_manifest() {
        let spec = resolve(&page("https://app.example/home#top", "  Meu   Site ", None)).unwrap();
        assert_eq!(spec.name, "Meu Site");
        assert_eq!(spec.start_url, "https://app.example/home");
        assert_eq!(spec.display, "standalone");
        assert_eq!(spec.theme_color, None);
        let no_title = resolve(&page("https://app.example/", "", None)).unwrap();
        assert_eq!(no_title.name, "app.example");
        let short = resolve(&page("https://app.example/", "T", Some(r#"{"short_name":"Apelido"}"#))).unwrap();
        assert_eq!(short.name, "Apelido");
    }

    #[test]
    fn rejects_bad_manifests_and_keeps_hostile_start_urls_on_the_page_origin() {
        assert_eq!(resolve(&page("https://app.example/", "T", Some("not json"))), Err(BAD_MANIFEST));
        assert_eq!(resolve(&page("https://app.example/", "T", Some("[]"))), Err(BAD_MANIFEST));
        let data = PageData { href: "https://app.example/manifest.webmanifest".into(), manifest_url: "https://app.example/manifest.webmanifest".into(), manifest: String::new(), ..page("https://app.example/", "T", None) };
        assert_eq!(resolve(&data), Err(MANIFEST_FETCH));
        let evil = r#"{"name":"Evil","start_url":"https://evil.example/x","display":"<b>","theme_color":"red;position:fixed"}"#;
        let spec = resolve(&page("https://app.example/p", "T", Some(evil))).unwrap();
        assert_eq!(spec.start_url, "https://app.example/p");
        assert_eq!(spec.display, "standalone");
        assert_eq!(spec.theme_color, None);
        let not_web = resolve(&page("godri://start", "T", None));
        assert_eq!(not_web, Err(NOT_WEB));
    }

    #[test]
    fn slugs_args_and_json_are_safe() {
        assert_eq!(slug("Meu App Ção!", "https://a.example/"), "meu-app-o");
        assert_eq!(slug("   ", "https://www.example.com/x"), "www-example-com");
        assert_eq!(slug("CON", "https://a.example/"), "app-con");
        assert_eq!(slug("a".repeat(100).as_str(), "https://a.example/").len(), 40);
        assert_eq!(shortcut_args("https://app.example/app/"), "--app --new-window \"https://app.example/app/\"");
        assert_eq!(
            shortcut_args_for("https://app.example/app/", Some("trabalho")),
            "--profile trabalho --app --new-window \"https://app.example/app/\""
        );
        assert_eq!(
            shortcut_args_for("https://app.example/app/", Some(crate::profiles::DEFAULT_SLUG)),
            "--app --new-window \"https://app.example/app/\""
        );
        assert_eq!(
            start_menu_root_for(Path::new("C:/roam")),
            Path::new("C:/roam").join("Microsoft").join("Windows").join("Start Menu").join("Programs").join("Godri")
        );
        let err = error_json("falhou \"<x>\"");
        let v: serde_json::Value = serde_json::from_str(&err).unwrap();
        assert_eq!(v["status"], "error");
        assert_eq!(v["message"], "falhou \"<x>\"");
        let ok = ok_json(&Installed { name: "App".into(), start_url: "https://a.example/".into(), shortcut: "webapps/app.lnk".into(), path: "C:/p/webapps/app.lnk".into(), display: "standalone".into(), theme_color: None, icon: None });
        let v: serde_json::Value = serde_json::from_str(&ok).unwrap();
        assert_eq!(v["status"], "ok");
        assert_eq!(v["shortcut"], "webapps/app.lnk");
        assert!(v["message"].as_str().unwrap().contains("instalado"));
    }

    #[test]
    fn creates_a_real_shortcut_and_registry_in_a_temp_dir() {
        let stamp = format!("{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos());
        let dir = std::env::temp_dir().join(format!("godri-pwa-test-{stamp}"));
        let menu = std::env::temp_dir().join(format!("godri-pwa-menu-{stamp}"));
        let exe = std::env::current_exe().unwrap();
        let spec = Spec { name: "Meu App de Teste".into(), start_url: "https://app.example/app/".into(), display: "standalone".into(), theme_color: Some("#112233".into()), icon: None };
        let first = install_in_at(&dir, &spec, &exe, None, Some(&menu)).unwrap();
        assert_eq!(first.name, "Meu App de Teste");
        assert_eq!(first.start_url, "https://app.example/app/");
        assert_eq!(first.shortcut, "webapps/meu-app-de-teste.lnk");
        let lnk = PathBuf::from(&first.path);
        assert!(lnk.is_file(), "shortcut written at {}", lnk.display());
        assert!(std::fs::metadata(&lnk).unwrap().len() > 0);
        let menu_lnk = menu.join("default").join("meu-app-de-teste.lnk");
        assert!(menu_lnk.is_file(), "Start Menu shortcut written at {}", menu_lnk.display());

        let reg: Vec<WebApp> = serde_json::from_str(&std::fs::read_to_string(dir.join(FILE)).unwrap()).unwrap();
        assert_eq!(reg.len(), 1);
        assert_eq!(reg[0], WebApp { name: "Meu App de Teste".into(), start_url: "https://app.example/app/".into(), shortcut: "webapps/meu-app-de-teste.lnk".into() });

        let (desc, args) = read_link(&lnk).expect("COM reads the shortcut back");
        assert_eq!(desc, "Meu App de Teste");
        assert_eq!(args, "--app --new-window \"https://app.example/app/\"");
        let (menu_desc, menu_args) = read_link(&menu_lnk).expect("COM reads the Start Menu shortcut back");
        assert_eq!(menu_desc, "Meu App de Teste");
        assert_eq!(menu_args, args);

        // Same start URL again updates the entry instead of duplicating it; the old shortcut leaves the Start Menu.
        let again = install_in_at(&dir, &Spec { name: "Outro Nome".into(), ..spec.clone() }, &exe, None, Some(&menu)).unwrap();
        assert_eq!(again.shortcut, "webapps/outro-nome.lnk");
        assert!(!menu_lnk.exists(), "old Start Menu shortcut removed on rename");
        assert!(menu.join("default").join("outro-nome.lnk").is_file());
        let reg: Vec<WebApp> = serde_json::from_str(&std::fs::read_to_string(dir.join(FILE)).unwrap()).unwrap();
        assert_eq!(reg.len(), 1, "same start_url replaces the registry entry");
        assert_eq!(reg[0].name, "Outro Nome");

        // Another site with the same name gets its own file.
        let second = install_in_at(&dir, &Spec { name: "Outro Nome".into(), start_url: "https://other.example/".into(), ..spec.clone() }, &exe, None, Some(&menu)).unwrap();
        assert_eq!(second.shortcut, "webapps/outro-nome-2.lnk");
        assert!(PathBuf::from(&second.path).is_file());
        assert!(menu.join("default").join("outro-nome-2.lnk").is_file());
        let reg: Vec<WebApp> = serde_json::from_str(&std::fs::read_to_string(dir.join(FILE)).unwrap()).unwrap();
        assert_eq!(reg.len(), 2);

        // A shortcut installed from a named profile reopens that profile, in the profile's Start Menu folder.
        let named = install_in_at(&dir, &Spec { name: "Perfil App".into(), start_url: "https://p.example/".into(), ..spec.clone() }, &exe, Some("trabalho"), Some(&menu)).unwrap();
        let (_, named_args) = read_link(Path::new(&named.path)).expect("COM reads the named shortcut back");
        assert_eq!(named_args, "--profile trabalho --app --new-window \"https://p.example/\"");
        let named_menu = menu.join("trabalho").join("perfil-app.lnk");
        assert!(named_menu.is_file(), "named profile Start Menu shortcut at {}", named_menu.display());
        let (_, named_menu_args) = read_link(&named_menu).expect("COM reads the named Start Menu shortcut back");
        assert_eq!(named_menu_args, named_args);

        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&menu);
    }

    #[test]
    fn parser_refuses_invalid_urls_and_skips_oversized_or_hostile_icons() {
        assert_eq!(resolve(&page("not a url", "T", None)), Err(NOT_WEB));
        assert_eq!(resolve(&page("javascript:alert(1)", "T", None)), Err(NOT_WEB));
        // Invalid manifest URL falls back to the page origin for start_url and icons.
        let data = PageData {
            url: "https://app.example/p".into(),
            title: "T".into(),
            href: "https://app.example/manifest.webmanifest".into(),
            manifest_url: "not a url".into(),
            manifest: r##"{"start_url":"/app/","icons":[{"src":"/ok.png"}]}"##.into(),
            error: String::new(),
        };
        let spec = resolve(&data).unwrap();
        assert_eq!(spec.start_url, "https://app.example/app/");
        assert_eq!(spec.icon.as_deref(), Some("https://app.example/ok.png"));

        let huge = "a".repeat(MAX_URL + 100);
        let manifest = format!(
            r##"{{"name":"X","start_url":"https://evil.example/{{}}","icons":[{{"src":"{huge}"}},{{"src":"data:image/png;base64,AAAA"}},{{"src":"javascript:alert(1)"}},{{"src":"/ok.png"}}]}}"##
        );
        let spec = resolve(&page("https://app.example/p", "T", Some(&manifest))).unwrap();
        assert_eq!(spec.start_url, "https://app.example/p", "other-origin start_url is refused");
        assert_eq!(spec.icon.as_deref(), Some("https://app.example/ok.png"), "oversized and non-web icons are skipped");

        let all_bad = format!(
            r##"{{"icons":[{{"src":"{huge}"}},{{"src":"data:image/png;base64,AAAA"}},{{"src":"//evil.example/icon.png"}}]}}"##
        );
        // A protocol-relative icon resolves against the manifest page origin; a non-web base does not.
        let icon = resolve(&page("https://app.example/", "T", Some(&all_bad))).unwrap().icon;
        assert_eq!(icon.as_deref(), Some("https://evil.example/icon.png"));
        let non_web_icon = format!(r##"{{"icons":[{{"src":"{huge}"}},{{"src":"javascript:alert(1)"}}]}}"##);
        assert_eq!(resolve(&page("https://app.example/", "T", Some(&non_web_icon))).unwrap().icon, None);
    }

    fn read_link(lnk: &Path) -> Option<(String, String)> {
        let path = lnk.to_string_lossy().into_owned();
        std::thread::spawn(move || unsafe {
            if CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_err() {
                return None;
            }
            let result = (|| -> windows::core::Result<(String, String)> {
                let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
                let file: IPersistFile = link.cast()?;
                file.Load(&HSTRING::from(&path), windows::Win32::System::Com::STGM_READ)?;
                let mut desc = [0u16; 1024];
                let mut args = [0u16; 4096];
                link.GetDescription(&mut desc)?;
                link.GetArguments(&mut args)?;
                let text = |buf: &[u16]| {
                    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                    String::from_utf16_lossy(&buf[..end])
                };
                Ok((text(&desc), text(&args)))
            })();
            CoUninitialize();
            result.ok()
        })
        .join()
        .ok()
        .flatten()
    }
}
