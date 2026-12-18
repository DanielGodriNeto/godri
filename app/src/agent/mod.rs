//! AI agent mode (docs/AI-MODE.md): a local pipe lets an authenticated agent
//! drive tabs of the "Agentes" workspace only.

mod approvals;
pub mod cli;
mod exec;
pub mod guard;
pub mod log;
pub mod pipe;
pub mod proto;
pub mod rules;
pub mod script;
pub mod token;
pub mod winsec;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::net::ToSocketAddrs;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};
use winit::event_loop::EventLoopProxy;

pub use exec::{execute, AgentJob, Op};
use approvals::Approvals;
use log::Entry;
use proto::{Cmd, Response, WaitTarget};

use crate::UserEvent;

/// Commands per second the pipe accepts.
const RATE_PER_SECOND: u32 = 20;
/// Longest a single step may take on the event loop.
const STEP_TIMEOUT: Duration = Duration::from_secs(30);

/// Authenticates requests on the pipe threads and forwards them to the event loop.
pub struct Gateway {
    proxy: EventLoopProxy<UserEvent>,
    token: Mutex<String>,
    limiter: Mutex<proto::RateLimiter>,
    /// "Parar IA" was pressed: final until the browser restarts.
    revoked: AtomicBool,
    /// Agent mode is on (Settings) and not revoked. Queued work stops when it falls.
    live: Arc<AtomicBool>,
    server: Mutex<Option<pipe::Server>>,
    nonce: AtomicU64,
    /// One question to the user at a time.
    asking: Mutex<()>,
    /// Sites the user allowed the agent to open in this run.
    approved: Mutex<Approvals>,
    /// Sites the task may reach; anything else needs the user's yes (`guard`).
    task: Mutex<guard::TaskSites>,
    /// When a `denied` line was last logged (at most one per second).
    last_denied_log: Mutex<Option<Instant>>,
}

/// Starts the pipe. It exists from launch but refuses every request with
/// `disabled` until agent mode is on (opt-in, off by default); the token file
/// is only created when it is turned on. `None` when the pipe cannot start
/// (for example another Godri already owns it); the browser runs on without it.
pub fn start(proxy: EventLoopProxy<UserEvent>, enabled: bool) -> Option<Arc<Gateway>> {
    let gateway = Arc::new(Gateway {
        proxy,
        token: Mutex::new(String::new()),
        limiter: Mutex::new(proto::RateLimiter::new(RATE_PER_SECOND, Instant::now())),
        revoked: AtomicBool::new(false),
        live: Arc::new(AtomicBool::new(false)),
        server: Mutex::new(None),
        nonce: AtomicU64::new(unix_now() as u64),
        asking: Mutex::new(()),
        approved: Mutex::new(Approvals::default()),
        task: Mutex::new(guard::TaskSites::default()),
        last_denied_log: Mutex::new(None),
    });
    gateway.set_enabled(enabled);
    let handler = gateway.clone();
    let server = pipe::start(Arc::new(move |line, conn| handler.handle_line(line, conn))).ok()?;
    *gateway.server.lock().ok()? = Some(server);
    Some(gateway)
}

/// The question for a download an agent tab asked for. The file name comes from the site, so it
/// loses control and direction characters (`fdp.exe` must not read as `exe.pdf`).
fn download_question(url: &str, file_name: &str) -> String {
    format!(
        "A IA quer baixar \"{}\" de {}.\n\nPermitir o download?",
        crate::risky_download::display_name(file_name),
        log::host_of(url)
    )
}

/// Downloads from agent tabs need the human's yes.
pub fn confirm_download(url: &str, file_name: &str) -> bool {
    winsec::confirm("Godri: download pedido pela IA", &download_question(url, file_name))
}

