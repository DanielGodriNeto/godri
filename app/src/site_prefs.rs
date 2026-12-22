//! Per-site preferences (the page actions menu): a remembered zoom, images off, scripts off.
//! One entry per host, keyed by the lowercase host name without a leading `www.`. This
//! module keeps and checks the list; the engines read it through `for_url`.

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize};

use crate::blocker::ImageMode;
use crate::store;

const FILE: &str = "site_prefs.json";
/// Most sites with a preference; a new site is refused above this.
pub const MAX_SITES: usize = 500;
pub const MIN_ZOOM: f64 = 0.25;
pub const MAX_ZOOM: f64 = 5.0;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SitePref {
    /// Remembered page zoom; `None` leaves the tab's own zoom alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zoom: Option<f64>,
    /// Per-site image mode; `None` follows the global default in Settings.
    #[serde(default, deserialize_with = "de_opt_image_mode", skip_serializing_if = "Option::is_none")]
    pub images: Option<ImageMode>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub no_scripts: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub never_hibernate: bool,
    /// Old file marker `no_images: true`; read as `images: all`, never written again.
    #[serde(default, rename = "no_images", skip_serializing)]
    legacy_no_images: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// Reads a saved image mode without failing the whole file on an unknown value.
fn de_opt_image_mode<'de, D>(deserializer: D) -> Result<Option<ImageMode>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(value.as_ref().and_then(|v| v.as_str()).and_then(ImageMode::from_name))
}

impl SitePref {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }

    fn normalized(mut self) -> Self {
        if self.legacy_no_images && self.images.is_none() {
            self.images = Some(ImageMode::All);
        }
        self.legacy_no_images = false;
        self
    }
}

fn counts_image(pref: &SitePref) -> bool {
    pref.images.is_some_and(|mode| mode != ImageMode::Load)
}

/// The key for the page at `url`: its host, lowercase, without `www.`. `None` for anything
/// but an http(s) page with a plausible host name (internal pages, IP literals in brackets).
pub fn with_key_of<R>(url: &str, f: impl FnOnce(&str) -> R) -> Option<R> {
    if let Some(raw_host) = crate::rules::ascii_http_host(url) {
        let mut host_buf = [0u8; 253];
        let lower: &str = if !raw_host.bytes().any(|b| b.is_ascii_uppercase()) {
            raw_host
        } else if raw_host.len() <= 253 {
            for (dst, &src) in host_buf[..raw_host.len()].iter_mut().zip(raw_host.as_bytes()) {
                *dst = src.to_ascii_lowercase();
            }
            // SAFETY: `raw_host` is valid ASCII.
            unsafe { std::str::from_utf8_unchecked(&host_buf[..raw_host.len()]) }
        } else {
            return None;
        };
        let host = lower.strip_prefix("www.").unwrap_or(lower);
        return crate::settings::is_host_name(host).then(|| f(host));
    }
    let parsed = url::Url::parse(url).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    let host = parsed.host_str()?.to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    crate::settings::is_host_name(host).then(|| f(host))
}

pub fn key_of(url: &str) -> Option<String> {
    with_key_of(url, str::to_string)
}

/// A zoom level inside the limits, to two decimals; `None` for NaN or infinity.
pub fn clamp_zoom(level: f64) -> Option<f64> {
    level.is_finite().then(|| (level.clamp(MIN_ZOOM, MAX_ZOOM) * 100.0).round() / 100.0)
}

#[derive(Debug, Default)]
pub struct SitePrefs {
    sites: BTreeMap<String, SitePref>,
    /// Zoom of a site without its own (from Settings, not saved here); 0.0 until set means 100%.
    default_zoom: f64,
    /// Images mode of a site without its own (from Settings, not saved here).
    default_images: ImageMode,
    images_count: usize,
    no_scripts_count: usize,
}

impl SitePrefs {
    /// Keeps only entries with a valid key and no default values, and at most `MAX_SITES`.
    fn from_map(map: BTreeMap<String, SitePref>) -> Self {
        let sites: BTreeMap<String, SitePref> = map
            .into_iter()
            .filter_map(|(key, pref)| {
                let valid_key = crate::settings::is_host_name(&key) && !key.starts_with("www.");
                let pref = pref.normalized();
                (valid_key && !pref.is_default() && pref.zoom.is_none_or(|z| clamp_zoom(z) == Some(z))).then_some((key, pref))
            })
            .take(MAX_SITES)
            .collect();
        let images_count = sites.values().filter(|p| counts_image(p)).count();
        let no_scripts_count = sites.values().filter(|p| p.no_scripts).count();
        Self { sites, default_zoom: 1.0, default_images: ImageMode::Load, images_count, no_scripts_count }
    }

    /// True when any page may drop images (global default or a site override).
    pub fn has_image_rules(&self) -> bool {
        self.default_images != ImageMode::Load || self.images_count > 0
    }

