//! Tab auto-grouping: a tiny multinomial naive Bayes learned from user feedback.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Pseudo-observations given to each built-in keyword.
const SEED_WEIGHT: u32 = 20;
/// User feedback counts as much as a seed keyword: heavier feedback let trained groups absorb
/// unrelated tabs (see `grouping_sweep`).
const USER_WEIGHT: u32 = SEED_WEIGHT;
/// User feedback weighed this many times a seed keyword before `FORMAT_VERSION` 1.
const LEGACY_USER_WEIGHT: u32 = 3 * SEED_WEIGHT;
/// Version at which user feedback switched to `USER_WEIGHT`.
const WEIGHT_VERSION: u32 = 1;
/// Saved-file format: 2 records where each learned label came from; version 1 used the current weight.
const FORMAT_VERSION: u32 = 2;
/// Minimum posterior probability needed to suggest a group. Above ~0.81 seeds-only recall collapses.
const MIN_PROBABILITY: f64 = 0.8;

/// How many tokens a suggestion explanation names.
const WHY_LIMIT: usize = 3;

const STOPWORDS: &[&str] = &[
    "www", "http", "https", "html", "htm", "php", "com", "org", "net", "gov", "edu", "amp",
    "index", "para", "uma", "uns", "das", "dos", "que", "por", "mais", "como", "sem", "sobre",
    "nao", "seu", "sua", "ele", "ela", "the", "and", "for", "with", "you", "your", "are", "this",
    "that", "from", "not", "all", "can", "has", "was",
];

const SEEDS: &[(&str, &[&str])] = &[
    (
        "Dev",
        &[
            "github", "gitlab", "stackoverflow", "rust", "docs", "crates", "npm", "python", "api",
            "code", "developer", "javascript", "typescript", "localhost", "bitbucket", "docker",
            "linux", "programming", "compiler", "repository",
        ],
    ),
    (
        "Faculdade",
        &[
            "moodle", "ava", "aula", "prova", "universidade", "ufpr", "usp", "scholar", "artigo",
            "pdf", "classroom", "faculdade", "disciplina", "curso", "course", "lecture", "thesis",
            "journal", "academic", "edu",
        ],
    ),
    (
        "Trabalho",
        &[
            "linkedin", "jira", "slack", "teams", "outlook", "notion", "confluence", "gupy", "vaga",
            "meet", "calendar", "trabalho", "reuniao", "meeting", "empresa", "curriculo", "career",
            "indeed", "catho", "office",
        ],
    ),
    (
        "Lazer",
        &[
            "youtube", "twitch", "netflix", "spotify", "anime", "game", "steam", "reddit",
            "crunchyroll", "video", "musica", "music", "filme", "movie", "serie", "jogo", "gaming",
            "instagram", "tiktok", "podcast",
        ],
    ),
    (
        "Compras",
        &[
            "amazon", "mercadolivre", "shopee", "aliexpress", "magalu", "walmart", "preco",
            "carrinho", "cupom", "loja", "shop", "store", "comprar", "oferta", "desconto", "cart",
            "checkout", "price", "frete", "produto",
        ],
    ),
    (
        "Notícias",
        &[
            "g1", "uol", "folha", "estadao", "news", "bbc", "cnn", "noticia", "noticias", "jornal",
            "reuters", "globo", "politica", "economia", "headline", "breaking", "mundo", "agora",
            "report", "reportagem",
        ],
    ),
];

/// Where a learned label came from: a manual action or an accepted suggestion.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    #[default]
    Manual,
    Accepted,
}

/// Token counts of one group.
#[derive(Clone, Default, Serialize, Deserialize)]
struct Group {
    counts: BTreeMap<String, u32>,
    total: u32,
    /// Part of `counts` learned from accepted suggestions; the rest is manual.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    accepted_counts: BTreeMap<String, u32>,
    #[serde(default, skip_serializing_if = "is_zero")]
    accepted_total: u32,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

fn add_count(counts: &mut BTreeMap<String, u32>, token: &str, weight: u32) {
    let count = counts.entry(token.to_string()).or_insert(0);
    *count = count.saturating_add(weight);
}

fn sub_count(counts: &mut BTreeMap<String, u32>, token: &str, weight: u32) -> u32 {
    let Some(count) = counts.get_mut(token) else { return 0 };
    let removed = weight.min(*count);
    *count -= removed;
    if *count == 0 {
        counts.remove(token);
    }
    removed
}

impl Group {
    fn add(&mut self, token: &str, weight: u32, source: Source) {
        add_count(&mut self.counts, token, weight);
        self.total = self.total.saturating_add(weight);
        if source == Source::Accepted {
            add_count(&mut self.accepted_counts, token, weight);
            self.accepted_total = self.accepted_total.saturating_add(weight);
        }
    }

    fn sub(&mut self, token: &str, weight: u32) {
        let removed = sub_count(&mut self.counts, token, weight);
        self.total = self.total.saturating_sub(removed);
        let removed_accepted = sub_count(&mut self.accepted_counts, token, removed);
        self.accepted_total = self.accepted_total.saturating_sub(removed_accepted);
    }

    fn has(&self, token: &str) -> bool {
        self.counts.contains_key(token)
    }