/// Shared by `open` and `goto`: joins every reason in one native box, logs one
/// answer and marks the site as allowed only on Yes. A No denies the whole move
/// and marks nothing. `from_host` is where the tab is; `None` for a new tab.
#[allow(clippy::too_many_arguments)]
fn navigate_gate(
    task: &mut guard::TaskSites,
    approved: &mut Approvals,
    from_host: Option<&str>,
    url: &str,
    blocked: bool,
    has_cookies: impl FnOnce(&str) -> Option<bool>,
    mut ask: impl FnMut(&str, &str) -> bool,
    mut log_answer: impl FnMut(bool),
    halted: impl FnOnce() -> Option<&'static str>,
) -> Result<(), &'static str> {
    if blocked {
        return Err("blocked_host");
    }
    let host = log::host_of(url);
    let mut reasons = Vec::new();
    if task.needs_question(from_host, url) {
        reasons.push(guard::Reason::LeaveTask);
    }
    if !approved.allows(&host) {
        if let Some(reason) = guard::Reason::for_cookies(has_cookies(url)) {
            reasons.push(reason);
        }
    }
    if !reasons.is_empty() {
        let yes = ask("Godri: a IA quer agir", &guard::question(&reasons, &host));
        log_answer(yes);
        if !yes {
            return Err("denied_by_user");
        }
    }
    if let Some(code) = halted() {
        return Err(code);
    }
    task.allow(url);
    approved.allow(&host);
    Ok(())
}

fn unix_now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

impl Gateway {
    /// One request line in, one response line out.
    pub fn handle_line(&self, line: &str, conn: &mut pipe::Conn) -> String {
        self.answer(line, conn).to_line()
    }

    /// Turns agent mode on or off (the Settings toggle). Turning it on creates
    /// the token on first use. Does nothing after "Parar IA".
    pub fn set_enabled(&self, on: bool) {
        if self.revoked.load(Ordering::SeqCst) {
            return;
        }
        let ready = on && self.load_token();
        self.live.store(ready, Ordering::SeqCst);
    }

    fn load_token(&self) -> bool {
        let Ok(token) = token::load_or_create() else { return false };
        self.token.lock().map(|mut t| *t = token).is_ok()
    }

