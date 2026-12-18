//! The page actions menu in the core: what the user chose for the site of the active tab
//! (remembered zoom, images off, scripts off) and what the UI is told about it.

use crate::blocker::{Kind, Load};
use crate::engine::EngineKind;
use crate::model::Model;
use crate::site_info::SiteInfo;
use crate::site_prefs::{self, key_of, SitePrefs};
use crate::state::SiteView;

const PRIVATE_NO_SITE_PREFS: &str = "Aba privada: o Godri não guarda preferências de site.";
const NO_SITE: &str = "Esta página não tem ações por site.";
const SCRIPTS_CHROMIUM_ONLY: &str = "Desligar scripts do site só funciona em abas Chromium. Troque o motor da aba.";
const SITE_DATA_CLEARED: &str = "Dados do site removidos.";
const SITE_DATA_FAILED: &str = "Não foi possível limpar os dados deste site.";

/// Whether turning scripts off is possible: only Chromium can run a page without them.
pub fn can_switch_scripts(engine: Option<EngineKind>) -> bool {
    engine == Some(EngineKind::Chromium)
}

/// True when the request must be dropped because the site of the page that makes it has
/// images off: an image request of a page the user switched images off for. Documents are
/// never dropped, so the page itself (or an image opened on its own) still loads.
pub fn drops_for_site(prefs: &SitePrefs, page: Option<&str>, load: Load) -> bool {
    load == Load::Resource(Kind::Image)
        && prefs.has_no_images()
        && page.is_some_and(|page| prefs.for_url(page).no_images)
}

/// The toast that refuses a site preference made in a private tab (nothing is kept for it).
fn private_refusal(active_persists: bool) -> Option<&'static str> {
    (!active_persists).then_some(PRIVATE_NO_SITE_PREFS)
}

impl Model {
    /// The user zoomed the active tab: the site remembers it (100% forgets it).
    pub fn remember_zoom(&mut self, page: Option<(String, f64)>) {
        let Some((url, level)) = page else { return };
        let Some(key) = key_of(&url) else { return };
        if self.sites.borrow_mut().set_zoom(&key, level) {
            site_prefs::save(&self.sites.borrow());
        }
    }

    /// Applies the choice to the site of the active tab: `images` and `scripts` say whether
    /// the site may load them, `never_hibernate` keeps its tabs loaded, and `reset` forgets
    /// everything about the site (zoom included). The page reloads when it has to, so the
    /// choice shows. Returns a toast, if any.
    pub fn site_pref(&mut self, images: Option<bool>, scripts: Option<bool>, never_hibernate: Option<bool>, reset: bool) -> Option<String> {
        if let Some(refusal) = private_refusal(self.tabs.active_persists()) {
            return Some(refusal.into());
        }
        let key = self.tabs.active_url().and_then(key_of);
        let Some(key) = key else { return Some(NO_SITE.into()) };
        if scripts == Some(false) && !can_switch_scripts(self.tabs.active_engine()) {
            return Some(SCRIPTS_CHROMIUM_ONLY.into());
        }
        let reload = images.is_some() || scripts.is_some() || reset;
        {
            let mut sites = self.sites.borrow_mut();
            if reset {
                sites.reset(&key);
            }
            let kept = sites.update(&key, |pref| {
                if let Some(allow) = images {
                    pref.no_images = !allow;
                }
                if let Some(allow) = scripts {
                    pref.no_scripts = !allow;
                }
                if let Some(keep) = never_hibernate {
                    pref.never_hibernate = keep;
                }
            });
            if !kept {
                return Some("Limite de sites com ações próprias atingido. Redefina algum site.".into());
            }
        }
        site_prefs::save(&self.sites.borrow());
        if reset {
            self.tabs.set_zoom(self.settings.default_zoom());
        }
        self.tabs.sync_request_filters();
        if reload {
            self.tabs.with_active(|engine| engine.reload());
        }
        None
    }

