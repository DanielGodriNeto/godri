//! Local CSS rules that hide known cookie notices and restore page scrolling.
//! The selector list lives in `app/ui/assets/cookie-selectors.txt` so the UI sample-page
//! test uses the exact same list. Hiding is cosmetic only: nothing is clicked or refused.

use std::sync::OnceLock;

use crate::site_prefs::SitePrefs;

/// Restores scrolling when a notice script had locked `html`/`body`.
pub const SCROLL_FIX: &str = "html,body{overflow:auto!important}";

const SELECTOR_FILE: &str = include_str!("../ui/assets/cookie-selectors.txt");

/// Known cookie notice selectors, in file order.
pub fn selectors() -> Vec<&'static str> {
    SELECTOR_FILE.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with("//")).collect()
}

/// One style sheet with `display: none` for each known notice and the scroll fix.
pub fn css() -> String {
    static CSS: OnceLock<String> = OnceLock::new();
    CSS.get_or_init(|| {
        let mut css = crate::blocker::hiding_css(selectors().into_iter().map(str::to_string));
        if !css.is_empty() {
            css.push('\n');
        }
        css.push_str(SCROLL_FIX);
        css
    })
    .clone()
}

/// The cookie style sheet for the page at `url`, when enabled globally and not turned off
/// for that site.
pub fn css_for(url: &str, sites: &SitePrefs) -> Option<String> {
    sites.hides_cookie_notices(url).then(css)
}

/// Joins the blocker's stylesheet and the cookie stylesheet into one injection, if any.
pub fn merge(ad: Option<String>, cookie: Option<String>) -> Option<String> {
    match (ad, cookie) {
        (Some(mut ad), Some(cookie)) => {
            ad.push('\n');
            ad.push_str(&cookie);
            Some(ad)
        }
        (Some(ad), None) => Some(ad),
        (None, Some(cookie)) => Some(cookie),
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NEWS: &str = include_str!("../ui/tests/fixtures/cookie-news.html");
    const SHOP: &str = include_str!("../ui/tests/fixtures/cookie-shop.html");
    const BLOG: &str = include_str!("../ui/tests/fixtures/cookie-blog.html");

    #[test]
    fn sample_pages_have_their_banners_hidden_and_scroll_restored() {
        assert!(NEWS.contains("overflow:hidden") && NEWS.contains(r#"id="onetrust-banner-sdk""#));
        assert!(SHOP.contains(r#"id="CybotCookiebotDialog""#));
        assert!(BLOG.contains(r#"class="cookie-banner""#));
        let css = css();
        assert!(css.contains("#onetrust-banner-sdk{display:none!important}"), "{css}");
        assert!(css.contains("#CybotCookiebotDialog{display:none!important}"), "{css}");
        assert!(css.contains(".cookie-banner{display:none!important}"), "{css}");
        assert!(!css.contains("#content") && !css.contains(".content"), "{css}");
        assert_eq!(css.lines().last(), Some(SCROLL_FIX), "{css}");
        assert_eq!(css.lines().count(), selectors().len() + 1);
        for sel in selectors() {
            assert!(css.contains(&format!("{sel}{{display:none!important}}")), "{sel}");
        }
    }

    #[test]
    fn cookie_css_follows_global_and_site_choices() {
        let mut sites = SitePrefs::default();
        assert!(css_for("https://www.news.example/a", &sites).is_some());
        assert!(sites.update("news.example", |p| p.hide_cookie_notices = Some(false)));
        assert!(css_for("https://www.news.example/a", &sites).is_none());
        assert!(css_for("https://shop.example/", &sites).is_some());
        sites.set_hide_cookie_notices_default(false);
        assert!(css_for("https://other.example/", &sites).is_none());
        assert!(sites.update("other.example", |p| p.hide_cookie_notices = Some(true)));
        assert!(css_for("https://other.example/", &sites).is_some());
        assert!(css_for("https://third.example/", &sites).is_none());
        assert!(css_for("file:///C:/x.html", &sites).is_none());
    }

    #[test]
    fn cookie_css_merges_with_ad_rules_in_the_same_sheet() {
        assert_eq!(merge(None, None), None);
        let ad = ".ad{display:none!important}".to_string();
        assert_eq!(merge(Some(ad.clone()), None), Some(ad.clone()));
        let cookie = css();
        assert_eq!(merge(None, Some(cookie.clone())), Some(cookie.clone()));
        let both = merge(Some(ad.clone()), Some(cookie.clone())).unwrap();
        assert_eq!(both, format!("{ad}\n{cookie}"));
    }
}
