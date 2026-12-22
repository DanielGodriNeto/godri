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

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, AtomicUsize, Ordering};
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

use crate::tabs::Tabs;
use crate::UserEvent;

/// Commands per second the pipe accepts.
const RATE_PER_SECOND: u32 = 20;
/// Longest a single step may take on the event loop.
const STEP_TIMEOUT: Duration = Duration::from_secs(30);
/// A question nobody answers in this time is a No.
const ASK_TIMEOUT: Duration = Duration::from_secs(60);
/// How often a waiting thread looks for "Parar IA".
const STOP_POLL: Duration = Duration::from_millis(50);

/// The session answer: not asked yet, yes, no.
const UNASKED: u8 = 0;
const ALLOWED: u8 = 1;
const DENIED: u8 = 2;

const CONSENT_QUESTION: &str = "Um programa neste computador quer usar o agente do Godri nesta sessão.\n\nEle poderá abrir sites com os seus logins e ler o texto das páginas nas abas dele.\n\nPermitir?";

/// What v1 lets the agent do: read and move around its own tabs. Anything not
/// listed here, including commands added later, is refused.
fn available_in_v1(cmd: &Cmd) -> bool {
    matches!(
        cmd,
        Cmd::Open { .. }
            | Cmd::Goto { .. }
            | Cmd::Tabs {}
            | Cmd::Read { .. }
            | Cmd::Status { .. }
            | Cmd::Wait { .. }
            | Cmd::Close { .. }
            // Only gives the tab to the user: it can restrict the agent, never widen it.
            | Cmd::Handoff { .. }
    )
}

/// What the native UI shows about the agent. "Parar" is [`Gateway::revoke`];
/// "Devolver" is `Tabs::agent_resume` with the id of the waiting tab.
#[allow(dead_code)] // the native UI is wired up later
#[derive(Debug, PartialEq)]
pub enum AgentState {
    /// Disabled, stopped, or no program allowed in this session.
    Off,
    Connected,
    Working,
    /// `Some`: that tab is with the user. `None`: a Yes/No box is open.
    WaitingForYou(Option<u32>),
}

/// Marks the native box as closed, however its thread ends.
struct BoxOpen(Arc<AtomicBool>);

impl Drop for BoxOpen {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// Authenticates requests on the pipe threads and forwards them to the event loop.
pub struct Gateway {
    host: Host,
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
    /// A box is on screen, maybe one already given up on.
    box_open: Arc<AtomicBool>,
    /// The user's answer for this session, and the lock that asks only once.
    consent: AtomicU8,
    consenting: Mutex<()>,
    /// Grows on every stop: whatever started before it is discarded.
    epoch: AtomicU64,
    /// Requests being served.
    busy: AtomicUsize,
    /// How long a box may stay unanswered before it counts as No.
    ask_timeout: Duration,
    /// Sites the user allowed the agent to open in this run.
    approved: Mutex<Approvals>,
    /// Sites the task may reach; anything else needs the user's yes (`guard`).
    task: Mutex<guard::TaskSites>,
    /// When a `denied` line was last logged (at most one per second).
    last_denied_log: Mutex<Option<Instant>>,
}

/// What the gateway needs from outside; tests replace it so they touch no
/// window, token file or log of the user.
struct Host {
    post: Box<dyn Fn(AgentJob) -> bool + Send + Sync>,
    confirm: Arc<dyn Fn(&str, &str) -> bool + Send + Sync>,
    rotate: Box<dyn Fn() -> String + Send + Sync>,
    audit: Box<dyn Fn(&Entry) + Send + Sync>,
}

/// Starts the pipe. It exists from launch but refuses every request with
/// `disabled` until agent mode is on (opt-in, off by default); the token file
/// is only created when it is turned on. `None` when the pipe cannot start
/// (for example another Godri already owns it); the browser runs on without it.
pub fn start(proxy: EventLoopProxy<UserEvent>, enabled: bool) -> Option<Arc<Gateway>> {
    let host = Host {
        post: Box::new(move |job| proxy.send_event(UserEvent::Agent(job)).is_ok()),
        confirm: Arc::new(winsec::confirm),
        rotate: Box::new(|| token::rotate().unwrap_or_default()),
        audit: Box::new(log::append),
    };
    let gateway = Arc::new(Gateway::new(host));
    gateway.set_enabled(enabled);
    let handler = gateway.clone();
    let server = pipe::start(Arc::new(move |line, conn| handler.handle_line(line, conn))).ok()?;
    *gateway.server.lock().ok()? = Some(server);
    Some(gateway)
}

/// Shared by `open` and `goto`: joins every reason in one native box, logs one
/// answer and remembers the site as approved only on Yes. A No denies the whole move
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
    if !reasons.is_empty() {
        task.allow(url);
        approved.allow(&host);
    } else if from_host.is_none() {
        // The first site still bounds the task; it is not an approval.
        task.allow(url);
    }
    Ok(())
}

