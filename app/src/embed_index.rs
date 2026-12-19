//! Local vector index for semantic history search (docs/issues/ai.md#embeddings).
//! Stored as `semantic.bin` in the profile; brute-force cosine search up to `MAX_ITEMS`.
//! Only the history id, a short title, the host and the vector are kept: never the full
//! URL, query, path, page text or credentials.

use std::cmp::Ordering;

use crate::store;

pub const FILE: &str = "semantic.bin";
pub const MAX_ITEMS: usize = 20_000;
pub const MAX_TITLE_CHARS: usize = 200;
pub const MAX_HOST_CHARS: usize = 120;
const MAX_DIM: usize = 16_384;
const MAX_TEXT_BYTES: usize = 4096;

const MAGIC: &[u8; 8] = b"GODRIEM1";

/// Who asked for the visit. Private tabs, agent tabs and pages that carried an
/// `Authorization` header never enter the index.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PageContext {
    pub private: bool,
    pub agent: bool,
    pub authorization: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: u64,
    pub title: String,
    pub host: String,
    pub vector: Vec<f32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct EmbedIndex {
    entries: Vec<Entry>,
}

fn valid_vector(vector: &[f32]) -> bool {
    !vector.is_empty() && vector.len() <= MAX_DIM && vector.iter().all(|v| v.is_finite())
}

fn cosine(a: &[f32], b: &[f32]) -> Option<f32> {
    if a.is_empty() || a.len() != b.len() {
        return None;
    }
    let (mut dot, mut na, mut nb) = (0.0f64, 0.0f64, 0.0f64);
    for (x, y) in a.iter().zip(b) {
        let (x, y) = (*x as f64, *y as f64);
        dot += x * y;
        na += x * x;
        nb += y * y;
    }
    if na == 0.0 || nb == 0.0 {
        return Some(0.0);
    }
    let score = dot / (na.sqrt() * nb.sqrt());
    score.is_finite().then_some(score as f32)
}

impl EmbedIndex {
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Stores or replaces the entry for `id`. Empty/non-finite vectors are refused.
    /// At `MAX_ITEMS` the oldest entry is evicted, like the history cap.
    pub fn insert(&mut self, id: u64, title: &str, host: &str, vector: Vec<f32>) -> bool {
        if !valid_vector(&vector) {
            return false;
        }
        let title = clean_title(title);
        let host: String = host.chars().take(MAX_HOST_CHARS).collect();
        if let Some(existing) = self.entries.iter_mut().find(|e| e.id == id) {
            existing.title = title;
            existing.host = host;
            existing.vector = vector;
            return true;
        }
        if self.entries.len() >= MAX_ITEMS {
            self.entries.remove(0);
        }
        self.entries.push(Entry { id, title, host, vector });
        true
    }

