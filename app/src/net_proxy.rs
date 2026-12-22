//! Network proxy chosen in the settings: the system's (default), none, or one proxy typed
//! by the user. One value for the whole run: WebView2 shares one browser process, so every view
//! must get the same arguments, and Servo reads it at start. Changing it needs a restart.
//!
//! The proxy is `[scheme://]host:port` where scheme is `http`, `socks5` or `socks5h`; the host
//! may be a DNS name, an IPv4 address or a bracketed IPv6 literal (`[::1]:1080`). No user name
//! or password: a secret has no place in `settings.json`. Anything else is refused, which also
//! keeps the value from adding browser arguments of its own.

use std::net::Ipv6Addr;
use std::sync::OnceLock;

use crate::settings::is_host_name;

/// Proxy protocol. `socks5h` asks the proxy to resolve the destination name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProxyScheme {
    Http,
    Socks5,
    Socks5h,
}

impl ProxyScheme {
    fn from_str(text: &str) -> Option<Self> {
        match text.to_ascii_lowercase().as_str() {
            "http" => Some(Self::Http),
            "socks5" => Some(Self::Socks5),
            "socks5h" => Some(Self::Socks5h),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Socks5 => "socks5",
            Self::Socks5h => "socks5h",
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

impl Proxy {
    /// `[http|socks5|socks5h]://host:port`; `None` for anything else.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let (scheme, rest) = match text.split_once("://") {
            Some((scheme, rest)) => (ProxyScheme::from_str(scheme)?, rest),
            None => (ProxyScheme::Http, text),
        };
        let (host, port_text) = if let Some(after_bracket) = rest.strip_prefix('[') {
            let (inside, tail) = after_bracket.split_once(']')?;
            let port_text = tail.strip_prefix(':')?;
            (inside.parse::<Ipv6Addr>().ok()?.to_string(), port_text)
        } else {
            let (host, port_text) = rest.rsplit_once(':')?;
            if host.contains(':') {
                return None;
            }
            (host.to_ascii_lowercase(), port_text)
        };
        let port: u16 = port_text.parse().ok().filter(|p| *p != 0)?;
        let plain_digits = port_text.bytes().all(|b| b.is_ascii_digit()) && port.to_string().len() == port_text.len();
        let host_ok = host.parse::<Ipv6Addr>().is_ok() || is_host_name(&host);
        (host_ok && plain_digits).then(|| Self { scheme, host, port })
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

    fn host_for_url(&self) -> String {
        if self.host.parse::<Ipv6Addr>().is_ok() {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        }
    }

    /// The address as Servo and WinHTTP take it (WinHTTP only understands HTTP proxies).
    pub fn uri(&self) -> String {
        format!("{}://{}:{}", self.scheme.as_str(), self.host_for_url(), self.port)
    }

    /// Chromium only knows `http`, `socks5` and `https` schemes; `socks5h` means remote
    /// resolution, which Chromium's SOCKS5 already does, so it uses `socks5`.
    fn chromium_uri(&self) -> String {
        let scheme = match self.scheme {
            ProxyScheme::Http => "http",
            ProxyScheme::Socks5 | ProxyScheme::Socks5h => "socks5",
        };
        format!("{scheme}://{}:{}", self.host_for_url(), self.port)
    }

    /// The `host:port` form WinHTTP takes.
    pub fn winhttp_name(&self) -> String {
        format!("{}:{}", self.host_for_url(), self.port)
    }
}

/// How the app reaches the network.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum NetProxy {
    /// What Windows (and, for Servo, the proxy variables) say.
    #[default]
    System,
    /// No proxy at all.
    Direct,
    Manual(Proxy),
}

impl NetProxy {
    /// From the `proxyMode` and `proxyServer` settings. An unknown mode, or a manual mode whose
    /// address is not valid, means the system's proxy (the settings page does not save a bad one).
    pub fn from_settings(mode: Option<&str>, server: Option<&str>) -> Self {
        match mode {
            Some("none") => Self::Direct,
            Some("manual") => server.and_then(Proxy::parse).map_or(Self::System, Self::Manual),
            _ => Self::System,
        }
    }

    /// The Chromium `--proxy-server` argument, if this mode needs one. Loopback addresses
    /// never use a proxy.
    pub fn chromium_arg(&self) -> Option<String> {
        match self {
            Self::System => None,
            Self::Direct => Some("--no-proxy-server".into()),
            Self::Manual(proxy) => Some(format!("--proxy-server={}", proxy.chromium_uri())),
        }
    }

    /// Chromium's explicit bypass for local addresses when a manual proxy is active.
    pub fn chromium_bypass_arg(&self) -> Option<String> {
        matches!(self, Self::Manual(_)).then(|| "--proxy-bypass-list=localhost;127.0.0.0/8;[::1]".into())
    }