fn unix_now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

impl Gateway {
    fn new(host: Host) -> Self {
        Self {
            host,
            token: Mutex::new(String::new()),
            limiter: Mutex::new(proto::RateLimiter::new(RATE_PER_SECOND, Instant::now())),
            revoked: AtomicBool::new(false),
            live: Arc::new(AtomicBool::new(false)),
            server: Mutex::new(None),
            nonce: AtomicU64::new(unix_now() as u64),
            asking: Mutex::new(()),
            box_open: Arc::default(),
            consent: AtomicU8::new(UNASKED),
            consenting: Mutex::new(()),
            epoch: AtomicU64::new(0),
            busy: AtomicUsize::new(0),
            ask_timeout: ASK_TIMEOUT,
            approved: Mutex::new(Approvals::default()),
            task: Mutex::new(guard::TaskSites::default()),
            last_denied_log: Mutex::new(None),
        }
    }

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
        if self.live.swap(ready, Ordering::SeqCst) && !ready {
            self.forget_session();
        }
    }

    /// Drops the session answer, the approved sites and everything still in
    /// flight. The epoch moves first, so a waiting thread frees the locks.
    fn forget_session(&self) {
        self.epoch.fetch_add(1, Ordering::SeqCst);
        self.consent.store(UNASKED, Ordering::SeqCst);
        if let Ok(mut task) = self.task.lock() {
            *task = guard::TaskSites::default();
        }
        if let Ok(mut approved) = self.approved.lock() {
            *approved = Approvals::default();
        }
    }

    /// The first request of a session needs the user's yes; the answer holds
    /// until agent mode is turned off, stopped or the browser restarts.
    fn consented(&self, epoch: u64) -> bool {
        let _one_question = self.consenting.lock();
        match self.consent.load(Ordering::SeqCst) {
            ALLOWED => true,
            DENIED => false,
            // The box of an earlier session is still on screen: refuse this
            // request without recording an answer the user never gave.
            _ if self.box_open.load(Ordering::SeqCst) => false,
            _ => {
                let yes = self.ask("Godri: agente quer se conectar", CONSENT_QUESTION);
                if self.epoch.load(Ordering::SeqCst) != epoch {
                    return false;
                }
                self.consent.store(if yes { ALLOWED } else { DENIED }, Ordering::SeqCst);
                let cmd = if yes { "allow_session" } else { "deny_session" };
                (self.host.audit)(&Entry { unix: unix_now(), cmd, tab: None, host: "-" });
                yes
            }
        }
    }

    /// The state for the native UI.
    #[allow(dead_code)] // the native UI is wired up later
    pub fn state(&self, tabs: &Tabs) -> AgentState {
        let waiting = tabs.agent_infos().iter().find(|t| t.waiting.is_some()).map(|t| t.id);
        self.state_with(waiting)
    }

    fn state_with(&self, waiting_tab: Option<u32>) -> AgentState {
        if self.halted().is_some() {
            AgentState::Off
        } else if self.box_open.load(Ordering::SeqCst) {
            AgentState::WaitingForYou(None)
        } else if self.consent.load(Ordering::SeqCst) != ALLOWED {
            AgentState::Off
        } else if waiting_tab.is_some() {
            AgentState::WaitingForYou(waiting_tab)
        } else if self.busy.load(Ordering::SeqCst) > 0 {
            AgentState::Working
        } else {
            AgentState::Connected
        }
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
        let cmd = match envelope.into_cmd() {
            Ok(cmd) => cmd,
            Err(code) => return Response::err(code),
        };
        // Before anything happens, the question to the user included.
        if !available_in_v1(&cmd) {
            return Response::err_with("not_available", json!({ "message": "não disponível nesta versão" }));
        }
        let epoch = self.epoch.load(Ordering::SeqCst);
        self.busy.fetch_add(1, Ordering::SeqCst);
        let response = if self.consented(epoch) { self.dispatch(cmd) } else { Response::err("denied_by_user") };
        self.busy.fetch_sub(1, Ordering::SeqCst);
        if self.epoch.load(Ordering::SeqCst) != epoch {
            // Stopped while this was running: the late answer is not delivered.
            conn.close = true;
            return Response::err(self.halted().unwrap_or("cancelled"));
        }
        response
    }

    /// Logs a refused token, at most once a second, so noise cannot push real history out of the log.
    fn log_denied(&self) {
        let now = Instant::now();
        let Ok(mut last) = self.last_denied_log.lock() else { return };
        if last.is_some_and(|t| now.duration_since(t) < Duration::from_secs(1)) {
            return;
        }
        *last = Some(now);
        (self.host.audit)(&Entry { unix: unix_now(), cmd: "denied", tab: None, host: "-" });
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
            |yes| (self.host.audit)(&Entry { unix: unix_now(), cmd: guard::SideEffect::LeaveSite.log_word(yes), tab: id, host: &host }),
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
        let asked = approvals::needs_question(has_cookies);
        if asked {
            let reason = guard::Reason::for_cookies(has_cookies).unwrap_or(guard::Reason::NewSite);
            let text = guard::question(&[reason], &host);
            if !self.ask("Godri: a IA quer abrir um site", &text) {
                return Some(Response::err("denied_by_user"));
            }
        }
        if let Some(code) = self.halted() {
            return Some(Response::err(code));
        }
        if asked {
            self.approved.lock().ok()?.allow(&host);
        }
        None
    }

    /// A Yes/No box (default No); one at a time, on its own thread so this one
    /// can give up. No answer in time, a box that cannot open, one still on
    /// screen or "Parar IA" all count as No; a late answer is ignored.
    fn ask(&self, caption: &str, text: &str) -> bool {
        let _one_at_a_time = self.asking.lock();
        let epoch = self.epoch.load(Ordering::SeqCst);
        if self.halted().is_some() || self.box_open.swap(true, Ordering::SeqCst) {
            return false;
        }
        let open = BoxOpen(self.box_open.clone());
        let (confirm, caption, text) = (self.host.confirm.clone(), caption.to_string(), text.to_string());
        let (reply, answer) = mpsc::channel();
        let asked = std::thread::Builder::new().name("agent-ask".into()).spawn(move || {
            let yes = confirm(&caption, &text);
            drop(open);
            let _ = reply.send(yes);
        });
        asked.is_ok() && self.wait_for(&answer, self.ask_timeout, epoch) == Some(true)
    }

    /// The next message, or `None` after `limit`, a dead sender or "Parar IA".
    fn wait_for<T>(&self, from: &mpsc::Receiver<T>, limit: Duration, epoch: u64) -> Option<T> {
        let deadline = Instant::now() + limit;
        while self.epoch.load(Ordering::SeqCst) == epoch && Instant::now() < deadline {
            match from.recv_timeout(STOP_POLL) {
                Ok(message) => return Some(message),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        None
    }

    /// "Parar IA". Stops the agent for good: what is waiting is cancelled, late
    /// answers are dropped, the token is replaced, the pipe closes, the agent's
    /// tabs are closed and every request is refused until the browser restarts.
    pub fn revoke(&self) {
        self.revoked.store(true, Ordering::SeqCst);
        self.live.store(false, Ordering::SeqCst);
        self.forget_session();
        let (reply, _) = mpsc::channel();
        (self.host.post)(AgentJob { op: Op::CloseAll, reply, live: self.live.clone() });
        if let Ok(mut token) = self.token.lock() {
            *token = (self.host.rotate)();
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
        let epoch = self.epoch.load(Ordering::SeqCst);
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
        if !(self.host.post)(job) {
            return Response::err("browser_closed");
        }
        self.wait_for(&answer, STEP_TIMEOUT, epoch).unwrap_or_else(|| Response::err(self.halted().unwrap_or("timeout")))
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
        (self.host.audit)(&Entry { unix: unix_now(), cmd: effect.log_word(yes), tab: id, host });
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
    use super::{navigate_gate, take_token};
    use crate::agent::approvals::Approvals;
    use crate::agent::guard::TaskSites;
    use std::sync::Mutex;
    use std::time::Instant;

    use crate::agent::proto::RateLimiter;

    mod channel {
        use super::super::*;
        use std::sync::atomic::AtomicUsize;

        const TOKEN: &str = "abababababababababababababababababababababababababababababababab";

        #[derive(Default)]
        struct Seen {
            ops: Mutex<Vec<&'static str>>,
            asked: AtomicUsize,
        }

        fn name(op: &Op) -> &'static str {
            match op {
                Op::Cmd(cmd) => cmd.name(),
                Op::HasCookies { .. } => "has_cookies",
                Op::Detect { .. } => "detect",
                Op::Decide { .. } => "decide",
                Op::Probe { .. } => "probe",
                Op::CloseAll => "close_all",
                _ => "other",
            }
        }

        fn reply_to(job: AgentJob) {
            let data = match job.op {
                Op::HasCookies { .. } => json!({ "has": false }),
                Op::Detect { .. } => json!({ "codes": [], "href": "" }),
                Op::Decide { .. } => json!({ "detected": null }),
                _ => json!({ "ready": true }),
            };
            let _ = job.reply.send(Response::ok(data));
        }

        /// A gateway with agent mode on. `answer` is the user; `page` is the browser.
        fn gateway(
            answer: impl Fn() -> bool + Send + Sync + 'static,
            page: impl Fn(AgentJob) + Send + Sync + 'static,
        ) -> (Arc<Gateway>, Arc<Seen>) {
            let seen = Arc::new(Seen::default());
            let (ops, asked) = (seen.clone(), seen.clone());
            let host = Host {
                post: Box::new(move |job| {
                    ops.ops.lock().unwrap().push(name(&job.op));
                    page(job);
                    true
                }),
                confirm: Arc::new(move |_, _| {
                    asked.asked.fetch_add(1, Ordering::SeqCst);
                    answer()
                }),
                rotate: Box::new(String::new),
                audit: Box::new(|_| {}),
            };
            let mut gateway = Gateway::new(host);
            gateway.ask_timeout = Duration::from_millis(300);
            *gateway.token.lock().unwrap() = TOKEN.to_string();
            gateway.live.store(true, Ordering::SeqCst);
            (Arc::new(gateway), seen)
        }

        fn send(gateway: &Gateway, cmd: &str, args: Value) -> Value {
            let line = json!({ "token": TOKEN, "cmd": cmd, "args": args }).to_string();
            serde_json::from_str(&gateway.handle_line(&line, &mut pipe::Conn::default())).unwrap()
        }

        fn until(what: impl Fn() -> bool) {
            let start = Instant::now();
            while !what() {
                assert!(start.elapsed() < Duration::from_secs(5), "gave up waiting");
                std::thread::sleep(Duration::from_millis(5));
            }
        }

        #[test]
        fn every_forbidden_command_is_refused_without_any_effect() {
            let (gateway, seen) = gateway(|| true, reply_to);
            for (cmd, args) in [
                ("click", json!({ "id": 1, "selector": "#a" })),
                ("type", json!({ "id": 1, "selector": "#a", "text": "x" })),
                ("eval", json!({ "id": 1, "js": "1" })),
                ("screenshot", json!({ "id": 1, "file": "C:\\x.png" })),
            ] {
                let reply = send(&gateway, cmd, args);
                assert_eq!(reply["error"], "not_available", "{cmd}: {reply}");
                assert_eq!(reply["data"]["message"], "não disponível nesta versão", "{cmd}");
            }
            assert!(seen.ops.lock().unwrap().is_empty(), "nothing reached the browser: {:?}", seen.ops.lock().unwrap());
            assert_eq!(seen.asked.load(Ordering::SeqCst), 0, "and nothing was asked");
        }

        #[test]
        fn the_session_is_asked_about_once_and_read_only_commands_then_run() {
            let (gateway, seen) = gateway(|| true, reply_to);
            assert_eq!(send(&gateway, "tabs", json!({}))["ok"], true);
            assert_eq!(send(&gateway, "read", json!({ "id": 1 }))["ok"], true);
            assert_eq!(seen.asked.load(Ordering::SeqCst), 1);
        }

        #[test]
        fn a_no_denies_the_session_without_touching_the_browser_or_asking_again() {
            let (gateway, seen) = gateway(|| false, reply_to);
            assert_eq!(send(&gateway, "tabs", json!({}))["error"], "denied_by_user");
            assert_eq!(send(&gateway, "open", json!({ "url": "https://a.invalid/" }))["error"], "denied_by_user");
            assert_eq!(seen.asked.load(Ordering::SeqCst), 1);
            assert!(seen.ops.lock().unwrap().is_empty());
        }

        #[test]
        fn turning_the_mode_back_on_with_a_box_open_does_not_store_a_no() {
            let (release, held) = mpsc::channel::<()>();
            let held = Mutex::new(held);
            let first = AtomicBool::new(true);
            let answer = move || {
                if first.swap(false, Ordering::SeqCst) {
                    let _ = held.lock().unwrap().recv();
                }
                true
            };
            let (gateway, seen) = gateway(answer, reply_to);
            let other = gateway.clone();
            let old = std::thread::spawn(move || send(&other, "tabs", json!({})));
            until(|| seen.asked.load(Ordering::SeqCst) == 1);
            gateway.set_enabled(false);
            gateway.live.store(true, Ordering::SeqCst);
            assert_eq!(send(&gateway, "tabs", json!({}))["ok"], false, "the old box is still on screen");
            release.send(()).unwrap();
            old.join().unwrap();
            until(|| !gateway.box_open.load(Ordering::SeqCst));
            assert_eq!(send(&gateway, "tabs", json!({}))["ok"], true, "asked now, not remembered as No");
            assert_eq!(seen.asked.load(Ordering::SeqCst), 2);
        }

        #[test]
        fn a_visit_without_cookies_does_not_approve_the_site() {
            let mut task = guard::TaskSites::default();
            let mut approved = Approvals::default();
            let result = navigate_gate(&mut task, &mut approved, None, "https://a.invalid/", false, |_| Some(false), |_, _| panic!("nothing to ask"), |_| {}, || None);
            assert_eq!(result, Ok(()));
            assert!(!approved.allows("a.invalid"));
            assert!(task.needs_question(None, "https://b.invalid/"), "still the first site of the task");
        }

        #[test]
        fn the_real_site_of_a_page_is_not_approved_without_a_yes() {
            let (gateway, _) = gateway(|| true, reply_to);
            assert!(gateway.confirm_site("https://93.184.216.34/").is_none());
            assert!(!gateway.approved.lock().unwrap().allows("93.184.216.34"));
        }

        #[test]
        fn turning_the_mode_off_forgets_approved_and_task_sites() {
            let (gateway, _) = gateway(|| true, reply_to);
            gateway.approved.lock().unwrap().allow("a.invalid");
            gateway.task.lock().unwrap().allow("https://a.invalid/");
            gateway.set_enabled(false);
            assert!(!gateway.approved.lock().unwrap().allows("a.invalid"));
            assert!(!gateway.task.lock().unwrap().needs_question(None, "https://b.invalid/"));
        }

        #[test]
        fn no_answer_in_time_is_a_no() {
            let slow = || {
                std::thread::sleep(Duration::from_secs(2));
                true
            };
            let (gateway, seen) = gateway(slow, reply_to);
            let start = Instant::now();
            assert_eq!(send(&gateway, "tabs", json!({}))["error"], "denied_by_user");
            assert!(start.elapsed() < Duration::from_secs(1));
            assert!(seen.ops.lock().unwrap().is_empty());
        }

        #[test]
        fn a_box_that_cannot_open_is_a_no() {
            let (gateway, seen) = gateway(|| panic!("no desktop"), reply_to);
            assert_eq!(send(&gateway, "tabs", json!({}))["error"], "denied_by_user");
            assert!(seen.ops.lock().unwrap().is_empty());
        }

        #[test]
        fn stop_ends_a_wait_for_the_user_and_a_late_yes_changes_nothing() {
            let slow = || {
                std::thread::sleep(Duration::from_millis(200));
                true
            };
            let (gateway, seen) = gateway(slow, reply_to);
            let other = gateway.clone();
            let waiting = std::thread::spawn(move || send(&other, "tabs", json!({})));
            until(|| seen.asked.load(Ordering::SeqCst) == 1);
            gateway.revoke();
            assert_eq!(waiting.join().unwrap()["error"], "revoked");
            std::thread::sleep(Duration::from_millis(300));
            assert!(!seen.ops.lock().unwrap().contains(&"tabs"));
        }

        #[test]
        fn a_reply_that_arrives_after_stop_is_dropped() {
            let held: Arc<Mutex<Vec<AgentJob>>> = Arc::default();
            let keep = held.clone();
            let (gateway, _) = gateway(|| true, move |job| keep.lock().unwrap().push(job));
            let other = gateway.clone();
            let waiting = std::thread::spawn(move || send(&other, "tabs", json!({})));
            until(|| !held.lock().unwrap().is_empty());
            gateway.revoke();
            let _ = held.lock().unwrap()[0].reply.send(Response::ok(json!({ "tabs": ["secret"] })));
            let reply = waiting.join().unwrap();
            assert_eq!(reply["error"], "revoked", "{reply}");
            assert!(reply.get("data").is_none());
        }

        #[test]
        fn only_the_listed_commands_exist_in_v1() {
            for cmd in [
                Cmd::Open { url: String::new() },
                Cmd::Goto { id: 1, url: String::new() },
                Cmd::Tabs {},
                Cmd::Read { id: 1 },
                Cmd::Status { id: None },
                Cmd::Wait { id: 1, target: String::new(), timeout_ms: None },
                Cmd::Close { id: 1 },
                Cmd::Handoff { id: 1, reason: None },
            ] {
                assert!(available_in_v1(&cmd), "{}", cmd.name());
            }
        }

        #[test]
        fn the_ui_state_follows_the_session() {
            let (gateway, _) = gateway(|| true, reply_to);
            assert_eq!(gateway.state_with(None), AgentState::Off);
            send(&gateway, "tabs", json!({}));
            assert_eq!(gateway.state_with(None), AgentState::Connected);
            assert_eq!(gateway.state_with(Some(4)), AgentState::WaitingForYou(Some(4)));
            gateway.busy.store(1, Ordering::SeqCst);
            assert_eq!(gateway.state_with(None), AgentState::Working);
            gateway.revoke();
            assert_eq!(gateway.state_with(None), AgentState::Off);
        }

        #[test]
        fn turning_agent_mode_off_forgets_the_yes() {
            let (gateway, seen) = gateway(|| true, reply_to);
            send(&gateway, "tabs", json!({}));
            gateway.set_enabled(false);
            gateway.live.store(true, Ordering::SeqCst);
            send(&gateway, "tabs", json!({}));
            assert_eq!(seen.asked.load(Ordering::SeqCst), 2);
        }

        #[test]
        fn stop_asks_the_browser_to_close_the_agent_tabs() {
            let (gateway, seen) = gateway(|| true, reply_to);
            gateway.revoke();
            assert_eq!(*seen.ops.lock().unwrap(), ["close_all"]);
        }
    }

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
}