    pub fn remove(&mut self, id: u64) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.id != id);
        self.entries.len() != before
    }

    pub fn clear(&mut self) -> bool {
        let had = !self.entries.is_empty();
        self.entries.clear();
        had
    }

    pub fn get(&self, id: u64) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id)
    }

    pub fn contains(&self, id: u64) -> bool {
        self.entries.iter().any(|e| e.id == id)
    }

    /// Brute-force cosine search over at most `MAX_ITEMS` entries. Vectors of another
    /// dimension are ignored; ties keep the lower id first.
    pub fn search(&self, query: &[f32], limit: usize) -> Vec<(u64, f32)> {
        if limit == 0 || !valid_vector(query) {
            return Vec::new();
        }
        let mut scored: Vec<(u64, f32)> = self.entries.iter().filter_map(|e| cosine(query, &e.vector).map(|s| (e.id, s))).collect();
        scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(Ordering::Equal).then_with(|| a.0.cmp(&b.0)));
        scored.truncate(limit);
        scored
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(16 + self.entries.len() * 64);
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&(self.entries.len() as u32).to_le_bytes());
        for entry in &self.entries {
            out.extend_from_slice(&entry.id.to_le_bytes());
            for text in [&entry.title, &entry.host] {
                out.extend_from_slice(&(text.len() as u32).to_le_bytes());
                out.extend_from_slice(text.as_bytes());
            }
            out.extend_from_slice(&(entry.vector.len() as u32).to_le_bytes());
            for value in &entry.vector {
                out.extend_from_slice(&value.to_le_bytes());
            }
        }
        out
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        fn take<'a>(bytes: &'a [u8], at: &mut usize, n: usize) -> Option<&'a [u8]> {
            let end = at.checked_add(n)?;
            let slice = bytes.get(*at..end)?;
            *at = end;
            Some(slice)
        }
        let mut at = 0usize;
        if take(bytes, &mut at, MAGIC.len())? != MAGIC {
            return None;
        }
        let count = u32::from_le_bytes(take(bytes, &mut at, 4)?.try_into().ok()?) as usize;
        if count > MAX_ITEMS {
            return None;
        }
        let mut entries = Vec::with_capacity(count);
        for _ in 0..count {
            let id = u64::from_le_bytes(take(bytes, &mut at, 8)?.try_into().ok()?);
            let mut text = |at: &mut usize| -> Option<String> {
                let len = u32::from_le_bytes(take(bytes, at, 4)?.try_into().ok()?) as usize;
                if len > MAX_TEXT_BYTES {
                    return None;
                }
                let raw = take(bytes, at, len)?;
                String::from_utf8(raw.to_vec()).ok()
            };
            let title = text(&mut at)?;
            let host = text(&mut at)?;
            let dim = u32::from_le_bytes(take(bytes, &mut at, 4)?.try_into().ok()?) as usize;
            if dim == 0 || dim > MAX_DIM {
                return None;
            }
            let raw = take(bytes, &mut at, dim.checked_mul(4)?)?;
            let mut vector = Vec::with_capacity(dim);
            for chunk in raw.chunks_exact(4) {
                let value = f32::from_le_bytes(chunk.try_into().ok()?);
                if !value.is_finite() {
                    return None;
                }
                vector.push(value);
            }
            entries.push(Entry { id, title, host, vector });
        }
        (at == bytes.len()).then_some(Self { entries })
    }
}

pub fn load() -> EmbedIndex {
    let Some(path) = store::path(FILE) else { return EmbedIndex::default() };
    let Ok(bytes) = std::fs::read(&path) else { return EmbedIndex::default() };
    match EmbedIndex::decode(&bytes) {
        Some(index) => index,
        None => {
            store::set_aside(&path);
            EmbedIndex::default()
        }
    }
}

pub fn save(index: &EmbedIndex) {
    store::save_bytes(FILE, &index.encode());
}

pub fn erase() {
    let Some(path) = store::path(FILE) else { return };
    let mut paths = vec![path.clone()];
    for suffix in [".tmp", ".corrupt"] {
        let mut raw = path.as_os_str().to_owned();
        raw.push(suffix);
        paths.push(raw.into());
    }
    for path in paths {
        let _ = std::fs::remove_file(path);
    }
}

/// Collapses whitespace, drops control characters and bounds the length.
pub fn clean_title(title: &str) -> String {
    let spaced: String = title.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let words: Vec<&str> = spaced.split_whitespace().collect();
    words.join(" ").chars().take(MAX_TITLE_CHARS).collect()
}

/// Host of an http(s) URL. Refuses URLs with a user name or password: credentials never
/// identify a page for the index. Query and path are simply not part of the returned host.
pub fn public_host(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") || !parsed.username().is_empty() || parsed.password().is_some() {
        return None;
    }
    let host = parsed.host_str()?.trim().to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    Some(host.chars().take(MAX_HOST_CHARS).collect())
}

fn may_index(ctx: PageContext) -> bool {
    !ctx.private && !ctx.agent && !ctx.authorization
}

/// A local, bounded short summary: clean title plus host only.
pub fn index_fields(url: &str, title: &str, ctx: PageContext) -> Option<(String, String)> {
    if !may_index(ctx) {
        return None;
    }
    Some((clean_title(title), public_host(url)?))
}

