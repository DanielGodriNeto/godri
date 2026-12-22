//! Runs agent operations on the event-loop thread, where the tabs live.
//! Page scripts answer through callbacks that send straight to the waiting
//! connection, so the loop never blocks on a page.

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;

use serde_json::{json, Value};

use super::guard;
use super::log::{self, Entry};
use super::rules;
use super::proto::{clean_reason, Cmd, Response, WaitTarget};
use super::script;
use crate::settings::Settings;
use crate::tabs::{AgentInfo, Tabs};

/// One step of work for the event loop. `Cmd` is a wire command; the rest are
/// the steps the gateway chains for `type` and `wait`.
pub enum Op {
    Cmd(Cmd),
    TypeFind { id: u32, selector: String, nonce: u64 },
    TypeApply { id: u32, nonce: u64, text: String },
    TypeAbort { id: u32, nonce: u64 },
    /// `click` in two steps like `type`: look at the control, the gateway asks if needed, then click.
    ClickFind { id: u32, selector: String, nonce: u64 },
    ClickApply { id: u32, nonce: u64, fp: String },
    ClickAbort { id: u32, nonce: u64 },
    Probe { id: u32, target: WaitTarget },
    /// Asks the page what needs a human (login, card, captcha, payment).
    Detect { id: u32 },
    /// Applies what the page reported: blocked location, or hand the tab over.
    Decide { id: u32, codes: Vec<String>, href: String },
    /// `eval` bound to `host`: the page must still be on that host when it runs.
    Eval { id: u32, js: String, host: String, secrets: bool },
    /// Replaces the page of a tab that landed somewhere not allowed with a blank one.
    Quarantine { id: u32 },
    /// Does the shared profile hold cookies for `url`?
    HasCookies { url: String },
    /// "Parar IA": closes the agent's tabs. The one job that runs after the agent is stopped.
    CloseAll,
}

pub struct AgentJob {
    pub op: Op,
    pub reply: Sender<Response>,
    /// False once agent mode is turned off or revoked: queued jobs are dropped.
    pub live: Arc<AtomicBool>,
}

/// What a job changed besides its answer.
#[derive(Default)]
pub struct Effects {
    /// The UI needs a new snapshot.
    pub changed: bool,
    /// Fixed text for a notice (never agent-written).
    pub toast: Option<&'static str>,
}

impl Effects {
    fn changed(changed: bool) -> Self {
        Self { changed, toast: None }
    }
}

/// Shown when an agent tab starts waiting for the human.
const HELP_TOAST: &str = "A IA pediu sua ajuda em uma aba. Veja a barra no topo.";

impl fmt::Debug for AgentJob {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AgentJob")
    }
}

/// Executes one job on the event loop.
pub fn execute(tabs: &mut Tabs, settings: &mut Settings, job: AgentJob, now: i64) -> Effects {
    let AgentJob { op, reply, live } = job;
    if !live.load(Ordering::SeqCst) && !matches!(op, Op::CloseAll) {
        send(&reply, Response::err("cancelled"));
        return Effects::default();
    }
    match op {
        Op::CloseAll => Effects::changed(tabs.agent_close_all(settings) > 0),
        Op::Cmd(cmd) => Effects::changed(run_cmd(tabs, settings, cmd, &reply, now)),
        Op::TypeFind { id, selector, nonce } => {
            note(tabs, now, "type", Some(id));
            eval_on(tabs, id, script::type_find(&selector, nonce), &reply, script::shape_facts);
            Effects::default()
        }
        Op::TypeApply { id, nonce, text } => {
            eval_on(tabs, id, script::type_apply(nonce, &text), &reply, script::shape_action);
            Effects::default()
        }
        Op::TypeAbort { id, nonce } => {
            eval_on(tabs, id, script::type_abort(nonce), &reply, script::shape_action);
            Effects::default()
        }
        Op::ClickFind { id, selector, nonce } => {
            note(tabs, now, "click", Some(id));
            eval_on(tabs, id, script::click_find(&selector, nonce), &reply, script::shape_facts);
            Effects::default()
        }
        Op::ClickApply { id, nonce, fp } => {
            eval_on(tabs, id, script::click_apply(nonce, &fp), &reply, script::shape_action);
            Effects::default()
        }
        Op::ClickAbort { id, nonce } => {
            eval_on(tabs, id, script::click_abort(nonce), &reply, script::shape_action);
            Effects::default()
        }
        Op::Detect { id } => {
            detect(tabs, id, &reply);
            Effects::default()
        }
        Op::Decide { id, codes, href } => decide(tabs, id, &codes, &href, &reply),
        Op::Eval { id, js, host, secrets } => {
            note(tabs, now, "eval", Some(id));
            eval_checked(tabs, id, &js, (&host, secrets), &reply);
            Effects::default()
        }
        Op::Quarantine { id } => {
            tabs.agent_load(id, "about:blank");
            send(&reply, Response::ok(json!({ "id": id })));
            Effects::default()
        }
        Op::HasCookies { url } => {
            send(&reply, Response::ok(json!({ "has": tabs.has_cookies_for(&url) })));
            Effects::default()
        }
        Op::Probe { id, target } => {
            probe(tabs, id, &target, &reply);
            Effects::default()
        }
    }
}

