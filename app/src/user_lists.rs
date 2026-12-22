//! User's own filter lists: strict parsing with line errors, HTTPS download through the
//! pinned client, and local storage. Lists are data only: scriptlets are refused.

use std::net::IpAddr;

use serde::{Deserialize, Serialize};

use crate::http_get::HttpError;
use crate::net_guard::SystemResolver;
use crate::store;

pub const MAX_BYTES: usize = 5 * 1024 * 1024;
pub const MAX_RULES: usize = 20_000;
pub const MAX_LISTS: usize = 5;
pub const MAX_LINE_BYTES: usize = 4096;
const FILE: &str = "user_lists.json";
const MAX_NAME: usize = 80;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListError {
    pub line: usize,
    pub message: &'static str,
}

impl std::fmt::Display for ListError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.line == 0 {
            write!(f, "{}", self.message)
        } else {
            write!(f, "linha {}: {}", self.line, self.message)
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParsedList {
    pub rules: Vec<String>,
}

fn has_scriptlet(line: &str) -> bool {
    line.contains("##+js(") || line.contains("#@#+js(") || line.contains("#$#+js(")
}

fn valid_host_chars(text: &str) -> bool {
    !text.is_empty() && text.len() <= 253 && text.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_')) && !text.starts_with('.') && !text.ends_with('.') && !text.contains("..")
}

fn valid_domain_list(domains: &str) -> bool {
    domains.split(',').all(|part| {
        let d = part.trim().trim_start_matches('~');
        valid_host_chars(d) || (d.len() <= 253 && d.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b'*')) && !d.is_empty())
    })
}

fn valid_options(options: &str) -> bool {
    !options.is_empty()
        && !options.chars().any(|c| c.is_whitespace() || c.is_control())
        && options.split(',').all(|o| {
            !o.is_empty() && o.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'=' | b'~' | b'.' | b'/' | b':'))
        })
}

fn cosmetic_marker(line: &str) -> Option<(usize, &'static str)> {
    const MARKERS: [&str; 4] = ["##", "#@#", "#?#", "#$#"];
    MARKERS.iter().filter_map(|m| line.find(m).map(|p| (p, *m))).min_by_key(|(p, m)| (*p, usize::MAX - m.len()))
}

fn valid_rule(line: &str) -> bool {
    if has_scriptlet(line) || line.starts_with('<') {
        return false;
    }
    if let Some((pos, marker)) = cosmetic_marker(line) {
        let (domains, selector) = (&line[..pos], &line[pos + marker.len()..]);
        if selector.trim().is_empty() || selector.chars().any(|c| c.is_control()) {
            return false;
        }
        return domains.is_empty() || valid_domain_list(domains);
    }
    let core = line.strip_prefix("@@").unwrap_or(line);
    if core.is_empty() {
        return false;
    }
    let (pattern, _) = match core.rsplit_once('$') {
        Some((p, o)) => {
            if !valid_options(o) {
                return false;
            }
            (p, Some(o))
        }
        None => (core, None),
    };
    if pattern.is_empty() {
        return false;
    }
    if pattern.starts_with('/') {
        return pattern.len() >= 2 && pattern.ends_with('/') && !pattern.chars().any(|c| c.is_whitespace() || c.is_control());
    }
    if pattern.bytes().any(|b| b <= 0x20 || b == 0x7f || matches!(b, b'<' | b'"' | b'`' | b'\\')) {
        return false;
    }
    if pattern.starts_with("||") || pattern.starts_with('|') {
        let rest = pattern.trim_start_matches('|');
        return !rest.is_empty() && !rest.starts_with('^') && !rest.starts_with('/');
    }
    if pattern.contains('^') || pattern.contains('*') {
        return !pattern.starts_with('^');
    }
    let host = pattern.split(|c| c == '^' || c == '/' || c == ':').next().unwrap_or("");
    valid_host_chars(host) && host.contains('.')
}

/// Parses a user filter list; comments and headings are dropped, malformed rules report
/// their 1-based line number. Scriptlets are never accepted.
pub fn parse(text: &str) -> Result<ParsedList, ListError> {
    if text.len() > MAX_BYTES {
        return Err(ListError { line: 0, message: "lista maior que 5 MiB" });
    }
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut rules = Vec::new();
    for (idx, raw) in text.lines().enumerate() {
        let line = idx + 1;
        if raw.contains('\0') {
            return Err(ListError { line, message: "caractere nulo" });
        }
        let t = raw.trim();
        if t.is_empty() || t.starts_with('!') {
            continue;
        }
        if t.starts_with('[') {
            if !t.ends_with(']') || t.len() > 80 {
                return Err(ListError { line, message: "cabeçalho inválido" });
            }
            continue;
        }
        if raw.len() > MAX_LINE_BYTES {
            return Err(ListError { line, message: "linha longa demais" });
        }
        if raw.chars().any(char::is_control) {
            return Err(ListError { line, message: "caractere de controle" });
        }
        if has_scriptlet(t) {
            return Err(ListError { line, message: "scriptlets não são permitidos em listas personalizadas" });
        }
        if !valid_rule(t) {
            return Err(ListError { line, message: "regra inválida" });
        }
        if rules.len() >= MAX_RULES {
            return Err(ListError { line, message: "limite de regras excedido" });
        }
        rules.push(t.to_string());
    }
    if rules.is_empty() {
        return Err(ListError { line: 0, message: "lista vazia" });
    }
    Ok(ParsedList { rules })
}