    /// Sets the global image mode used by sites without their own choice.
    pub fn set_default_images(&mut self, mode: ImageMode) {
        self.default_images = mode;
    }

    pub fn default_images(&self) -> ImageMode {
        self.default_images
    }

    /// The image mode the page at `url` gets: the site's own or the global default.
    /// Pages that are not http(s) always load images.
    pub fn image_mode(&self, url: &str) -> ImageMode {
        with_key_of(url, |key| self.sites.get(key).and_then(|p| p.images).unwrap_or(self.default_images)).unwrap_or(ImageMode::Load)
    }

    pub fn has_no_scripts(&self) -> bool {
        self.no_scripts_count > 0
    }

    /// Sets the zoom a site gets when it has none of its own; invalid values mean 100%.
    pub fn set_default_zoom(&mut self, level: f64) {
        self.default_zoom = clamp_zoom(level).unwrap_or(1.0);
    }

    fn default_zoom(&self) -> f64 {
        if self.default_zoom > 0.0 { self.default_zoom } else { 1.0 }
    }

    /// The zoom a page opens with: the site's own, else the default; 100% for non-web pages.
    pub fn zoom_for_url(&self, url: &str) -> f64 {
        if self.sites.is_empty() {
            return with_key_of(url, |_| self.default_zoom()).unwrap_or(1.0);
        }
        with_key_of(url, |key| self.sites.get(key).and_then(|p| p.zoom).unwrap_or_else(|| self.default_zoom())).unwrap_or(1.0)
    }

    pub fn get(&self, key: &str) -> SitePref {
        self.sites.get(key).cloned().unwrap_or_default()
    }

    /// The preference for the page at `url`; the default when the site has none.
    pub fn for_url(&self, url: &str) -> SitePref {
        if self.sites.is_empty() {
            return SitePref::default();
        }
        with_key_of(url, |key| self.get(key)).unwrap_or_default()
    }

    /// True when the site of `url` is on the user's "never hibernate" list.
    pub fn never_hibernate(&self, url: &str) -> bool {
        if self.sites.is_empty() {
            return false;
        }
        with_key_of(url, |key| self.sites.get(key).is_some_and(|p| p.never_hibernate)).unwrap_or(false)
    }

    /// Changes `key`'s preference with `change`; an entry that ends up with nothing set is
    /// removed. False (nothing changed) when `key` is new and the list is full.
    pub fn update(&mut self, key: &str, change: impl FnOnce(&mut SitePref)) -> bool {
        let old = self.sites.get(key).cloned();
        if old.is_none() && self.sites.len() >= MAX_SITES {
            return false;
        }
        let mut pref = old.clone().unwrap_or_default();
        change(&mut pref);
        if let Some(prev) = old {
            if counts_image(&prev) {
                self.images_count = self.images_count.saturating_sub(1);
            }
            if prev.no_scripts {
                self.no_scripts_count = self.no_scripts_count.saturating_sub(1);
            }
        }
        if pref.is_default() {
            self.sites.remove(key);
        } else {
            if counts_image(&pref) {
                self.images_count += 1;
            }
            if pref.no_scripts {
                self.no_scripts_count += 1;
            }
            self.sites.insert(key.to_string(), pref);
        }
        true
    }

    /// Remembers `level` for the site; the default zoom forgets it.
    pub fn set_zoom(&mut self, key: &str, level: f64) -> bool {
        let Some(level) = clamp_zoom(level) else { return false };
        let default = self.default_zoom();
        self.update(key, |pref| pref.zoom = (level != default).then_some(level))
    }

    /// Forgets everything about the site.
    pub fn reset(&mut self, key: &str) {
        if let Some(prev) = self.sites.remove(key) {
            if counts_image(&prev) {
                self.images_count = self.images_count.saturating_sub(1);
            }
            if prev.no_scripts {
                self.no_scripts_count = self.no_scripts_count.saturating_sub(1);
            }
        }
    }

    /// The zoom a tab at `current` zoom should switch to when it moves from `from` to `to`:
    /// the new site's remembered zoom, or 100%. `None` when the site stays the same, the new
    /// address is not a web page, or the zoom is right already.
    pub fn zoom_on_arrival(&self, from: &str, to: &str, current: f64) -> Option<f64> {
        with_key_of(to, |target| {
            let same = with_key_of(from, |f| f == target).unwrap_or(false);
            if same {
                return None;
            }
            let wanted = self.sites.get(target).and_then(|p| p.zoom).unwrap_or_else(|| self.default_zoom());
            (wanted != current).then_some(wanted)
        })
        .flatten()
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.sites.len()
    }
}

pub fn load() -> SitePrefs {
    store::load::<BTreeMap<String, SitePref>>(FILE).map(SitePrefs::from_map).unwrap_or_default()
}