    /// Same group without the labels learned from accepted suggestions.
    fn manual_only(&self) -> Self {
        let mut out = self.clone();
        for (token, weight) in &self.accepted_counts {
            sub_count(&mut out.counts, token, *weight);
        }
        out.total = out.total.saturating_sub(self.accepted_total);
        out.accepted_counts.clear();
        out.accepted_total = 0;
        out
    }

    /// Log-likelihood of the tokens with Laplace smoothing over `vocab` words.
    fn log_likelihood(&self, tokens: &[&String], vocab: f64) -> f64 {
        let denom = f64::from(self.total) + vocab;
        tokens
            .iter()
            .map(|t| ((f64::from(self.counts.get(*t).copied().unwrap_or(0)) + 1.0) / denom).ln())
            .sum()
    }
}

/// Multinomial naive Bayes over URL and title tokens, one class per group.
#[derive(Clone, Serialize, Deserialize)]
pub struct GroupModel {
    #[serde(default)]
    version: u32,
    groups: BTreeMap<String, Group>,
}

impl GroupModel {
    /// Model primed with built-in keywords for the default groups.
    pub fn with_seeds() -> Self {
        Self::with_seed_weight(SEED_WEIGHT)
    }

    fn with_seed_weight(seed_weight: u32) -> Self {
        let mut model = Self { version: FORMAT_VERSION, groups: BTreeMap::new() };
        for (name, words) in SEEDS {
            let group = model.groups.entry((*name).to_string()).or_default();
            for word in *words {
                group.add(word, seed_weight, Source::Manual);
            }
        }
        model
    }

    /// Best group and its probability, or `None` when the model is not confident.
    pub fn predict(&self, url: &str, title: &str) -> Option<(String, f64)> {
        self.predict_at(url, title, MIN_PROBABILITY)
    }

    fn predict_at(&self, url: &str, title: &str, min_probability: f64) -> Option<(String, f64)> {
        let all = tokens(url, title);
        let known: Vec<&String> = all.iter().filter(|t| self.knows(t)).collect();
        if known.is_empty() {
            return None;
        }
        let vocab = self.vocab().len() as f64;
        let scores: Vec<(&String, f64)> = self
            .groups
            .iter()
            .map(|(name, g)| (name, g.log_likelihood(&known, vocab)))
            .collect();
        let (name, probability) = best_posterior(&scores)?;
        let seen = self.groups.get(name)?;
        let supported = known.iter().any(|t| seen.has(t));
        (supported && probability >= min_probability).then(|| (name.clone(), probability))
    }

    /// The tokens of this tab that weigh most in `group`, heaviest first (ties by name).
    /// Empty when the group or every token is unknown. Used to explain a suggestion.
    pub fn why(&self, url: &str, title: &str, group: &str) -> Vec<String> {
        let Some(seen) = self.groups.get(group) else { return Vec::new() };
        let mut known: Vec<(u32, String)> = tokens(url, title)
            .into_iter()
            .filter(|t| !t.starts_with("host:"))
            .filter_map(|t| seen.counts.get(&t).map(|c| (*c, t)))
            .collect();
        known.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        known.into_iter().take(WHY_LIMIT).map(|(_, t)| t).collect()
    }

    /// Records that the user put this tab in `group` (creates the group if new).
    pub fn learn(&mut self, url: &str, title: &str, group: &str) {
        self.learn_from(url, title, group, Source::Manual);
    }

    /// Records a label and whether it came from a manual action or an accepted suggestion.
    pub fn learn_from(&mut self, url: &str, title: &str, group: &str, source: Source) {
        self.learn_weighted(url, title, group, USER_WEIGHT, source);
    }

    fn learn_weighted(&mut self, url: &str, title: &str, group: &str, weight: u32, source: Source) {
        let entry = self.groups.entry(group.to_string()).or_default();
        for token in tokens(url, title) {
            entry.add(&token, weight, source);
        }
    }

    /// The model without the labels learned from accepted suggestions.
    pub fn manual_only(&self) -> Self {
        let groups = self
            .groups
            .iter()
            .filter_map(|(name, group)| {
                let manual = group.manual_only();
                (!manual.counts.is_empty()).then(|| (name.clone(), manual))
            })
            .collect();
        Self { version: FORMAT_VERSION, groups }
    }

    /// Reverts feedback: the user removed this tab from `group`.
    pub fn unlearn(&mut self, url: &str, title: &str, group: &str) {
        let Some(entry) = self.groups.get_mut(group) else { return };
        for token in tokens(url, title) {
            entry.sub(&token, USER_WEIGHT);
        }
    }

    /// The user moved a tab: forgets the automatic group `from` and learns the chosen `to`.
    pub fn relocate(&mut self, url: &str, title: &str, from: Option<&str>, to: Option<&str>) {
        self.relocate_from(url, title, from, to, Source::Manual);
    }

    /// Like `relocate`, recording where the chosen label came from. Accepting a suggestion
    /// (`from == to`, an accepted source) still records an accepted example.
    pub fn relocate_from(&mut self, url: &str, title: &str, from: Option<&str>, to: Option<&str>, source: Source) {
        if from == to {
            if source == Source::Accepted {
                if let Some(group) = to {
                    self.learn_from(url, title, group, Source::Accepted);
                }
            }
            return;
        }
        if let Some(prev) = from {
            self.unlearn(url, title, prev);
        }
        if let Some(next) = to {
            self.learn_from(url, title, next, source);
        }
    }

