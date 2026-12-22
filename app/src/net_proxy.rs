//! Network proxy chosen in the settings: the system's (default), none, or one manual proxy
//! typed by the user. One value for the whole run: WebView2 shares one browser process, so every
//! view must get the same arguments, and Servo reads it at start. Changing it needs a restart.
//!
//! The proxy is `host:port` (HTTP), `http://host:port`, `https://host:port` or
//! `socks5://host:port`. No user name or password: a secret has no place in `settings.json`.
//! Anything else is refused, which also keeps the value from adding browser arguments of its own.

use std::sync::OnceLock;

use crate::settings::is_host_name;

/// The scheme of a manual proxy address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProxyScheme {
    Http,
    Https,
    Socks5,
}

impl ProxyScheme {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Https => "https",
            Self::Socks5 => "socks5",
        }
    }
}

/// A manual proxy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proxy {
    scheme: ProxyScheme,
    host: String,
    port: u16,
}

fn strip_prefix_ci<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let bytes = text.as_bytes();
    let prefix = prefix.as_bytes();
    (bytes.len() >= prefix.len() && bytes[..prefix.len()].eq_ignore_ascii_case(prefix))
        .then(|| &text[prefix.len()..])
}

fn split_scheme(text: &str) -> Option<(ProxyScheme, &str)> {
    for (prefix, scheme) in [
        ("http://", ProxyScheme::Http),
        ("https://", ProxyScheme::Https),
        ("socks5://", ProxyScheme::Socks5),
        ("socks://", ProxyScheme::Socks5),
    ] {
        if let Some(rest) = strip_prefix_ci(text, prefix) {
            return Some((scheme, rest));
        }
    }
    if text.contains("://") {
        return None;
    }
    Some((ProxyScheme::Http, text))
}

impl Proxy {
    /// `host:port`, `http://host:port`, `https://host:port` or `socks5://host:port`;
    /// `None` for anything else.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let (scheme, rest) = split_scheme(text)?;
        let (host, port) = rest.rsplit_once(':')?;
        let port: u16 = port.parse().ok().filter(|p| *p != 0)?;
        let plain_digits = port.to_string().len() == rest.len() - host.len() - 1;
        (is_host_name(host) && plain_digits).then(|| Self { scheme, host: host.to_ascii_lowercase(), port })
    }

    pub fn scheme(&self) -> ProxyScheme {
        self.scheme
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// The address with its scheme, as Chromium, curl and Servo take it.
    pub fn uri(&self) -> String {
        format!("{}://{}:{}", self.scheme.as_str(), self.host, self.port)
    }

    /// The `host:port` form WinHTTP takes.
    pub fn winhttp_name(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }
}

/// How the app reaches the network. Pure value: see `servo_proxy`/`chromium_arg`/`curl_args`
/// for the per-engine conversion.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ProxySpec {
    /// What Windows (and, for Servo, the proxy variables) say.
    #[default]
    System,
    /// No proxy at all.
    Direct,
    Manual(Proxy),
}

/// Old name kept for callers.
pub type NetProxy = ProxySpec;

/// What Servo's proxy preferences must be set to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServoProxy {
    /// Leave Servo's own defaults (it reads the proxy environment variables).
    Default,
    /// Clear both proxy URIs.
    Direct,
    /// Plain HTTP CONNECT proxy. Servo 0.8 tunnels every request with `CONNECT` and assumes
    /// port 443 when the destination has none, so this works for https:// pages only; plain
    /// http:// pages must use Chromium (`servo_supports_url`).
    Http { uri: String },
    /// Scheme Servo's connector cannot speak (TLS to the proxy or SOCKS); no Servo tab may be
    /// routed with it.
    Unsupported(ProxyScheme),
}

impl ProxySpec {
    /// From the `proxyMode` and `proxyServer` settings. An unknown mode, or a manual mode whose
    /// address is not valid, means the system's proxy (the settings page does not save a bad one).
    pub fn from_settings(mode: Option<&str>, server: Option<&str>) -> Self {
        match mode {
            Some("none") => Self::Direct,
            Some("manual") => server.and_then(Proxy::parse).map_or(Self::System, Self::Manual),
            _ => Self::System,
        }
    }

    /// The Chromium argument, if this mode needs one. Loopback addresses never use a proxy.
    pub fn chromium_arg(&self) -> Option<String> {
        match self {
            Self::System => None,
            Self::Direct => Some("--no-proxy-server".into()),
            Self::Manual(proxy) => Some(format!("--proxy-server={}", proxy.uri())),
        }
    }

    /// `curl` arguments: `curl.exe` follows the proxy variables, not Windows, so "none" must switch
    /// them off and "manual" must name the proxy. The system mode leaves curl as it is.
    pub fn curl_args(&self) -> Vec<String> {
        match self {
            Self::System => Vec::new(),
            Self::Direct => vec!["--noproxy".into(), "*".into()],
            Self::Manual(proxy) => vec!["--proxy".into(), proxy.uri()],
        }
    }