    /// What the page actions menu shows for the active tab; `None` for pages without a site.
    pub fn site_view(&self) -> Option<SiteView> {
        let host = self.tabs.active_url().and_then(key_of)?;
        let pref = self.sites.borrow().get(&host);
        Some(SiteView {
            host,
            zoom: pref.zoom,
            images: !pref.no_images,
            scripts: !pref.no_scripts,
            never_hibernate: pref.never_hibernate,
            scripts_supported: can_switch_scripts(self.tabs.active_engine()),
        })
    }

    /// The lock panel data for the active tab; `None` for internal pages and without an engine.
    pub fn site_info(&self) -> Option<SiteInfo> {
        let url = self.tabs.active_url()?;
        let engine = self.tabs.active_engine()?;
        let entries = self.permissions.borrow().entries();
        crate::site_info::build(url, engine, self.tabs.active_blocked(), &entries)
    }

    /// Clears the active page's cookies and storage in its engine. Returns a toast.
    pub fn clear_site_data(&mut self) -> Option<String> {
        let Some(url) = self.tabs.active_url().map(str::to_owned) else { return Some(NO_SITE.into()) };
        let Some(origin) = clear_target(&url) else { return Some(NO_SITE.into()) };
        let mut cleared = false;
        self.tabs.with_active(|engine| {
            cleared = engine.clear_site_data(&origin);
        });
        if !cleared {
            return Some(SITE_DATA_FAILED.into());
        }
        self.tabs.with_active(|engine| engine.reload());
        Some(SITE_DATA_CLEARED.into())
    }
}

/// The URL passed to the engine when clearing site data: pages without an http(s)
/// origin (internal pages, blank, files) have nothing to clear and return a refusal toast.
fn clear_target(url: &str) -> Option<String> {
    crate::site_info::origin_of(url).map(|_| url.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clear_site_data_only_accepts_web_pages() {
        assert_eq!(clear_target("https://shop.example/a").as_deref(), Some("https://shop.example/a"));
        assert!(clear_target("http://localhost:8080/x").is_some());
        assert!(clear_target("godri://start").is_none());
        assert!(clear_target("about:blank").is_none());
        assert!(clear_target("file:///C:/secret.txt").is_none());
    }

    #[test]
    fn a_site_preference_is_refused_in_a_private_tab_only() {
        assert!(private_refusal(false).is_some());
        assert!(private_refusal(true).is_none());
    }

    fn images_off(site: &str) -> SitePrefs {
        let mut prefs = SitePrefs::default();
        prefs.update(site, |p| p.no_images = true);
        prefs
    }

    #[test]
    fn images_are_dropped_only_for_the_site_that_turned_them_off() {
        let prefs = images_off("example.com");
        let image = Load::Resource(Kind::Image);
        assert!(drops_for_site(&prefs, Some("https://www.example.com/a"), image));
        assert!(!drops_for_site(&prefs, Some("https://other.com/"), image));
        assert!(!drops_for_site(&prefs, None, image));
        assert!(!drops_for_site(&prefs, Some("godri://start"), image));
    }

    #[test]
    fn nothing_but_images_is_dropped() {
        let prefs = images_off("example.com");
        let page = Some("https://example.com/");
        for load in [Load::Document, Load::Resource(Kind::Script), Load::Resource(Kind::Style), Load::Resource(Kind::Media), Load::Resource(Kind::Font), Load::Resource(Kind::Xhr), Load::Resource(Kind::Subdocument)] {
            assert!(!drops_for_site(&prefs, page, load), "{load:?}");
        }
        assert!(!drops_for_site(&SitePrefs::default(), page, Load::Resource(Kind::Image)));
    }

    #[test]
    fn only_chromium_can_switch_scripts() {
        assert!(can_switch_scripts(Some(EngineKind::Chromium)));
        assert!(!can_switch_scripts(Some(EngineKind::Servo)));
        assert!(!can_switch_scripts(None));
    }
}
