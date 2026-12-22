//! Test-only control port. With `GODRI_DEVTOOLS_PORT` set, every WebView2 view
//! (the UI and the pages) opens the Chrome DevTools protocol on 127.0.0.1 at that port,
//! so scripts can click menus and take screenshots. Unset, nothing changes.

/// The browser arguments for a view: the shared lean arguments (wry's disabled features
/// plus the unused Chromium features and process limits) and the control port / proxy when set.
/// All views must get the same arguments: WebView2 shares one browser process and rejects a
/// second environment with different options for the same user data folder.
fn args_for(value: Option<&str>, proxy_arg: Option<&str>) -> String {
    crate::chromium_engine::build_browser_args(value, proxy_arg)
}

/// Adds the shared browser arguments to a builder. The UI webview is created first in
/// `--webview-ui` mode and hands its environment to the tabs, so it must carry the same lean
/// arguments the native-UI path creates its shared environment with.
pub fn apply(builder: wry::WebViewBuilder) -> wry::WebViewBuilder {
    use wry::WebViewBuilderExtWindows;
    let proxy = crate::net_proxy::current().chromium_launch_args();
    builder.with_additional_browser_args(&args_for(std::env::var("GODRI_DEVTOOLS_PORT").ok().as_deref(), proxy.as_deref()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unset_or_bad_values_keep_the_lean_defaults_without_a_port() {
        for value in [None, Some("abc"), Some("80"), Some("70000")] {
            let args = args_for(value, None);
            assert!(args.starts_with("--disable-features="));
            assert!(args.contains("--renderer-process-limit=4"));
            assert!(args.contains("--process-per-site"));
            assert!(!args.contains("--remote-debugging-port"));
        }
    }

    #[test]
    fn a_valid_port_keeps_wry_defaults_and_binds_loopback() {
        let args = args_for(Some(" 9335 "), None);
        assert!(args.contains("--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection"));
        assert!(args.contains("--remote-debugging-port=9335"));
        assert!(args.contains("--remote-debugging-address=127.0.0.1"));
    }

    #[test]
    fn the_proxy_argument_follows_the_defaults_with_or_without_the_port() {
        let only = args_for(None, Some("--proxy-server=http://p.example:80"));
        assert_eq!(only, "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,Translate,OptimizationHints,MediaRouter --disable-background-networking --disable-breakpad --disable-component-update --disable-domain-reliability --renderer-process-limit=4 --process-per-site --proxy-server=http://p.example:80");
        let both = args_for(Some("9335"), Some("--no-proxy-server"));
        assert!(both.contains("--remote-debugging-port=9335"));
        assert!(both.ends_with(" --no-proxy-server"));
    }
}