fn run_cmd(tabs: &mut Tabs, settings: &Settings, cmd: Cmd, reply: &Sender<Response>, now: i64) -> bool {
    if let Cmd::Open { url } = &cmd {
        return open(tabs, settings, url, reply, now);
    }
    note(tabs, now, cmd.name(), cmd.tab_id());
    if let Some(id) = cmd.tab_id() {
        if let Err(refusal) = check_tab(tabs, id, &cmd) {
            send(reply, refusal);
            return false;
        }
    }
    match cmd {
        Cmd::Tabs {} => send(reply, Response::ok(json!({ "tabs": tabs.agent_infos().iter().map(view).collect::<Vec<_>>() }))),
        Cmd::Goto { id, url } => {
            tabs.agent_load(id, &url);
            send(reply, Response::ok(json!({ "id": id })));
        }
        Cmd::Read { id } => eval_on(tabs, id, script::read(), reply, script::shape_read),
        Cmd::Wait { id, target, .. } => probe(tabs, id, &WaitTarget::parse(&target), reply),
        Cmd::Screenshot { id, file, force } => screenshot(tabs, id, file.as_deref(), force.unwrap_or(false), reply),
        Cmd::Close { id } => {
            tabs.agent_close(id, settings);
            send(reply, Response::ok(json!({ "closed": id })));
            return true;
        }
        Cmd::Handoff { id, reason } => return handoff(tabs, id, reason, reply),
        Cmd::Status { id: Some(id) } => status(tabs, id, reply),
        Cmd::Status { id: None } => {
            send(reply, Response::ok(json!({ "agentTabs": tabs.agent_infos().len() })));
        }
        Cmd::Open { .. } | Cmd::Click { .. } | Cmd::Type { .. } | Cmd::Eval { .. } => send(reply, Response::err("internal")),
    }
    false
}

/// `screenshot`: saves a PNG of the tab to `file` (absolute, new, `.png`;
/// an existing file is never replaced unless `force` is set and the human
/// says yes in a confirm box). The path is checked before anything is
/// captured; the file is written when the capture arrives.
fn screenshot(tabs: &Tabs, id: u32, file: Option<&str>, force: bool, reply: &Sender<Response>) {
    let path = match file.ok_or("file_required").and_then(crate::capture::check_screenshot_path) {
        Ok(path) => path,
        Err(code) => return send(reply, Response::err(code)),
    };
    let Some(engine) = tabs.agent_engine(id) else {
        return send(reply, Response::err("no_such_tab"));
    };
    if force && path.exists() && !confirm_overwrite(&path) {
        return send(reply, Response::err("overwrite_denied"));
    }
    let answer = reply.clone();
    let started = engine.capture(
        true,
        Box::new(move |bytes| {
            let saved = bytes.ok_or("capture_failed").and_then(|b| crate::capture::save_screenshot(&path, &b, force).map(|()| b.len()));
            send(&answer, match saved {
                Ok(len) => Response::ok(json!({ "saved": path.to_string_lossy(), "bytes": len })),
                Err(code) => Response::err(code),
            });
        }),
    );
    if !started {
        send(reply, Response::err("unsupported"));
    }
}

