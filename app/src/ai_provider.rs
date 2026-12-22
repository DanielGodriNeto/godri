//! Which AI model the app talks to (bring your own model): pure configuration and validation.
//! The choice (kind, address, model name) is not secret and lives in `settings.json` under
//! `aiProvider`. The API key never does: see `secret_store`. Default: no provider (off), so
//! nobody's behaviour changes until they pick one.

use serde_json::{Map, Value};
use url::{Host, Url};

const MAX_MODEL_LEN: usize = 128;
const FIELDS: [&str; 3] = ["kind", "baseUrl", "model"];

/// The wire protocol a provider speaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    /// `POST /v1/chat/completions` (OpenAI, Ollama, LM Studio and look-alikes).
    OpenAi,
    /// `POST /v1/messages`.
    Anthropic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Ollama,
    LmStudio,
    OpenAi,
    Anthropic,
}

impl Kind {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "ollama" => Some(Self::Ollama),
            "lmstudio" => Some(Self::LmStudio),
            "openai" => Some(Self::OpenAi),
            "anthropic" => Some(Self::Anthropic),
            _ => None,
        }
    }

    /// The name used in settings, IPC and as the key's account in the Credential Manager.
    pub fn id(self) -> &'static str {
        match self {
            Self::Ollama => "ollama",
            Self::LmStudio => "lmstudio",
            Self::OpenAi => "openai",
            Self::Anthropic => "anthropic",
        }
    }

    pub fn protocol(self) -> Protocol {
        if self == Self::Anthropic { Protocol::Anthropic } else { Protocol::OpenAi }
    }

    /// Local servers (Ollama, LM Studio) do not need a key.
    pub fn needs_key(self) -> bool {
        matches!(self, Self::OpenAi | Self::Anthropic)
    }

    fn default_url(self) -> &'static str {
        match self {
            Self::Ollama => "http://localhost:11434",
            Self::LmStudio => "http://localhost:1234",
            Self::OpenAi => "https://api.openai.com",
            Self::Anthropic => "https://api.anthropic.com",
        }
    }

    /// Ollama and LM Studio are local by definition: they only accept a loopback address.
    fn local_only(self) -> bool {
        !self.needs_key()
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum ConfigError {
    BadKind,
    BadUrl,
    BadModel,
}

/// A validated address: HTTPS for remote hosts, HTTP only for loopback.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoint {
    pub https: bool,
    pub host: String,
    pub port: u16,
    /// Path prefix without a trailing slash (often empty).
    pub base_path: String,
}

/// A complete, valid choice. Cloneable and `Send`, so a worker thread can own one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderConfig {
    pub kind: Kind,
    pub endpoint: Endpoint,
    pub model: String,
}

/// Plain HTTP is allowed only to a literal loopback IP (127.0.0.0/8, ::1) or the exact name
/// `localhost`. Every other name, `*.localhost` and look-alikes included, needs HTTPS: a name
/// can resolve anywhere. `localhost` is resolved and checked again at connect time
/// (`pick_loopback`).
fn is_loopback(host: &Host<&str>) -> bool {
    match host {
        Host::Domain(name) => name.eq_ignore_ascii_case("localhost"),
        Host::Ipv4(ip) => ip.is_loopback(),
        Host::Ipv6(ip) => ip.is_loopback(),
    }
}

/// The address to connect to for a plain-HTTP `localhost`: the first of `addrs` (IPv4 first),
/// but only when there is at least one and every one is loopback. A DNS or hosts-file answer
/// that points elsewhere gives `None`, so nothing is sent.
pub fn pick_loopback(addrs: &[std::net::IpAddr]) -> Option<std::net::IpAddr> {
    if addrs.is_empty() || !addrs.iter().all(std::net::IpAddr::is_loopback) {
        return None;
    }
    addrs.iter().find(|a| a.is_ipv4()).or(addrs.first()).copied()
}