    /// Pure conversion of this spec to Servo's proxy configuration.
    pub fn servo_proxy(&self) -> ServoProxy {
        match self {
            Self::System => ServoProxy::Default,
            Self::Direct => ServoProxy::Direct,
            Self::Manual(proxy) => match proxy.scheme {
                ProxyScheme::Http => ServoProxy::Http { uri: proxy.uri() },
                other => ServoProxy::Unsupported(other),
            },
        }
    }

    /// Whether Servo can load `url` under this proxy spec; when false the tab must use Chromium.
    pub fn servo_supports_url(&self, url: &str) -> bool {
        match self.servo_proxy() {
            ServoProxy::Default | ServoProxy::Direct => true,
            ServoProxy::Http { .. } => !is_plain_http(url),
            ServoProxy::Unsupported(_) => false,
        }
    }
}

fn is_plain_http(url: &str) -> bool {
    let bytes = url.as_bytes();
    bytes.len() >= 7 && bytes[..7].eq_ignore_ascii_case(b"http://")
}

/// Opens a WinHTTP session that follows the proxy of this run (suggestions and extension
/// downloads must not go around it).
///
/// SAFETY: plain WinHTTP call; the proxy string lives until the call returns.
pub unsafe fn open_winhttp_session(agent: &windows::core::HSTRING) -> *mut std::ffi::c_void {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Networking::WinHttp::{
        WinHttpOpen, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ACCESS_TYPE_NAMED_PROXY, WINHTTP_ACCESS_TYPE_NO_PROXY,
    };
    match current() {
        NetProxy::System => WinHttpOpen(agent, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0),
        NetProxy::Direct => WinHttpOpen(agent, WINHTTP_ACCESS_TYPE_NO_PROXY, PCWSTR::null(), PCWSTR::null(), 0),
        NetProxy::Manual(proxy) => {
            let name = HSTRING::from(proxy.winhttp_name());
            WinHttpOpen(agent, WINHTTP_ACCESS_TYPE_NAMED_PROXY, &name, PCWSTR::null(), 0)
        }
    }
}

static CURRENT: OnceLock<NetProxy> = OnceLock::new();

/// Fixes the proxy for this run. Later calls change nothing.
pub fn init(proxy: NetProxy) {
    let _ = CURRENT.set(proxy);
}