    /// Renames a group, merging counts when `to` already exists.
    pub fn rename_group(&mut self, from: &str, to: &str) {
        if from == to {
            return;
        }
        let Some(moved) = self.groups.remove(from) else { return };
        let target = self.groups.entry(to.to_string()).or_default();
        for (token, count) in moved.counts {
            target.add(&token, count, Source::Manual);
        }
        for (token, count) in moved.accepted_counts {
            add_count(&mut target.accepted_counts, &token, count);
        }
        target.accepted_total = target.accepted_total.saturating_add(moved.accepted_total);
    }

    /// Names of all known groups, sorted.
    #[cfg(test)]
    pub fn groups(&self) -> Vec<String> {
        self.groups.keys().cloned().collect()
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_else(|_| "{}".into())
    }

    /// Parses a saved model; falls back to the seeds on bad or empty input.
    pub fn from_json(text: &str) -> Self {
        serde_json::from_str::<Self>(text)
            .ok()
            .filter(|m| !m.groups.is_empty())
            .map(Self::migrated)
            .unwrap_or_else(Self::with_seeds)
    }

    /// Rescales a file saved with the legacy user weight so old training keeps its relative
    /// strength: the seed part of each count stays, the user part shrinks to `USER_WEIGHT`.
    fn migrated(mut self) -> Self {
        if self.version < WEIGHT_VERSION {
            for (name, group) in self.groups.iter_mut() {
                let seeds: BTreeSet<&str> = SEEDS
                    .iter()
                    .filter(|(n, _)| n == name)
                    .flat_map(|(_, words)| words.iter().copied())
                    .collect();
                for (token, count) in group.counts.iter_mut() {
                    let seed_part = if seeds.contains(token.as_str()) { (*count).min(SEED_WEIGHT) } else { 0 };
                    let user_part = (*count - seed_part).div_ceil(LEGACY_USER_WEIGHT / USER_WEIGHT);
                    *count = seed_part + user_part;
                }
                group.total = group.counts.values().sum();
            }
        }
        // Older files have no `accepted_*` fields, so every learned label stays manual.
        self.version = FORMAT_VERSION;
        self
    }

    fn knows(&self, token: &str) -> bool {
        self.groups.values().any(|g| g.has(token))
    }

    fn vocab(&self) -> BTreeSet<&str> {
        self.groups.values().flat_map(|g| g.counts.keys().map(String::as_str)).collect()
    }
}

/// Softmax over log scores; returns the winner with its probability.
fn best_posterior<'a>(scores: &[(&'a String, f64)]) -> Option<(&'a String, f64)> {
    let (best, top) = scores.iter().copied().max_by(|a, b| a.1.total_cmp(&b.1))?;
    let sum: f64 = scores.iter().map(|(_, s)| (s - top).exp()).sum();
    Some((best, 1.0 / sum))
}

// ---- tokenization (pure) ----

/// Lowercases and strips common Latin accents.
fn fold(text: &str) -> String {
    text.chars().flat_map(char::to_lowercase).map(fold_char).collect()
}

fn fold_char(c: char) -> char {
    match c {
        'á' | 'à' | 'â' | 'ã' | 'ä' | 'å' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
        'ú' | 'ù' | 'û' | 'ü' => 'u',
        'ç' => 'c',
        'ñ' => 'n',
        other => other,
    }
}

fn keep(word: &str, min_len: usize) -> bool {
    word.chars().count() >= min_len
        && !word.chars().all(|c| c.is_ascii_digit())
        && !STOPWORDS.contains(&word)
}

fn words(text: &str, out: &mut Vec<String>) {
    let folded = fold(text);
    let parts = folded.split(|c: char| !c.is_alphanumeric());
    out.extend(parts.filter(|w| keep(w, 3)).map(str::to_string));
}

fn host_tokens(host: &str, out: &mut Vec<String>) {
    let host = fold(host);
    let host = host.trim_start_matches("www.");
    out.push(format!("host:{host}"));
    let mut labels: Vec<&str> = host.split('.').collect();
    if labels.len() > 1 {
        labels.pop();
    }
    out.extend(labels.into_iter().filter(|l| keep(l, 2)).map(str::to_string));
}

/// Features of a tab: host labels, full host, path words and title words.
pub fn tokens(url: &str, title: &str) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(parsed) = url::Url::parse(url) {
        if let Some(host) = parsed.host_str() {
            host_tokens(host, &mut out);
        }
        words(parsed.path(), &mut out);
    }
    words(title, &mut out);
    let mut seen = BTreeSet::new();
    out.retain(|t| seen.insert(t.clone()));
    out
}

// ---- persistence (I/O edge) ----

fn model_path() -> Option<PathBuf> {
    crate::store::path("groups.json")
}

pub fn load() -> GroupModel {
    model_path().map(|p| load_from(&p)).unwrap_or_else(GroupModel::with_seeds)
}

fn load_from(file: &std::path::Path) -> GroupModel {
    let Some(text) = crate::store::read_text(file) else { return GroupModel::with_seeds() };
    // Set aside before a save can replace it; a valid model with no groups stays.
    if serde_json::from_str::<GroupModel>(&text).is_err() {
        crate::store::set_aside(file);
    }
    GroupModel::from_json(&text)
}

