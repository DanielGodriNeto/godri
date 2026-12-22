//! Obscura, the headless browser Godri uses as a helper for the read-only research agent
//! (docs/OBSCURA-STEALTH.md). Godri never downloads it: the user supplies the files and the
//! hashes pinned in `pin.json` decide whether they may run.

pub mod audit;
pub mod consent;
pub mod mcp;
pub mod pin;
pub mod rate;
pub mod research;
pub mod session;
pub mod process;

#[cfg(test)]
mod fake;

use serde::Serialize;
use serde_json::{json, Value};

use research::{Outcome, Stop};
use session::StartError;

/// The longest task the user may type.
pub const MAX_TASK_CHARS: usize = 2000;

/// What the UI shows about the research helper. The binary state is cheap to compute: the
/// hash is checked only when a task starts.
#[derive(Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ObscuraView {
    pub stealth: bool,
    pub needs_notice: bool,
    pub notice_version: u32,
    pub notice_text: &'static str,
    /// `ready`, `missing` (no obscura.exe where expected) or `unpinned` (this build has no hashes yet).
    pub binary: &'static str,
}

pub fn view(configured: Option<&str>) -> ObscuraView {
    let state = consent::load();
    ObscuraView {
        stealth: state.enabled(),
        needs_notice: state.needs_notice(),
        notice_version: consent::NOTICE_VERSION,
        notice_text: consent::NOTICE_TEXT,
        binary: binary_state(configured),
    }
}

fn binary_state(configured: Option<&str>) -> &'static str {
    let Ok(pin) = pin::Pin::embedded() else { return "unpinned" };
    if !pin.is_pinned() {
        return "unpinned";
    }
    match pin::resolve_binary(configured, pin::default_dir().as_deref()) {
        Ok(exe) if exe.is_file() => "ready",
        _ => "missing",
    }
}

/// A task text the agent may start with, or `None`.
pub fn clean_task(task: &str) -> Option<String> {
    let task: String = task.chars().filter(|c| !c.is_control() || *c == '\n').take(MAX_TASK_CHARS).collect();
    let task = task.trim();
    if task.is_empty() { None } else { Some(task.to_string()) }
}

/// The JSON `onObscura` receives. The answer is plain text from the model: the UI shows it as
/// text and never as HTML.
pub fn result_json(req: u64, result: &Result<Outcome, StartError>) -> String {
    let body: Value = match result {
        Ok(Outcome::Answer(text)) => json!({"status": "done", "text": text}),
        Ok(Outcome::Captcha { host }) => json!({"status": "captcha", "message": format!("O site {} pediu um CAPTCHA. A pesquisa parou: o Godri não resolve CAPTCHA. Abra o site você mesmo.", crate::agent::log::clean_host(host))}),
        Ok(Outcome::Stopped(stop)) => json!({"status": "error", "message": stop_message(stop)}),
        Err(error) => json!({"status": "error", "message": start_message(error)}),
    };
    let mut body = body;
    body["req"] = json!(req);
    body.to_string()
}

/// What the UI shows when the research thread panicked.
const INTERNAL_ERROR: &str = "A pesquisa parou por um erro interno.";

/// Sends the final `ObscuraDone` of a task exactly once. If the task never reports (the thread
/// panicked or returned early), `Drop` sends an error instead, so the UI never stays busy.
pub struct DoneOnDrop<S: Fn(u64, String)> {
    req: u64,
    send: S,
    sent: bool,
}

impl<S: Fn(u64, String)> DoneOnDrop<S> {
    pub fn new(req: u64, send: S) -> Self {
        Self { req, send, sent: false }
    }

    pub fn finish(&mut self, json: String) {
        if !self.sent {
            self.sent = true;
            (self.send)(self.req, json);
        }
    }
}

impl<S: Fn(u64, String)> Drop for DoneOnDrop<S> {
    fn drop(&mut self) {
        let json = error_json(self.req, INTERNAL_ERROR);
        self.finish(json);
    }
}

/// Runs `work` (which returns the result JSON) and reports it through `send`. A panic in `work`
/// is caught and reported as a friendly error; `send` is called exactly once either way.
pub fn run_reported(req: u64, send: impl Fn(u64, String), work: impl FnOnce() -> String) {
    let mut done = DoneOnDrop::new(req, send);
    let json = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).unwrap_or_else(|_| error_json(req, INTERNAL_ERROR));
    done.finish(json);
}

fn error_json(req: u64, message: &str) -> String {
    json!({"req": req, "status": "error", "message": message}).to_string()
}

fn stop_message(stop: &Stop) -> &'static str {
    match stop {
        Stop::Steps => "A pesquisa passou do limite de passos sem chegar a uma resposta.",
        Stop::Loads => "A pesquisa passou do limite de páginas abertas sem chegar a uma resposta.",
        Stop::BadActions => "O modelo pediu ações que não existem aqui. A pesquisa só lê; nada foi feito.",
        Stop::Blocked => "A página abriu em um endereço local ou privado. O texto foi descartado e a pesquisa parou.",
        Stop::Model(crate::ai_chat::AiError::NoProvider) => "Escolha um modelo de IA nas configurações.",
        Stop::Model(_) => "O modelo de IA não respondeu. Veja as configurações de IA.",
    }
}

