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
/// Saved-file format: 1 stores user feedback at `USER_WEIGHT`; files without it used the legacy weight.
const FORMAT_VERSION: u32 = 1;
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

/// Token counts of one group.
#[derive(Clone, Default, Serialize, Deserialize)]
struct Group {
    counts: BTreeMap<String, u32>,
    total: u32,
}

impl Group {
    fn add(&mut self, token: &str, weight: u32) {
        let count = self.counts.entry(token.to_string()).or_insert(0);
        *count = count.saturating_add(weight);
        self.total = self.total.saturating_add(weight);
    }

    fn sub(&mut self, token: &str, weight: u32) {
        let Some(count) = self.counts.get_mut(token) else { return };
        let removed = weight.min(*count);
        *count -= removed;
        self.total = self.total.saturating_sub(removed);
        if *count == 0 {
            self.counts.remove(token);
        }
    }

    fn has(&self, token: &str) -> bool {
        self.counts.contains_key(token)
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
                group.add(word, seed_weight);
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
        self.learn_weighted(url, title, group, USER_WEIGHT);
    }

    fn learn_weighted(&mut self, url: &str, title: &str, group: &str, weight: u32) {
        let entry = self.groups.entry(group.to_string()).or_default();
        for token in tokens(url, title) {
            entry.add(&token, weight);
        }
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
        if from == to {
            return;
        }
        if let Some(prev) = from {
            self.unlearn(url, title, prev);
        }
        if let Some(next) = to {
            self.learn(url, title, next);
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
            target.add(&token, count);
        }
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
        if self.version >= FORMAT_VERSION {
            return self;
        }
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
    model_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map(|t| GroupModel::from_json(&t))
        .unwrap_or_else(GroupModel::with_seeds)
}

pub fn save(model: &GroupModel) {
    let Some(path) = model_path() else { return };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = crate::store::write_atomic(&path, model.to_json().as_bytes());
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
    }

    fn rows() -> Vec<Row> {
        FIXTURE
            .lines()
            .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
            .map(|l| {
                let mut cols = l.split('\t');
                let (url, title, label) = (cols.next(), cols.next(), cols.next());
                Row {
                    url: url.expect("url column").to_string(),
                    title: title.expect("title column").to_string(),
                    label: label.expect("label column").trim().to_string(),
                }
            })
            .collect()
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
    }

    impl Report {
        fn record(&mut self, expected: &str, got: Option<&str>) {
            let got_name = got.unwrap_or(NONE).to_string();
            *self.confusion.entry((expected.to_string(), got_name)).or_insert(0) += 1;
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

        fn print(&self, title: &str) {
            println!("== {title}: precision {:.3}, recall {:.3}", self.precision(), self.recall());
            for (name, t) in &self.by_group {
                let p = Self::ratio(t.hits, t.predicted).unwrap_or(0.0);
                let r = Self::ratio(t.hits, t.labelled).unwrap_or(0.0);
                let c = Self::ratio(t.decided, t.labelled).unwrap_or(0.0);
                println!("  {name:<10} P {p:.2}  R {r:.2}  cover {c:.2}  ({} rows)", t.labelled);
            }
            for ((want, got), n) in &self.confusion {
                if want != got {
                    println!("  confusion: {want} -> {got} x{n}");
                }
            }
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
                if row.label != NONE {
                    model.learn_weighted(&row.url, &row.title, &row.label, tuning.user_weight);
                }
            }
            let test: Vec<&Row> = all.iter().enumerate().filter(|(i, _)| i % FOLDS == fold).map(|(_, r)| r).collect();
            judge(&model, tuning, &test, &mut report);
        }
        report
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
}
