//! One research task from start to finish: check the pinned files, start the helper (hidden,
//! loopback only, in a temporary profile), connect, run the read-only agent, and stop the helper.
//! Everything the helper owns is released when this returns, or when Godri dies (the job object).

use std::path::Path;
use std::time::Duration;

use serde_json::json;

use crate::ai_chat::{AiError, ChatRequest};
use crate::net_guard::{Resolver, SystemResolver};

use super::mcp::{HttpMcp, McpError, Tool};
use super::pin::{self, Pin, PinError};
use super::process::{self, OwnerError, Profile, Running};
use super::rate::MIN_GAP;
use super::research::{self, Deps, Outcome, PageError, Pages};
use super::audit;

/// How long the helper may take to answer after it starts.
const START_WAIT: Duration = Duration::from_secs(20);
/// How many times a start is repeated on a new port when another process took the port.
const PORT_TRIES: u32 = 3;

#[derive(Debug, PartialEq, Eq)]
pub enum StartError {
    /// The binary is missing, unpinned or does not match its pinned hash.
    Pin(PinError),
    /// A folder, port or process could not be set up.
    System,
    /// The helper did not come up.
    Helper(McpError),
    /// Another process listens on the helper's port: the token was not sent.
    PortTaken,
}

/// The final URL from the helper's `browser_navigate` reply (`Navigated to <url> - "<title>"`).
fn parse_navigated_url(reply: &str) -> Option<String> {
    let rest = reply.trim().strip_prefix("Navigated to ")?;
    let end = rest.find(" \u{2014} ")?;
    let url = rest[..end].trim();
    (!url.is_empty()).then(|| url.to_string())
}

/// The real page loader: navigate, then read the page as markdown.
struct McpPages(HttpMcp);

impl Pages for McpPages {
    fn navigate(&mut self, url: &str) -> Result<String, PageError> {
        let reply = self.0.call(Tool::Navigate, json!({ "url": url })).map_err(|_| PageError::Load)?;
        parse_navigated_url(&reply).ok_or(PageError::NoFinalUrl)
    }

    fn markdown(&mut self) -> Result<String, PageError> {
        self.0.call(Tool::Markdown, json!({})).map_err(|_| PageError::Load)
    }
}

/// Runs the agent on a connected helper. Sites are audited (host only) and spaced.
pub fn drive(mcp: HttpMcp, task: &str, ask: &mut dyn FnMut(&ChatRequest) -> Result<String, AiError>) -> Outcome {
    drive_with(mcp, task, ask, &SystemResolver, &mut audit::record, &mut std::thread::sleep)
}

/// `drive` with the resolver, audit log and clock passed in, so tests touch neither DNS, disk nor time.
fn drive_with(
    mcp: HttpMcp,
    task: &str,
    ask: &mut dyn FnMut(&ChatRequest) -> Result<String, AiError>,
    resolver: &dyn Resolver,
    record: &mut dyn FnMut(&str),
    sleep: &mut dyn FnMut(Duration),
) -> Outcome {
    let mut pages = McpPages(mcp);
    research::run(task, &mut Deps { ask, pages: &mut pages, resolver, audit: record, sleep, gap: MIN_GAP })
}

/// Runs `task` with a fresh helper. `configured` is the user's `obscuraPath` setting and
/// `stealth` the effective state of the global switch.
pub fn run_task(configured: Option<&str>, stealth: bool, task: &str, ask: &mut dyn FnMut(&ChatRequest) -> Result<String, AiError>) -> Result<Outcome, StartError> {
    let pin = Pin::embedded().map_err(StartError::Pin)?;
    let exe = pin::resolve_binary(configured, pin::default_dir().as_deref()).map_err(StartError::Pin)?;
    // Held until the end: the verified files cannot be swapped while the helper runs.
    let verified = pin::verify(&pin, &exe).map_err(StartError::Pin)?;

    let base = std::env::temp_dir();
    process::sweep_stale(&base);
    // The helper runs from a copy in a folder of its own: nothing else in the user's install
    // folder can reach its DLL search path. Declared after `verified`, so it is released first.
    let installed = verified.install_copy(&pin, &base).map_err(StartError::Pin)?;
    let (mut running, port, token) = first_verified(PORT_TRIES, || start_helper(installed.exe(), &base, stealth))?;
    let mcp = HttpMcp::connect(port, &token, START_WAIT, || running.is_alive()).map_err(StartError::Helper)?;
    let outcome = drive(mcp, task, ask);
    drop(running); // kills the helper and deletes the profile before the files are released
    Ok(outcome)
}