pub fn save(model: &GroupModel) {
    crate::store::save_bytes("groups.json", model.to_json().as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group_of(m: &GroupModel, url: &str, title: &str) -> Option<String> {
        m.predict(url, title).map(|(g, _)| g)
    }

    #[test]
    fn seeds_classify_known_sites() {
        let m = GroupModel::with_seeds();
        let dev = group_of(&m, "https://github.com/rust-lang/rust", "rust-lang/rust");
        assert_eq!(dev.as_deref(), Some("Dev"));
        let fun = group_of(&m, "https://www.youtube.com/watch?v=abc", "Cool clip");
        assert_eq!(fun.as_deref(), Some("Lazer"));
    }

    #[test]
    fn why_names_the_tokens_that_decided_the_group() {
        let m = GroupModel::with_seeds();
        let why = m.why("https://github.com/rust-lang/rust", "rust-lang/rust", "Dev");
        assert!(why.contains(&"github".to_string()) && why.contains(&"rust".to_string()), "{why:?}");
        assert!(why.len() <= WHY_LIMIT);
        assert!(why.iter().all(|w| !w.starts_with("host:")), "{why:?}");
    }

    #[test]
    fn why_is_empty_for_unknown_group_or_tokens() {
        let m = GroupModel::with_seeds();
        assert!(m.why("https://github.com/", "x", "Nada").is_empty());
        assert!(m.why("https://zzqx.example.xyz/blorp", "Quux", "Dev").is_empty());
    }

    #[test]
    fn legacy_file_is_rescaled_to_the_current_user_weight() {
        // Saved before versioning: one user lesson on a seed word (20 + 60) and one on a new word (60).
        let legacy = r#"{"groups":{"Dev":{"counts":{"github":80,"acme":60},"total":140}}}"#;
        let m = GroupModel::from_json(legacy);
        let fresh = {
            let mut f = GroupModel::with_seeds();
            f.learn("https://acme.com/", "x", "Dev");
            f
        };
        assert_eq!(m.groups.get("Dev").map(|g| (g.counts["github"], g.counts["acme"], g.total)), Some((40, 20, 60)));
        assert_eq!(fresh.groups["Dev"].counts["acme"], 20);
        // already migrated files are left alone
        let again = GroupModel::from_json(&m.to_json());
        assert_eq!(again.groups["Dev"].counts["github"], 40);
    }

    #[test]
    fn version_one_file_loads_without_loss_as_manual() {
        let old = r#"{"version":1,"groups":{"Dev":{"counts":{"github":40,"acme":20},"total":60}}}"#;
        let m = GroupModel::from_json(old);
        let dev = &m.groups["Dev"];
        assert_eq!((dev.counts["github"], dev.counts["acme"], dev.total), (40, 20, 60));
        assert!(dev.accepted_counts.is_empty() && dev.accepted_total == 0);
        assert_eq!(m.manual_only().groups["Dev"].counts["acme"], 20);
    }

    #[test]
    fn accepted_lessons_are_marked_and_left_out_of_the_manual_model() {
        let mut m = GroupModel::with_seeds();
        m.learn_from("https://intranet.acme.com/", "Painel", "Trabalho", Source::Accepted);
        let before = m.groups["Trabalho"].counts["intranet"];
        assert_eq!(m.groups["Trabalho"].accepted_counts["intranet"], USER_WEIGHT);
        let back = GroupModel::from_json(&m.to_json());
        assert_eq!(back.groups["Trabalho"].accepted_counts["intranet"], USER_WEIGHT);
        let manual = m.manual_only();
        // The seed count stays in both; only the accepted lesson is removed.
        assert_eq!(manual.groups["Trabalho"].counts.get("intranet").copied().unwrap_or(0), before - USER_WEIGHT);
        assert_eq!(back.manual_only().groups["Trabalho"].counts.get("intranet").copied().unwrap_or(0), before - USER_WEIGHT);
    }

    #[test]
    fn relocating_records_the_source() {
        let (url, title) = ("https://www.youtube.com/watch?v=1", "Cool clip");
        let mut m = GroupModel::with_seeds();
        m.relocate(url, title, Some("Lazer"), Some("Dev"));
        assert!(m.groups["Dev"].accepted_counts.is_empty(), "manual move is manual");
        m.relocate_from(url, title, Some("Dev"), Some("Dev"), Source::Accepted);
        assert!(!m.groups["Dev"].accepted_counts.is_empty());
        assert!(m.groups["Dev"].counts.contains_key("host:youtube.com"));
    }

    #[test]
    fn why_tokens_are_plain_alphanumerics() {
        let m = GroupModel::with_seeds();
        let why = m.why("https://github.com/a%3Cscript%3E", "<img src=x onerror=alert(1)> rust \"&", "Dev");
        assert!(why.iter().all(|w| w.chars().all(char::is_alphanumeric)), "{why:?}");
    }

    #[test]
    fn why_ranks_heavier_tokens_first() {
        let mut m = GroupModel::with_seeds();
        m.learn("https://intranet.acme.com/", "painel", "Trabalho");
        m.learn("https://intranet.acme.com/", "painel", "Trabalho");
        let why = m.why("https://intranet.acme.com/", "painel reuniao", "Trabalho");
        // "reuniao" is only a seed keyword (lighter), so the learned tokens fill the limit.
        assert_eq!(why, ["acme", "intranet", "painel"]);
    }

    #[test]
    fn unknown_page_is_not_grouped() {
        let m = GroupModel::with_seeds();
        assert_eq!(m.predict("https://zzqx.example.xyz/blorp", "Quux wibble"), None);
    }

    #[test]
    fn learns_from_feedback() {
        let mut m = GroupModel::with_seeds();
        m.learn("https://intranet.acme.com/x", "Painel", "Trabalho");
        m.learn("https://intranet.acme.com/x", "Painel", "Trabalho");
        let got = group_of(&m, "https://intranet.acme.com/rh", "Inicio");
        assert_eq!(got.as_deref(), Some("Trabalho"));
    }

    #[test]
    fn new_groups_are_allowed_and_renamable() {
        let mut m = GroupModel::with_seeds();
        m.learn("https://orquidea.club/", "Orquideas", "Plantas");
        assert!(m.groups().contains(&"Plantas".to_string()));
        m.rename_group("Plantas", "Jardim");
        assert!(!m.groups().contains(&"Plantas".to_string()));
        assert_eq!(group_of(&m, "https://orquidea.club/a", "x").as_deref(), Some("Jardim"));
    }

    #[test]
    fn unlearn_reduces_confidence() {
        let mut m = GroupModel::with_seeds();
        let (url, title) = ("https://acme.com/rh", "Inicio");
        m.learn(url, title, "Trabalho");
        m.learn(url, title, "Trabalho");
        let before = m.predict(url, title).map(|r| r.1).unwrap_or(0.0);
        m.unlearn(url, title, "Trabalho");
        let after = m.predict(url, title).map(|r| r.1).unwrap_or(0.0);
        assert!(after < before, "{after} !< {before}");
        m.unlearn(url, title, "Trabalho");
        m.unlearn(url, title, "Trabalho");
        assert_eq!(m.predict(url, title), None);
    }

    #[test]
    fn moving_out_of_an_auto_group_teaches_the_model() {
        let mut m = GroupModel::with_seeds();
        let (url, title) = ("https://www.youtube.com/watch?v=1", "Cool clip");
        assert_eq!(group_of(&m, url, title).as_deref(), Some("Lazer"));
        m.relocate(url, title, Some("Lazer"), Some("Dev"));
        m.relocate(url, title, None, Some("Dev"));
        assert_eq!(group_of(&m, url, title).as_deref(), Some("Dev"));
    }

    #[test]
    fn leaving_a_group_alone_lowers_its_confidence() {
        let mut m = GroupModel::with_seeds();
        let (url, title) = ("https://acme.com/rh", "Inicio");
        m.learn(url, title, "Trabalho");
        m.relocate(url, title, Some("Trabalho"), None);
        assert_eq!(m.predict(url, title), None);
    }

    #[test]
    fn relocate_to_same_group_changes_nothing() {
        let mut m = GroupModel::with_seeds();
        let before = m.to_json();
        m.relocate("https://github.com/", "x", Some("Dev"), Some("Dev"));
        assert_eq!(m.to_json(), before);
    }

    #[test]
    fn round_trips_json_and_survives_garbage() {
        let mut m = GroupModel::with_seeds();
        m.learn("https://acme.com/", "Painel", "Trabalho");
        let back = GroupModel::from_json(&m.to_json());
        assert_eq!(back.groups(), m.groups());
        assert_eq!(back.predict("https://acme.com/", "Painel"), m.predict("https://acme.com/", "Painel"));
        assert_eq!(GroupModel::from_json("garbage").groups(), GroupModel::with_seeds().groups());
        assert_eq!(GroupModel::from_json("{\"groups\":{}}").groups(), GroupModel::with_seeds().groups());
    }

    #[test]
    fn strips_accents_and_case() {
        let t = tokens("https://exemplo.com/", "Notícias de Ação Çá");
        assert!(t.contains(&"noticias".to_string()));
        assert!(t.contains(&"acao".to_string()));
    }

    #[test]
    fn drops_stopwords_short_and_numeric_tokens() {
        let t = tokens("https://www.docs.google.com/2024/ab", "The guide for 12345 and you");
        assert!(t.contains(&"host:docs.google.com".to_string()));
        assert!(t.contains(&"docs".to_string()) && t.contains(&"google".to_string()));
        for bad in ["www", "com", "the", "for", "and", "you", "2024", "12345", "ab"] {
            assert!(!t.contains(&bad.to_string()), "{bad} should be dropped");
        }
        assert!(t.contains(&"guide".to_string()));
    }
}

/// Offline quality evaluation against a labelled fixture (public, invented data).
/// Run `cargo test -p godri grouping_eval -- --nocapture` for the per-group report.
#[cfg(test)]
mod eval {
    use super::*;

    const FIXTURE: &str = include_str!("grouping/fixtures/tabs.tsv");
    const NONE: &str = "-";
    const FOLDS: usize = 5;

    struct Row {
        url: String,
        title: String,
        label: String,
        source: Source,
    }

    fn parse_rows(text: &str) -> Vec<Row> {
        text.lines()
            .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
            .map(|l| {
                let mut cols = l.split('\t');
                let (url, title, label, source) = (cols.next(), cols.next(), cols.next(), cols.next());
                Row {
                    url: url.expect("url column").to_string(),
                    title: title.expect("title column").to_string(),
                    label: label.expect("label column").trim().to_string(),
                    source: match source.map(str::trim) {
                        Some(s) if s.eq_ignore_ascii_case("accepted") => Source::Accepted,
                        _ => Source::Manual,
                    },
                }
            })
            .collect()
    }

    fn rows() -> Vec<Row> {
        parse_rows(FIXTURE)
    }

    /// Host used to split folds so the same site never appears in training and test together.
    fn host_of(url: &str) -> String {
        url::Url::parse(url).ok().and_then(|u| u.host_str().map(str::to_lowercase)).unwrap_or_default()
    }

    fn host_fold(host: &str) -> usize {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in host.as_bytes() {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        (hash % FOLDS as u64) as usize
    }

    fn fold_of(row: &Row) -> usize {
        host_fold(&host_of(&row.url))
    }

    #[derive(Default)]
    struct Tally {
        hits: u32,
        predicted: u32,
        labelled: u32,
        decided: u32,
    }

    #[derive(Default)]
    struct Report {
        by_group: BTreeMap<String, Tally>,
        /// (expected, predicted) -> count, for the confusion list.
        confusion: BTreeMap<(String, String), u32>,
        rows: u32,
        correct: u32,
    }

    impl Report {
        fn record(&mut self, expected: &str, got: Option<&str>) {
            let got_name = got.unwrap_or(NONE);
            *self.confusion.entry((expected.to_string(), got_name.to_string())).or_insert(0) += 1;
            self.rows += 1;
            self.correct += u32::from(got_name == expected);
            if expected != NONE {
                let t = self.by_group.entry(expected.to_string()).or_default();
                t.labelled += 1;
                t.decided += u32::from(got.is_some());
            }
            if let Some(g) = got {
                let t = self.by_group.entry(g.to_string()).or_default();
                t.predicted += 1;
                t.hits += u32::from(g == expected);
            }
        }

        fn ratio(num: u32, den: u32) -> Option<f64> {
            (den > 0).then(|| f64::from(num) / f64::from(den))
        }

        /// Mean precision over groups that predicted something.
        fn precision(&self) -> f64 {
            mean(self.by_group.values().filter_map(|t| Self::ratio(t.hits, t.predicted)))
        }

        /// Mean recall over groups that have labelled rows.
        fn recall(&self) -> f64 {
            mean(self.by_group.values().filter_map(|t| Self::ratio(t.hits, t.labelled)))
        }

        fn accuracy(&self) -> f64 {
            Self::ratio(self.correct, self.rows).unwrap_or(0.0)
        }

        fn text(&self, title: &str, labels: &BTreeMap<String, String>) -> String {
            let name = |n: &str| labels.get(n).cloned().unwrap_or_else(|| n.to_string());
            let mut out = format!(
                "== {title}: precision {:.3}, recall {:.3}, accuracy {:.3}\n",
                self.precision(),
                self.recall(),
                self.accuracy()
            );
            for (group, t) in &self.by_group {
                let p = Self::ratio(t.hits, t.predicted).unwrap_or(0.0);
                let r = Self::ratio(t.hits, t.labelled).unwrap_or(0.0);
                let c = Self::ratio(t.decided, t.labelled).unwrap_or(0.0);
                out.push_str(&format!("  {:<10} P {p:.2}  R {r:.2}  cover {c:.2}  ({} rows)\n", name(group), t.labelled));
            }
            for ((want, got), n) in &self.confusion {
                if want != got {
                    out.push_str(&format!("  confusion: {} -> {} x{n}\n", name(want), name(got)));
                }
            }
            out
        }

        fn print(&self, title: &str) {
            print!("{}", self.text(title, &BTreeMap::new()));
        }

        fn indexed_text(&self, title: &str) -> String {
            let mut names: BTreeSet<&str> = BTreeSet::new();
            for name in self.by_group.keys().chain(self.confusion.keys().flat_map(|(a, b)| [a, b].into_iter())) {
                names.insert(name.as_str());
            }
            let labels: BTreeMap<String, String> =
                names.into_iter().enumerate().map(|(i, n)| (n.to_string(), format!("G{}", i + 1))).collect();
            self.text(title, &labels)
        }

        /// Prints with group names replaced by opaque indices (safe for real browsing data).
        fn print_indexed(&self, title: &str) {
            print!("{}", self.indexed_text(title));
        }
    }

    fn mean(values: impl Iterator<Item = f64>) -> f64 {
        let all: Vec<f64> = values.collect();
        if all.is_empty() {
            return 0.0;
        }
        all.iter().sum::<f64>() / all.len() as f64
    }

    /// The three knobs the sweep varies; `current()` mirrors the production constants.
    #[derive(Clone, Copy)]
    struct Tuning {
        seed_weight: u32,
        user_weight: u32,
        min_probability: f64,
    }

    impl Tuning {
        fn current() -> Self {
            Self { seed_weight: SEED_WEIGHT, user_weight: USER_WEIGHT, min_probability: MIN_PROBABILITY }
        }
    }

    fn judge(model: &GroupModel, tuning: Tuning, test: &[&Row], report: &mut Report) {
        for row in test {
            let got = model.predict_at(&row.url, &row.title, tuning.min_probability).map(|(g, _)| g);
            report.record(&row.label, got.as_deref());
        }
    }

    fn seeds_only(all: &[Row], tuning: Tuning) -> Report {
        let mut report = Report::default();
        let test: Vec<&Row> = all.iter().collect();
        judge(&GroupModel::with_seed_weight(tuning.seed_weight), tuning, &test, &mut report);
        report
    }

    fn cross_validated(all: &[Row], tuning: Tuning) -> Report {
        let mut report = Report::default();
        for fold in 0..FOLDS {
            let mut model = GroupModel::with_seed_weight(tuning.seed_weight);
            for row in all.iter().enumerate().filter(|(i, _)| i % FOLDS != fold).map(|(_, r)| r) {
                if row.label != NONE && row.source == Source::Manual {
                    model.learn_weighted(&row.url, &row.title, &row.label, tuning.user_weight, Source::Manual);
                }
            }
            let test: Vec<&Row> = all.iter().enumerate().filter(|(i, _)| i % FOLDS == fold).map(|(_, r)| r).collect();
            judge(&model, tuning, &test, &mut report);
        }
        report
    }

    /// Cross-validation whose folds are whole hosts, so no site is in training and test at once.
    fn cross_validated_by_host(all: &[Row], tuning: Tuning) -> Report {
        let mut report = Report::default();
        let folds: Vec<usize> = all.iter().map(fold_of).collect();
        for fold in 0..FOLDS {
            let mut model = GroupModel::with_seed_weight(tuning.seed_weight);
            for (i, row) in all.iter().enumerate() {
                if folds[i] != fold && row.label != NONE && row.source == Source::Manual {
                    model.learn_weighted(&row.url, &row.title, &row.label, tuning.user_weight, Source::Manual);
                }
            }
            let test: Vec<&Row> = all.iter().enumerate().filter(|(i, _)| folds[*i] == fold).map(|(_, r)| r).collect();
            if test.is_empty() {
                continue;
            }
            judge(&model, tuning, &test, &mut report);
        }
        report
    }

    /// Paths outside the repository only; real profile exports never enter the repo.
    fn outside_repo(path: &std::path::Path) -> bool {
        let Ok(canon) = path.canonicalize() else { return false };
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap_or(std::path::Path::new("."));
        let Ok(root) = root.canonicalize() else { return false };
        !canon.starts_with(root)
    }

    fn read_external(path: Option<&std::path::Path>) -> Result<Option<Vec<Row>>, String> {
        let Some(path) = path else { return Ok(None) };
        if !outside_repo(path) {
            return Err("GODRI_EVAL_TSV must point to a file outside the repository".into());
        }
        std::fs::read_to_string(path).map(|text| Some(parse_rows(&text))).map_err(|e| format!("cannot read GODRI_EVAL_TSV: {e}"))
    }

    fn manual_rows(rows: Vec<Row>) -> Vec<Row> {
        rows.into_iter().filter(|r| r.source == Source::Manual).collect()
    }

    #[test]
    fn fixture_is_well_formed() {
        let all = rows();
        assert!(all.len() >= 290, "fixture too small: {}", all.len());
        // Repeated URLs would leak test rows into training across cross-validation folds.
        let mut urls = BTreeSet::new();
        for row in &all {
            let key = row.url.to_lowercase().trim_end_matches('/').to_string();
            assert!(urls.insert(key), "duplicate fixture url: {}", row.url);
        }
        let groups: BTreeSet<&str> = all.iter().map(|r| r.label.as_str()).collect();
        for name in SEEDS.iter().map(|(n, _)| *n).chain([NONE]) {
            assert!(groups.contains(name), "no fixture rows for {name}");
        }
        assert!(groups.iter().all(|g| *g == NONE || SEEDS.iter().any(|(n, _)| n == g)), "unknown label");
    }

    #[test]
    fn grouping_eval_seeds_only() {
        let report = seeds_only(&rows(), Tuning::current());
        report.print("seeds only");
        assert!(report.precision() >= MIN_SEED_PRECISION, "precision {:.3}", report.precision());
        assert!(report.recall() >= MIN_SEED_RECALL, "recall {:.3}", report.recall());
    }

    #[test]
    fn grouping_eval_cross_validated() {
        let report = cross_validated(&rows(), Tuning::current());
        report.print("5-fold with simulated training");
        assert!(report.precision() >= MIN_TRAINED_PRECISION, "precision {:.3}", report.precision());
        assert!(report.recall() >= MIN_TRAINED_RECALL, "recall {:.3}", report.recall());
    }

    #[test]
    fn hosts_never_appear_in_training_and_test_folds_together() {
        let all = rows();
        let folds: Vec<usize> = all.iter().map(fold_of).collect();
        let mut seen = BTreeSet::new();
        for fold in 0..FOLDS {
            let train: BTreeSet<String> = all.iter().enumerate().filter(|(i, _)| folds[*i] != fold).map(|(_, r)| host_of(&r.url)).collect();
            let test: BTreeSet<String> = all.iter().enumerate().filter(|(i, _)| folds[*i] == fold).map(|(_, r)| host_of(&r.url)).collect();
            assert!(train.is_disjoint(&test), "fold {fold} leaks a host between train and test");
            seen.extend(test);
            for (i, row) in all.iter().enumerate() {
                if folds[i] == fold {
                    assert!(host_fold(&host_of(&row.url)) == fold);
                }
            }
        }
        assert!(!seen.is_empty());
    }

    #[test]
    fn local_eval_uses_only_manual_rows() {
        let text = "https://a.example/x\tA\tDev\tmanual\nhttps://b.example/y\tB\tLazer\taccepted\nhttps://c.example/z\tC\tTrabalho\n";
        let all = parse_rows(text);
        assert_eq!(all[2].source, Source::Manual, "missing column defaults to manual");
        let manual = manual_rows(all);
        assert_eq!(manual.len(), 2);
        assert!(manual.iter().all(|r| r.source == Source::Manual));
    }

    #[test]
    fn external_source_is_optional_and_must_live_outside_the_repo() {
        assert!(read_external(None).unwrap().is_none(), "without GODRI_EVAL_TSV nothing runs");
        let inside = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("grouping/fixtures/tabs.tsv");
        assert!(read_external(Some(&inside)).is_err(), "repo files are refused");
    }

    #[test]
    fn fixture_eval_with_host_folds() {
        let report = cross_validated_by_host(&rows(), Tuning::current());
        assert!(report.rows > 0, "host folds must cover the fixture");
        assert!(report.precision() > 0.85 && report.recall() > 0.85, "P {:.3} R {:.3}", report.precision(), report.recall());
    }

    #[test]
    fn indexed_report_contains_no_host_url_title_or_group_name() {
        let all = rows();
        let report = cross_validated_by_host(&all, Tuning::current());
        let text = report.indexed_text("local");
        for row in &all {
            let host = host_of(&row.url);
            assert!(!text.contains(&row.url), "url leaked");
            assert!(!text.contains(&row.title), "title leaked");
            if !host.is_empty() {
                assert!(!text.contains(&host), "host leaked: {host}");
            }
            if row.label != NONE {
                assert!(!text.contains(&format!("  {}", row.label)), "group name leaked: {}", row.label);
            }
        }
    }

    #[test]
    #[ignore = "reads GODRI_EVAL_TSV (local profile export); prints aggregate numbers only"]
    fn grouping_eval_real() {
        let path = std::env::var_os("GODRI_EVAL_TSV").map(PathBuf::from);
        let real_rows = match read_external(path.as_deref()) {
            Ok(Some(rows)) => rows,
            Ok(None) => {
                println!("GODRI_EVAL_TSV is not set; nothing to do");
                return;
            }
            Err(e) => panic!("{e}"),
        };
        let manual = manual_rows(real_rows);
        if manual.is_empty() {
            println!("no manual labels to evaluate");
            return;
        }
        let tuning = Tuning::current();
        let real = cross_validated_by_host(&manual, tuning);
        real.print_indexed("local (manual labels, folds by host)");
        let fixture = cross_validated_by_host(&rows(), tuning);
        fixture.print_indexed("fixture (folds by host)");
        println!(
            "== delta (local - fixture): precision {:+.3}, recall {:+.3}, accuracy {:+.3}",
            real.precision() - fixture.precision(),
            real.recall() - fixture.recall(),
            real.accuracy() - fixture.accuracy()
        );
    }

    /// Prints the grid used to choose the production constants.
    /// Run `cargo test -p godri grouping_sweep -- --nocapture`.
    #[test]
    #[ignore = "prints a tuning grid; run with --ignored --nocapture"]
    fn grouping_sweep() {
        let all = rows();
        println!("seed user  minP | seeds P/R     | trained P/R");
        for seed_weight in [10, 20, 40] {
            for ratio in [1, 2, 3, 5] {
                for min_probability in [0.5, 0.6, 0.7, 0.78, 0.8, 0.82, 0.85, 0.9, 0.95] {
                    let t = Tuning { seed_weight, user_weight: ratio * seed_weight, min_probability };
                    let (s, c) = (seeds_only(&all, t), cross_validated(&all, t));
                    println!(
                        "{seed_weight:>4} x{ratio}  {min_probability:.2} | {:.3} {:.3} | {:.3} {:.3}",
                        s.precision(),
                        s.recall(),
                        c.precision(),
                        c.recall()
                    );
                }
            }
        }
    }

    // Gates sit just under the numbers measured on the 306-row fixture with the tuned constants
    // (seeds only: P 0.958, R 0.936; 5-fold trained: P 0.904, R 0.968). Before tuning the trained
    // numbers were P 0.881, R 0.980. Raise the gates when an improvement lifts the numbers; never lower.
    const MIN_SEED_PRECISION: f64 = 0.95;
    const MIN_SEED_RECALL: f64 = 0.93;
    const MIN_TRAINED_PRECISION: f64 = 0.90;
    const MIN_TRAINED_RECALL: f64 = 0.96;

    #[test]
    fn a_broken_model_is_set_aside_and_an_empty_one_is_left_alone() {
        let dir = std::env::temp_dir().join(format!("godri-groups-broken-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("groups.json");
        std::fs::write(&file, GroupModel { groups: Default::default(), ..GroupModel::with_seeds() }.to_json()).unwrap();
        load_from(&file);
        assert!(file.exists());
        std::fs::write(&file, "{broken").unwrap();
        load_from(&file);
        assert!(!file.exists());
        assert_eq!(std::fs::read(dir.join("groups.json.corrupt")).unwrap(), b"{broken");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
