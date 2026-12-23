//! Certificate error state of one tab. Memory only: nothing is written to disk and no URL is logged.
//!
//! The engine reports a certificate error before the page changes, so the alert stores the URI
//! as reported and the page origin is compared when the security state is read.
//! Sequence: an error is stored; a failed navigation (the error page) keeps it; a successful
//! `NavigationCompleted` clears it. Cancelled navigations and downloads raise no completion
//! event, so they keep it. When unsure, the warning stays.

use godri_chrome::contract::{security_with_cert, Security};

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct CertAlert {
    uri: Option<String>,
}

impl CertAlert {
    /// The engine reported a certificate error for `uri`. Only the latest one is kept.
    pub fn error_detected(&mut self, uri: &str) {
        self.uri = Some(uri.to_owned());
    }

    /// A navigation completed. Only a successful one clears the alert.
    pub fn navigation_completed(&mut self, success: bool) {
        if success {
            self.uri = None;
        }
    }

    /// The URI of the stored error, if any.
    pub fn uri(&self) -> Option<&str> {
        self.uri.as_deref()
    }

    /// Security state of the page at `page_url`, given this alert.
    pub fn security(&self, page_url: &str) -> Security {
        security_with_cert(page_url, self.uri())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BAD: &str = "https://bad.test/";

    #[test]
    fn error_on_the_page_shows_cert_error() {
        let mut a = CertAlert::default();
        a.error_detected(BAD);
        assert_eq!(a.security(BAD), Security::CertError);
    }

    #[test]
    fn error_before_url_change_applies_once_page_matches() {
        let mut a = CertAlert::default();
        a.error_detected(BAD);
        // Page URL still the previous one: no warning yet.
        assert_eq!(a.security("https://old.test/"), Security::Unknown);
        assert_eq!(a.security(BAD), Security::CertError);
    }

    #[test]
    fn failed_completion_of_the_error_page_keeps_the_alert() {
        let mut a = CertAlert::default();
        a.error_detected(BAD);
        a.navigation_completed(false);
        assert_eq!(a.security(BAD), Security::CertError);
    }

    #[test]
    fn successful_reload_clears_the_alert() {
        let mut a = CertAlert::default();
        a.error_detected(BAD);
        a.navigation_completed(true);
        assert_eq!(a.uri(), None);
        assert_eq!(a.security(BAD), Security::Unknown);
    }

    #[test]
    fn cancelled_navigation_and_download_keep_the_alert() {
        // A cancelled navigation or a download raises no completion event.
        let mut a = CertAlert::default();
        a.error_detected(BAD);
        assert_eq!(a.security(BAD), Security::CertError);
    }

    #[test]
    fn other_origin_content_is_not_marked_and_clears_on_success() {
        let mut a = CertAlert::default();
        a.error_detected("https://cdn.test/x.js");
        assert_eq!(a.security(BAD), Security::Unknown);
        a.navigation_completed(true);
        assert_eq!(a.uri(), None);
    }

    #[test]
    fn back_to_a_cleared_page_has_no_warning() {
        let mut a = CertAlert::default();
        a.error_detected(BAD);
        a.navigation_completed(true); // succeeded on another origin
        assert_eq!(a.security(BAD), Security::Unknown);
    }

    #[test]
    fn tabs_keep_their_own_alert() {
        let mut bad_tab = CertAlert::default();
        let other_tab = CertAlert::default();
        bad_tab.error_detected(BAD);
        assert_eq!(bad_tab.security(BAD), Security::CertError);
        assert_eq!(other_tab.security(BAD), Security::Unknown);
    }

    #[test]
    fn runtime_without_the_event_stays_neutral() {
        // No event ever arrives on an old runtime: the default alert is neutral.
        assert_eq!(CertAlert::default().security(BAD), Security::Unknown);
    }
}