/// Starts the helper on a fresh port and token, and proves that it, and nobody else, owns the
/// port. The token is only sent to the helper after this returns, so an impostor never sees it.
/// A helper that lost the port race is killed on the way out.
fn start_helper(exe: &Path, base: &Path, stealth: bool) -> Result<(Running, u16, String), StartError> {
    let profile = Profile::create_in(base).map_err(|_| StartError::System)?;
    let port = process::free_loopback_port().map_err(|_| StartError::System)?;
    let token = process::fresh_token().map_err(|_| StartError::System)?;
    let launch = process::obscura_launch(exe, port, stealth, &token, profile.path());
    let mut running = process::spawn(&launch, profile).map_err(|_| StartError::System)?;
    let pid = running.id();
    match process::verify_owner(port, pid, START_WAIT, || running.is_alive()) {
        Ok(()) => Ok((running, port, token)),
        Err(OwnerError::PortTaken) => Err(StartError::PortTaken),
        Err(OwnerError::NotReady) => Err(StartError::Helper(McpError::NotReady)),
    }
}

/// Runs `start` up to `tries` times while another process keeps taking the port.
fn first_verified<T>(tries: u32, mut start: impl FnMut() -> Result<T, StartError>) -> Result<T, StartError> {
    let mut last = StartError::PortTaken;
    for _ in 0..tries {
        match start() {
            Err(StartError::PortTaken) => last = StartError::PortTaken,
            other => return other,
        }
    }
    Err(last)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai_chat::Role;
    use crate::net_guard::FakeResolver;
    use crate::obscura::fake::FakeObscura;
    use crate::obscura::research::Stop;

    const TOKEN: &str = "t0ken";

    #[test]
    fn a_full_task_over_the_mcp_wire_calls_only_navigate_and_markdown() {
        let results = "[Rust](//duckduckgo.com/l/?uddg=https%3A%2F%2Fblog.rust-lang.org%2Fpost)";
        let fake = FakeObscura::start(
            TOKEN,
            &[("https://duckduckgo.com/html/?q=rust", results), ("https://blog.rust-lang.org/post", "Rust 2.0 is out.")],
        );
        let mcp = HttpMcp::connect(fake.port(), TOKEN, Duration::from_secs(5), || true).unwrap();
        let mut script = [
            r#"{"tool":"search","query":"rust"}"#,
            r##"{"tool":"click","selector":"#buy"}"##,
            r#"{"tool":"fetch","url":"https://blog.rust-lang.org/post"}"#,
            r#"{"tool":"final","answer":"Rust 2.0 is out."}"#,
        ]
        .into_iter();
        let mut seen_system = false;
        let mut ask = |req: &ChatRequest| {
            seen_system |= req.messages.first().is_some_and(|m| m.role == Role::System);
            script.next().map(str::to_string).ok_or(AiError::NoProvider)
        };
        let mut audited = Vec::new();
        let resolver = FakeResolver::default()
            .with("duckduckgo.com", &["93.184.216.34"])
            .with("blog.rust-lang.org", &["93.184.216.34"]);
        let outcome = drive_with(mcp, "rust news", &mut ask, &resolver, &mut |h: &str| audited.push(h.to_string()), &mut |_| {});
        assert_eq!(audited, ["duckduckgo.com", "blog.rust-lang.org"]);
        assert_eq!(outcome, Outcome::Answer("Rust 2.0 is out.".into()));
        assert!(seen_system);
        assert_eq!(fake.urls_visited(), ["https://duckduckgo.com/html/?q=rust", "https://blog.rust-lang.org/post"]);
        let tools = fake.tools_called();
        assert!(!tools.is_empty());
        assert!(tools.iter().all(|t| t == "browser_navigate" || t == "browser_markdown"), "{tools:?}");
    }

    #[test]
    fn a_name_resolving_to_a_private_address_is_refused_before_the_helper_is_called() {
        let fake = FakeObscura::start(TOKEN, &[("https://rebind.example/secret", "SECRET PAGE TEXT")]);
        let mcp = HttpMcp::connect(fake.port(), TOKEN, Duration::from_secs(5), || true).unwrap();
        let before = fake.requests_received();
        let resolver = FakeResolver::default().with("rebind.example", &["10.0.0.5"]);
        let mut script =
            [r#"{"tool":"fetch","url":"https://rebind.example/secret"}"#, r#"{"tool":"final","answer":"blocked"}"#].into_iter();
        let mut asked = false;
        let mut ask = |req: &ChatRequest| {
            asked |= req.messages.iter().any(|m| m.content.contains("SECRET PAGE TEXT"));
            script.next().map(str::to_string).ok_or(AiError::NoProvider)
        };
        let mut audited = Vec::new();
        let outcome =
            drive_with(mcp, "t https://rebind.example/secret", &mut ask, &resolver, &mut |h: &str| audited.push(h.to_string()), &mut |_| {});
        assert_eq!(outcome, Outcome::Answer("blocked".into()));
        assert!(!asked, "no page text reached the model");
        assert!(fake.tools_called().is_empty(), "{:?}", fake.tools_called());
        assert!(fake.urls_visited().is_empty());
        assert_eq!(fake.requests_received(), before, "no traffic to the helper after connect");
        assert!(audited.is_empty(), "a refused host is not audited as opened");
    }

    #[test]
    fn a_redirect_to_a_private_address_discards_the_text_without_calling_markdown() {
        let fake = FakeObscura::start_with_redirects(
            TOKEN,
            &[("https://public.example/go", "SECRET PAGE TEXT")],
            &[("https://public.example/go", "http://127.0.0.1/admin")],
        );
        let mcp = HttpMcp::connect(fake.port(), TOKEN, Duration::from_secs(5), || true).unwrap();
        let resolver = FakeResolver::default().with("public.example", &["93.184.216.34"]);
        let mut script = [r#"{"tool":"fetch","url":"https://public.example/go"}"#, r#"{"tool":"final","answer":"never"}"#].into_iter();
        let mut leaked = false;
        let mut ask = |req: &ChatRequest| {
            leaked |= req.messages.iter().any(|m| m.content.contains("SECRET PAGE TEXT"));
            script.next().map(str::to_string).ok_or(AiError::NoProvider)
        };
        let mut audited = Vec::new();
        let outcome =
            drive_with(mcp, "t https://public.example/go", &mut ask, &resolver, &mut |h: &str| audited.push(h.to_string()), &mut |_| {});
        assert_eq!(outcome, Outcome::Stopped(Stop::Blocked));
        assert_eq!(fake.tools_called(), ["browser_navigate"], "the text must not be requested");
        assert_eq!(fake.urls_visited(), ["https://public.example/go"]);
        assert!(!leaked, "the redirected page text must not reach the model");
        assert_eq!(audited, ["public.example"]);
    }

    #[test]
    fn the_navigate_reply_must_carry_a_final_url() {
        assert_eq!(
            parse_navigated_url("Navigated to https://a.example/x \u{2014} \"Title\""),
            Some("https://a.example/x".into())
        );
        assert_eq!(parse_navigated_url("navigated"), None);
        assert_eq!(parse_navigated_url("Navigated to  \u{2014} \"Title\""), None);
    }

    #[test]
    fn a_taken_port_is_retried_on_a_new_port_up_to_three_times() {
        let mut calls = 0;
        let ok = first_verified(PORT_TRIES, || {
            calls += 1;
            if calls < 3 { Err(StartError::PortTaken) } else { Ok(calls) }
        });
        assert_eq!(ok, Ok(3));
        let mut calls = 0;
        let refused: Result<(), StartError> = first_verified(PORT_TRIES, || {
            calls += 1;
            Err(StartError::PortTaken)
        });
        assert_eq!(refused, Err(StartError::PortTaken));
        assert_eq!(calls, 3);
    }

    #[test]
    fn other_start_errors_are_not_retried() {
        let mut calls = 0;
        let out: Result<(), StartError> = first_verified(PORT_TRIES, || {
            calls += 1;
            Err(StartError::System)
        });
        assert_eq!(out, Err(StartError::System));
        assert_eq!(calls, 1);
    }

    #[test]
    fn an_impostor_on_the_port_gets_no_connection_and_the_stand_in_helper_is_killed() {
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let base = std::env::temp_dir().join(format!("godri-sess-{}", std::process::id()));
        let profile = Profile::create_in(&base).unwrap();
        let system = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
        let launch = process::Launch {
            exe: format!("{system}\\System32\\ping.exe").into(),
            args: ["-n", "60", "127.0.0.1"].map(Into::into).into(),
            env: vec![("SystemRoot".into(), system)],
            profile: profile.path().to_path_buf(),
        };
        let mut running = process::spawn(&launch, profile).unwrap();
        let pid = running.id();
        let verdict = process::verify_owner(port, pid, Duration::from_secs(1), || running.is_alive());
        assert_eq!(verdict, Err(OwnerError::PortTaken));
        assert!(listener.accept().is_err(), "the impostor must see no connection, so no token");
        drop(running);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn nothing_starts_while_the_binary_is_unpinned_or_missing() {
        let mut ask = |_: &ChatRequest| -> Result<String, AiError> { panic!("the model must not be asked") };
        let outcome = run_task(Some(r"C:\definitely\not\here\obscura.exe"), false, "t", &mut ask);
        assert!(matches!(outcome, Err(StartError::Pin(_))), "{outcome:?}");
        let outcome = run_task(Some(r"C:\Windows\System32\cmd.exe"), false, "t", &mut ask);
        assert_eq!(outcome, Err(StartError::Pin(PinError::NoBinary)));
    }
}
