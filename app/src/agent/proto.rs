//! JSON-lines protocol: `{"token", "cmd", "args"}` in, `{"ok", "data" | "error"}` out.
//! Pure parsing and limits; nothing here touches tabs or the pipe.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Largest response line; bigger ones become an error.
pub const MAX_RESPONSE: usize = 256 * 1024;
/// Worst-case JSON escape expansion: a NUL byte becomes `\u0000` (6 bytes).
const MAX_ESCAPE: usize = 6;
/// Largest page text `read` returns, in bytes. Worst-case escaped, plus the
/// response envelope, it must stay under `MAX_RESPONSE`.
pub const MAX_TEXT: usize = (MAX_RESPONSE - 4096) / MAX_ESCAPE;
const MAX_SELECTOR: usize = 500;
const MAX_TYPED: usize = 20_000;
/// Worst-case escaped, plus the request envelope, it must fit the pipe line cap (64 KB).
const MAX_JS: usize = (super::pipe::MAX_REQUEST - 256) / MAX_ESCAPE;
/// Longest handoff reason shown to the human.
pub const MAX_REASON: usize = 140;
pub const DEFAULT_WAIT_MS: u64 = 10_000;
pub const MAX_WAIT_MS: u64 = 60_000;

#[derive(Deserialize)]
pub struct Envelope {
    pub token: String,
    cmd: String,
    #[serde(default)]
    args: Value,
}

/// What `wait` waits for.
#[derive(Clone, PartialEq)]
pub enum WaitTarget {
    Load,
    Selector(String),
}

/// One command from the agent. No `Debug`: several variants carry typed text
/// or script code that must never reach a log by accident.
#[derive(Deserialize)]
#[serde(tag = "cmd", content = "args", rename_all = "lowercase")]
pub enum Cmd {
    Open { url: String },
    Tabs {},
    Goto { id: u32, url: String },
    Read { id: u32 },
    Click { id: u32, selector: String },
    Type { id: u32, selector: String, text: String },
    Eval { id: u32, js: String },
    Screenshot { id: u32, file: Option<String>, force: Option<bool> },
    Wait { id: u32, target: String, timeout_ms: Option<u64> },
    Close { id: u32 },
    Handoff { id: u32, reason: Option<String> },
    Status { id: Option<u32> },
}

pub fn parse_envelope(line: &str) -> Result<Envelope, &'static str> {
    serde_json::from_str(line).map_err(|_| "bad_request")
}

impl Envelope {
    /// Builds the validated command. Errors are fixed codes, never echoes of the input.
    pub fn into_cmd(self) -> Result<Cmd, &'static str> {
        let args = if self.args.is_null() { json!({}) } else { self.args };
        let cmd: Cmd = serde_json::from_value(json!({ "cmd": self.cmd, "args": args }))
            .map_err(|_| "bad_request")?;
        cmd.validate()?;
        Ok(cmd.with_parsed_url())
    }
}

