//! The UI's settings object, stored verbatim; the core reads only the few
//! fields it needs, each with a default for missing or invalid values.

use serde_json::Value;

use crate::print::{Margins, Paper, PdfOptions};
use crate::store;

const FILE: &str = "settings.json";
const SEARCH_ENGINES: &[&str] = &["duckduckgo", "google", "bing", "brave", "startpage"];
const DEFAULT_SEARCH: &str = "duckduckgo";
const DEFAULT_HIBERNATE_MINUTES: u64 = 10;
/// Private memory of Godri and its WebView2 processes (MB) above which the longest idle tab is unloaded; 0 means no ceiling.
const DEFAULT_MEMORY_CEILING_MB: u64 = 2048;
const DEFAULT_AGENT_MAX_TABS: usize = 8;
const MAX_ADBLOCK_ALLOW: usize = 500;

/// A plausible DNS name: dot-separated labels of letters, digits and inner hyphens,
/// 253 characters at most. No empty labels (consecutive dots) and no label may start
/// or end with a hyphen.
pub(crate) fn is_host_name(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 253
        && host.split('.').all(|label| {
            !label.is_empty()
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

/// A host the user may exempt from blocking: a plausible DNS name with a registrable domain.
/// A bare public suffix (`com`, `co.uk`, `github.io`) would switch blocking off for a whole
/// part of the web, so it is refused. IP addresses are fine.
fn is_exemptable_host(host: &str) -> bool {
    if !is_host_name(host) {
        return false;
    }
    if host.parse::<std::net::Ipv4Addr>().is_ok() {
        return true;
    }
    psl::domain(host.as_bytes()).is_some_and(|domain| domain.suffix().as_bytes() != host.as_bytes())
}

/// Which engine opens web pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnginePolicy {
    Auto,
    Servo,
    Chromium,
}

/// Default image loading policy (global or per-site).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImagePolicy {
    Load,
    BlockThirdParty,
    BlockAll,
}

impl ImagePolicy {
    pub fn parse(s: &str) -> Self {
        match s.trim() {
            "third-party" | "block-third-party" => Self::BlockThirdParty,
            "none" | "block-all" => Self::BlockAll,
            _ => Self::Load,
        }
    }
}

/// The single switch for the AI agent mode. v1 ships without the Stop button and
/// the indicator, so it stays off; turn on when the UI has them.
pub const AGENT_MODE_AVAILABLE: bool = false;

#[derive(Clone, Debug)]
pub struct Settings(Value);

impl Default for Settings {
    fn default() -> Self {
        Self(Value::Object(serde_json::Map::new()))
    }
}

impl Settings {
    /// Accepts only a JSON object; anything else yields `None`.
    pub fn from_value(mut value: Value) -> Option<Self> {
        if !value.is_object() {
            return None;
        }
        crate::ai_provider::scrub(&mut value);
        Some(Self(value))
    }

    /// The AI model the user chose, or `None` (the default) when none or an invalid one.
    pub fn ai_provider(&self) -> Option<crate::ai_provider::ProviderConfig> {
        crate::ai_provider::from_settings(&self.0)
    }

    /// Valid assistant skills from `aiSkills`, in order.
    pub fn ai_skills(&self) -> Vec<crate::ai_skills::Skill> {
        crate::ai_skills::from_settings(&self.0)
    }

    /// Valid per-site automation rules from `automations`, in order.
    pub fn automations(&self) -> Vec<crate::ai_automations::Automation> {
        crate::ai_automations::from_settings(&self.0)
    }

    /// Valid MCP servers from `mcpServers`, in order.
    pub fn mcp_servers(&self) -> Vec<crate::ai_mcp::McpServer> {
        crate::ai_mcp::from_settings(&self.0)
    }

    /// Global image loading policy (defaults to `Load`).
    pub fn image_policy(&self) -> ImagePolicy {
        self.0
            .get("imagePolicy")
            .and_then(Value::as_str)
            .map(ImagePolicy::parse)
            .unwrap_or(ImagePolicy::Load)
    }

    /// Image loading policy for a specific host, falling back to `image_policy()`.
    pub fn image_policy_for(&self, host: &str) -> ImagePolicy {
        self.0
            .get("siteImagePolicies")
            .and_then(Value::as_object)
            .and_then(|m| m.get(&host.to_ascii_lowercase()))
            .and_then(Value::as_str)
            .map(ImagePolicy::parse)
            .unwrap_or_else(|| self.image_policy())
    }

    /// Extra instruction for the assistant and translation prompts, if set and valid.
    pub fn ai_boost(&self) -> Option<String> {
        crate::ai_boost::from_settings(&self.0)
    }

    /// The path the user gave for `obscura.exe`, if any. `obscura::pin::resolve_binary` decides if it is acceptable.
    pub fn obscura_path(&self) -> Option<&str> {
        self.0.get("obscuraPath").and_then(Value::as_str)
    }

    pub fn value(&self) -> &Value {
        &self.0
    }

    /// One of the known engine names; `duckduckgo` otherwise.
    pub fn search_engine(&self) -> &str {
        let name = self.0.get("searchEngine").and_then(Value::as_str).unwrap_or(DEFAULT_SEARCH);
        SEARCH_ENGINES.iter().find(|e| **e == name).copied().unwrap_or(DEFAULT_SEARCH)
    }

    pub fn engine_policy(&self) -> EnginePolicy {
        match self.0.get("enginePolicy").and_then(Value::as_str) {
            Some("servo") => EnginePolicy::Servo,
            Some("chromium") => EnginePolicy::Chromium,
            _ => EnginePolicy::Auto,
        }
    }

    /// Layout of a page saved as PDF. Unknown values mean the defaults: portrait, normal
    /// margins, no backgrounds.
    pub fn pdf_options(&self) -> PdfOptions {
        let text = |key: &str| self.0.get(key).and_then(Value::as_str);
        let margins = match text("pdfMargins") {
            Some("small") => Margins::Small,
            Some("none") => Margins::None,
            _ => Margins::Normal,
        };
        let paper = match text("pdfPaper") {
            Some("letter") => Paper::Letter,
            Some("legal") => Paper::Legal,
            _ => Paper::A4,
        };
        let flag = |key: &str| self.0.get(key).and_then(Value::as_bool).unwrap_or(false);
        PdfOptions { landscape: text("pdfOrientation") == Some("landscape"), margins, backgrounds: flag("pdfBackgrounds"), paper, header_footer: flag("pdfHeaderFooter") }
    }

    /// Idle minutes before a tab is unloaded; 0 means never.
    pub fn hibernate_minutes(&self) -> u64 {
        let Some(value) = self.0.get("hibernateMinutes") else { return DEFAULT_HIBERNATE_MINUTES };
        value
            .as_u64()
            .or_else(|| value.as_f64().filter(|f| *f >= 0.0).map(|f| f as u64))
            .unwrap_or(DEFAULT_HIBERNATE_MINUTES)
    }

    /// Memory ceiling in MB; 0 means none. Anything that is not a number uses the default.
    pub fn memory_ceiling_mb(&self) -> u64 {
        let Some(value) = self.0.get("memoryCeilingMb") else { return DEFAULT_MEMORY_CEILING_MB };
        value
            .as_u64()
            .or_else(|| value.as_f64().filter(|f| *f >= 0.0).map(|f| f as u64))
            .unwrap_or(DEFAULT_MEMORY_CEILING_MB)
    }

    /// Zoom for sites without their own, 25% to 500%; 100% when missing or invalid.
    pub fn default_zoom(&self) -> f64 {
        let level = self.0.get("defaultZoom").and_then(Value::as_f64).unwrap_or(1.0);
        if level.is_finite() { level.clamp(crate::site_prefs::MIN_ZOOM, crate::site_prefs::MAX_ZOOM) } else { 1.0 }
    }

    /// The network proxy: `proxyMode` (`system`, `none`, `manual`) and, for manual, `proxyServer`.
    pub fn net_proxy(&self) -> crate::net_proxy::NetProxy {
        let text = |key: &str| self.0.get(key).and_then(Value::as_str);
        crate::net_proxy::NetProxy::from_settings(text("proxyMode"), text("proxyServer"))
    }

    pub fn auto_group(&self) -> bool {
        self.0.get("autoGroup").and_then(Value::as_bool).unwrap_or(true)
    }

    /// Mouse gestures (right-button drags and rocker) in user tabs; on unless turned off.
    pub fn gestures(&self) -> bool {
        self.0.get("gestures").and_then(Value::as_bool).unwrap_or(true)
    }

    /// Two-button (rocker) gestures: hold right and click left = back; hold left and click
    /// right = forward. On unless the user turned it off.
    pub fn rocker(&self) -> bool {
        self.0.get("rocker").and_then(Value::as_bool).unwrap_or(true)
    }

    /// What a stroke pattern does. A pattern the user did not set, or set to an unknown name,
    /// keeps its default; `"none"` turns the pattern off.
    pub fn gesture_action(&self, strokes: &str) -> Option<crate::gesture::Gesture> {
        let chosen = self.0.get("gestureMap").and_then(|m| m.get(strokes)).and_then(Value::as_str);
        match chosen {
            Some("none") => None,
            Some(name) => crate::gesture::Gesture::from_name(name).or_else(|| crate::gesture::default_action(strokes)),
            None => crate::gesture::default_action(strokes),
        }
    }

    /// The downloads folder the user chose, as text; empty means the default folder.
    /// Validation happens where it is used (`download_dir::resolve`).
    pub fn download_dir(&self) -> Option<&str> {
        self.0.get("downloadDir").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
    }

    /// Ask where to save each download; off by default.
    pub fn ask_download_location(&self) -> bool {
        self.0.get("askDownloadLocation").and_then(Value::as_bool).unwrap_or(false)
    }

    /// Show a finished download in its folder; off by default.
    pub fn reveal_downloads(&self) -> bool {
        self.0.get("revealDownloads").and_then(Value::as_bool).unwrap_or(false)
    }

    /// Stores `dir` (normalised) as the downloads folder, or clears the choice when `dir` is
    /// `None` or not a valid absolute local path. Returns whether a folder is now set.
    pub fn set_download_dir(&mut self, dir: Option<&str>) -> bool {
        let valid = dir.and_then(|text| crate::download_dir::validate(text).ok());
        let Some(object) = self.0.as_object_mut() else { return false };
        match &valid {
            Some(path) => object.insert("downloadDir".into(), Value::from(path.to_string_lossy().into_owned())),
            None => object.remove("downloadDir"),
        };
        valid.is_some()
    }

    /// Search suggestions send what is typed to the search engine, so they are off until the
    /// user turns them on.
    pub fn search_suggest(&self) -> bool {
        self.0.get("searchSuggest").and_then(Value::as_bool).unwrap_or(false)
    }

    pub fn restore_session(&self) -> bool {
        self.0.get("restoreSession").and_then(Value::as_bool).unwrap_or(true)
    }

    /// Saving and filling passwords (the browser engine's own vault); on unless turned off.
    pub fn passwords(&self) -> bool {
        self.0.get("passwords").and_then(Value::as_bool).unwrap_or(true)
    }

    /// Opens `http://` pages on the open web as `https://`; opt-in, because a site without
    /// HTTPS then needs a second try.
    pub fn https_only(&self) -> bool {
        self.0.get("httpsOnly").and_then(Value::as_bool).unwrap_or(false)
    }

    /// What to erase when the app quits. Opt-in: `None` unless `clearOnClose.enabled` is exactly
    /// `true` and at least one kind of data is chosen.
    pub fn clear_on_close(&self) -> Option<crate::clear_on_close::Plan> {
        let section = self.0.get("clearOnClose")?;
        if section.get("enabled").and_then(Value::as_bool) != Some(true) {
            return None;
        }
        let flag = |name: &str| section.get(name).and_then(Value::as_bool).unwrap_or(false);
        let plan = crate::clear_on_close::Plan { cookies: flag("cookies"), cache: flag("cache"), history: flag("history"), site_data: flag("siteData"), permissions: flag("permissions"), extensions: flag("extensions") };
        (!plan.is_empty()).then_some(plan)
    }

    /// Where a new tab opens: `end` (default) or `afterActive`.
    pub fn new_tab_at(&self) -> crate::tab_policy::NewTabAt {
        crate::tab_policy::NewTabAt::parse(self.0.get("newTabAt").and_then(Value::as_str))
    }

    /// Which tab takes over when the active one is closed: `neighbor` (default) or `recent`.
    pub fn close_to(&self) -> crate::tab_policy::CloseTo {
        crate::tab_policy::CloseTo::parse(self.0.get("closeTabTo").and_then(Value::as_str))
    }

    /// Semantic history search sends titles and hosts to the chosen AI provider. Off by default.
    pub fn semantic_history(&self) -> bool {
        self.0.get("semanticHistory").and_then(Value::as_bool).unwrap_or(false)
    }

    /// AI agent mode is opt-in, and off for everyone while `AGENT_MODE_AVAILABLE`
    /// is false: a saved "on" is ignored, not erased.
    pub fn agent_mode(&self) -> bool {
        AGENT_MODE_AVAILABLE && self.0.get("agentMode").and_then(Value::as_bool).unwrap_or(false)
    }

    /// Ad and tracker blocking level: `off` (default), `trackers` or `ads`.
    pub fn adblock_mode(&self) -> crate::blocker::Mode {
        crate::blocker::Mode::parse(self.0.get("adblock").and_then(Value::as_str).unwrap_or("off"))
    }

    /// Hosts where blocking is off (each also covers its subdomains): valid
    /// lowercase host names only, at most `MAX_ADBLOCK_ALLOW`.
    pub fn adblock_allow(&self) -> std::collections::HashSet<String> {
        let list = self.0.get("adblockAllow").and_then(Value::as_array);
        let hosts = list.into_iter().flatten().filter_map(Value::as_str).map(|h| h.trim().to_ascii_lowercase());
        hosts.filter(|h| is_exemptable_host(h)).take(MAX_ADBLOCK_ALLOW).collect()
    }

    /// Most tabs the agent may have open at once.
    pub fn agent_max_tabs(&self) -> usize {
        let value = self.0.get("agentMaxTabs").and_then(Value::as_u64).unwrap_or(DEFAULT_AGENT_MAX_TABS as u64);
        value.clamp(1, 32) as usize
    }
}

pub fn load() -> Settings {
    store::load::<Value>(FILE).and_then(Settings::from_value).unwrap_or_default()
}

/// What a session runs with when the settings cannot be understood.
fn restrictive() -> Settings {
    Settings(serde_json::json!({"httpsOnly": true, "adblock": "ads", "passwords": false}))
}

/// The settings in `dir`. True: a file is there but cannot be understood, so these are the
/// restrictive ones. The file is not touched.
pub fn load_checked(dir: &std::path::Path) -> (Settings, bool) {
    let file = dir.join(FILE);
    let parsed = match store::read_bytes(&file) {
        Some(bytes) => serde_json::from_slice(&bytes).ok().and_then(Settings::from_value),
        None if !crate::writer::is_sealed(&file) => Some(Settings::default()),
        None => None,
    };
    parsed.map_or_else(|| (restrictive(), true), |settings| (settings, false))
}

/// Keeps the restrictive settings for the next starts, once the user accepted them. A copy of
/// the old file is set aside, and it is only replaced once the new content is written: on any
/// failure it stays, so the next start asks again.
pub fn keep_restrictive(dir: &std::path::Path, settings: &Settings) {
    let file = dir.join(FILE);
    let written = store::copy_aside(&file)
        .and_then(|()| serde_json::to_vec(settings.value()).map_err(std::io::Error::from))
        .and_then(|bytes| store::write_atomic(&file, &bytes));
    if written.is_err() {
        crate::writer::report_lost(&file, false);
    }
}

pub fn save(settings: &Settings) {
    store::save(FILE, settings.value());
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn settings(v: Value) -> Settings {
        Settings::from_value(v).unwrap()
    }

    #[test]
    fn host_names_reject_edge_hyphens_and_consecutive_dots() {
        for good in ["a", "example.com", "a.b-c.org", "sub.example.co.uk", "10.0.0.5", "a-b.c-d.example"] {
            assert!(is_host_name(good), "{good:?}");
        }
        for bad in [
            "", "-example.com", "example-.com", "example.-com", "example.com-", "-",
            "a..b", "a...b", ".example.com", "example.com.", "exa_mple.com", "exa mple.com",
        ] {
            assert!(!is_host_name(bad), "{bad:?}");
        }
        assert!(!is_host_name(&"a".repeat(254)));
    }

    #[test]
    fn gesture_actions_default_then_follow_the_user() {
        use crate::gesture::Gesture;
        let plain = Settings::default();
        assert_eq!(plain.gesture_action("L"), Some(Gesture::Back));
        assert_eq!(plain.gesture_action("D"), None);
        let own = settings(json!({"gestureMap": {"L": "reload", "D": "close-tab", "R": "none", "U": "bogus", "DR": 3}}));
        assert_eq!(own.gesture_action("L"), Some(Gesture::Reload));
        assert_eq!(own.gesture_action("D"), Some(Gesture::CloseTab));
        assert_eq!(own.gesture_action("R"), None);
        assert_eq!(own.gesture_action("U"), Some(Gesture::NewTab));
        assert_eq!(own.gesture_action("DR"), Some(Gesture::CloseTab));
        assert_eq!(settings(json!({"gestureMap": "x"})).gesture_action("L"), Some(Gesture::Back));
    }

    #[test]
    fn download_prompts_are_off_unless_exactly_true() {
        assert!(!Settings::default().ask_download_location());
        assert!(!Settings::default().reveal_downloads());
        assert!(!settings(json!({"askDownloadLocation": "yes", "revealDownloads": 1})).ask_download_location());
        let on = settings(json!({"askDownloadLocation": true, "revealDownloads": true}));
        assert!(on.ask_download_location() && on.reveal_downloads());
    }

    #[test]
    fn download_dir_is_the_trimmed_text_or_none() {
        assert_eq!(Settings::default().download_dir(), None);
        assert_eq!(settings(json!({"downloadDir": ""})).download_dir(), None);
        assert_eq!(settings(json!({"downloadDir": 4})).download_dir(), None);
        assert_eq!(settings(json!({"downloadDir": " D:/Dl "})).download_dir(), Some("D:/Dl"));
    }

    #[test]
    fn set_download_dir_keeps_only_valid_paths() {
        let mut s = Settings::default();
        assert!(s.set_download_dir(Some("d:/Dl/")));
        assert_eq!(s.download_dir(), Some(r"D:\Dl"));
        assert!(!s.set_download_dir(Some(r"\\server\share")));
        assert_eq!(s.download_dir(), None);
        assert!(s.set_download_dir(Some("E:/x")));
        assert!(!s.set_download_dir(None));
        assert_eq!(s.download_dir(), None);
    }

    #[test]
    fn only_https_is_off_unless_turned_on() {
        assert!(!Settings::default().https_only());
        assert!(!settings(json!({"httpsOnly": "yes"})).https_only());
        assert!(settings(json!({"httpsOnly": true})).https_only());
    }

    #[test]
    fn search_suggestions_are_off_unless_turned_on() {
        assert!(!Settings::default().search_suggest());
        assert!(!settings(json!({"searchSuggest": "yes"})).search_suggest());
        assert!(settings(json!({"searchSuggest": true})).search_suggest());
    }

    #[test]
    fn adblock_defaults_to_off_and_reads_the_mode() {
        use crate::blocker::Mode;
        assert_eq!(Settings::default().adblock_mode(), Mode::Off);
        assert_eq!(settings(json!({"adblock": "ads"})).adblock_mode(), Mode::Ads);
        assert_eq!(settings(json!({"adblock": "trackers"})).adblock_mode(), Mode::Trackers);
        assert_eq!(settings(json!({"adblock": 7})).adblock_mode(), Mode::Off);
    }

    #[test]
    fn adblock_allow_keeps_only_host_names() {
        let s = settings(json!({"adblockAllow": ["Example.com", " a.b-c.org ", "bad host", "x/y", "", ".a.com", 5, "http://a.com"]}));
        let mut hosts: Vec<_> = s.adblock_allow().into_iter().collect();
        hosts.sort();
        assert_eq!(hosts, ["a.b-c.org", "example.com"]);
        assert!(Settings::default().adblock_allow().is_empty());
    }

    #[test]
    fn net_proxy_reads_mode_and_server() {
        use crate::net_proxy::NetProxy;
        assert_eq!(Settings::default().net_proxy(), NetProxy::System);
        assert_eq!(Settings::from_value(json!({"proxyMode": "none"})).unwrap().net_proxy(), NetProxy::Direct);
        let manual = Settings::from_value(json!({"proxyMode": "manual", "proxyServer": "p.example:8080"})).unwrap();
        assert_eq!(manual.net_proxy().chromium_arg().as_deref(), Some("--proxy-server=http://p.example:8080"));
        assert_eq!(Settings::from_value(json!({"proxyMode": "manual", "proxyServer": 5})).unwrap().net_proxy(), NetProxy::System);
    }

    #[test]
    fn pdf_options_read_the_three_settings_and_default_when_unknown() {
        assert_eq!(Settings::default().pdf_options(), PdfOptions::default());
        let s = settings(json!({"pdfOrientation": "landscape", "pdfMargins": "none", "pdfBackgrounds": true}));
        assert_eq!(s.pdf_options(), PdfOptions { landscape: true, margins: Margins::None, backgrounds: true, ..PdfOptions::default() });
        let s = settings(json!({"pdfPaper": "legal", "pdfHeaderFooter": true}));
        assert_eq!((s.pdf_options().paper, s.pdf_options().header_footer), (Paper::Legal, true));
        assert_eq!(settings(json!({"pdfPaper": "letter"})).pdf_options().paper, Paper::Letter);
        let s = settings(json!({"pdfOrientation": "sideways", "pdfMargins": "huge", "pdfBackgrounds": "yes", "pdfPaper": "tabloid", "pdfHeaderFooter": 1}));
        assert_eq!(s.pdf_options(), PdfOptions::default());
        assert_eq!(settings(json!({"pdfMargins": "small"})).pdf_options().margins, Margins::Small);
    }

    #[test]
    fn adblock_allow_refuses_public_suffixes() {
        let s = settings(json!({"adblockAllow": ["com", "co.uk", "COM", "github.io", "uk", "localhost", "foo", "a.com", "x.co.uk", "sub.example.org", "192.168.0.1"]}));
        let mut hosts: Vec<_> = s.adblock_allow().into_iter().collect();
        hosts.sort();
        assert_eq!(hosts, ["192.168.0.1", "a.com", "sub.example.org", "x.co.uk"]);
    }

    #[test]
    fn adblock_allow_is_capped() {
        let many: Vec<String> = (0..MAX_ADBLOCK_ALLOW + 50).map(|i| format!("h{i}.com")).collect();
        assert_eq!(settings(json!({ "adblockAllow": many })).adblock_allow().len(), MAX_ADBLOCK_ALLOW);
    }

    #[test]
    fn ai_provider_is_off_by_default_and_never_keeps_a_key() {
        assert!(settings(json!({})).ai_provider().is_none());
        let saved = settings(json!({ "aiProvider": { "kind": "ollama", "model": "llama3", "apiKey": "sk-secret-123" } }));
        assert!(saved.ai_provider().is_some());
        assert!(!saved.value().to_string().contains("sk-secret"));
    }

    #[test]
    fn defaults_when_empty() {
        let s = Settings::default();
        assert_eq!(s.search_engine(), "duckduckgo");
        assert_eq!(s.engine_policy(), EnginePolicy::Auto);
        assert_eq!(s.hibernate_minutes(), 10);
        assert!(s.restore_session());
    }

    #[test]
    fn default_zoom_is_clamped_and_falls_back_to_100() {
        let zoom = |v: Value| Settings::from_value(serde_json::json!({ "defaultZoom": v })).unwrap().default_zoom();
        assert_eq!(Settings::default().default_zoom(), 1.0);
        assert_eq!(zoom(serde_json::json!(1.25)), 1.25);
        assert_eq!(zoom(serde_json::json!(9)), 5.0);
        assert_eq!(zoom(serde_json::json!(0.1)), 0.25);
        assert_eq!(zoom(serde_json::json!("big")), 1.0);
    }

    #[test]
    fn memory_ceiling_defaults_to_2_gb_and_zero_turns_it_off() {
        assert_eq!(settings(json!({})).memory_ceiling_mb(), 2048);
        assert_eq!(settings(json!({"memoryCeilingMb": 0})).memory_ceiling_mb(), 0);
        assert_eq!(settings(json!({"memoryCeilingMb": 1500})).memory_ceiling_mb(), 1500);
        assert_eq!(settings(json!({"memoryCeilingMb": -1})).memory_ceiling_mb(), 2048);
        assert_eq!(settings(json!({"memoryCeilingMb": "big"})).memory_ceiling_mb(), 2048);
    }

    #[test]
    fn reads_valid_values() {
        let s = settings(json!({
            "searchEngine": "brave", "enginePolicy": "chromium",
            "hibernateMinutes": 0, "restoreSession": false
        }));
        assert_eq!(s.search_engine(), "brave");
        assert_eq!(s.engine_policy(), EnginePolicy::Chromium);
        assert_eq!(s.hibernate_minutes(), 0);
        assert!(!s.restore_session());
        assert_eq!(settings(json!({"enginePolicy": "servo"})).engine_policy(), EnginePolicy::Servo);
    }

    #[test]
    fn invalid_values_fall_back_to_defaults() {
        let s = settings(json!({
            "searchEngine": "evil", "enginePolicy": 3,
            "hibernateMinutes": "x", "restoreSession": "yes"
        }));
        assert_eq!(s.search_engine(), "duckduckgo");
        assert_eq!(s.engine_policy(), EnginePolicy::Auto);
        assert_eq!(s.hibernate_minutes(), 10);
        assert!(s.restore_session());
        assert_eq!(settings(json!({"hibernateMinutes": -5})).hibernate_minutes(), 10);
    }

    #[test]
    fn gestures_are_on_unless_switched_off() {
        assert!(settings(json!({})).gestures());
        assert!(settings(json!({"gestures": "no"})).gestures());
        assert!(!settings(json!({"gestures": false})).gestures());
        assert!(settings(json!({})).rocker());
        assert!(settings(json!({"rocker": "no"})).rocker());
        assert!(!settings(json!({"rocker": false})).rocker());
    }

    #[test]
    fn passwords_are_on_unless_the_user_turned_them_off() {
        assert!(Settings::default().passwords());
        assert!(settings(json!({"passwords": "no"})).passwords());
        assert!(!settings(json!({"passwords": false})).passwords());
    }

    #[test]
    fn semantic_history_is_off_by_default_and_needs_a_real_bool() {
        assert!(!Settings::default().semantic_history());
        assert!(!settings(json!({"semanticHistory": "yes"})).semantic_history());
        assert!(!settings(json!({"semanticHistory": 1})).semantic_history());
        assert!(settings(json!({"semanticHistory": true})).semantic_history());
    }

    #[test]
    fn agent_mode_is_off_unless_the_user_turned_it_on() {
        assert!(!Settings::default().agent_mode());
        assert!(!settings(json!({"agentMode": "yes"})).agent_mode());
        // v1 has no agent mode: a saved "on" reads as off and the value is kept.
        let saved = settings(json!({"agentMode": true}));
        assert!(!saved.agent_mode());
        assert_eq!(saved.0.get("agentMode"), Some(&json!(true)));
    }

    #[test]
    fn agent_tab_cap_defaults_to_eight_and_is_bounded() {
        assert_eq!(Settings::default().agent_max_tabs(), 8);
        assert_eq!(settings(json!({"agentMaxTabs": 0})).agent_max_tabs(), 1);
        assert_eq!(settings(json!({"agentMaxTabs": 500})).agent_max_tabs(), 32);
        assert_eq!(settings(json!({"agentMaxTabs": 3})).agent_max_tabs(), 3);
    }

    #[test]
    fn only_objects_are_accepted_and_kept_whole() {
        assert!(Settings::from_value(json!([1])).is_none());
        let s = settings(json!({"theme": "dark", "startPage": {"city": "x"}}));
        assert_eq!(s.value()["startPage"]["city"], "x");
    }

    fn settings_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("godri-settings-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn restrictive(settings: &Settings) -> bool {
        settings.https_only() && settings.adblock_mode() == crate::blocker::Mode::Ads && !settings.passwords()
    }

    #[test]
    fn missing_settings_are_the_defaults() {
        let dir = settings_dir("absent");
        let (settings, lost) = load_checked(&dir);
        assert!(!lost && !settings.https_only() && settings.passwords());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_settings_are_restrictive_and_stay_so_once_accepted() {
        for (tag, bytes) in [("broken", &b"{oops"[..]), ("array", b"[1]"), ("binary", &[0xff, 0xfe])] {
            let dir = settings_dir(tag);
            let file = dir.join(FILE);
            std::fs::write(&file, bytes).unwrap();
            let (settings, lost) = load_checked(&dir);
            assert!(lost && restrictive(&settings), "{tag}");
            // Refusing the question leaves the file, so the next start asks again.
            assert_eq!(std::fs::read(&file).unwrap(), bytes, "{tag}");
            keep_restrictive(&dir, &settings);
            assert_eq!(std::fs::read(dir.join("settings.json.corrupt")).unwrap(), bytes, "{tag}");
            let (again, lost) = load_checked(&dir);
            assert!(!lost && restrictive(&again), "{tag}");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn unreadable_settings_are_restrictive_and_untouched() {
        let dir = settings_dir("locked");
        let file = dir.join(FILE);
        std::fs::write(&file, "{}").unwrap();
        let held = store::hold(&file, 0);
        let (settings, lost) = load_checked(&dir);
        drop(held);
        assert!(lost && restrictive(&settings));
        keep_restrictive(&dir, &settings);
        assert_eq!(std::fs::read(&file).unwrap(), b"{}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn restrictive_settings_that_cannot_be_written_leave_the_file_to_ask_again() {
        let dir = settings_dir("restrict-unwritable");
        let file = dir.join(FILE);
        std::fs::write(&file, b"{oops").unwrap();
        // A folder where the temp file goes: the new content cannot be written.
        std::fs::create_dir(dir.join(format!("{FILE}.tmp"))).unwrap();
        let (settings, _) = load_checked(&dir);
        keep_restrictive(&dir, &settings);
        assert_eq!(std::fs::read(&file).unwrap_or_default(), b"{oops");
        assert!(load_checked(&dir).1, "the next start must ask again");
        assert!(crate::writer::TOLD.lock().unwrap().contains(&(file, false)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_write_that_fails_on_every_start_keeps_one_copy() {
        let dir = settings_dir("restrict-once");
        let file = dir.join(FILE);
        std::fs::write(&file, b"{oops").unwrap();
        std::fs::create_dir(dir.join(format!("{FILE}.tmp"))).unwrap();
        for _ in 0..2 {
            keep_restrictive(&dir, &load_checked(&dir).0);
        }
        assert!(dir.join("settings.json.corrupt").exists());
        assert!(!dir.join("settings.json.corrupt.1").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