/// Parses an address. Refuses anything but `https://`, except `http://` to the local machine;
/// refuses credentials in the URL, queries and fragments; local kinds must be loopback.
pub fn parse_endpoint(text: &str, kind: Kind) -> Result<Endpoint, ConfigError> {
    let text = text.trim();
    let url = Url::parse(if text.is_empty() { kind.default_url() } else { text }).map_err(|_| ConfigError::BadUrl)?;
    let host = url.host().ok_or(ConfigError::BadUrl)?;
    let loopback = is_loopback(&host);
    let https = match url.scheme() {
        "https" => true,
        "http" if loopback => false,
        _ => return Err(ConfigError::BadUrl),
    };
    let clean = url.username().is_empty() && url.password().is_none() && url.query().is_none() && url.fragment().is_none();
    if !clean || (kind.local_only() && !loopback) {
        return Err(ConfigError::BadUrl);
    }
    let port = url.port_or_known_default().ok_or(ConfigError::BadUrl)?;
    let host = url.host_str().ok_or(ConfigError::BadUrl)?.trim_matches(['[', ']']).to_string();
    Ok(Endpoint { https, host, port, base_path: url.path().trim_end_matches('/').to_string() })
}

/// Rebuilds the `baseUrl` form from an endpoint; round-trips through `validate`.
pub fn base_url(endpoint: &Endpoint) -> String {
    let host = if endpoint.host.contains(':') { format!("[{}]", endpoint.host) } else { endpoint.host.clone() };
    format!("{}://{host}:{}{}", if endpoint.https { "https" } else { "http" }, endpoint.port, endpoint.base_path)
}

/// A model name as providers write them (`llama3.2:3b`, `gpt-4o`, `org/model`).
pub fn parse_model(text: &str) -> Result<String, ConfigError> {
    let text = text.trim();
    let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '/' | '@' | '-');
    if text.is_empty() || text.len() > MAX_MODEL_LEN || !text.chars().all(allowed) {
        return Err(ConfigError::BadModel);
    }
    Ok(text.to_string())
}

/// Validates the three fields of the UI form.
pub fn validate(kind: &str, base_url: &str, model: &str) -> Result<ProviderConfig, ConfigError> {
    let kind = Kind::parse(kind).ok_or(ConfigError::BadKind)?;
    Ok(ProviderConfig { kind, endpoint: parse_endpoint(base_url, kind)?, model: parse_model(model)? })
}

/// The provider in settings, or `None` (the default: AI off) when missing or invalid.
/// Never a half-valid choice.
pub fn from_settings(settings: &Value) -> Option<ProviderConfig> {
    let block = settings.get("aiProvider")?;
    let field = |name: &str| block.get(name).and_then(Value::as_str).unwrap_or("");
    validate(field("kind"), field("baseUrl"), field("model")).ok()
}