    /// Why nothing runs right now, when nothing does.
    fn halted(&self) -> Option<&'static str> {
        if self.live.load(Ordering::SeqCst) {
            None
        } else if self.revoked.load(Ordering::SeqCst) {
            Some("revoked")
        } else {
            Some("disabled")
        }
    }

    fn answer(&self, line: &str, conn: &mut pipe::Conn) -> Response {
        if let Some(code) = self.halted() {
            conn.close = true;
            return Response::err(code);
        }
        let Ok(envelope) = proto::parse_envelope(line) else {
            conn.strike();
            return Response::err("bad_request");
        };
        if !self.token_matches(&envelope.token) {
            conn.strike();
            self.log_denied();
            return Response::err("unauthorized");
        }
        // The limit counts authenticated commands and their internal steps only:
        // strangers cannot use up the agent's budget.
        if !take_token(&self.limiter, Instant::now()) {
            return Response::err("rate_limited");
        }
        match envelope.into_cmd() {
            Ok(cmd) => self.dispatch(cmd),
            Err(code) => Response::err(code),
        }
    }

    /// Logs a refused token, at most once a second, so noise cannot push real history out of the log.
    fn log_denied(&self) {
        let now = Instant::now();
        let Ok(mut last) = self.last_denied_log.lock() else { return };
        if last.is_some_and(|t| now.duration_since(t) < Duration::from_secs(1)) {
            return;
        }
        *last = Some(now);
        log::append(&Entry { unix: unix_now(), cmd: "denied", tab: None, host: "-" });
    }

    fn token_matches(&self, offered: &str) -> bool {
        self.token.lock().is_ok_and(|t| token::accepts(&t, offered))
    }

    fn dispatch(&self, cmd: Cmd) -> Response {
        let id = cmd.tab_id();
        let mut real_href = String::new();
        if let Some(id) = id.filter(|_| cmd.touches_page()) {
            match self.vet_page(id) {
                Ok(href) => real_href = href,
                Err(stop) => return stop,
            }
        }
        if let Cmd::Status { id: Some(id) } = &cmd {
            let _ = self.vet_page(*id);
        }
        if let Some(stop) = self.ask_if_needed(&cmd) {
            return stop;
        }
        match cmd {
            Cmd::Type { id, selector, text } => self.type_text(id, selector, text),
            Cmd::Click { id, selector } => self.click(id, selector, &real_href),
            Cmd::Wait { id, target, timeout_ms } => {
                let budget = proto::wait_budget(timeout_ms);
                self.wait(id, &target, budget)
            }
            Cmd::Eval { id, js } => self.eval(id, js, &real_href),
            other => self.step(Op::Cmd(other)),
        }
    }

    /// Looks at the page before a command runs and returns where it really is
    /// (the page's own `location.href`, not what the browser last reported).
    /// A location in a private place, or on a host the user has not allowed
    /// (a redirect, a link, in-page navigation), stops the command and sends
    /// the tab to a blank page. When a login, card field, captcha or payment
    /// page is there (and the human has not just handled exactly that on this
    /// exact location), the tab goes to the human and the command is answered
    /// with `waiting_human`.
    fn vet_page(&self, id: u32) -> Result<String, Response> {
        let seen = self.step(Op::Detect { id });
        if !seen.ok {
            return Err(seen);
        }
        let data = seen.data.unwrap_or(Value::Null);
        let codes = data.get("codes").and_then(Value::as_array).map_or_else(Vec::new, |list| {
            list.iter().filter_map(Value::as_str).map(str::to_string).collect()
        });
        let href = data.get("href").and_then(Value::as_str).unwrap_or("").to_string();
        if let Some(stop) = self.confirm_location(&href) {
            self.step(Op::Quarantine { id });
            return Err(stop);
        }
        let decided = self.step(Op::Decide { id, codes, href: href.clone() });
        if !decided.ok {
            return Err(decided);
        }
        match decided.data.as_ref().and_then(|d| d.get("detected")).and_then(Value::as_str) {
            Some(reason) => Err(Response::err_with("waiting_human", json!({ "reason": reason }))),
            None => Ok(href),
        }
    }

    /// The same site rules as `open`, applied to where the tab really is.
    fn confirm_location(&self, href: &str) -> Option<Response> {
        approvals::site_of(href)?;
        self.confirm_site(href)
    }

    /// Commands that need the user's yes first: opening a site where they have
    /// cookies (or could not be checked), and leaving the task's sites. Scripts
    /// ask in `eval`, with their code. One box and one audit line per move.
    fn ask_if_needed(&self, cmd: &Cmd) -> Option<Response> {
        match cmd {
            Cmd::Open { url } => self.gate_navigation(None, None, url),
            Cmd::Goto { id, url } => {
                let from = self.step(Op::Cmd(Cmd::Status { id: Some(*id) }));
                let here = from.data.as_ref().and_then(|d| d.get("url")).and_then(Value::as_str).map(log::host_of);
                self.gate_navigation(Some(*id), here.as_deref(), url)
            }
            _ => None,
        }
    }

    /// Gathers every reason for `open`/`goto`, asks once and writes one `agent.log` line.
    fn gate_navigation(&self, id: Option<u32>, from_host: Option<&str>, url: &str) -> Option<Response> {
        let host = log::host_of(url);
        let blocked = resolves_inside_the_network(&host);
        let mut task = self.task.lock().ok()?;
        let mut approved = self.approved.lock().ok()?;
        let cookies_url = url.to_string();
        let result = navigate_gate(
            &mut task,
            &mut approved,
            from_host,
            url,
            blocked,
            |_| {
                let has = self.step(Op::HasCookies { url: cookies_url });
                has.data.as_ref().and_then(|d| d.get("has")).and_then(Value::as_bool)
            },
            |caption, text| self.ask(caption, text),
            |yes| log::append(&Entry { unix: unix_now(), cmd: guard::SideEffect::LeaveSite.log_word(yes), tab: id, host: &host }),
            || self.halted(),
        );
        result.err().map(Response::err)
    }

    /// A site the agent has not opened yet in this run: public address only
    /// (names are resolved, a name that points inside the network is refused),
    /// and the user decides when the profile holds cookies for it.
    fn confirm_site(&self, url: &str) -> Option<Response> {
        let host = log::host_of(url);
        if resolves_inside_the_network(&host) {
            return Some(Response::err("blocked_host"));
        }
        if self.approved.lock().is_ok_and(|a| a.allows(&host)) {
            return None;
        }
        let has = self.step(Op::HasCookies { url: url.to_string() });
        let has_cookies = has.data.as_ref().and_then(|d| d.get("has")).and_then(Value::as_bool);
        if approvals::needs_question(has_cookies) {
            let reason = guard::Reason::for_cookies(has_cookies).unwrap_or(guard::Reason::NewSite);
            let text = guard::question(&[reason], &host);
            if !self.ask("Godri: a IA quer abrir um site", &text) {
                return Some(Response::err("denied_by_user"));
            }
        }
        if let Some(code) = self.halted() {
            return Some(Response::err(code));
        }
        self.approved.lock().ok()?.allow(&host);
        None
    }

    /// A Yes/No box (default No); one at a time.
    fn ask(&self, caption: &str, text: &str) -> bool {
        let _one_at_a_time = self.asking.lock();
        winsec::confirm(caption, text)
    }

    /// Stops the agent for good: the token is replaced, the pipe closes, and
    /// every request is refused until the browser restarts.
    pub fn revoke(&self) {
        self.revoked.store(true, Ordering::SeqCst);
        self.live.store(false, Ordering::SeqCst);
        if let Ok(mut token) = self.token.lock() {
            *token = token::rotate().unwrap_or_default();
        }
        if let Some(server) = self.server.lock().ok().and_then(|mut s| s.take()) {
            server.stop();
        }
    }

    /// True until "Parar IA" is pressed.
    pub fn active(&self) -> bool {
        !self.revoked.load(Ordering::SeqCst)
    }

    /// Sends one step to the event loop and waits for its answer.
    /// Refused at once when agent mode was turned off or revoked meanwhile.
    fn step(&self, op: Op) -> Response {
        if let Some(code) = self.halted() {
            return Response::err(code);
        }
        // Internal steps (Detect/Decide/ClickFind/ClickApply) and wait probes
        // share the command budget, so a burst of clicks cannot bypass the cap.
        if !take_token(&self.limiter, Instant::now()) {
            return Response::err("rate_limited");
        }
        let (reply, answer) = mpsc::channel();
        let job = AgentJob { op, reply, live: self.live.clone() };
        if self.proxy.send_event(UserEvent::Agent(job)).is_err() {
            return Response::err("browser_closed");
        }
        answer.recv_timeout(STEP_TIMEOUT).unwrap_or_else(|_| Response::err("timeout"))
    }

    /// `type` in two steps: look at the element, apply the rules, then write.
    fn type_text(&self, id: u32, selector: String, text: String) -> Response {
        let nonce = self.nonce.fetch_add(1, Ordering::SeqCst);
        let found = self.step(Op::TypeFind { id, selector, nonce });
        if !found.ok {
            return found;
        }
        let facts: rules::ElementFacts = found.data.and_then(|d| serde_json::from_value(d).ok()).unwrap_or_default();
        if let Some(refusal) = rules::refuse_type(&facts) {
            self.step(Op::TypeAbort { id, nonce });
            return Response::err(refusal);
        }
        self.step(Op::TypeApply { id, nonce, text })
    }

    /// `eval`: every script needs the user's yes, in a box the page cannot reach that shows the
    /// code. The yes is for this script once, never remembered per site: the check on cookies and
    /// storage only covers code that runs at once, so timers, promises and event handlers could
    /// slip past it, and the box is what keeps them out. The guard stays as a second line.
    fn eval(&self, id: u32, js: String, page_href: &str) -> Response {
        if let Some(code) = self.halted() {
            return Response::err(code);
        }
        let host = log::host_of(page_href);
        let gate = guard::eval_gate(&host, &js, |question| {
            let _one_at_a_time = self.asking.lock();
            if self.halted().is_some() {
                return false;
            }
            let yes = winsec::confirm("Godri: a IA quer executar um script", question);
            log::append(&Entry { unix: unix_now(), cmd: guard::SideEffect::RunScript.log_word(yes), tab: Some(id), host: &host });
            yes
        });
        let secrets = match gate {
            Ok(secrets) => secrets,
            Err(code) => return Response::err(code),
        };
        if let Some(code) = self.halted() {
            return Response::err(code);
        }
        // The box can stay open for minutes: look at the page again, and run only if it is
        // still exactly where the user saw it.
        match self.vet_page(id) {
            Ok(href) if href == page_href => {}
            Ok(_) => return Response::err("page_changed"),
            Err(stop) => return stop,
        }
        self.step(Op::Eval { id, js, host, secrets })
    }

    /// `click` in two steps: look at the control, ask the human when the click has a
    /// side effect (`guard`), then click only if the control is still the one approved.
    fn click(&self, id: u32, selector: String, page_href: &str) -> Response {
        let nonce = self.nonce.fetch_add(1, Ordering::SeqCst);
        let found = self.step(Op::ClickFind { id, selector, nonce });
        if !found.ok {
            return found;
        }
        let facts: guard::ClickFacts = found.data.and_then(|d| serde_json::from_value(d).ok()).unwrap_or_default();
        if !facts.found {
            // Facts that did not parse leave a mark on the page; clear it.
            self.step(Op::ClickAbort { id, nonce });
            return Response::err(if facts.error.is_empty() { "not_found" } else { "bad_selector" });
        }
        let host = log::host_of(page_href);
        match guard::classify_click(&facts, &host) {
            guard::Verdict::Allow => {}
            guard::Verdict::Refuse(code) => {
                self.step(Op::ClickAbort { id, nonce });
                return Response::err(code);
            }
            guard::Verdict::Ask(effect) => {
                if !self.confirm_effect(Some(id), effect, &host, &facts.label) {
                    self.step(Op::ClickAbort { id, nonce });
                    return Response::err("denied_by_user");
                }
            }
        }
        self.step(Op::ClickApply { id, nonce, fp: facts.fp })
    }

    /// Asks in a native box the page cannot reach, and writes the answer (kind of action and
    /// host only) to the audit log.
    fn confirm_effect(&self, id: Option<u32>, effect: guard::SideEffect, host: &str, label: &str) -> bool {
        let yes = self.ask("Godri: a IA quer agir", &guard::effect_question(effect, host, label));
        log::append(&Entry { unix: unix_now(), cmd: effect.log_word(yes), tab: id, host });
        yes
    }

    /// `wait`: polls from this thread so the event loop stays free.
    fn wait(&self, id: u32, target: &str, budget_ms: u64) -> Response {
        let deadline = Instant::now() + Duration::from_millis(budget_ms);
        let wanted = WaitTarget::parse(target);
        let mut answer = self.step(Op::Cmd(Cmd::Wait { id, target: target.to_string(), timeout_ms: None }));
        loop {
            if !answer.ok || is_ready(answer.data.as_ref()) {
                return answer;
            }
            if Instant::now() >= deadline {
                return Response::err("timeout");
            }
            std::thread::sleep(proto::POLL_INTERVAL);
            answer = self.step(Op::Probe { id, target: wanted.clone() });
        }
    }
}