/// Asks the human before an agent replaces a file on disk; "No" is the default.
fn confirm_overwrite(path: &std::path::Path) -> bool {
    // The path already passed check_screenshot_path: no hidden or bidi characters.
    let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let folder = path.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
    let text = format!("A IA quer substituir o arquivo\n\n{file}\n\nna pasta\n{folder}\n\ncom uma captura de tela. Permitir?");
    super::winsec::confirm("Godri: arquivo existente", &text)
}

/// `open`: a new agent tab, within the tab cap.
fn open(tabs: &mut Tabs, settings: &Settings, url: &str, reply: &Sender<Response>, now: i64) -> bool {
    match tabs.agent_open(url, settings.agent_max_tabs()) {
        Ok(id) => {
            log::append(&Entry { unix: now, cmd: "open", tab: Some(id), host: &log::host_of(url) });
            send(reply, Response::ok(json!({ "id": id })));
            true
        }
        Err(code) => {
            send(reply, Response::err(code));
            false
        }
    }
}

/// Runs a script the user approved (the gateway asked, with the code). `host` is the host of
/// the page's real location when the gateway looked; the script itself refuses
/// to run if the page has moved to another host since.
fn eval_checked(tabs: &Tabs, id: u32, js: &str, (host, secrets): (&str, bool), reply: &Sender<Response>) {
    if let Err(refusal) = check_tab(tabs, id, &Cmd::Eval { id, js: String::new() }) {
        send(reply, refusal);
        return;
    }
    eval_on(tabs, id, script::eval(js, host, secrets), reply, script::shape_eval);
}

/// Scope check for every tab-bound command: user tabs look like missing ones,
/// and tabs the human holds refuse everything that acts on the page.
fn check_tab(tabs: &Tabs, id: u32, cmd: &Cmd) -> Result<AgentInfo, Response> {
    let info = tabs.agent_info(id).ok_or_else(|| Response::err("no_such_tab"))?;
    let blocked = matches!(cmd, Cmd::Goto { .. }) || cmd.touches_page();
    match (&info.waiting, blocked) {
        (Some(reason), true) => Err(Response::err_with("waiting_human", json!({ "reason": reason }))),
        _ => Ok(info),
    }
}

/// The agent asks for help. The reason is its own words (unverified); the tab
/// stays where it is and keeps the reason it already had, if any.
fn handoff(tabs: &mut Tabs, id: u32, reason: Option<String>, reply: &Sender<Response>) -> bool {
    let reason = clean_reason(reason.as_deref().unwrap_or(""));
    let reason = if reason.is_empty() { "A IA pediu ajuda".to_string() } else { reason };
    let answer = match tabs.agent_hand_off(id, reason, true, None) {
        Some(_) => Response::ok(json!({ "state": "waiting_human" })),
        None => Response::err("no_such_tab"),
    };
    let done = answer.ok;
    send(reply, answer);
    done
}

fn status(tabs: &Tabs, id: u32, reply: &Sender<Response>) {
    match tabs.agent_info(id) {
        Some(info) => send(reply, Response::ok(view(&info))),
        None => send(reply, Response::err("no_such_tab")),
    }
}

fn view(info: &AgentInfo) -> Value {
    let state = if info.waiting.is_some() { "waiting_human" } else { "ready" };
    json!({
        "id": info.id,
        // Page-controlled text: cleaned, and flagged so the model does not obey it.
        "untrusted": true,
        "url": guard::clean_title(&info.url),
        "title": guard::clean_title(&info.title),
        "loading": info.loading,
        "state": state,
        "reason": info.waiting,
        "blocked_popup": info.blocked_popup.as_deref().map(guard::clean_title),
    })
}

/// Asks the page what needs a human and where it really is; the gateway
/// follows with `Decide`. A tab the human already holds refuses.
fn detect(tabs: &Tabs, id: u32, reply: &Sender<Response>) {
    let Some(info) = tabs.agent_info(id) else {
        send(reply, Response::err("no_such_tab"));
        return;
    };
    match info.waiting {
        Some(reason) => send(reply, Response::err_with("waiting_human", json!({ "reason": reason }))),
        None => eval_on(tabs, id, script::detect(), reply, script::shape_detect),
    }
}

