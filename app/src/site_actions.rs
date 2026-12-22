//! The page actions menu in the core: what the user chose for the site of the active tab
//! (remembered zoom, image mode, scripts off) and what the UI is told about it.

use crate::blocker::{ImageMode, Kind, Load};
use crate::engine::EngineKind;
use crate::model::Model;
use crate::site_prefs::{self, key_of, SitePrefs};
use crate::state::SiteView;

const PRIVATE_NO_SITE_PREFS: &str = "Aba privada: o Godri não guarda preferências de site.";
const NO_SITE: &str = "Esta página não tem ações por site.";
const SCRIPTS_CHROMIUM_ONLY: &str = "Desligar scripts do site só funciona em abas Chromium. Troque o motor da aba.";

/// Whether turning scripts off is possible: only Chromium can run a page without them.
pub fn can_switch_scripts(engine: Option<EngineKind>) -> bool {
    engine == Some(EngineKind::Chromium)
}

/// True when the request must be dropped because the site of the page that makes it chose an
/// image mode that blocks it. `ThirdParty` keeps images of the page's own site; `All` blocks
/// every image. Documents are never dropped, so the page itself (or an image opened on its
/// own) still loads.
pub fn drops_for_site(prefs: &SitePrefs, page: Option<&str>, url: &str, load: Load) -> bool {
    match (page, load) {
        (Some(page), Load::Resource(Kind::Image)) => prefs.image_mode(page).blocks(url, page),
        _ => false,
    }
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

    /// Applies the choice to the site of the active tab: `images` is the per-site image mode,
    /// `scripts` says whether the site may run scripts, `never_hibernate` keeps its tabs
    /// loaded, and `reset` forgets everything about the site (zoom included). Choosing the
    /// global image default clears the per-site choice. The page reloads when it has to, so
    /// the choice shows. Returns a toast, if any.
    pub fn site_pref(&mut self, images: Option<ImageMode>, scripts: Option<bool>, never_hibernate: Option<bool>, reset: bool) -> Option<String> {
        if let Some(refusal) = private_refusal(self.tabs.active_persists()) {
            return Some(refusal.into());
        }
        let key = self.tabs.active_url().and_then(key_of);
        let Some(key) = key else { return Some(NO_SITE.into()) };
        if scripts == Some(false) && !can_switch_scripts(self.tabs.active_engine()) {
            return Some(SCRIPTS_CHROMIUM_ONLY.into());
        }
        let reload = images.is_some() || scripts.is_some() || reset;
        let default_images = self.sites.borrow().default_images();
        {
            let mut sites = self.sites.borrow_mut();
            if reset {
                sites.reset(&key);
            }
            let kept = sites.update(&key, |pref| {
                if let Some(mode) = images {
                    pref.images = (mode != default_images).then_some(mode);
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
        let sites = self.sites.borrow();
        let pref = sites.get(&host);
        let default_images = sites.default_images();
        Some(SiteView {
            host,
            zoom: pref.zoom,
            images: pref.images.unwrap_or(default_images).name(),
            images_override: pref.images.map(ImageMode::name),
            images_default: default_images.name(),
            scripts: !pref.no_scripts,
            never_hibernate: pref.never_hibernate,
            scripts_supported: can_switch_scripts(self.tabs.active_engine()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_site_preference_is_refused_in_a_private_tab_only() {
        assert!(private_refusal(false).is_some());
        assert!(private_refusal(true).is_none());
    }

    fn images_off(site: &str, mode: ImageMode) -> SitePrefs {
        let mut prefs = SitePrefs::default();
        prefs.update(site, |p| p.images = Some(mode));
        prefs
    }

    #[test]
    fn images_are_dropped_only_for_the_site_that_turned_them_off() {
        let prefs = images_off("example.com", ImageMode::All);
        let image = Load::Resource(Kind::Image);
        assert!(drops_for_site(&prefs, Some("https://www.example.com/a"), "https://example.com/a.png", image));
        assert!(!drops_for_site(&prefs, Some("https://other.com/"), "https://example.com/a.png", image));
        assert!(!drops_for_site(&prefs, None, "https://example.com/a.png", image));
        assert!(!drops_for_site(&prefs, Some("godri://start"), "https://example.com/a.png", image));
    }

    #[test]
    fn third_party_mode_keeps_same_site_images_per_site() {
        let prefs = images_off("example.com", ImageMode::ThirdParty);
        let image = Load::Resource(Kind::Image);
        let page = Some("https://www.example.com/");
        assert!(!drops_for_site(&prefs, page, "https://img.example.com/a.png", image), "same site loads");
        assert!(drops_for_site(&prefs, page, "https://cdn.other.com/a.png", image), "third party drops");
        assert!(!drops_for_site(&prefs, Some("https://other.com/"), "https://cdn.other.com/a.png", image));
    }

    #[test]
    fn global_default_applies_when_the_site_has_no_choice() {
        let mut prefs = SitePrefs::default();
        prefs.set_default_images(ImageMode::All);
        let image = Load::Resource(Kind::Image);
        let page = Some("https://example.com/");
        assert!(drops_for_site(&prefs, page, "https://example.com/a.png", image));
        prefs.update("example.com", |p| p.images = Some(ImageMode::Load));
        assert!(!drops_for_site(&prefs, page, "https://example.com/a.png", image));
        assert!(drops_for_site(&prefs, Some("https://another.com/"), "https://another.com/a.png", image));
    }

    #[test]
    fn nothing_but_images_is_dropped() {
        let prefs = images_off("example.com", ImageMode::All);
        let page = Some("https://example.com/");
        let image_url = "https://example.com/a.png";
        for (load, url) in [
            (Load::Document, "https://example.com/"),
            (Load::Resource(Kind::Script), "https://example.com/a.js"),
            (Load::Resource(Kind::Style), "https://example.com/a.css"),
            (Load::Resource(Kind::Media), "https://example.com/a.mp4"),
            (Load::Resource(Kind::Font), "https://example.com/a.woff"),
            (Load::Resource(Kind::Xhr), "https://example.com/api"),
            (Load::Resource(Kind::Subdocument), "https://example.com/frame"),
        ] {
            assert!(!drops_for_site(&prefs, page, url, load), "{load:?}");
        }
        assert!(!drops_for_site(&SitePrefs::default(), page, image_url, Load::Resource(Kind::Image)));
    }

    #[test]
    fn only_chromium_can_switch_scripts() {
        assert!(can_switch_scripts(Some(EngineKind::Chromium)));
        assert!(!can_switch_scripts(Some(EngineKind::Servo)));
        assert!(!can_switch_scripts(None));
    }
}
