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

use std::collections::HashMap;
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

/// Wakes pipe threads blocked in `wait`. The event loop and page-script callbacks
/// notify it when a page may have changed.
#[derive(Clone)]
pub struct WaitSignal {
    inner: Arc<WaitSignalInner>,
}

struct WaitSignalInner {
    next: AtomicU64,
    waiters: Mutex<HashMap<u64, Waiter>>,
}

struct Waiter {
    #[allow(dead_code)]
    tab: u32,
    #[allow(dead_code)]
    target: WaitTarget,
    wake: mpsc::SyncSender<()>,
}

impl WaitSignal {
    fn new() -> Self {
        Self { inner: Arc::new(WaitSignalInner { next: AtomicU64::new(0), waiters: Mutex::new(HashMap::new()) }) }
    }

    fn register(&self, tab: u32, target: WaitTarget) -> (u64, mpsc::Receiver<()>) {
        // Capacity 1: a burst of page events coalesces into one wakeup.
        let (wake, receiver) = mpsc::sync_channel(1);
        let token = self.inner.next.fetch_add(1, Ordering::Relaxed);
        if let Ok(mut waiters) = self.inner.waiters.lock() {
            waiters.insert(token, Waiter { tab, target, wake });
        }
        (token, receiver)
    }

    fn unregister(&self, token: u64) {
        if let Ok(mut waiters) = self.inner.waiters.lock() {
            waiters.remove(&token);
        }
    }

    pub fn notify(&self) {
        if let Ok(waiters) = self.inner.waiters.lock() {
            for waiter in waiters.values() {
                let _ = waiter.wake.try_send(());
            }
        }
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.inner.waiters.lock().map_or(0, |waiters| waiters.len())
    }
}

/// Authenticates requests on the pipe threads and forwards them to the event loop.
pub struct Gateway {
    proxy: EventLoopProxy<UserEvent>,
    token: Mutex<String>,
    limiter: Mutex<proto::RateLimiter>,
    /// Waiters to wake when a page may have changed.
    waits: WaitSignal,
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
        waits: WaitSignal::new(),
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
    /// cookies, and leaving the task's sites. Scripts ask in `eval`, with their code.
    fn ask_if_needed(&self, cmd: &Cmd) -> Option<Response> {
        match cmd {
            Cmd::Open { url } => self.confirm_task_site(None, url).or_else(|| self.confirm_site(url)),
            Cmd::Goto { id, url } => {
                let from = self.step(Op::Cmd(Cmd::Status { id: Some(*id) }));
                let here = from.data.as_ref().and_then(|d| d.get("url")).and_then(Value::as_str).map(log::host_of);
                self.confirm_task_site(Some((*id, here)), url).or_else(|| self.confirm_site(url))
            }
            _ => None,
        }
    }