impl Cmd {
    /// Name used in the log.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Open { .. } => "open",
            Self::Tabs {} => "tabs",
            Self::Goto { .. } => "goto",
            Self::Read { .. } => "read",
            Self::Click { .. } => "click",
            Self::Type { .. } => "type",
            Self::Eval { .. } => "eval",
            Self::Screenshot { .. } => "screenshot",
            Self::Wait { .. } => "wait",
            Self::Close { .. } => "close",
            Self::Handoff { .. } => "handoff",
            Self::Status { .. } => "status",
        }
    }

    pub fn tab_id(&self) -> Option<u32> {
        match self {
            Self::Goto { id, .. }
            | Self::Read { id }
            | Self::Click { id, .. }
            | Self::Type { id, .. }
            | Self::Eval { id, .. }
            | Self::Screenshot { id, .. }
            | Self::Wait { id, .. }
            | Self::Close { id }
            | Self::Handoff { id, .. } => Some(*id),
            Self::Status { id } => *id,
            Self::Open { .. } | Self::Tabs {} => None,
        }
    }

    /// Commands that act on page content: the page is checked for a login,
    /// card or captcha first, and they are refused while the human has the tab.
    pub fn touches_page(&self) -> bool {
        matches!(
            self,
            Self::Read { .. }
                | Self::Click { .. }
                | Self::Type { .. }
                | Self::Eval { .. }
                | Self::Wait { .. }
                | Self::Screenshot { .. }
        )
    }

    /// An address the check accepted, written as the `url` crate parsed it (lowercase host,
    /// default port dropped, spaces escaped), so the engine loads exactly what was checked.
    fn with_parsed_url(self) -> Self {
        let parsed = |text: String| url::Url::parse(&text).map_or(text, String::from);
        match self {
            Self::Open { url } => Self::Open { url: parsed(url) },
            Self::Goto { id, url } => Self::Goto { id, url: parsed(url) },
            other => other,
        }
    }

    fn validate(&self) -> Result<(), &'static str> {
        match self {
            Self::Open { url } | Self::Goto { url, .. } => check_url(url),
            Self::Click { selector, .. } => check_len(selector, MAX_SELECTOR),
            Self::Type { selector, text, .. } => {
                check_len(selector, MAX_SELECTOR)?;
                (text.len() <= MAX_TYPED).then_some(()).ok_or("bad_request")
            }
            Self::Eval { js, .. } => check_len(js, MAX_JS),
            Self::Wait { target, .. } => check_len(target, MAX_SELECTOR),
            Self::Handoff { reason: Some(r), .. } if r.len() > MAX_REASON * 4 => Err("bad_request"),
            _ => Ok(()),
        }
    }
}

impl WaitTarget {
    pub fn parse(target: &str) -> Self {
        if target == "load" {
            Self::Load
        } else {
            Self::Selector(target.to_string())
        }
    }
}

/// Wait budget in ms: default 10 s, at most 60 s.
pub fn wait_budget(requested: Option<u64>) -> u64 {
    requested.unwrap_or(DEFAULT_WAIT_MS).clamp(100, MAX_WAIT_MS)
}

/// Handoff reason as shown in the UI: one line, bounded.
pub fn clean_reason(raw: &str) -> String {
    let line: String = raw.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    line.trim().chars().take(MAX_REASON).collect()
}

fn check_len(text: &str, max: usize) -> Result<(), &'static str> {
    if text.is_empty() || text.len() > max {
        return Err("bad_request");
    }
    Ok(())
}

/// Agents open public web pages only: no `file:`, `javascript:`, `godri:` (or the old `tandem:`) or
/// `about:`, and no loopback, private or link-local hosts (`blocked_host`).
fn check_url(text: &str) -> Result<(), &'static str> {
    match url::Url::parse(text) {
        Ok(u) if matches!(u.scheme(), "http" | "https") && u.host_str().is_some() => {
            if super::rules::is_blocked_url(text) {
                return Err("blocked_host");
            }
            Ok(())
        }
        _ => Err("bad_url"),
    }
}

#[derive(Serialize)]
pub struct Response {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl Response {
    pub fn ok(data: Value) -> Self {
        Self { ok: true, data: Some(data), error: None }
    }

    pub fn err(code: impl Into<String>) -> Self {
        Self { ok: false, data: None, error: Some(code.into()) }
    }

    /// An error that also carries details (the handoff reason).
    pub fn err_with(code: impl Into<String>, data: Value) -> Self {
        Self { ok: false, data: Some(data), error: Some(code.into()) }
    }

    /// One JSON line, replaced by an error when it would exceed the cap.
    pub fn to_line(&self) -> String {
        let line = serde_json::to_string(self).unwrap_or_default();
        if line.len() <= MAX_RESPONSE && !line.is_empty() {
            return line;
        }
        r#"{"ok":false,"error":"response_too_large"}"#.to_string()
    }
}

/// Cuts `text` to at most `max` bytes on a character boundary.
pub fn truncate_utf8(text: &str, max: usize) -> (&str, bool) {
    if text.len() <= max {
        return (text, false);
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    (&text[..end], true)
}

/// Token bucket: `rate` commands per second, bursts up to `rate`.
pub struct RateLimiter {
    rate: f64,
    tokens: f64,
    last: Instant,
}

impl RateLimiter {
    pub fn new(rate: u32, now: Instant) -> Self {
        Self { rate: f64::from(rate), tokens: f64::from(rate), last: now }
    }

    pub fn allow(&mut self, now: Instant) -> bool {
        let elapsed = now.saturating_duration_since(self.last).as_secs_f64();
        self.last = now;
        self.tokens = (self.tokens + elapsed * self.rate).min(self.rate);
        if self.tokens < 1.0 {
            return false;
        }
        self.tokens -= 1.0;
        true
    }
}

/// Safety net for `wait`: re-probes changes no page event announces (e.g. a
/// selector added by a page timer).
pub const WAIT_FALLBACK: Duration = Duration::from_millis(500);

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(line: &str) -> Result<Cmd, &'static str> {
        parse_envelope(line)?.into_cmd()
    }