fn start_message(error: &StartError) -> &'static str {
    use pin::PinError as P;
    match error {
        StartError::Pin(P::NotPinned) => "Esta versão do Godri ainda não tem os hashes do Obscura. Rode scripts\\obscura-pin.ps1 (veja docs/OBSCURA-STEALTH.md).",
        StartError::Pin(P::NoBinary) => "O Obscura não foi encontrado. Baixe você mesmo e rode scripts\\obscura-pin.ps1 (veja docs/OBSCURA-STEALTH.md).",
        StartError::Pin(P::Unreadable(_)) => "Um arquivo do Obscura sumiu ou não pôde ser lido. A pesquisa não rodou.",
        StartError::Pin(P::Mismatch(_)) => "Um arquivo do Obscura não confere com o hash fixado. Nada foi executado.",
        StartError::Pin(P::Unexpected(_)) => "Há um programa ou biblioteca a mais na pasta do Obscura. Nada foi executado.",
        StartError::Pin(P::CopyFailed(_)) => "Não foi possível preparar uma cópia verificada do Obscura. Nada foi executado.",
        StartError::Pin(P::Malformed) => "A lista de hashes do Obscura está inválida nesta versão.",
        StartError::System => "Não foi possível preparar o navegador auxiliar.",
        StartError::Helper(_) => "O navegador auxiliar não respondeu.",
        StartError::PortTaken => "Outro programa ocupou a porta do navegador auxiliar. A pesquisa não rodou e nada foi enviado a ele.",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn collect() -> (std::sync::mpsc::Sender<(u64, String)>, std::sync::mpsc::Receiver<(u64, String)>) {
        std::sync::mpsc::channel()
    }

    #[test]
    fn a_panic_in_the_work_still_reports_one_friendly_error() {
        let (tx, rx) = collect();
        run_reported(5, |req, json| tx.send((req, json)).unwrap(), || panic!("boom with a secret detail"));
        let (req, json) = rx.try_recv().expect("ObscuraDone must be sent");
        assert!(rx.try_recv().is_err(), "exactly one message");
        let body: Value = serde_json::from_str(&json).unwrap();
        assert_eq!((req, body["req"].as_u64(), body["status"].as_str()), (5, Some(5), Some("error")));
        assert_eq!(body["message"], INTERNAL_ERROR);
        assert!(!json.contains("secret"), "the panic text never reaches the UI");
    }

    #[test]
    fn a_normal_result_is_sent_once_and_untouched() {
        let (tx, rx) = collect();
        run_reported(6, |req, json| tx.send((req, json)).unwrap(), || "{\"req\":6,\"status\":\"done\"}".to_string());
        assert_eq!(rx.try_recv().unwrap(), (6, "{\"req\":6,\"status\":\"done\"}".to_string()));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn a_guard_dropped_without_finishing_reports_an_error() {
        let (tx, rx) = collect();
        drop(DoneOnDrop::new(7, |req, json| tx.send((req, json)).unwrap()));
        let (req, json) = rx.try_recv().unwrap();
        assert_eq!(req, 7);
        assert!(json.contains("erro interno"));
        let mut finished = DoneOnDrop::new(8, |req, json| tx.send((req, json)).unwrap());
        finished.finish("{}".into());
        drop(finished);
        assert_eq!(rx.try_recv().unwrap().1, "{}");
        assert!(rx.try_recv().is_err(), "a finished guard does not report again");
    }

    #[test]
    fn tasks_are_trimmed_and_bounded() {
        assert_eq!(clean_task("  buscar x \u{7} "), Some("buscar x".into()));
        assert_eq!(clean_task(" \n "), None);
        assert_eq!(clean_task(&"a".repeat(MAX_TASK_CHARS + 10)).unwrap().chars().count(), MAX_TASK_CHARS);
    }

    #[test]
    fn results_carry_the_request_number_and_a_status() {
        let done: Value = serde_json::from_str(&result_json(7, &Ok(Outcome::Answer("oi".into())))).unwrap();
        assert_eq!((done["req"].as_u64(), done["status"].as_str(), done["text"].as_str()), (Some(7), Some("done"), Some("oi")));
        let captcha: Value = serde_json::from_str(&result_json(8, &Ok(Outcome::Captcha { host: "a.example".into() }))).unwrap();
        assert_eq!(captcha["status"], "captcha");
        assert!(captcha["message"].as_str().unwrap().contains("a.example"));
        let failed: Value = serde_json::from_str(&result_json(9, &Err(StartError::Pin(pin::PinError::Mismatch("obscura.exe".into()))))).unwrap();
        assert_eq!(failed["status"], "error");
        assert!(!failed["message"].as_str().unwrap().contains("obscura.exe"), "no file names from the pin leak into the text");
        let blocked: Value = serde_json::from_str(&result_json(10, &Ok(Outcome::Stopped(Stop::Blocked)))).unwrap();
        assert_eq!(blocked["status"], "error");
        assert!(blocked["message"].as_str().unwrap().contains("descartado"));
    }

    #[test]
    fn this_build_reports_an_unpinned_binary() {
        assert_eq!(binary_state(None), "unpinned");
    }

    #[test]
    fn prop_clean_task_and_result_json_enforce_caps_and_redaction() {
        crate::proptest::check("obscura_clean_task_and_json", 0x119_0010, 300, |rng| {
            let raw = rng.gen_adversarial_str(MAX_TASK_CHARS + 200);
            if let Some(cleaned) = clean_task(&raw) {
                if cleaned.is_empty() || cleaned.chars().count() > MAX_TASK_CHARS {
                    return Err("clean_task violated emptiness or length bound".into());
                }
                if cleaned.chars().any(|c| c.is_control() && c != '\n') {
                    return Err("clean_task kept disallowed control char".into());
                }
            }
            let secret = format!("secret-{}", rng.next_u64());
            let pin_err = Err(StartError::Pin(pin::PinError::Mismatch(secret.clone())));
            let json_text = result_json(rng.next_u64(), &pin_err);
            if json_text.contains(&secret) {
                return Err("result_json leaked pin filename".into());
            }
            Ok(())
        });
    }
}