    /// A move to a site outside the task (`guard::TaskSites`) needs the user's yes.
    /// `from` is the tab and the host it is on; `None` for a new tab.
    fn confirm_task_site(&self, from: Option<(u32, Option<String>)>, url: &str) -> Option<Response> {
        let here = from.as_ref().and_then(|(_, host)| host.as_deref());
        let ask = self.task.lock().ok()?.needs_question(here, url);
        if ask {
            let (to, id) = (log::host_of(url), from.as_ref().map(|(id, _)| *id));
            let label = format!("{} -> {to}", here.unwrap_or("nova aba"));
            if !self.confirm_effect(id, guard::SideEffect::LeaveSite, &to, &label) {
                return Some(Response::err("denied_by_user"));
            }
        }
        self.task.lock().ok()?.allow(url);
        None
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
            let text = format!(
                "A IA quer abrir {host}.\n\nO Godri tem cookies deste site (ou não conseguiu conferir), então a página pode abrir com uma sessão sua.\n\nPermitir?"
            );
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

    /// Wakes every `wait` blocked on the pipe after a page change or script end.
    pub fn wake_waiters(&self) {
        self.waits.notify();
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
        let wake = op_wakes_waiters(&op).then(|| self.waits.clone());
        let job = AgentJob { op, reply, live: self.live.clone(), wake };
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
        let yes = self.ask("Godri: a IA quer agir", &guard::question(effect, host, label));
        log::append(&Entry { unix: unix_now(), cmd: effect.log_word(yes), tab: id, host });
        yes
    }

    /// `wait`: probes from this thread, then sleeps until a page event wakes it
    /// (or the fallback timer fires) so the event loop stays free and polling stops.
    fn wait(&self, id: u32, target: &str, budget_ms: u64) -> Response {
        let deadline = Instant::now() + Duration::from_millis(budget_ms);
        let wanted = WaitTarget::parse(target);
        // Register before the first probe so a change during it is not missed.
        let (token, wake_rx) = self.waits.register(id, wanted.clone());
        let first = self.step(Op::Cmd(Cmd::Wait { id, target: target.to_string(), timeout_ms: None }));
        let mut probe = |target: &WaitTarget| self.step(Op::Probe { id, target: target.clone() });
        let mut wait_event = |timeout: Duration| match wake_rx.recv_timeout(timeout) {
            Ok(()) => true,
            Err(mpsc::RecvTimeoutError::Timeout | mpsc::RecvTimeoutError::Disconnected) => false,
        };
        let mut now = Instant::now;
        let answer = await_ready(first, deadline, &wanted, proto::WAIT_FALLBACK, &mut probe, &mut wait_event, &mut now);
        self.waits.unregister(token);
        answer
    }
}

/// True for steps that may change a page (anything except a wait probe), so their
/// completion wakes other waits.
fn op_wakes_waiters(op: &Op) -> bool {
    !matches!(op, Op::Probe { .. } | Op::Cmd(Cmd::Wait { .. }))
}

/// Probes once, then waits on `wake` (true when an event arrived, false on the
/// fallback timer) until the target is ready, the probe fails, or `deadline` passes.
fn await_ready<P, W, N>(
    mut answer: Response,
    deadline: Instant,
    target: &WaitTarget,
    fallback: Duration,
    probe: &mut P,
    wake: &mut W,
    now: &mut N,
) -> Response
where
    P: FnMut(&WaitTarget) -> Response,
    W: FnMut(Duration) -> bool,
    N: FnMut() -> Instant,
{
    loop {
        if !answer.ok || is_ready(answer.data.as_ref()) {
            return answer;
        }
        let current = now();
        if current >= deadline {
            return Response::err("timeout");
        }
        let remaining = deadline.saturating_duration_since(current);
        let woken = wake(remaining.min(fallback));
        if !woken && now() >= deadline {
            return Response::err("timeout");
        }
        answer = probe(target);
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
    use super::{await_ready, download_question, is_ready, take_token, WaitSignal};
    use std::cell::{Cell, RefCell};
    use std::sync::mpsc;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    use crate::agent::proto::{RateLimiter, Response, WaitTarget};
    use serde_json::json;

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

    #[test]
    fn an_event_wakes_wait_with_a_single_probe_and_no_200ms_polling() {
        let start = Instant::now();
        let clock = Cell::new(start);
        let waits = RefCell::new(Vec::new());
        let mut wake = |timeout: Duration| {
            waits.borrow_mut().push(timeout);
            // The page finishes loading 450 ms after the command started.
            clock.set(clock.get() + Duration::from_millis(450));
            true
        };
        let mut now = || clock.get();
        let probes = Cell::new(0);
        let target = WaitTarget::Selector("#done".into());
        let mut probe = |seen: &WaitTarget| {
            probes.set(probes.get() + 1);
            assert!(seen == &target);
            Response::ok(json!({ "ready": true }))
        };
        let first = Response::ok(json!({ "ready": false }));
        let answer = await_ready(
            first,
            start + Duration::from_secs(10),
            &target,
            Duration::from_millis(500),
            &mut probe,
            &mut wake,
            &mut now,
        );
        assert!(is_ready(answer.data.as_ref()));
        assert_eq!(probes.get(), 1, "an event-driven wait probes once, not every 200 ms");
        assert_eq!(waits.borrow().as_slice(), &[Duration::from_millis(500)]);
    }

    #[test]
    fn the_fallback_timer_probes_when_nothing_signals_a_change() {
        let start = Instant::now();
        let clock = Cell::new(start);
        let waits = RefCell::new(Vec::new());
        let mut wake = |timeout: Duration| {
            waits.borrow_mut().push(timeout);
            clock.set(clock.get() + timeout);
            false
        };
        let mut now = || clock.get();
        let probes = Cell::new(0);
        let target = WaitTarget::Selector("#late".into());
        let mut probe = |_: &WaitTarget| {
            let n = probes.get() + 1;
            probes.set(n);
            Response::ok(json!({ "ready": n == 2 }))
        };
        let first = Response::ok(json!({ "ready": false }));
        let answer = await_ready(
            first,
            start + Duration::from_millis(1500),
            &target,
            Duration::from_millis(500),
            &mut probe,
            &mut wake,
            &mut now,
        );
        assert!(is_ready(answer.data.as_ref()));
        assert_eq!(probes.get(), 2);
        assert_eq!(
            waits.borrow().as_slice(),
            &[Duration::from_millis(500), Duration::from_millis(500)]
        );
    }

    #[test]
    fn wait_times_out_at_the_budget_without_extra_probes() {
        let start = Instant::now();
        let clock = Cell::new(start);
        let waits = RefCell::new(Vec::new());
        let mut wake = |timeout: Duration| {
            waits.borrow_mut().push(timeout);
            clock.set(clock.get() + timeout);
            false
        };
        let mut now = || clock.get();
        let probes = Cell::new(0);
        let target = WaitTarget::Load;
        let mut probe = |_: &WaitTarget| {
            probes.set(probes.get() + 1);
            Response::ok(json!({ "ready": false }))
        };
        let answer = await_ready(
            Response::ok(json!({ "ready": false })),
            start + Duration::from_millis(1200),
            &target,
            Duration::from_millis(500),
            &mut probe,
            &mut wake,
            &mut now,
        );
        assert_eq!(answer.error.as_deref(), Some("timeout"));
        assert!(answer.data.is_none());
        assert_eq!(probes.get(), 2);
        assert_eq!(
            waits.borrow().as_slice(),
            &[
                Duration::from_millis(500),
                Duration::from_millis(500),
                Duration::from_millis(200)
            ]
        );
    }

    #[test]
    fn a_selector_error_stops_the_wait_at_once() {
        let start = Instant::now();
        let clock = Cell::new(start);
        let waits = RefCell::new(Vec::new());
        let mut wake = |timeout: Duration| {
            waits.borrow_mut().push(timeout);
            clock.set(clock.get() + timeout);
            true
        };
        let mut now = || clock.get();
        let probes = Cell::new(0);
        let target = WaitTarget::Selector("[[[".into());
        let mut probe = |_: &WaitTarget| {
            probes.set(probes.get() + 1);
            Response::err("bad_selector")
        };
        let answer = await_ready(
            Response::ok(json!({ "ready": false })),
            start + Duration::from_secs(1),
            &target,
            Duration::from_millis(500),
            &mut probe,
            &mut wake,
            &mut now,
        );
        assert_eq!(answer.error.as_deref(), Some("bad_selector"));
        assert_eq!(probes.get(), 1);
        assert_eq!(waits.borrow().as_slice(), &[Duration::from_millis(500)]);
    }

    #[test]
    fn event_driven_probes_still_spend_rate_limit_tokens() {
        let start = Instant::now();
        let limiter = Mutex::new(RateLimiter::new(20, start));
        let clock = Cell::new(start);
        let mut wake = |timeout: Duration| {
            clock.set(clock.get() + timeout);
            false
        };
        let mut now = || clock.get();
        let probes = Cell::new(0);
        let target = WaitTarget::Selector("#never".into());
        let mut probe = |_: &WaitTarget| {
            probes.set(probes.get() + 1);
            if take_token(&limiter, clock.get()) {
                Response::ok(json!({ "ready": false }))
            } else {
                Response::err("rate_limited")
            }
        };
        let answer = await_ready(
            Response::ok(json!({ "ready": false })),
            start + Duration::from_secs(2),
            &target,
            Duration::from_millis(1),
            &mut probe,
            &mut wake,
            &mut now,
        );
        assert_eq!(answer.error.as_deref(), Some("rate_limited"));
        assert_eq!(probes.get(), 21, "every probe takes one token from the limiter");
    }

    #[test]
    fn a_wakeup_queued_during_the_first_probe_is_not_lost() {
        let signal = WaitSignal::new();
        let target = WaitTarget::Load;
        let (token, rx) = signal.register(3, target.clone());
        // PageChanged arrives while the first probe is still in flight.
        signal.notify();
        let start = Instant::now();
        let probes = Cell::new(0);
        let mut probe = |_: &WaitTarget| {
            probes.set(probes.get() + 1);
            Response::ok(json!({ "ready": true }))
        };
        let mut wake = |timeout: Duration| match rx.recv_timeout(timeout) {
            Ok(()) => true,
            Err(mpsc::RecvTimeoutError::Timeout | mpsc::RecvTimeoutError::Disconnected) => false,
        };
        let mut now = || start;
        let answer = await_ready(
            Response::ok(json!({ "ready": false })),
            start + Duration::from_secs(1),
            &target,
            Duration::from_millis(500),
            &mut probe,
            &mut wake,
            &mut now,
        );
        assert!(is_ready(answer.data.as_ref()));
        assert_eq!(probes.get(), 1);
        signal.unregister(token);
        assert_eq!(signal.len(), 0);
    }

    #[test]
    fn wait_signal_coalesces_wakes_and_forgets_unregistered_waiters() {
        let signal = WaitSignal::new();
        let (token, rx) = signal.register(1, WaitTarget::Load);
        assert_eq!(signal.len(), 1);
        signal.notify();
        signal.notify();
        assert!(matches!(rx.recv_timeout(Duration::from_millis(10)), Ok(())));
        assert!(rx.try_recv().is_err(), "pending wakes coalesce into one");
        signal.unregister(token);
        assert_eq!(signal.len(), 0);
        signal.notify();
        assert!(rx.recv_timeout(Duration::from_millis(10)).is_err());
    }
}