/// Splits a supported HTTPS list URL into the host and path+query `pinned_get` takes.
pub fn parse_fetch_url(raw: &str) -> Result<(String, String), &'static str> {
    let url = url::Url::parse(raw.trim()).map_err(|_| "URL inválida: use um endereço https.")?;
    if url.scheme() != "https" {
        return Err("URL inválida: use um endereço https.");
    }
    if !url.username().is_empty() || url.password().is_some() || url.port().is_some_and(|p| p != 443) {
        return Err("URL inválida: sem usuário, senha ou porta alternativa.");
    }
    let host = url.host_str().ok_or("URL inválida: sem host.")?;
    if host.parse::<IpAddr>().is_ok() || !valid_host_chars(host) {
        return Err("URL inválida: use um nome de host público.");
    }
    let mut path = url.path().to_string();
    if path.is_empty() {
        path.push('/');
    }
    if let Some(query) = url.query() {
        path.push('?');
        path.push_str(query);
    }
    if !path.starts_with('/') || !path.bytes().all(|b| (0x21..=0x7e).contains(&b)) {
        return Err("URL inválida: caminho com caracteres não suportados.");
    }
    Ok((host.to_ascii_lowercase(), path))
}

fn clean_name(raw: &str) -> String {
    let text: String = raw.chars().filter(|c| !c.is_control()).take(MAX_NAME).collect();
    let trimmed = text.trim();
    if trimmed.is_empty() {
        "Lista personalizada".to_string()
    } else {
        trimmed.to_string()
    }
}

fn clean_origin(raw: &str) -> String {
    raw.chars().filter(|c| !c.is_control()).take(2048).collect()
}