/// True when `host` is a name whose address is private, loopback or link-local
/// (a public-looking name that points into the user's network). Names that do
/// not resolve are left to the page to fail on.
fn resolves_inside_the_network(host: &str) -> bool {
    let Ok(mut addresses) = (host, 443).to_socket_addrs() else { return false };
    addresses.any(|a| rules::is_blocked_ip(a.ip()))
}

/// Takes one token from the pipe's limiter, for a command or an internal step.
fn take_token(limiter: &Mutex<proto::RateLimiter>, now: Instant) -> bool {
    limiter.lock().is_ok_and(|mut l| l.allow(now))
}

fn is_ready(data: Option<&Value>) -> bool {
    data.and_then(|d| d.get("ready")).and_then(Value::as_bool) == Some(true)
}

#[cfg(test)]
mod tests {
    use super::{download_question, navigate_gate, take_token};
    use crate::agent::approvals::Approvals;
    use crate::agent::guard::TaskSites;
    use std::sync::Mutex;
    use std::time::Instant;

    use crate::agent::proto::RateLimiter;

    #[test]
    fn goto_to_a_new_site_with_cookies_asks_once_with_both_reasons() {
        let mut task = TaskSites::default();
        task.allow("https://a.example/");
        let mut approved = Approvals::default();
        approved.allow("a.example");
        let (mut asked, mut logged) = (Vec::new(), Vec::new());
        let result = navigate_gate(
            &mut task,
            &mut approved,
            Some("a.example"),
            "https://b.example/x",
            false,
            |_| Some(true),
            |_caption, text| {
                asked.push(text.to_string());
                true
            },
            |yes| logged.push(yes),
            || None,
        );
        assert_eq!(result, Ok(()));
        assert_eq!(asked.len(), 1, "one box for both reasons: {asked:?}");
        assert!(asked[0].contains("b.example"), "{}", asked[0]);
        assert!(asked[0].contains("cookies"), "{}", asked[0]);
        assert!(asked[0].contains("fora dos sites da tarefa"), "{}", asked[0]);
        assert!(asked[0].ends_with("Permitir?"));
        assert_eq!(logged, vec![true], "one log line");
        assert!(!task.needs_question(Some("a.example"), "https://b.example/x"), "approved site joins the task");
        assert!(approved.allows("b.example"));
    }