    /// All Chromium proxy arguments, joined for `build_browser_args`.
    pub fn chromium_launch_args(&self) -> Option<String> {
        match (self.chromium_arg(), self.chromium_bypass_arg()) {
            (Some(server), Some(bypass)) => Some(format!("{server} {bypass}")),
            (server, _) => server,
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

    /// `(http proxy, https proxy)` for Servo; `None` leaves Servo's own defaults.
    pub fn servo_uris(&self) -> Option<(String, String)> {
        match self {
            Self::System => None,
            Self::Direct => Some((String::new(), String::new())),
            Self::Manual(proxy) => Some((proxy.uri(), proxy.uri())),
        }
    }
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
    fn schemes_are_http_socks5_and_socks5h() {
        let socks5 = Proxy::parse("SOCKS5://Proxy.Example:1080").expect("socks5");
        assert_eq!(socks5.scheme(), ProxyScheme::Socks5);
        assert_eq!(socks5.uri(), "socks5://proxy.example:1080");
        assert_eq!(
            NetProxy::Manual(socks5).chromium_arg().as_deref(),
            Some("--proxy-server=socks5://proxy.example:1080")
        );

        let socks5h = Proxy::parse("socks5h://proxy.example:1080").expect("socks5h");
        assert_eq!(socks5h.scheme(), ProxyScheme::Socks5h);
        assert_eq!(socks5h.uri(), "socks5h://proxy.example:1080");
        assert_eq!(socks5h.winhttp_name(), "proxy.example:1080");

        assert_eq!(
            NetProxy::Manual(socks5h).curl_args(),
            ["--proxy", "socks5h://proxy.example:1080"]
        );
        assert_eq!(Proxy::parse("https://proxy.example:443"), None);
        assert_eq!(Proxy::parse("socks4://proxy.example:1080"), None);
    }

    #[test]
    fn ipv6_hosts_are_bracketed_in_uris() {
        let plain = Proxy::parse("[::1]:1080").expect("ipv6");
        assert_eq!(plain.host(), "::1");
        assert_eq!(plain.port(), 1080);
        assert_eq!(plain.uri(), "http://[::1]:1080");
        assert_eq!(plain.winhttp_name(), "[::1]:1080");
        assert_eq!(
            NetProxy::Manual(plain).chromium_arg().as_deref(),
            Some("--proxy-server=http://[::1]:1080")
        );

        assert_eq!(Proxy::parse("http://[::1]:8080").map(|p| p.uri()), Some("http://[::1]:8080".into()));
        let socks5 = Proxy::parse("socks5://[::1]:1080").expect("socks5 ipv6");
        assert_eq!(NetProxy::Manual(socks5).chromium_arg().as_deref(), Some("--proxy-server=socks5://[::1]:1080"));
        assert_eq!(Proxy::parse("socks5h://[::1]:1080").map(|p| p.uri()), Some("socks5h://[::1]:1080".into()));
        assert_eq!(Proxy::parse("[0:0:0:0:0:0:0:1]:1080").map(|p| p.uri()), Some("http://[::1]:1080".into()));
    }

    #[test]
    fn chromium_launch_args_include_the_proxy_and_the_loopback_bypass() {
        let socks = NetProxy::from_settings(Some("manual"), Some("socks5://[::1]:1080"));
        assert_eq!(
            socks.chromium_launch_args().as_deref(),
            Some("--proxy-server=socks5://[::1]:1080 --proxy-bypass-list=localhost;127.0.0.0/8;[::1]")
        );
        let http = NetProxy::from_settings(Some("manual"), Some("p.example:8080"));
        assert_eq!(http.chromium_arg().as_deref(), Some("--proxy-server=http://p.example:8080"));
        assert_eq!(NetProxy::Direct.chromium_launch_args().as_deref(), Some("--no-proxy-server"));
        assert_eq!(NetProxy::System.chromium_launch_args(), None);
    }

    #[test]
    fn credentials_paths_other_schemes_and_extra_arguments_are_refused() {
        for bad in [
            "user:pw@proxy.example:80",
            "http://user@proxy.example:80",
            "http://user:pw@proxy.example:80",
            "socks5://user:pw@proxy.example:1080",
            "socks5h://user@proxy.example:1080",
            "proxy.example:80/path",
            "socks5://proxy.example:1080/path",
            "socks5://[::1]:1080/path",
            "https://proxy.example:443",
            "socks4://proxy.example:1080",
            "proxy.example",
            "proxy.example:",
            "socks5://proxy.example",
            "socks5h://proxy.example",
            "proxy.example:0",
            "socks5://proxy.example:0",
            "proxy.example:65536",
            "socks5://proxy.example:65536",
            "proxy.example:+80",
            "socks5://proxy.example:+80",
            "proxy.example:-1",
            "proxy.example:8o",
            "proxy.example:080",
            "socks5://proxy.example:080",
            ":80",
            "pro xy.example:80",
            "proxy.example:80 --no-sandbox",
            "socks5://[::1]:1080 --no-sandbox",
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
            "[::1]",
            "[::1]:",
            "[::1]:0",
            "[::1]:65536",
            "[::1]:080",
            "[::1]:80/path",
            "[::1:80",
            "[::1]]:80",
            "[zz::1]:80",
            "[fe80::1%25eth0]:80",
            "::1:8080",
            "socks5://::1:1080",
            "--proxy-pac-url=x:80",
            "",
        ] {
            assert_eq!(Proxy::parse(bad), None, "{bad:?}");
        }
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
        assert_eq!(manual.servo_uris(), Some(("http://p.example:8080".into(), "http://p.example:8080".into())));
        assert_eq!(NetProxy::Direct.chromium_arg().as_deref(), Some("--no-proxy-server"));
        assert_eq!(NetProxy::Direct.servo_uris(), Some((String::new(), String::new())));
        assert_eq!(NetProxy::System.chromium_arg(), None);
        assert_eq!(NetProxy::System.servo_uris(), None);
    }
}