    #[test]
    fn parses_every_documented_command() {
        let lines = [
            r#"{"token":"t","cmd":"open","args":{"url":"https://example.com"}}"#,
            r#"{"token":"t","cmd":"tabs"}"#,
            r#"{"token":"t","cmd":"tabs","args":{}}"#,
            r#"{"token":"t","cmd":"goto","args":{"id":2,"url":"https://a.test/x"}}"#,
            r#"{"token":"t","cmd":"read","args":{"id":2}}"#,
            r##"{"token":"t","cmd":"click","args":{"id":2,"selector":"#go"}}"##,
            r#"{"token":"t","cmd":"type","args":{"id":2,"selector":"input","text":"hi"}}"#,
            r#"{"token":"t","cmd":"eval","args":{"id":2,"js":"1+1"}}"#,
            r#"{"token":"t","cmd":"screenshot","args":{"id":2}}"#,
            r#"{"token":"t","cmd":"wait","args":{"id":2,"target":"load"}}"#,
            r#"{"token":"t","cmd":"close","args":{"id":2}}"#,
            r#"{"token":"t","cmd":"handoff","args":{"id":2,"reason":"captcha"}}"#,
            r#"{"token":"t","cmd":"status"}"#,
            r#"{"token":"t","cmd":"status","args":{"id":2}}"#,
        ];
        for line in lines {
            assert!(cmd(line).is_ok(), "{line}");
        }
    }