pub fn save(prefs: &SitePrefs) {
    store::save(FILE, &prefs.sites);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_lowercase_hosts_without_www() {
        assert_eq!(key_of("https://WWW.Example.com/a?b#c").as_deref(), Some("example.com"));
        assert_eq!(key_of("http://sub.example.com:8080/").as_deref(), Some("sub.example.com"));
        assert_eq!(key_of("https://192.168.0.1/").as_deref(), Some("192.168.0.1"));
    }

    #[test]
    fn only_web_pages_have_keys() {
        for url in ["godri://start", "file:///C:/x.html", "about:blank", "javascript:alert(1)", "not a url", "https://[::1]/", ""] {
            assert_eq!(key_of(url), None, "{url}");
        }
    }

    #[test]
    fn defaults_leave_no_entry() {
        let mut prefs = SitePrefs::default();
        assert!(prefs.update("a.com", |p| p.images = Some(ImageMode::All)));
        assert_eq!(prefs.len(), 1);
        assert!(prefs.update("a.com", |p| p.images = None));
        assert_eq!(prefs.len(), 0);
        assert_eq!(prefs.get("a.com"), SitePref::default());
    }

    #[test]
    fn zoom_is_clamped_rounded_and_forgotten_at_100() {
        let mut prefs = SitePrefs::default();
        assert!(prefs.set_zoom("a.com", 9.0));
        assert_eq!(prefs.get("a.com").zoom, Some(5.0));
        assert!(prefs.set_zoom("a.com", 1.256));
        assert_eq!(prefs.get("a.com").zoom, Some(1.26));
        assert!(prefs.set_zoom("a.com", 1.0));
        assert_eq!(prefs.len(), 0);
        assert!(!prefs.set_zoom("a.com", f64::NAN));
        assert!(!prefs.set_zoom("a.com", f64::INFINITY));
        assert_eq!(prefs.len(), 0);
    }

    #[test]
    fn a_full_list_refuses_new_sites_but_keeps_editing_old_ones() {
        let mut prefs = SitePrefs::default();
        for n in 0..MAX_SITES {
            assert!(prefs.update(&format!("s{n}.example"), |p| p.no_scripts = true));
        }
        assert!(!prefs.update("new.example", |p| p.no_scripts = true));
        assert!(prefs.update("s0.example", |p| p.images = Some(ImageMode::All)));
        prefs.reset("s1.example");
        assert!(prefs.update("new.example", |p| p.no_scripts = true));
        assert_eq!(prefs.len(), MAX_SITES);
    }

    #[test]
    fn the_preference_follows_the_page_address() {
        let mut prefs = SitePrefs::default();
        prefs.update("example.com", |p| p.images = Some(ImageMode::ThirdParty));
        assert_eq!(prefs.for_url("https://www.example.com/x").images, Some(ImageMode::ThirdParty));
        assert_eq!(prefs.image_mode("https://www.example.com/x"), ImageMode::ThirdParty);
        assert_eq!(prefs.image_mode("https://other.com/"), ImageMode::Load);
        assert_eq!(prefs.for_url("https://other.com/").images, None);
        assert_eq!(prefs.for_url("godri://start"), SitePref::default());
    }

    #[test]
    fn images_follow_the_global_default_and_the_site_override() {
        let mut prefs = SitePrefs::default();
        assert_eq!(prefs.default_images(), ImageMode::Load);
        assert_eq!(prefs.image_mode("https://example.com/"), ImageMode::Load);
        assert!(!prefs.has_image_rules());
        prefs.set_default_images(ImageMode::ThirdParty);
        assert_eq!(prefs.default_images(), ImageMode::ThirdParty);
        assert_eq!(prefs.image_mode("https://example.com/"), ImageMode::ThirdParty);
        assert_eq!(prefs.image_mode("godri://start"), ImageMode::Load, "internal pages keep loading");
        assert!(prefs.has_image_rules());
        assert!(prefs.update("example.com", |p| p.images = Some(ImageMode::All)));
        assert_eq!(prefs.image_mode("https://www.example.com/x"), ImageMode::All);
        assert_eq!(prefs.image_mode("https://other.com/"), ImageMode::ThirdParty);
        assert!(prefs.update("example.com", |p| p.images = Some(ImageMode::Load)));
        assert_eq!(prefs.image_mode("https://example.com/"), ImageMode::Load);
        assert!(prefs.has_image_rules(), "default still blocks third-party images");
        prefs.reset("example.com");
        assert_eq!(prefs.image_mode("https://example.com/"), ImageMode::ThirdParty);
        prefs.set_default_images(ImageMode::Load);
        assert!(!prefs.has_image_rules());
    }

    #[test]
    fn images_serialize_as_modes_and_legacy_no_images_reads_as_all() {
        let mut prefs = SitePrefs::default();
        assert!(prefs.update("a.com", |p| p.images = Some(ImageMode::ThirdParty)));
        assert_eq!(serde_json::to_string(&prefs.sites).unwrap(), r#"{"a.com":{"images":"third-party"}}"#);
        let old: BTreeMap<String, SitePref> = serde_json::from_str(
            r#"{"b.com":{"no_images":true},"c.com":{"images":"all"},"d.com":{"images":"nope"}}"#,
        )
        .unwrap();
        let prefs = SitePrefs::from_map(old);
        assert_eq!(prefs.image_mode("https://b.com/"), ImageMode::All);
        assert_eq!(prefs.image_mode("https://c.com/"), ImageMode::All);
        assert_eq!(prefs.len(), 2, "an invalid mode leaves no entry behind");
        assert_eq!(serde_json::to_string(&prefs.sites).unwrap(), r#"{"b.com":{"images":"all"},"c.com":{"images":"all"}}"#);
    }

    #[test]
    fn arriving_on_a_site_applies_its_zoom_and_leaving_it_resets_to_100() {
        let mut prefs = SitePrefs::default();
        prefs.set_zoom("big.com", 1.5);
        assert_eq!(prefs.zoom_on_arrival("https://a.com/", "https://www.big.com/x", 1.0), Some(1.5));
        assert_eq!(prefs.zoom_on_arrival("https://big.com/", "https://a.com/", 1.5), Some(1.0));
        assert_eq!(prefs.zoom_on_arrival("https://big.com/a", "https://big.com/b", 1.5), None, "same site");
        assert_eq!(prefs.zoom_on_arrival("https://a.com/", "https://b.com/", 1.0), None, "already right");
        assert_eq!(prefs.zoom_on_arrival("https://big.com/", "godri://start", 1.5), None, "internal page");
    }

    #[test]
    fn a_site_without_its_own_zoom_gets_the_default() {
        let mut prefs = SitePrefs::default();
        prefs.set_default_zoom(1.25);
        assert_eq!(prefs.zoom_for_url("https://a.com/"), 1.25);
        assert_eq!(prefs.zoom_for_url("godri://start"), 1.0, "internal page");
        assert_eq!(prefs.zoom_on_arrival("godri://start", "https://a.com/", 1.0), Some(1.25));
        prefs.set_zoom("a.com", 1.0);
        assert_eq!(prefs.zoom_for_url("https://a.com/"), 1.0, "100% is kept as the site's choice");
        prefs.set_zoom("a.com", 1.25);
        assert_eq!(prefs.zoom_for_url("https://www.a.com/"), 1.25);
        assert_eq!(prefs.len(), 0, "the default zoom forgets the entry");
        prefs.set_default_zoom(f64::NAN);
        assert_eq!(prefs.zoom_for_url("https://a.com/"), 1.0);
    }

    #[test]
    fn a_saved_file_is_checked_when_read() {
        let json = r#"{
            "good.com": {"zoom": 1.5, "no_images": true},
            "www.bad.com": {"no_images": true},
            "bad host": {"no_images": true},
            "empty.com": {},
            "far.com": {"zoom": 90.0},
            "long.com": {"zoom": 1.234567},
            "x/y": {"no_scripts": true}
        }"#;
        let prefs = SitePrefs::from_map(serde_json::from_str(json).unwrap());
        assert_eq!(prefs.len(), 1);
        assert_eq!(prefs.get("good.com").zoom, Some(1.5));
    }

    #[test]
    fn the_file_holds_only_what_is_set() {
        let mut prefs = SitePrefs::default();
        prefs.update("a.com", |p| p.no_scripts = true);
        assert_eq!(serde_json::to_string(&prefs.sites).unwrap(), r#"{"a.com":{"no_scripts":true}}"#);
    }

    #[test]
    fn never_hibernate_follows_the_site_and_is_persisted() {
        let mut prefs = SitePrefs::default();
        assert!(!prefs.never_hibernate("https://a.com/"));
        assert!(prefs.update("a.com", |p| p.never_hibernate = true));
        assert!(prefs.never_hibernate("https://www.a.com/page"));
        assert!(!prefs.never_hibernate("https://b.com/"));
        assert!(!prefs.never_hibernate("godri://start"));
        let json = serde_json::to_string(&prefs.sites).unwrap();
        assert_eq!(json, r#"{"a.com":{"never_hibernate":true}}"#);
        let round: BTreeMap<String, SitePref> = serde_json::from_str(&json).unwrap();
        assert!(SitePrefs::from_map(round).never_hibernate("https://a.com/"));
        assert!(prefs.update("a.com", |p| p.never_hibernate = false));
        assert_eq!(prefs.len(), 0);
        assert!(!prefs.never_hibernate("https://a.com/"));
    }
}
