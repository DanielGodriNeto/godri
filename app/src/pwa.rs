//! Install the active site as a web app (PG-39). The page script reads `<link rel="manifest">`
//! and fetches the manifest; this module validates it, writes a real Windows shortcut
//! (`webapps/<slug>.lnk`) in the profile data folder and keeps `webapps.json`.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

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
pub fn refusal(_tab: Option<TabFacts>) -> Option<&'static str> {
    todo!()
}

/// Script run in the page: reads the manifest link, fetches it synchronously (same-origin,
/// capped) and returns the page URL, title and manifest text.
pub const SCRIPT: &str = "";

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

pub fn parse_page(_json: &str) -> Option<PageData> {
    todo!()
}

pub fn resolve(_page: &PageData) -> Result<Spec, &'static str> {
    todo!()
}

pub fn slug(_name: &str, _url: &str) -> String {
    todo!()
}

pub fn shortcut_args(_start_url: &str) -> String {
    todo!()
}

pub fn install_in(_data_dir: &Path, _spec: &Spec, _exe: &Path) -> Result<Installed, &'static str> {
    todo!()
}

pub fn install_from_page(_json: &str) -> Result<Installed, &'static str> {
    todo!()
}

pub fn ok_json(_installed: &Installed) -> String {
    todo!()
}

pub fn error_json(_message: &str) -> String {
    todo!()
}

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
        assert_eq!(shortcut_args("https://app.example/app/"), "--new-window \"https://app.example/app/\"");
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
        let dir = std::env::temp_dir().join(format!("godri-pwa-test-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        let exe = std::env::current_exe().unwrap();
        let spec = Spec { name: "Meu App de Teste".into(), start_url: "https://app.example/app/".into(), display: "standalone".into(), theme_color: Some("#112233".into()), icon: None };
        let first = install_in(&dir, &spec, &exe).unwrap();
        assert_eq!(first.name, "Meu App de Teste");
        assert_eq!(first.start_url, "https://app.example/app/");
        assert_eq!(first.shortcut, "webapps/meu-app-de-teste.lnk");
        let lnk = PathBuf::from(&first.path);
        assert!(lnk.is_file(), "shortcut written at {}", lnk.display());
        assert!(std::fs::metadata(&lnk).unwrap().len() > 0);

        let reg: Vec<WebApp> = serde_json::from_str(&std::fs::read_to_string(dir.join(FILE)).unwrap()).unwrap();
        assert_eq!(reg.len(), 1);
        assert_eq!(reg[0], WebApp { name: "Meu App de Teste".into(), start_url: "https://app.example/app/".into(), shortcut: "webapps/meu-app-de-teste.lnk".into() });

        let (desc, args) = read_link(&lnk).expect("COM reads the shortcut back");
        assert_eq!(desc, "Meu App de Teste");
        assert_eq!(args, "--new-window \"https://app.example/app/\"");

        // Same start URL again updates the entry instead of duplicating it.
        let again = install_in(&dir, &Spec { name: "Outro Nome".into(), ..spec.clone() }, &exe).unwrap();
        assert_eq!(again.shortcut, "webapps/outro-nome.lnk");
        let reg: Vec<WebApp> = serde_json::from_str(&std::fs::read_to_string(dir.join(FILE)).unwrap()).unwrap();
        assert_eq!(reg.len(), 1, "same start_url replaces the registry entry");
        assert_eq!(reg[0].name, "Outro Nome");

        // Another site with the same name gets its own file.
        let second = install_in(&dir, &Spec { name: "Outro Nome".into(), start_url: "https://other.example/".into(), ..spec.clone() }, &exe).unwrap();
        assert_eq!(second.shortcut, "webapps/outro-nome-2.lnk");
        assert!(PathBuf::from(&second.path).is_file());
        let reg: Vec<WebApp> = serde_json::from_str(&std::fs::read_to_string(dir.join(FILE)).unwrap()).unwrap();
        assert_eq!(reg.len(), 2);

        let _ = std::fs::remove_dir_all(&dir);
    }

    fn read_link(lnk: &Path) -> Option<(String, String)> {
        todo!()
    }
}