/// The proxy of this run; the system's until `init` runs.
pub fn current() -> NetProxy {
    CURRENT.get().cloned().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_host_and_port_parse_with_or_without_the_scheme() {
        let want = Proxy { scheme: ProxyScheme::Http, host: "proxy.corp.example".into(), port: 3128 };
        assert_eq!(Proxy::parse("proxy.corp.example:3128"), Some(want.clone()));
        assert_eq!(Proxy::parse(" http://Proxy.Corp.Example:3128 "), Some(want));
        assert_eq!(Proxy::parse("10.0.0.5:8080").map(|p| p.uri()), Some("http://10.0.0.5:8080".into()));
    }

    #[test]
    fn http_https_and_socks_schemes_are_kept_and_idempotent() {
        let http = Proxy::parse("http://Proxy.Example:3128").expect("http");
        assert_eq!(http.scheme(), ProxyScheme::Http);
        assert_eq!(http.uri(), "http://proxy.example:3128");
        let https = Proxy::parse("https://proxy.example:443").expect("https");
        assert_eq!(https.scheme(), ProxyScheme::Https);
        assert_eq!(https.uri(), "https://proxy.example:443");
        let socks = Proxy::parse("socks5://proxy.example:1080").expect("socks5");
        assert_eq!(socks.scheme(), ProxyScheme::Socks5);
        assert_eq!(socks.uri(), "socks5://proxy.example:1080");
        assert_eq!(Proxy::parse("socks://proxy.example:1080").map(|p| p.uri()), Some("socks5://proxy.example:1080".into()));
        assert_eq!(Proxy::parse("proxy.example:8080").map(|p| p.scheme()), Some(ProxyScheme::Http));
        for raw in ["http://a.example:80", "https://a.example:443", "socks5://a.example:1080"] {
            let proxy = Proxy::parse(raw).expect(raw);
            assert_eq!(Proxy::parse(&proxy.uri()), Some(proxy), "{raw}");
        }
    }

    #[test]
    fn credentials_paths_other_schemes_and_extra_arguments_are_refused() {
        for bad in [
            "user:pw@proxy.example:80",
            "http://user@proxy.example:80",
            "https://user:pw@proxy.example:443",
            "socks5://user@proxy.example:1080",
            "proxy.example:80/path",
            "https://proxy.example:443/path",
            "socks5://proxy.example:1080/path",
            "ftp://proxy.example:21",
            "socks4://proxy.example:1080",
            "socks4a://proxy.example:1080",
            "socks5h://proxy.example:1080",
            "proxy.example",
            "proxy.example:0",
            "proxy.example:65536",
            "proxy.example:+80",
            "proxy.example:080",
            ":80",
            "pro xy.example:80",
            "proxy.example:80 --no-sandbox",
            "proxy.example:80;other:81",
            "proxy.example:80,other:81",
            "proxy.example:80\n--no-sandbox",
            "proxy.example:80\r\n--no-sandbox",
            "\"proxy.example\":80",
            "'proxy.example':80",
            "proxy.example:80--no-sandbox",
            "http://http://proxy.example:80",
            "pr\u{043e}xy.example:80",
            "proxy.ex\u{00e4}mple:80",
            "[::1]:8080",
            "http://[::1]:8080",
            "::1:8080",
            "--proxy-pac-url=x:80",
            "",
        ] {
            assert_eq!(Proxy::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn pure_conversion_maps_modes_and_schemes_to_each_engine() {
        let system = ProxySpec::System;
        assert_eq!(system.servo_proxy(), ServoProxy::Default);
        assert_eq!(system.chromium_arg(), None);
        assert!(system.servo_supports_url("http://site.example/"));

        assert_eq!(ProxySpec::Direct.servo_proxy(), ServoProxy::Direct);
        assert_eq!(ProxySpec::Direct.chromium_arg().as_deref(), Some("--no-proxy-server"));
        assert!(ProxySpec::Direct.servo_supports_url("http://site.example/"));

        let http = ProxySpec::from_settings(Some("manual"), Some("http://p.example:8080"));
        assert_eq!(http.servo_proxy(), ServoProxy::Http { uri: "http://p.example:8080".into() });
        assert_eq!(http.chromium_arg().as_deref(), Some("--proxy-server=http://p.example:8080"));
        assert_eq!(http.curl_args(), ["--proxy", "http://p.example:8080"]);
        assert!(http.servo_supports_url("https://site.example/"));
        assert!(!http.servo_supports_url("http://site.example/"));

        let https = ProxySpec::from_settings(Some("manual"), Some("https://p.example:443"));
        assert_eq!(https.servo_proxy(), ServoProxy::Unsupported(ProxyScheme::Https));
        assert_eq!(https.chromium_arg().as_deref(), Some("--proxy-server=https://p.example:443"));
        assert_eq!(https.curl_args(), ["--proxy", "https://p.example:443"]);
        assert!(!https.servo_supports_url("https://site.example/"));

        let socks = ProxySpec::from_settings(Some("manual"), Some("socks5://p.example:1080"));
        assert_eq!(socks.servo_proxy(), ServoProxy::Unsupported(ProxyScheme::Socks5));
        assert_eq!(socks.chromium_arg().as_deref(), Some("--proxy-server=socks5://p.example:1080"));
        assert_eq!(socks.curl_args(), ["--proxy", "socks5://p.example:1080"]);
        assert!(!socks.servo_supports_url("https://site.example/"));
        assert!(!socks.servo_supports_url("http://site.example/"));
    }

    #[test]
    fn a_valid_value_can_only_become_one_argument() {
        let arg = NetProxy::from_settings(Some("manual"), Some("no--sandbox.example:80")).chromium_arg().expect("arg");
        assert_eq!(arg, "--proxy-server=http://no--sandbox.example:80");
        assert!(!arg.contains(char::is_whitespace));
        assert_eq!(NetProxy::from_settings(Some("manual"), Some("--no-sandbox:80")), NetProxy::System);
    }

    #[test]
    fn curl_follows_the_mode() {
        assert!(NetProxy::System.curl_args().is_empty());
        assert_eq!(NetProxy::Direct.curl_args(), ["--noproxy", "*"]);
        let manual = NetProxy::from_settings(Some("manual"), Some("p.example:8080"));
        assert_eq!(manual.curl_args(), ["--proxy", "http://p.example:8080"]);
    }

    #[test]
    fn unknown_mode_or_bad_manual_address_means_the_system_proxy() {
        assert_eq!(NetProxy::from_settings(None, None), NetProxy::System);
        assert_eq!(NetProxy::from_settings(Some("system"), Some("a.example:80")), NetProxy::System);
        assert_eq!(NetProxy::from_settings(Some("weird"), None), NetProxy::System);
        assert_eq!(NetProxy::from_settings(Some("manual"), None), NetProxy::System);
        assert_eq!(NetProxy::from_settings(Some("manual"), Some("a b:80")), NetProxy::System);
        assert_eq!(NetProxy::from_settings(Some("none"), Some("a.example:80")), NetProxy::Direct);
    }

    #[test]
    fn each_mode_maps_to_chromium_and_servo_settings() {
        let manual = NetProxy::from_settings(Some("manual"), Some("p.example:8080"));
        assert_eq!(manual.chromium_arg().as_deref(), Some("--proxy-server=http://p.example:8080"));
        assert_eq!(manual.servo_proxy(), ServoProxy::Http { uri: "http://p.example:8080".into() });
        assert_eq!(NetProxy::Direct.chromium_arg().as_deref(), Some("--no-proxy-server"));
        assert_eq!(NetProxy::Direct.servo_proxy(), ServoProxy::Direct);
        assert_eq!(NetProxy::System.chromium_arg(), None);
        assert_eq!(NetProxy::System.servo_proxy(), ServoProxy::Default);
    }
}
