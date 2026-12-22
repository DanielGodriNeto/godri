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

pub fn rules_from_settings(settings: &Value) -> Vec<Rule> {
    let Some(list) = settings.get(KEY_RULES).and_then(Value::as_array) else { return Vec::new() };
    let mut out = Vec::new();
    let mut ids = std::collections::BTreeSet::new();
    for item in list {
        if out.len() >= MAX_RULES {
            break;
        }
        let Some(object) = item.as_object() else { continue };
        let Some(id) = object.get("id").and_then(Value::as_u64).filter(|id| *id > 0) else { continue };
        if !ids.insert(id) {
            continue;
        }
        let Some(text) = object.get("text").and_then(Value::as_str) else { continue };
        let Ok((trigger, action)) = parse_rule_text(text) else { continue };
        let enabled = object.get("enabled").and_then(Value::as_bool).unwrap_or(true);
        out.push(Rule { id, text: clean_text(text), trigger, action, enabled });
    }
    out
}

pub fn log_from_settings(settings: &Value) -> Vec<LogEntry> {
    let Some(list) = settings.get(KEY_LOG).and_then(Value::as_array) else { return Vec::new() };
    let mut out: Vec<LogEntry> = Vec::new();
    for item in list {
        let Ok(entry) = serde_json::from_value::<LogEntry>(item.clone()) else { continue };
        if entry.id == 0 || entry.rule_id == 0 {
            continue;
        }
        out.push(entry);
        if out.len() > MAX_LOG {
            out.remove(0);
        }
    }
    out
}

pub fn rules_to_value(rules: &[Rule]) -> Value {
    Value::Array(
        rules
            .iter()
            .take(MAX_RULES)
            .map(|r| serde_json::json!({"id": r.id, "text": r.text, "enabled": r.enabled}))
            .collect(),
    )
}

pub fn log_to_value(log: &[LogEntry]) -> Value {
    let start = log.len().saturating_sub(MAX_LOG);
    serde_json::to_value(&log[start..]).unwrap_or_else(|_| Value::Array(Vec::new()))
}

fn eligible(tab: &TabSnapshot) -> bool {
    !tab.private && !tab.agent && host_matches("*", &tab.url)
}

fn host_matches(pattern: &str, url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url) else { return false };
    if !matches!(parsed.scheme(), "http" | "https") {
        return false;
    }
    let Some(host) = parsed.host_str() else { return false };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if pattern == "*" {
        return true;
    }
    match pattern.strip_prefix("*.") {
        Some(base) => host == base || host.ends_with(&format!(".{base}")),
        None => host == pattern,
    }
}

impl Engine {
    pub fn from_settings(settings: &Value) -> Self {
        let rules = rules_from_settings(settings);
        let log = log_from_settings(settings);
        let max_rule = rules.iter().map(|r| r.id).max().unwrap_or(0);
        let max_log = log.iter().map(|e| e.id).max().unwrap_or(0);
        Self {
            rules,
            log,
            next_rule_id: max_rule.saturating_add(1).max(1),
            next_log_id: max_log.saturating_add(1).max(1),
            seeded: false,
            seen: std::collections::BTreeMap::new(),
            fired_tab: std::collections::BTreeSet::new(),
            fired_time: std::collections::BTreeMap::new(),
        }
    }

    pub fn rules(&self) -> &[Rule] {
        &self.rules
    }

    pub fn log(&self) -> &[LogEntry] {
        &self.log
    }

    pub fn rules_value(&self) -> Value {
        rules_to_value(&self.rules)
    }

    pub fn log_value(&self) -> Value {
        log_to_value(&self.log)
    }

    pub fn create(&mut self, text: &str) -> Result<Rule, Error> {
        if self.rules.len() >= MAX_RULES {
            return Err(Error::TooManyRules);
        }
        let (trigger, action) = parse_rule_text(text)?;
        let rule = Rule { id: self.next_rule_id, text: clean_text(text), trigger, action, enabled: true };
        self.next_rule_id = self.next_rule_id.saturating_add(1).max(1);
        self.rules.push(rule.clone());
        Ok(rule)
    }

    pub fn remove(&mut self, id: u64) -> bool {
        let Some(pos) = self.rules.iter().position(|r| r.id == id) else { return false };
        self.rules.remove(pos);
        self.fired_tab.retain(|(rule_id, _)| *rule_id != id);
        self.fired_time.remove(&id);
        true
    }