fn name_from_url(raw: &str, host: &str) -> String {
    let from_path = url::Url::parse(raw)
        .ok()
        .and_then(|u| u.path_segments().and_then(|mut s| s.next_back().map(str::to_string)))
        .filter(|s| !s.is_empty());
    clean_name(from_path.as_deref().unwrap_or(host))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserList {
    pub id: u32,
    pub name: String,
    pub source: String,
    pub origin: String,
    pub rules: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserLists {
    pub lists: Vec<UserList>,
    #[serde(default)]
    pub next_id: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ListView {
    pub id: u32,
    pub name: String,
    pub source: String,
    pub rules: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FetchedList {
    pub name: String,
    pub origin: String,
    pub rules: Vec<String>,
}

impl UserLists {
    fn sanitized_list(mut list: UserList) -> Option<UserList> {
        list.name = clean_name(&list.name);
        if list.source != "url" {
            list.source = "file".into();
        }
        list.origin = clean_origin(&list.origin);
        list.rules = list
            .rules
            .into_iter()
            .take(MAX_RULES)
            .filter_map(|rule| parse(&rule).ok().and_then(|p| p.rules.into_iter().next()))
            .collect();
        (!list.rules.is_empty()).then_some(list)
    }

    pub fn sanitized(raw: Self) -> Self {
        let mut lists = Vec::new();
        let mut next_id = raw.next_id.max(1);
        for list in raw.lists {
            if lists.len() >= MAX_LISTS {
                break;
            }
            let Some(list) = Self::sanitized_list(list) else { continue };
            next_id = next_id.max(list.id.saturating_add(1));
            lists.push(list);
        }
        Self { lists, next_id }
    }

    pub fn load() -> Self {
        store::load::<UserLists>(FILE).map(Self::sanitized).unwrap_or_default()
    }

    pub fn add(&mut self, name: String, source: &str, origin: String, rules: Vec<String>) -> Result<u32, &'static str> {
        if self.lists.len() >= MAX_LISTS {
            return Err("Limite de 5 listas personalizadas atingido.");
        }
        if rules.is_empty() || rules.len() > MAX_RULES {
            return Err("Lista inválida.");
        }
        let parsed = parse(&rules.join("\n")).map_err(|_| "Lista inválida.")?;
        let id = self.next_id.max(1);
        self.next_id = id.checked_add(1).ok_or("Limite de listas personalizadas atingido.")?;
        self.lists.push(UserList {
            id,
            name: clean_name(&name),
            source: if source == "url" { "url".into() } else { "file".into() },
            origin: clean_origin(&origin),
            rules: parsed.rules,
        });
        Ok(id)
    }

    pub fn remove(&mut self, id: u32) -> bool {
        let before = self.lists.len();
        self.lists.retain(|l| l.id != id);
        self.lists.len() != before
    }

    pub fn texts(&self) -> Vec<String> {
        self.lists.iter().map(|l| l.rules.join("\n")).collect()
    }

    pub fn views(&self) -> Vec<ListView> {
        self.lists.iter().map(|l| ListView { id: l.id, name: l.name.clone(), source: l.source.clone(), rules: l.rules.len() }).collect()
    }
}

pub fn save(lists: &UserLists) {
    store::save(FILE, lists);
}

/// Downloads and parses a user list over HTTPS through the pinned client. Blocking.
pub fn fetch_url(raw: &str) -> Result<FetchedList, String> {
    let (host, path) = parse_fetch_url(raw).map_err(str::to_string)?;
    let answer = crate::pinned_get::get(&host, &path, &SystemResolver, MAX_BYTES).map_err(|error| match error {
        HttpError::Blocked => "Endereço não permitido: só hosts públicos.".to_string(),
        HttpError::TooBig => "Lista inválida: o arquivo passa de 5 MiB.".to_string(),
        _ => "Não foi possível baixar a lista.".to_string(),
    })?;
    if !(200..300).contains(&answer.status) {
        return Err(format!("O servidor respondeu com o erro {}.", answer.status));
    }
    let text = String::from_utf8(answer.body).map_err(|_| "O arquivo baixado não é texto UTF-8.".to_string())?;
    let parsed = parse(&text).map_err(|error| format!("Lista inválida: {error}"))?;
    Ok(FetchedList { name: name_from_url(raw, &host), origin: raw.trim().to_string(), rules: parsed.rules })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_malformed_line_reports_its_number() {
        let err = parse("! Title: x\n||ok.example^\nnot a rule\n||other.example^\n").unwrap_err();
        assert_eq!(err.line, 3);
        assert!(err.to_string().contains("linha 3"));
    }

    #[test]
    fn html_bad_options_empty_nul_and_caps_are_refused() {
        assert_eq!(parse("<html><body>x</body></html>").unwrap_err().line, 1);
        assert_eq!(parse("||ok.example^\n||e.example^$script,,x\n").unwrap_err().line, 2);
        assert_eq!(parse("! only comment\n\n").unwrap_err().line, 0);
        assert_eq!(parse("||ok.example^\n||e.example^\0\n").unwrap_err().line, 2);
        let many = format!("||ok.example^\n{}", "||a.example^\n".repeat(MAX_RULES));
        assert_eq!(parse(&many).unwrap_err().line, MAX_RULES + 1);
        assert_eq!(parse(&"x".repeat(MAX_BYTES + 1)).unwrap_err().line, 0);
    }

    #[test]
    fn scriptlets_are_refused_in_user_lists() {
        let err = parse("! x\nnews.example##+js(set-constant, a, b)\n").unwrap_err();
        assert_eq!(err.line, 2);
    }

    #[test]
    fn valid_adblock_rules_are_kept_and_comments_dropped() {
        let p = parse("\u{feff}[Adblock Plus 2.0]\n! Title: Minha\n\n||ads.example^\n@@||ok.example^$script\n##.banner\nnews.example##.promo > a\nbanner.example^$third-party\n").unwrap();
        assert_eq!(p.rules, vec!["||ads.example^", "@@||ok.example^$script", "##.banner", "news.example##.promo > a", "banner.example^$third-party"]);
    }

    #[test]
    fn only_https_urls_without_a_user_or_nonstandard_port_are_accepted() {
        assert_eq!(parse_fetch_url("https://Example.com/lists/a.txt?x=1").unwrap(), ("example.com".to_string(), "/lists/a.txt?x=1".to_string()));
        for u in ["http://example.com/a", "https://user:pw@example.com/a", "https://example.com:8443/a", "file:///a", "not a url", "https://127.0.0.1/a"] {
            assert!(parse_fetch_url(u).is_err(), "{u}");
        }
    }

    #[test]
    fn lists_are_capped_and_stored_with_labels() {
        let mut lists = UserLists::default();
        let id = lists.add("A".into(), "file", "a.txt".into(), vec!["||a.example^".into()]).unwrap();
        assert_eq!(lists.views()[0].rules, 1);
        assert_eq!(lists.texts(), vec!["||a.example^".to_string()]);
        assert!(lists.remove(id));
        assert!(!lists.remove(id));
        for n in 0..MAX_LISTS {
            lists.add(format!("L{n}"), "file", format!("l{n}.txt"), vec!["||a.example^".into()]).unwrap();
        }
        assert!(lists.add("L".into(), "file", "x.txt".into(), vec!["||a.example^".into()]).is_err());
    }

    #[test]
    fn tampered_rules_are_sanitized_when_loaded() {
        let raw = UserLists {
            lists: vec![UserList { id: 1, name: "x".into(), source: "file".into(), origin: "x".into(), rules: vec!["news.example##+js(alert, 1)".into(), "||ok.example^".into()] }],
            next_id: 2,
        };
        let clean = UserLists::sanitized(raw);
        assert_eq!(clean.lists.len(), 1);
        assert_eq!(clean.lists[0].rules, vec!["||ok.example^"]);
        assert!(clean.remove(1));
    }
}