    #[test]
    fn a_no_on_the_single_box_denies_everything_and_marks_no_site() {
        let mut task = TaskSites::default();
        task.allow("https://a.example/");
        let mut approved = Approvals::default();
        approved.allow("a.example");
        let (mut calls, mut logged) = (0, Vec::new());
        let result = navigate_gate(
            &mut task,
            &mut approved,
            Some("a.example"),
            "https://b.example/x",
            false,
            |_| Some(true),
            |_, _| {
                calls += 1;
                false
            },
            |yes| logged.push(yes),
            || None,
        );
        assert_eq!(result, Err("denied_by_user"));
        assert_eq!(calls, 1);
        assert_eq!(logged, vec![false]);
        assert!(task.needs_question(Some("a.example"), "https://b.example/x"), "denied site is not in the task");
        assert!(!approved.allows("b.example"));
    }

    #[test]
    fn open_to_a_site_with_cookies_asks_once_and_unknown_cookies_says_new_site() {
        let mut task = TaskSites::default();
        let mut approved = Approvals::default();
        let mut asked = Vec::new();
        let result = navigate_gate(
            &mut task,
            &mut approved,
            None,
            "https://b.example/",
            false,
            |_| None,
            |_, text| {
                asked.push(text.to_string());
                true
            },
            |_| {},
            || None,
        );
        assert_eq!(result, Ok(()));
        assert_eq!(asked.len(), 1);
        assert!(asked[0].contains("cookies"), "{}", asked[0]);
        assert!(asked[0].contains("site novo"), "{}", asked[0]);
        assert!(!asked[0].contains("fora dos sites da tarefa"), "{}", asked[0]);
    }

