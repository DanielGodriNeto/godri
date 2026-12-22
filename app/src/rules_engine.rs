//! Declarative rules engine ("quando X, faça Y") with a closed set of triggers and actions.
//!
//! Rules are created from text, validated against an allow-list (any risky action is refused
//! at creation), persisted in settings (`aiRules`) and every execution is logged
//! (`aiRulesLog`, visible and revocable). The clock is injected so tests use a fake one.

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const MAX_RULES: usize = 50;
pub const MAX_RULE_TEXT: usize = 200;
pub const MAX_LOG: usize = 100;
pub const MAX_MINUTES: u32 = 10_080;
pub const MAX_GROUP_CHARS: usize = 40;

/// Settings keys owned by the engine.
pub const KEY_RULES: &str = "aiRules";
pub const KEY_LOG: &str = "aiRulesLog";

/// Injectable clock: Unix seconds plus local hour/minute for the time-of-day trigger.
pub trait Clock {
    fn now_seconds(&self) -> i64;
    fn local_time(&self) -> (u8, u8);
}

/// Real clock used by the browser.
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_seconds(&self) -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64)
    }

    fn local_time(&self) -> (u8, u8) {
        // SAFETY: GetLocalTime only fills the structure it returns.
        let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        (t.wHour as u8, t.wMinute as u8)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Empty,
    TooLong,
    BadFormat,
    BadTrigger,
    BadMinutes,
    BadTime,
    BadHost,
    BadGroup,
    RiskyAction,
    UnknownAction,
    TooManyRules,
    RuleNotFound,
    LogNotFound,
    AlreadyRevoked,
}