    pub fn set_enabled(&mut self, id: u64, enabled: bool) -> bool {
        let Some(rule) = self.rules.iter_mut().find(|r| r.id == id) else { return false };
        rule.enabled = enabled;
        true
    }

    pub fn tick(&mut self, clock: &dyn Clock, tabs: &[TabSnapshot]) -> Vec<Effect> {
        let now = clock.now_seconds();
        let (hour, minute) = clock.local_time();
        let previously_seeded = self.seeded;
        let mut present = std::collections::BTreeSet::new();
        let mut site_events: Vec<(u32, String)> = Vec::new();
        for tab in tabs {
            present.insert(tab.id);
            match self.seen.get_mut(&tab.id) {
                Some(seen) => {
                    if seen.url != tab.url {
                        seen.url = tab.url.clone();
                        if previously_seeded {
                            site_events.push((tab.id, tab.url.clone()));
                        }
                    }
                }
                None => {
                    self.seen.insert(tab.id, Seen { at: now, url: tab.url.clone() });
                    if previously_seeded {
                        site_events.push((tab.id, tab.url.clone()));
                    }
                }
            }
        }
        self.seen.retain(|id, _| present.contains(id));
        self.fired_tab.retain(|(_, id)| present.contains(id));
        self.seeded = true;

        let rules = self.rules.clone();
        let mut effects = Vec::new();
        for rule in &rules {
            if !rule.enabled {
                continue;
            }
            match &rule.trigger {
                Trigger::SiteVisited { host } => {
                    for (tab_id, url) in &site_events {
                        if !host_matches(host, url) {
                            continue;
                        }
                        let Some(tab) = tabs.iter().find(|t| t.id == *tab_id && eligible(t)) else { continue };
                        self.execute(rule, tab, now, &mut effects);
                    }
                }
                Trigger::TabOpen { minutes } => {
                    for tab in tabs.iter().filter(|t| eligible(t)) {
                        let Some(seen) = self.seen.get(&tab.id) else { continue };
                        let age = now.saturating_sub(seen.at);
                        if age >= i64::from(*minutes) * 60 && self.fired_tab.insert((rule.id, tab.id)) {
                            self.execute(rule, tab, now, &mut effects);
                        }
                    }
                }
                Trigger::TimeOfDay { hour: target_hour, minute: target_minute } => {
                    if (hour, minute) != (*target_hour, *target_minute) {
                        continue;
                    }
                    if self.fired_time.get(&rule.id).is_some_and(|last| now.saturating_sub(*last) < 23 * 3600) {
                        continue;
                    }
                    let Some(tab) = tabs.iter().find(|t| t.active && eligible(t)) else { continue };
                    self.fired_time.insert(rule.id, now);
                    self.execute(rule, tab, now, &mut effects);
                }
            }
        }
        effects
    }

    fn execute(&mut self, rule: &Rule, tab: &TabSnapshot, at: i64, effects: &mut Vec<Effect>) {
        let (label, kind, group, effect) = match &rule.action {
            Action::CloseTab => (
                "fechar aba".to_string(),
                "close_tab",
                None,
                Effect::CloseTab { tab_id: tab.id, url: tab.url.clone(), title: tab.title.clone() },
            ),
            Action::MoveToGroup { group } => (
                format!("mover para pilha {group}"),
                "move_to_group",
                Some(group.clone()),
                Effect::MoveToGroup { tab_id: tab.id, group: group.clone(), previous: tab.group.clone() },
            ),
            Action::Summarize => (
                "resumir".to_string(),
                "summarize",
                None,
                Effect::Summarize { tab_id: tab.id, url: tab.url.clone(), title: tab.title.clone() },
            ),
        };
        let id = self.next_log_id;
        self.next_log_id = self.next_log_id.saturating_add(1).max(1);
        self.log.push(LogEntry {
            id,
            rule_id: rule.id,
            rule: rule.text.clone(),
            at,
            action: label,
            kind: kind.to_string(),
            tab: Some(tab.id),
            url: Some(tab.url.clone()),
            title: Some(tab.title.clone()),
            group,
            previous_group: tab.group.clone(),
            undone: false,
        });
        if self.log.len() > MAX_LOG {
            let excess = self.log.len() - MAX_LOG;
            self.log.drain(0..excess);
        }
        effects.push(effect);
    }