    #[test]
    fn a_private_host_is_refused_before_any_question() {
        let mut task = TaskSites::default();
        let mut approved = Approvals::default();
        let mut asked = 0;
        let result = navigate_gate(
            &mut task,
            &mut approved,
            None,
            "http://192.168.0.1/",
            true,
            |_| Some(true),
            |_, _| {
                asked += 1;
                true
            },
            |_| panic!("must not log without a question"),
            || None,
        );
        assert_eq!(result, Err("blocked_host"));
        assert_eq!(asked, 0);
        assert!(!approved.allows("192.168.0.1"));
    }

    #[test]
    fn click_internal_steps_count_against_the_rate_limit() {
        // One click costs the command token plus Detect, Decide, ClickFind, ClickApply.
        let start = Instant::now();
        let limiter = Mutex::new(RateLimiter::new(20, start));
        let cost = 5;
        let mut clicks = 0;
        for _ in 0..20 {
            if (0..cost).all(|_| take_token(&limiter, start)) {
                clicks += 1;
            }
        }
        assert_eq!(clicks, 4);
        assert!(!take_token(&limiter, start));
    }

    #[test]
    fn wait_probes_count_against_the_rate_limit() {
        let start = Instant::now();
        let limiter = Mutex::new(RateLimiter::new(20, start));
        // The wait command itself takes one token, then probes take one each.
        assert!(take_token(&limiter, start));
        let probes = (0..100).filter(|_| take_token(&limiter, start)).count();
        assert_eq!(probes, 19);
    }

    #[test]
    fn the_download_question_hides_direction_overrides_and_control_characters() {
        let text = download_question("https://dl.example.com/x", "cod\u{202e}fdp.exe\nnote");
        assert!(text.contains("dl.example.com") && text.contains("codfdp.exenote"));
        assert!(!text.contains('\u{202e}') && !text.contains("exe\nnote"));
    }

    #[test]
    fn a_long_download_name_is_cut() {
        assert!(download_question("https://a.b/", &"x".repeat(500)).len() < 300);
    }
}