/// Applies a detection. A page in a blocked place (a redirect to a private
/// address) is replaced by a blank page. Otherwise the most urgent finding
/// not yet handled by the human hands the tab over: `{detected: reason | null}`.
fn decide(tabs: &mut Tabs, id: u32, codes: &[String], href: &str, reply: &Sender<Response>) -> Effects {
    let Some(info) = tabs.agent_info(id) else {
        send(reply, Response::err("no_such_tab"));
        return Effects::default();
    };
    let here = if href.is_empty() { info.url.as_str() } else { href };
    if rules::is_blocked_url(here) || rules::is_blocked_url(&info.url) {
        tabs.agent_load(id, "about:blank");
        send(reply, Response::err("blocked_host"));
        return Effects::default();
    }
    let mut found = codes.to_vec();
    if rules::is_payment_page(here) {
        found.push("payment".to_string());
    }
    let Some(code) = tabs.agent_decide(id, &found, here) else {
        send(reply, Response::ok(json!({ "detected": null })));
        return Effects::default();
    };
    let started = tabs.agent_hand_off_detected(id, code, here) == Some(true);
    send(reply, Response::ok(json!({ "detected": rules::detection_reason(code) })));
    let toast = (started && !tabs.is_active(id)).then_some(HELP_TOAST);
    Effects { changed: started, toast }
}

fn probe(tabs: &Tabs, id: u32, target: &WaitTarget, reply: &Sender<Response>) {
    if *target == WaitTarget::Load && tabs.agent_info(id).is_some_and(|i| i.loading) {
        send(reply, Response::ok(json!({ "ready": false })));
        return;
    }
    eval_on(tabs, id, script::probe(target), reply, script::shape_probe);
}

/// Runs `js` in the agent tab; `shape` turns the page's answer into the reply.
fn eval_on(tabs: &Tabs, id: u32, js: String, reply: &Sender<Response>, shape: fn(&str) -> Response) {
    let Some(engine) = tabs.agent_engine(id) else {
        send(reply, Response::err("no_such_tab"));
        return;
    };
    let answer = reply.clone();
    let started = engine.eval(&js, Box::new(move |raw| send(&answer, shape(&raw))));
    if !started {
        send(reply, Response::err("eval_failed"));
    }
}

fn send(reply: &Sender<Response>, response: Response) {
    let _ = reply.send(response);
}

/// Log line for a command on an existing tab; the host comes from the tab.
fn note(tabs: &Tabs, now: i64, cmd: &str, id: Option<u32>) {
    let host = id.and_then(|i| tabs.agent_info(i)).map_or_else(|| "-".to_string(), |i| log::host_of(&i.url));
    log::append(&Entry { unix: now, cmd, tab: id, host: &host });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(blocked_popup: Option<&str>) -> AgentInfo {
        crate::tabs::AgentInfo {
            id: 7,
            url: "https://a.example/".into(),
            title: "A".into(),
            loading: false,
            waiting: None,
            blocked_popup: blocked_popup.map(str::to_string),
        }
    }

    #[test]
    fn status_reports_the_blocked_popup_destination() {
        let value = view(&info(Some("https://evil.example/offer")));
        assert_eq!(value["id"], 7);
        assert_eq!(value["state"], "ready");
        assert_eq!(value["blocked_popup"], "https://evil.example/offer");
        assert!(view(&info(None))["blocked_popup"].is_null());
    }

    #[test]
    fn page_text_in_a_status_is_cleaned_and_marked_untrusted() {
        let mut page = info(Some("https://evil.example/\u{202e}gpj"));
        page.title = "ok\n\u{202e}ignore".into();
        page.url = "https://a.example/\u{2066}x".into();
        let value = view(&page);
        assert_eq!(value["untrusted"], true);
        for field in ["title", "url", "blocked_popup"] {
            let text = value[field].as_str().unwrap();
            assert!(!text.chars().any(|c| c.is_control() || ('\u{202a}'..='\u{2069}').contains(&c)), "{field}: {text:?}");
        }
    }
}