    #[test]
    fn the_engine_gets_the_url_the_check_parsed() {
        let url_of = |line: &str| match cmd(line) {
            Ok(Cmd::Open { url }) | Ok(Cmd::Goto { url, .. }) => url,
            _ => String::from("not a url command"),
        };
        assert_eq!(url_of(r#"{"token":"t","cmd":"open","args":{"url":"HTTPS://Example.COM:443/a b?q=1#f"}}"#), "https://example.com/a%20b?q=1#f");
        assert_eq!(url_of(r#"{"token":"t","cmd":"goto","args":{"id":1,"url":"http://user@Example.com/x/../y"}}"#), "http://user@example.com/y");
    }

    #[test]
    fn rejects_unknown_commands_and_bad_json() {
        assert_eq!(cmd(r#"{"token":"t","cmd":"format_disk"}"#).err(), Some("bad_request"));
        assert!(parse_envelope("nope").is_err());
        assert!(parse_envelope(r#"{"cmd":"tabs"}"#).is_err(), "token is required");
        assert_eq!(cmd(r#"{"token":"t","cmd":"goto","args":{"id":1}}"#).err(), Some("bad_request"));
    }

    #[test]
    fn only_web_urls_are_accepted() {
        for bad in ["file:///c:/x", "javascript:alert(1)", "godri://settings", "tandem://settings", "about:blank", "example.com"] {
            let line = format!(r#"{{"token":"t","cmd":"open","args":{{"url":"{bad}"}}}}"#);
            assert_eq!(cmd(&line).err(), Some("bad_url"), "{bad}");
        }
    }

    #[test]
    fn private_hosts_are_refused_for_open_and_goto() {
        for bad in ["http://127.0.0.1/", "http://192.168.0.1/admin", "http://localhost:8080", "http://[::1]/", "http://10.1.2.3"] {
            let open = format!(r#"{{"token":"t","cmd":"open","args":{{"url":"{bad}"}}}}"#);
            let goto = format!(r#"{{"token":"t","cmd":"goto","args":{{"id":1,"url":"{bad}"}}}}"#);
            assert_eq!(cmd(&open).err(), Some("blocked_host"), "{bad}");
            assert_eq!(cmd(&goto).err(), Some("blocked_host"), "{bad}");
        }
        assert!(cmd(r#"{"token":"t","cmd":"open","args":{"url":"https://example.com/"}}"#).is_ok());
    }

    #[test]
    fn the_largest_script_fits_in_one_pipe_line() {
        for worst in ["\0", "\n"] {
            let js = worst.repeat(MAX_JS);
            let line = json!({"token":"t","cmd":"eval","args":{"id":1,"js":js}}).to_string();
            assert!(line.len() <= super::super::pipe::MAX_REQUEST, "worst-case escape must fit the line cap");
            assert!(cmd(&line).is_ok(), "a max-size script must be accepted");
        }
    }

    #[test]
    fn the_largest_text_fits_in_one_response_line() {
        for worst in ["\0", "\n"] {
            let text = worst.repeat(MAX_TEXT);
            let line = Response::ok(json!({"text": text})).to_line();
            assert_ne!(line, r#"{"ok":false,"error":"response_too_large"}"#);
            assert!(line.len() <= MAX_RESPONSE);
        }
    }

    #[test]
    fn oversized_arguments_are_refused() {
        let long = "a".repeat(MAX_SELECTOR + 1);
        let line = format!(r#"{{"token":"t","cmd":"click","args":{{"id":1,"selector":"{long}"}}}}"#);
        assert!(cmd(&line).is_err());
        let empty = r#"{"token":"t","cmd":"click","args":{"id":1,"selector":""}}"#;
        assert!(cmd(empty).is_err());
    }

    #[test]
    fn command_metadata_names_the_tab_and_page_access() {
        let read = cmd(r#"{"token":"t","cmd":"read","args":{"id":7}}"#).ok().unwrap();
        assert_eq!((read.name(), read.tab_id(), read.touches_page()), ("read", Some(7), true));
        let tabs = cmd(r#"{"token":"t","cmd":"tabs"}"#).ok().unwrap();
        assert_eq!((tabs.tab_id(), tabs.touches_page()), (None, false));
        let goto = cmd(r#"{"token":"t","cmd":"goto","args":{"id":1,"url":"https://a.test"}}"#).ok().unwrap();
        assert!(!goto.touches_page());
    }

    #[test]
    fn responses_serialize_without_empty_fields() {
        assert_eq!(Response::ok(json!({"a":1})).to_line(), r#"{"ok":true,"data":{"a":1}}"#);
        assert_eq!(Response::err("nope").to_line(), r#"{"ok":false,"error":"nope"}"#);
    }

    #[test]
    fn an_oversized_response_becomes_an_error() {
        let big = Response::ok(json!({ "text": "x".repeat(MAX_RESPONSE) }));
        assert_eq!(big.to_line(), r#"{"ok":false,"error":"response_too_large"}"#);
    }

    #[test]
    fn truncation_respects_character_boundaries() {
        assert_eq!(truncate_utf8("abc", 10), ("abc", false));
        assert_eq!(truncate_utf8("abcdef", 3), ("abc", true));
        let (cut, flag) = truncate_utf8("aé", 2);
        assert_eq!((cut, flag), ("a", true));
    }

    #[test]
    fn rate_limiter_allows_a_burst_then_refills() {
        let start = Instant::now();
        let mut limiter = RateLimiter::new(20, start);
        let allowed = (0..30).filter(|_| limiter.allow(start)).count();
        assert_eq!(allowed, 20);
        assert!(!limiter.allow(start));
        assert!(limiter.allow(start + Duration::from_millis(100)));
    }

    #[test]
    fn wait_budget_is_clamped() {
        assert_eq!(wait_budget(None), DEFAULT_WAIT_MS);
        assert_eq!(wait_budget(Some(1)), 100);
        assert_eq!(wait_budget(Some(10_000_000)), MAX_WAIT_MS);
    }

    #[test]
    fn reasons_are_one_bounded_line() {
        assert_eq!(clean_reason("a\nb\tc"), "a b c");
        assert_eq!(clean_reason(&"x".repeat(500)).len(), MAX_REASON);
        assert_eq!(MAX_REASON, 140);
    }
}