/// The only text that may be sent to an embeddings provider for a history visit.
pub fn embedding_text(url: &str, title: &str, ctx: PageContext) -> Option<String> {
    let (title, host) = index_fields(url, title, ctx)?;
    Some(if title.is_empty() { host.clone() } else { format!("{title}\n{host}") })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insert_search_remove_and_clear() {
        let mut idx = EmbedIndex::default();
        assert!(idx.insert(1, "Cache de CPU", "cpu.example", vec![1.0, 0.0]));
        assert!(idx.insert(2, "Receita de bolo", "food.example", vec![0.0, 1.0]));
        assert_eq!(idx.len(), 2);
        assert_eq!(idx.get(1).map(|e| e.host.as_str()), Some("cpu.example"));
        let hits = idx.search(&[0.9, 0.1], 2);
        assert_eq!(hits[0].0, 1);
        assert!(hits[0].1 > hits[1].1);
        assert!(idx.search(&[1.0], 5).is_empty(), "different dimension is ignored");
        assert!(idx.remove(1));
        assert!(!idx.remove(1));
        assert_eq!(idx.len(), 1);
        assert!(idx.clear());
        assert!(!idx.clear());
        assert!(idx.is_empty());
    }

    #[test]
    fn upsert_replaces_the_same_id_and_rejects_empty_vectors() {
        let mut idx = EmbedIndex::default();
        assert!(idx.insert(7, "A", "a.example", vec![1.0, 0.0]));
        assert!(idx.insert(7, "B", "b.example", vec![0.0, 2.0]));
        assert_eq!(idx.len(), 1);
        assert_eq!(idx.get(7).map(|e| e.title.as_str()), Some("B"));
        assert_eq!(idx.search(&[0.0, 1.0], 1)[0].0, 7);
        assert!(!idx.insert(8, "x", "x.example", vec![]));
        assert_eq!(idx.len(), 1);
    }

    #[test]
    fn limit_caps_at_twenty_thousand_and_evicts_the_oldest() {
        let mut idx = EmbedIndex::default();
        for id in 1..=(MAX_ITEMS as u64 + 5) {
            assert!(idx.insert(id, "t", "h.example", vec![1.0]));
        }
        assert_eq!(idx.len(), MAX_ITEMS);
        assert!(idx.get(1).is_none());
        assert!(idx.get(MAX_ITEMS as u64 + 5).is_some());
    }

    #[test]
    fn encode_decode_round_trip_and_corrupt_is_rejected() {
        let mut idx = EmbedIndex::default();
        idx.insert(1, "Cache de CPU", "cpu.example", vec![0.25, -0.5]);
        let bytes = idx.encode();
        assert_eq!(EmbedIndex::decode(&bytes), Some(idx));
        assert!(EmbedIndex::decode(b"").is_none());
        assert!(EmbedIndex::decode(b"not an index").is_none());
        let mut cut = bytes;
        cut.truncate(cut.len() - 1);
        assert!(EmbedIndex::decode(&cut).is_none());
    }

    #[test]
    fn private_agent_and_authorization_pages_never_index() {
        let url = "https://news.example/article";
        let ok = PageContext::default();
        assert!(embedding_text(url, "Cache de CPU", ok).is_some());
        for ctx in [
            PageContext { private: true, ..ok },
            PageContext { agent: true, ..ok },
            PageContext { authorization: true, ..ok },
        ] {
            assert_eq!(embedding_text(url, "Cache de CPU", ctx), None, "{ctx:?}");
            assert_eq!(index_fields(url, "Cache de CPU", ctx), None, "{ctx:?}");
        }
    }

    #[test]
    fn query_path_and_credentials_never_reach_the_embedding_text() {
        let text = embedding_text("https://news.example/search?q=segredo#frag", "  Cache   de\nCPU  ", PageContext::default()).unwrap();
        assert_eq!(text, "Cache de CPU\nnews.example");
        assert!(!text.contains("segredo") && !text.contains("search"));
        assert_eq!(public_host("https://user:pw@news.example/?token=x"), None, "credentials in the URL are never indexed");
        assert!(embedding_text("https://user:pw@news.example/", "Cache", PageContext::default()).is_none());
        assert!(embedding_text("file:///C:/secret.txt", "Segredo", PageContext::default()).is_none());
        assert!(embedding_text("https://news.example/", "   ", PageContext::default()).is_some());
    }

    #[test]
    fn metadata_is_bounded_and_clean() {
        assert_eq!(clean_title("  A\u{0007}  B\n C  "), "A B C");
        let long = "x".repeat(MAX_TITLE_CHARS + 50);
        assert_eq!(clean_title(&long).chars().count(), MAX_TITLE_CHARS);
        let host = public_host("https://World.Example/").unwrap();
        assert_eq!(host, "world.example");
    }
}