    pub fn revoke_log(&mut self, log_id: u64) -> Result<Undo, Error> {
        let entry = self.log.iter_mut().find(|e| e.id == log_id).ok_or(Error::LogNotFound)?;
        if entry.undone {
            return Err(Error::AlreadyRevoked);
        }
        entry.undone = true;
        Ok(match entry.kind.as_str() {
            "close_tab" => Undo::Reopen {
                url: entry.url.clone().unwrap_or_default(),
                title: entry.title.clone().unwrap_or_default(),
            },
            "move_to_group" => Undo::RestoreGroup { tab_id: entry.tab.unwrap_or(0), group: entry.previous_group.clone() },
            _ => Undo::Nothing,
        })
    }

    pub fn clear_log(&mut self) {
        self.log.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct FakeClock {
        now: i64,
        hm: (u8, u8),
    }

    impl FakeClock {
        fn at(now: i64, hour: u8, minute: u8) -> Self {
            Self { now, hm: (hour, minute) }
        }
        fn advance(&mut self, secs: i64) {
            self.now += secs;
        }
    }

    impl Clock for FakeClock {
        fn now_seconds(&self) -> i64 {
            self.now
        }
        fn local_time(&self) -> (u8, u8) {
            self.hm
        }
    }

    fn tab(id: u32, url: &str) -> TabSnapshot {
        TabSnapshot {
            id,
            url: url.into(),
            title: format!("Tab {id}"),
            group: None,
            active: id == 1,
            private: false,
            agent: false,
            hibernated: false,
        }
    }

    fn engine_with(text: &str) -> (Engine, Rule) {
        let mut engine = Engine::default();
        let rule = engine.create(text).expect("valid rule");
        (engine, rule)
    }

    #[test]
    fn risky_actions_are_refused_at_creation() {
        let mut engine = Engine::default();
        for text in [
            "quando visitar example.com, clicar em comprar",
            "quando visitar example.com, clique no botão",
            "quando visitar example.com, digitar senha",
            "quando visitar example.com, preencher o formulário",
            "quando visitar example.com, enviar o formulário",
            "quando visitar example.com, executar script",
            "quando visitar example.com, baixar o arquivo",
            "quando visitar example.com, apertar o botão",
            "quando visitar example.com, navegar para outro site",
            "quando visitar example.com, fechar aba e clicar",
        ] {
            assert_eq!(engine.create(text), Err(Error::RiskyAction), "{text}");
        }
        assert!(engine.rules().is_empty());
        for text in [
            "quando visitar example.com, fechar aba",
            "quando visitar example.com, mover para pilha Trabalho",
            "quando visitar example.com, resumir",
        ] {
            assert!(engine.create(text).is_ok(), "{text}");
        }
        assert_eq!(engine.rules().len(), 3);
    }

    #[test]
    fn invalid_rules_are_refused() {
        let mut engine = Engine::default();
        assert_eq!(engine.create("   "), Err(Error::Empty));
        assert_eq!(engine.create("quando visitar example.com"), Err(Error::BadFormat));
        assert_eq!(engine.create(&"x".repeat(MAX_RULE_TEXT + 1)), Err(Error::TooLong));
        assert_eq!(engine.create("quando dançar, fechar aba"), Err(Error::BadTrigger));
        assert_eq!(engine.create("quando aba aberta há 0 min, fechar aba"), Err(Error::BadMinutes));
        assert_eq!(engine.create("quando aba aberta há 99999 min, fechar aba"), Err(Error::BadMinutes));
        assert_eq!(engine.create("quando for 25:00, fechar aba"), Err(Error::BadTime));
        assert_eq!(engine.create("quando for 12:60, fechar aba"), Err(Error::BadTime));
        assert_eq!(engine.create("quando visitar http://example.com, fechar aba"), Err(Error::BadHost));
        assert_eq!(engine.create("quando visitar bad host, fechar aba"), Err(Error::BadHost));
        assert_eq!(engine.create("quando visitar example.com, dançar"), Err(Error::UnknownAction));
        assert_eq!(engine.create("quando visitar example.com, mover para pilha"), Err(Error::BadGroup));
        assert_eq!(engine.create(&format!("quando visitar example.com, mover para pilha {}", "x".repeat(MAX_GROUP_CHARS + 1))), Err(Error::BadGroup));
        assert_eq!(engine.create("quando visitar example.com, mover para pilha a\u{7}b"), Err(Error::BadFormat));
        assert!(engine.rules().is_empty());
    }

    #[test]
    fn valid_text_forms_parse_to_closed_triggers_and_actions() {
        assert_eq!(
            parse_rule_text("quando aba aberta há 30 min, fechar aba"),
            Ok((Trigger::TabOpen { minutes: 30 }, Action::CloseTab))
        );
        assert_eq!(
            parse_rule_text("quando uma aba fica aberta por 2 horas, resumir"),
            Ok((Trigger::TabOpen { minutes: 120 }, Action::Summarize))
        );
        assert_eq!(
            parse_rule_text("quando visitar *.example.com, mover para pilha Estudo"),
            Ok((Trigger::SiteVisited { host: "*.example.com".into() }, Action::MoveToGroup { group: "Estudo".into() }))
        );
        assert_eq!(
            parse_rule_text("quando for 07:05, resumir a página"),
            Ok((Trigger::TimeOfDay { hour: 7, minute: 5 }, Action::Summarize))
        );
        assert_eq!(
            parse_rule_text("quando às 18h30, fechar aba"),
            Ok((Trigger::TimeOfDay { hour: 18, minute: 30 }, Action::CloseTab))
        );
        assert_eq!(
            parse_rule_text("aba aberta ha 5 minutos, fechar aba"),
            Ok((Trigger::TabOpen { minutes: 5 }, Action::CloseTab))
        );
    }

    #[test]
    fn rules_listen_to_settings_but_drop_invalid_entries_and_cap_the_list() {
        let many: Vec<Value> = (0..MAX_RULES + 5)
            .map(|i| json!({"id": i + 1, "text": format!("quando visitar h{i}.com, fechar aba"), "enabled": true}))
            .collect();
        assert_eq!(rules_from_settings(&json!({ "aiRules": many })).len(), MAX_RULES);
        assert!(rules_from_settings(&json!({ "aiRules": "x" })).is_empty());
        let got = rules_from_settings(&json!({ "aiRules": [
            3,
            {"id": 1, "text": "quando visitar a.com, fechar aba"},
            {"id": 2, "text": "quando visitar b.com, clicar"},
            {"id": 3, "text": "quando visitar c.com, resumir", "enabled": false},
            {"id": 3, "text": "quando visitar d.com, fechar aba"},
            {"id": 4, "text": 5},
            {"text": "quando visitar e.com, fechar aba"}
        ] }));
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].id, 1);
        assert!(got[0].enabled);
        assert_eq!(got[1].id, 3);
        assert!(!got[1].enabled);
        assert_eq!(got[1].action, Action::Summarize);
    }

    #[test]
    fn rule_count_is_capped() {
        let mut engine = Engine::default();
        for i in 0..MAX_RULES {
            engine.create(&format!("quando visitar h{i}.com, fechar aba")).unwrap();
        }
        assert_eq!(engine.create("quando visitar overflow.com, fechar aba"), Err(Error::TooManyRules));
        assert_eq!(engine.rules().len(), MAX_RULES);
    }

    #[test]
    fn tab_open_trigger_fires_once_with_the_fake_clock() {
        let (mut engine, rule) = engine_with("quando aba aberta há 30 min, fechar aba");
        let mut clock = FakeClock::at(1_000, 12, 0);
        let tabs = vec![tab(1, "https://a.com/")];

        assert!(engine.tick(&clock, &tabs).is_empty(), "first observation only starts the timer");
        clock.advance(29 * 60);
        assert!(engine.tick(&clock, &tabs).is_empty());
        clock.advance(60);
        assert_eq!(engine.tick(&clock, &tabs), vec![Effect::CloseTab { tab_id: 1, url: "https://a.com/".into(), title: "Tab 1".into() }]);
        assert_eq!(engine.log().len(), 1);
        assert_eq!(engine.log()[0].at, clock.now);
        assert_eq!(engine.log()[0].rule_id, rule.id);
        assert_eq!(engine.log()[0].action, "fechar aba");
        assert_eq!(engine.log()[0].kind, "close_tab");
        assert_eq!(engine.log()[0].tab, Some(1));
        assert!(!engine.log()[0].undone);
        clock.advance(3600);
        assert!(engine.tick(&clock, &tabs).is_empty(), "does not fire twice for the same tab");
    }

    #[test]
    fn disabled_rules_do_not_run_and_private_or_agent_tabs_are_skipped() {
        let (mut engine, rule) = engine_with("quando aba aberta há 1 min, fechar aba");
        let mut clock = FakeClock::at(100, 10, 0);
        let ineligible = vec![
            TabSnapshot { private: true, ..tab(2, "https://a.com/") },
            TabSnapshot { agent: true, active: false, ..tab(3, "https://a.com/") },
            tab(4, "godri://settings"),
        ];
        assert!(engine.tick(&clock, &ineligible).is_empty());
        clock.advance(120);
        assert!(engine.tick(&clock, &ineligible).is_empty(), "only ineligible tabs are present");
        let tabs = vec![tab(1, "https://a.com/")];
        assert!(engine.tick(&clock, &tabs).is_empty(), "first observation starts the timer");
        clock.advance(120);
        assert!(engine.set_enabled(rule.id, false));
        assert!(engine.tick(&clock, &tabs).is_empty(), "disabled");
        assert!(engine.set_enabled(rule.id, true));
        assert_eq!(engine.tick(&clock, &tabs).len(), 1);
    }

    #[test]
    fn site_visited_trigger_matches_hosts_and_wildcards() {
        let (mut engine, _) = engine_with("quando visitar example.com, mover para pilha Trabalho");
        engine.create("quando visitar *.news.com, resumir").unwrap();
        let mut clock = FakeClock::at(1_000, 12, 0);
        let base = vec![tab(1, "https://other.com/")];
        assert!(engine.tick(&clock, &base).is_empty(), "seed existing navigation");
        let visited = vec![tab(1, "https://example.com/page")];
        assert_eq!(
            engine.tick(&clock, &visited),
            vec![Effect::MoveToGroup { tab_id: 1, group: "Trabalho".into(), previous: None }]
        );
        assert_eq!(engine.log().len(), 1);
        assert_eq!(engine.log()[0].kind, "move_to_group");
        assert_eq!(engine.log()[0].group.as_deref(), Some("Trabalho"));
        assert_eq!(engine.log()[0].previous_group, None);
        clock.advance(60);
        assert!(engine.tick(&clock, &visited).is_empty(), "same URL does not fire again");

        let sub = vec![tab(1, "https://a.news.com/story")];
        assert_eq!(engine.tick(&clock, &sub), vec![Effect::Summarize { tab_id: 1, url: "https://a.news.com/story".into(), title: "Tab 1".into() }]);
        assert_eq!(engine.log().len(), 2);
        let evil = vec![tab(1, "https://example.com.evil.test/")];
        assert!(engine.tick(&clock, &evil).is_empty());
        let back = vec![tab(1, "https://example.com/again")];
        assert_eq!(engine.tick(&clock, &back).len(), 1, "a new visit fires again");
    }

    #[test]
    fn time_of_day_trigger_uses_local_clock_and_fires_once_per_day() {
        let (mut engine, _) = engine_with("quando for 18:30, resumir");
        let tabs = vec![tab(1, "https://a.com/")];
        let mut clock = FakeClock::at(10_000, 18, 29);
        assert!(engine.tick(&clock, &tabs).is_empty());
        clock.hm = (18, 30);
        assert_eq!(engine.tick(&clock, &tabs), vec![Effect::Summarize { tab_id: 1, url: "https://a.com/".into(), title: "Tab 1".into() }]);
        assert_eq!(engine.log().len(), 1);
        assert_eq!(engine.log()[0].action, "resumir");
        assert_eq!(engine.log()[0].kind, "summarize");
        clock.advance(20);
        assert!(engine.tick(&clock, &tabs).is_empty(), "same minute runs once");
        clock.advance(86_400);
        assert_eq!(engine.tick(&clock, &tabs).len(), 1, "next day fires again");
        let none = vec![TabSnapshot { agent: true, ..tab(1, "https://a.com/") }];
        clock.advance(86_400);
        assert!(engine.tick(&clock, &none).is_empty(), "no eligible active tab");
    }

    #[test]
    fn every_execution_is_logged_visible_and_revocable() {
        let (mut engine, _) = engine_with("quando visitar example.com, mover para pilha Trabalho");
        let mut clock = FakeClock::at(1_000, 12, 0);
        assert!(engine.tick(&clock, &[tab(1, "https://other.com/")]).is_empty());
        let mut current = tab(1, "https://example.com/x");
        current.group = Some("Antigo".into());
        let effects = engine.tick(&clock, &[current.clone()]);
        assert_eq!(effects, vec![Effect::MoveToGroup { tab_id: 1, group: "Trabalho".into(), previous: Some("Antigo".into()) }]);
        let entry = engine.log()[0].clone();
        assert_eq!(entry.url.as_deref(), Some("https://example.com/x"));
        assert_eq!(entry.title.as_deref(), Some("Tab 1"));
        assert_eq!(entry.previous_group.as_deref(), Some("Antigo"));
        assert_eq!(engine.revoke_log(entry.id), Ok(Undo::RestoreGroup { tab_id: 1, group: Some("Antigo".into()) }));
        assert!(engine.log()[0].undone);
        assert_eq!(engine.revoke_log(entry.id), Err(Error::AlreadyRevoked));
        assert_eq!(engine.revoke_log(999), Err(Error::LogNotFound));

        let (mut closer, _) = engine_with("quando visitar close.com, fechar aba");
        assert!(closer.tick(&clock, &[tab(2, "https://other.com/")]).is_empty());
        assert_eq!(closer.tick(&clock, &[tab(2, "https://close.com/")]).len(), 1);
        assert_eq!(closer.revoke_log(closer.log()[0].id), Ok(Undo::Reopen { url: "https://close.com/".into(), title: "Tab 2".into() }));

        let (mut summarizer, _) = engine_with("quando visitar read.com, resumir");
        assert!(summarizer.tick(&clock, &[tab(3, "https://other.com/")]).is_empty());
        assert_eq!(summarizer.tick(&clock, &[tab(3, "https://read.com/")]).len(), 1);
        assert_eq!(summarizer.revoke_log(summarizer.log()[0].id), Ok(Undo::Nothing));
    }

    #[test]
    fn log_keeps_only_the_most_recent_entries() {
        let (mut engine, _) = engine_with("quando for 09:00, resumir");
        let mut clock = FakeClock::at(1_000, 9, 0);
        let tabs = vec![tab(1, "https://a.com/")];
        for _ in 0..(MAX_LOG + 7) {
            let effects = engine.tick(&clock, &tabs);
            assert_eq!(effects.len(), 1);
            clock.advance(86_400);
        }
        assert_eq!(engine.log().len(), MAX_LOG);
        assert_eq!(engine.log().last().unwrap().at, clock.now - 86_400);
        assert!(engine.log()[0].at > 1_000);
    }

    #[test]
    fn rules_and_log_persist_in_settings() {
        let (mut engine, _) = engine_with("quando visitar example.com, fechar aba");
        let mut clock = FakeClock::at(1_000, 12, 0);
        assert!(engine.tick(&clock, &[tab(1, "https://other.com/")]).is_empty());
        assert_eq!(engine.tick(&clock, &[tab(1, "https://example.com/")]).len(), 1);

        let mut settings = crate::settings::Settings::from_value(json!({})).unwrap();
        settings.set_ai_rules(engine.rules());
        settings.set_ai_rules_log(engine.log());
        assert_eq!(settings.ai_rules(), engine.rules());
        assert_eq!(settings.ai_rules_log(), engine.log());

        let restored = Engine::from_settings(settings.value());
        assert_eq!(restored.rules(), engine.rules());
        assert_eq!(restored.log(), engine.log());
        assert_eq!(restored.log()[0].at, 1_000);
        assert_eq!(restored.log()[0].url.as_deref(), Some("https://example.com/"));

        let bad = Engine::from_settings(&json!({ "aiRules": [{"id": 7, "text": "quando visitar a.com, clicar"}], "aiRulesLog": "x" }));
        assert!(bad.rules().is_empty() && bad.log().is_empty());
        let bad_log = log_from_settings(&json!({ "aiRulesLog": [3, {"id": 1}] }));
        assert!(bad_log.is_empty());
    }

    #[test]
    fn remove_and_missing_ids() {
        let (mut engine, rule) = engine_with("quando visitar example.com, fechar aba");
        assert!(!engine.set_enabled(999, false));
        assert!(!engine.remove(999));
        assert!(engine.remove(rule.id));
        assert!(engine.rules().is_empty());
    }
}