impl Error {
    pub fn message(self) -> &'static str {
        match self {
            Self::Empty => "Escreva a regra.",
            Self::TooLong => "A regra é longa demais.",
            Self::BadFormat => "Use o formato: quando <gatilho>, <ação>.",
            Self::BadTrigger => "Gatilho inválido. Use aba aberta há N min, visitar <site> ou for HH:MM.",
            Self::BadMinutes => "Tempo inválido: use de 1 minuto a 7 dias.",
            Self::BadTime => "Horário inválido: use HH:MM entre 00:00 e 23:59.",
            Self::BadHost => "Site inválido: use um domínio como example.com ou *.example.com.",
            Self::BadGroup => "Nome da pilha inválido: 1 a 40 caracteres, sem controles.",
            Self::RiskyAction => "Ação recusada: regras não podem clicar, digitar, enviar, baixar nem executar scripts.",
            Self::UnknownAction => "Ação desconhecida. Use fechar aba, mover para pilha <nome> ou resumir.",
            Self::TooManyRules => "Limite de regras atingido.",
            Self::RuleNotFound => "Regra não encontrada.",
            Self::LogNotFound => "Execução não encontrada no log.",
            Self::AlreadyRevoked => "Esta execução já foi revogada.",
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Trigger {
    TabOpen { minutes: u32 },
    SiteVisited { host: String },
    TimeOfDay { hour: u8, minute: u8 },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Action {
    CloseTab,
    MoveToGroup { group: String },
    Summarize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    pub id: u64,
    pub text: String,
    pub trigger: Trigger,
    pub action: Action,
    pub enabled: bool,
}

/// What the engine knows about one open tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabSnapshot {
    pub id: u32,
    pub url: String,
    pub title: String,
    pub group: Option<String>,
    pub active: bool,
    pub private: bool,
    pub agent: bool,
    pub hibernated: bool,
}

/// One logged execution. `undone` marks a revoked execution.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    pub id: u64,
    pub rule_id: u64,
    pub rule: String,
    pub at: i64,
    pub action: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub tab: Option<u32>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub group: Option<String>,
    #[serde(default)]
    pub previous_group: Option<String>,
    #[serde(default)]
    pub undone: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    CloseTab { tab_id: u32, url: String, title: String },
    MoveToGroup { tab_id: u32, group: String, previous: Option<String> },
    Summarize { tab_id: u32, url: String, title: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Undo {
    Reopen { url: String, title: String },
    RestoreGroup { tab_id: u32, group: Option<String> },
    Nothing,
}

#[derive(Default)]
pub struct Engine {
    rules: Vec<Rule>,
    log: Vec<LogEntry>,
    next_rule_id: u64,
    next_log_id: u64,
    seeded: bool,
    seen: std::collections::BTreeMap<u32, Seen>,
    fired_tab: std::collections::BTreeSet<(u64, u32)>,
    fired_time: std::collections::BTreeMap<u64, i64>,
}

struct Seen {
    at: i64,
    url: String,
}

pub fn parse_rule_text(text: &str) -> Result<(Trigger, Action), Error> {
    let raw = text.trim();
    if raw.is_empty() {
        return Err(Error::Empty);
    }
    if text.chars().count() > MAX_RULE_TEXT {
        return Err(Error::TooLong);
    }
    if text.chars().any(char::is_control) {
        return Err(Error::BadFormat);
    }
    let (trigger_raw, action_raw) = text.split_once(',').ok_or(Error::BadFormat)?;
    if trigger_raw.trim().is_empty() || action_raw.trim().is_empty() {
        return Err(Error::BadFormat);
    }
    Ok((parse_trigger(trigger_raw)?, parse_action(action_raw)?))
}

fn fold(ch: char) -> char {
    match ch.to_lowercase().next().unwrap_or(ch) {
        'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
        'ú' | 'ù' | 'û' | 'ü' => 'u',
        'ç' => 'c',
        'ñ' => 'n',
        other => other,
    }
}

/// Lowercase, accents folded and whitespace collapsed, one char per source char.
fn normalize(text: &str) -> String {
    let folded: String = text.chars().map(fold).collect();
    folded.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn clean_text(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn parse_trigger(raw: &str) -> Result<Trigger, Error> {
    let norm = normalize(raw);
    let body = norm.strip_prefix("quando ").unwrap_or(&norm).trim();
    if body.is_empty() {
        return Err(Error::BadTrigger);
    }
    if body.split(' ').any(|t| t == "aba") && body.split(' ').any(|t| t == "aberta" || t == "aberto") {
        return parse_tab_open(body).map(|minutes| Trigger::TabOpen { minutes });
    }
    for prefix in ["visitar ", "visite ", "site ", "acessar "] {
        if let Some(rest) = body.strip_prefix(prefix) {
            return Ok(Trigger::SiteVisited { host: parse_host(rest)? });
        }
    }
    for prefix in ["for ", "as ", "horario ", "hora "] {
        if let Some(rest) = body.strip_prefix(prefix) {
            let (hour, minute) = parse_time(rest)?;
            return Ok(Trigger::TimeOfDay { hour, minute });
        }
    }
    if body.contains(':') {
        let (hour, minute) = parse_time(body)?;
        return Ok(Trigger::TimeOfDay { hour, minute });
    }
    Err(Error::BadTrigger)
}

fn parse_tab_open(body: &str) -> Result<u32, Error> {
    let tokens: Vec<&str> = body.split(' ').collect();
    for (i, token) in tokens.iter().enumerate() {
        let digits: String = token.chars().take_while(char::is_ascii_digit).collect();
        if digits.is_empty() {
            continue;
        }
        let Ok(value) = digits.parse::<u32>() else { return Err(Error::BadMinutes) };
        let suffix: String = token.chars().skip(digits.chars().count()).collect();
        let unit = if suffix.is_empty() { tokens.get(i + 1).copied().unwrap_or("") } else { suffix.as_str() };
        let minutes = if unit.starts_with("hora") || unit == "h" || unit == "hs" {
            value.saturating_mul(60)
        } else {
            value
        };
        if value == 0 || minutes == 0 || minutes > MAX_MINUTES {
            return Err(Error::BadMinutes);
        }
        return Ok(minutes);
    }
    Err(Error::BadMinutes)
}

fn parse_host(raw: &str) -> Result<String, Error> {
    let p = raw.trim().trim_end_matches('.').to_ascii_lowercase();
    if let Some(rest) = p.strip_prefix("*.") {
        if rest.contains('.') && crate::settings::is_host_name(rest) {
            return Ok(format!("*.{rest}"));
        }
        return Err(Error::BadHost);
    }
    if p.contains('.') && crate::settings::is_host_name(&p) {
        Ok(p)
    } else {
        Err(Error::BadHost)
    }
}

fn parse_time(raw: &str) -> Result<(u8, u8), Error> {
    let compact: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
    let (hour_text, minute_text) = if let Some((h, m)) = compact.split_once(':') {
        if m.contains(':') {
            return Err(Error::BadTime);
        }
        (h.to_string(), m.to_string())
    } else if let Some(pos) = compact.find('h') {
        let h = &compact[..pos];
        let m = &compact[pos + 1..];
        if m.is_empty() {
            (h.to_string(), "0".to_string())
        } else if m.chars().all(|c| c.is_ascii_digit()) {
            (h.to_string(), m.to_string())
        } else {
            return Err(Error::BadTime);
        }
    } else {
        return Err(Error::BadTime);
    };
    if hour_text.is_empty() || minute_text.is_empty() || !hour_text.chars().all(|c| c.is_ascii_digit()) || !minute_text.chars().all(|c| c.is_ascii_digit()) {
        return Err(Error::BadTime);
    }
    let hour: u8 = hour_text.parse().map_err(|_| Error::BadTime)?;
    let minute: u8 = minute_text.parse().map_err(|_| Error::BadTime)?;
    if hour > 23 || minute > 59 {
        return Err(Error::BadTime);
    }
    Ok((hour, minute))
}

fn parse_group(raw: &str) -> Result<String, Error> {
    if raw.chars().any(char::is_control) {
        return Err(Error::BadGroup);
    }
    let group = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if group.is_empty() || group.chars().count() > MAX_GROUP_CHARS {
        return Err(Error::BadGroup);
    }
    Ok(group)
}

const RISKY_WORDS: &[&str] = &[
    "clicar", "clique", "click", "digitar", "digite", "digitacao", "type", "escrever", "preencher", "preencha",
    "fill", "enviar", "envie", "envio", "submit", "send", "apertar", "aperte", "pressionar", "eval", "executar",
    "execute", "script", "scripts", "javascript", "baixar", "baixe", "download", "pagar", "pague", "comprar",
    "compre", "navegar", "navegue", "goto", "abrir", "abra", "login", "entrar", "apagar", "apague", "deletar",
    "delete", "remover", "instalar", "upload", "post", "excluir", "configurar", "mudar",
];

fn parse_action(raw: &str) -> Result<Action, Error> {
    let norm = normalize(raw);
    let nt: Vec<&str> = norm.split(' ').filter(|t| !t.is_empty()).collect();
    let ot: Vec<&str> = raw.split_whitespace().collect();
    if nt.is_empty() {
        return Err(Error::BadFormat);
    }
    match norm.as_str() {
        "fechar aba" | "fechar a aba" | "fechar aba atual" | "close tab" | "close" => return Ok(Action::CloseTab),
        "resumir" | "resumir pagina" | "resumir a pagina" | "resumir esta pagina" | "summarize" | "summarize page" => {
            return Ok(Action::Summarize);
        }
        _ => {}
    }
    const PREFIXES: &[&[&str]] = &[
        &["mover", "para", "pilha"],
        &["mover", "para", "grupo"],
        &["mover", "para", "a", "pilha"],
        &["mover", "pilha"],
        &["mover", "grupo"],
    ];
    for prefix in PREFIXES {
        if nt.len() >= prefix.len() && prefix.iter().zip(nt.iter()).all(|(a, b)| a == b) {
            if nt.len() == prefix.len() || ot.len() != nt.len() {
                return Err(Error::BadGroup);
            }
            return Ok(Action::MoveToGroup { group: parse_group(&ot[prefix.len()..].join(" "))? });
        }
    }
    if nt.iter().any(|t| RISKY_WORDS.contains(t)) {
        return Err(Error::RiskyAction);
    }
    Err(Error::UnknownAction)
}