/// Drops everything but the three known fields from `aiProvider`, so a key (or anything else)
/// pasted into settings by a page or an old build is not kept or saved.
pub fn scrub(settings: &mut Value) {
    let Some(block) = settings.get_mut("aiProvider") else { return };
    match block.as_object() {
        Some(map) => {
            let kept: Map<String, Value> = map.iter().filter(|(k, _)| FIELDS.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect();
            *block = Value::Object(kept);
        }
        None => settings.as_object_mut().into_iter().for_each(|m| {
            m.remove("aiProvider");
        }),
    }
}

/// The `aiProvider` block to store for a validated choice.
pub fn to_settings_block(config: &ProviderConfig, base_url: &str) -> Value {
    serde_json::json!({ "kind": config.kind.id(), "baseUrl": base_url.trim(), "model": config.model })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn base_url_round_trips_through_validate() {
        for (kind, url, model) in [
            ("openai", "https://api.openai.com", "gpt-4o"),
            ("ollama", "http://127.0.0.1:11434", "llama3"),
            ("lmstudio", "http://localhost:1234/v1", "m"),
            ("ollama", "http://[::1]:8080", "m"),
        ] {
            let config = validate(kind, url, model).unwrap();
            let back = validate(kind, &base_url(&config.endpoint), model).unwrap();
            assert_eq!(back, config, "{url}");
        }
    }

    #[test]
    fn remote_providers_need_https() {
        assert!(validate("openai", "http://api.example.com", "gpt-4o").is_err());
        assert!(validate("anthropic", "ftp://api.example.com", "m").is_err());
        assert!(validate("openai", "https://api.example.com/v1", "gpt-4o").is_ok());
    }

    #[test]
    fn loopback_may_use_http_but_lookalikes_may_not() {
        for url in ["http://localhost:11434", "http://LOCALHOST:1234", "http://127.0.0.1:1234", "http://127.5.6.7", "http://[::1]:8080"] {
            assert!(validate("openai", url, "m").is_ok(), "{url}");
        }
        for url in [
            "http://localhost.evil.com",
            "http://localhost.",
            "http://x.localhost",
            "http://127.0.0.1.evil.com",
            "http://192.168.1.5:11434",
            "http://10.0.0.2",
            "http://0.0.0.0:11434",
            "http://[::ffff:8.8.8.8]",
        ] {
            assert!(validate("openai", url, "m").is_err(), "{url}");
        }
    }

    #[test]
    fn localhost_must_resolve_only_to_loopback() {
        use std::net::IpAddr;
        let ip = |s: &str| s.parse::<IpAddr>().unwrap();
        assert_eq!(pick_loopback(&[ip("::1"), ip("127.0.0.1")]), Some(ip("127.0.0.1")));
        assert_eq!(pick_loopback(&[ip("::1")]), Some(ip("::1")));
        assert_eq!(pick_loopback(&[ip("127.0.0.1"), ip("203.0.113.9")]), None);
        assert_eq!(pick_loopback(&[ip("203.0.113.9")]), None);
        assert_eq!(pick_loopback(&[]), None);
    }

    #[test]
    fn local_kinds_refuse_remote_addresses() {
        assert!(validate("ollama", "https://evil.example.com", "llama3").is_err());
        assert!(validate("lmstudio", "https://evil.example.com", "m").is_err());
        assert!(validate("ollama", "", "llama3.2:3b").is_ok());
    }

    #[test]
    fn invalid_urls_are_refused() {
        for url in ["not a url", "https://", "https://user:pw@api.example.com", "https://api.example.com/?key=1", "https://api.example.com/#x", "javascript:alert(1)", "file:///c:/x"] {
            assert!(validate("openai", url, "m").is_err(), "{url}");
        }
    }

    #[test]
    fn defaults_fill_an_empty_address() {
        let config = validate("anthropic", "", "claude-x").unwrap();
        assert_eq!((config.endpoint.https, config.endpoint.host.as_str(), config.endpoint.port), (true, "api.anthropic.com", 443));
        let local = validate("ollama", "  ", "llama3").unwrap();
        assert_eq!((local.endpoint.https, local.endpoint.port), (false, 11434));
    }

    #[test]
    fn model_names_are_checked() {
        assert!(parse_model("llama3.2:3b").is_ok());
        assert!(parse_model("org/model-v1@q4").is_ok());
        for bad in ["", "   ", "a b", "x\"y", "a\nb", &"m".repeat(MAX_MODEL_LEN + 1)] {
            assert!(parse_model(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn unknown_kind_is_refused() {
        assert_eq!(validate("gemini", "https://a.example.com", "m"), Err(ConfigError::BadKind));
    }

    #[test]
    fn missing_or_invalid_settings_fall_back_to_off() {
        assert!(from_settings(&json!({})).is_none());
        assert!(from_settings(&json!({ "aiProvider": "x" })).is_none());
        assert!(from_settings(&json!({ "aiProvider": { "kind": "openai", "baseUrl": "http://evil.example.com", "model": "m" } })).is_none());
        assert!(from_settings(&json!({ "aiProvider": { "kind": "ollama", "model": "" } })).is_none());
        let good = from_settings(&json!({ "aiProvider": { "kind": "ollama", "model": "llama3" } })).unwrap();
        assert_eq!(good.kind, Kind::Ollama);
    }

    #[test]
    fn scrub_removes_keys_and_unknown_fields() {
        let mut settings = json!({
            "theme": "dark",
            "aiProvider": { "kind": "openai", "model": "m", "apiKey": "sk-secret-123", "Authorization": "Bearer sk-secret-123" }
        });
        scrub(&mut settings);
        assert!(!settings.to_string().contains("sk-secret"));
        assert_eq!(settings["theme"], "dark");
        assert_eq!(settings["aiProvider"]["kind"], "openai");
        let mut bad = json!({ "aiProvider": "sk-secret-123" });
        scrub(&mut bad);
        assert!(!bad.to_string().contains("sk-secret"));
    }
}
