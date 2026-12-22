//! Address bar answers from the bookmarks and the history: the rows to list and the text
//! to complete inside the field. Pure data in, pure data out; `Library` does the scoring.

use std::collections::HashMap;

use serde::Serialize;

use crate::library::{self, Library};

const MAX_ITEMS: usize = 6;

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub url: String,
    pub title: String,
    pub bookmark: bool,
    /// Newest history entry of this address; the UI deletes the suggestion with it.
    pub history_id: Option<u64>,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Answer {
    /// What the field should say when the user types `text`: `text` plus the rest of a host.
    pub inline: Option<String>,
    pub items: Vec<Item>,
}

/// One address the user knows, with the fields matching needs.
struct Known<'a> {
    url: &'a str,
    title: &'a str,
    bookmark: bool,
    history_id: Option<u64>,
    score: u32,
}

pub fn query(lib: &Library, text: &str, now: i64) -> Answer {
    query_with_semantic(lib, text, now, None)
}

/// Minimum cosine similarity for a semantic row to show up in the address bar.
const MIN_SEMANTIC_SCORE: f32 = 0.20;

/// Text matches plus, when `query_vector` is present (semantic search on and query embedded),
/// history rows whose indexed vector is close enough. The text-only path is unchanged.
pub fn query_with_semantic(lib: &Library, text: &str, now: i64, query_vector: Option<&[f32]>) -> Answer {
    let text = text.trim_start();
    let known = known_addresses(lib, now);
    let inline = inline_completion(&known, text);
    let mut items = matching_items(known, text);
    if let Some(vector) = query_vector.filter(|_| !text.trim().is_empty()) {
        for (id, score) in lib.semantic.search(vector, MAX_ITEMS) {
            if score < MIN_SEMANTIC_SCORE || items.len() >= MAX_ITEMS {
                break;
            }
            let Some(entry) = lib.history.iter().find(|h| h.id == id) else { continue };
            if items.iter().any(|i| i.url == entry.url) {
                continue;
            }
            let title = if entry.title.is_empty() { entry.url.as_str() } else { entry.title.as_str() };
            items.push(Item {
                url: entry.url.clone(),
                title: title.to_string(),
                bookmark: lib.bookmarks.iter().any(|b| b.url == entry.url),
                history_id: Some(entry.id),
            });
        }
    }
    Answer { inline, items }
}

fn known_addresses(lib: &Library, now: i64) -> Vec<Known<'_>> {
    let mut by_url: HashMap<&str, Known> = HashMap::with_capacity(lib.history.len() + lib.bookmarks.len());
    for h in &lib.history {
        let entry = by_url.entry(h.url.as_str()).or_insert_with(|| Known {
            url: &h.url,
            title: &h.title,
            bookmark: false,
            history_id: Some(h.id),
            score: 0,
        });
        entry.score += library::visit_points(h, now);
        if entry.title.is_empty() {
            entry.title = &h.title;
        }
    }
    for b in &lib.bookmarks {
        let entry = by_url.entry(b.url.as_str()).or_insert_with(|| Known {
            url: &b.url,
            title: &b.title,
            bookmark: true,
            history_id: None,
            score: 0,
        });
        entry.bookmark = true;
        entry.score += library::BOOKMARK_BONUS;
        if !b.title.is_empty() {
            entry.title = &b.title;
        }
    }
    by_url.into_values().collect()
}

/// Case-insensitive substring search without allocating on the ASCII fast path.
fn contains_fold(hay: &str, needle: &str) -> bool {
    if hay.is_ascii() && needle.is_ascii() {
        let (hay, needle) = (hay.as_bytes(), needle.as_bytes());
        needle.len() <= hay.len() && hay.windows(needle.len()).any(|w| w.eq_ignore_ascii_case(needle))
    } else {
        hay.to_lowercase().contains(needle)
    }
}

fn matches(k: &Known, terms: &[String]) -> bool {
    let url = k.url.split_once("://").map_or(k.url, |(_, rest)| rest);
    terms.iter().all(|t| contains_fold(k.title, t) || contains_fold(url, t))
}

fn matching_items(known: Vec<Known>, text: &str) -> Vec<Item> {
    let terms: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
    if terms.is_empty() {
        return Vec::new();
    }
    let mut hits: Vec<Known> = known.into_iter().filter(|k| matches(k, &terms)).collect();
    // Top-k: only the rows that are shown get sorted. Addresses are unique, so the order is total
    // and the result is the same as a full sort.
    let rank = |a: &Known, b: &Known| b.score.cmp(&a.score).then_with(|| a.url.cmp(b.url));
    if hits.len() > MAX_ITEMS {
        hits.select_nth_unstable_by(MAX_ITEMS - 1, rank);
        hits.truncate(MAX_ITEMS);
    }
    hits.sort_unstable_by(rank);
    hits.into_iter().map(into_item).collect()
}

fn into_item(k: Known) -> Item {
    let title = if k.title.is_empty() { k.url } else { k.title };
    Item { url: k.url.into(), title: title.into(), bookmark: k.bookmark, history_id: k.history_id }
}

/// The text with the rest of the best host appended, only up to the end of the host.
/// Nothing for text with a space, a path or an empty host part.
fn inline_completion(known: &[Known], text: &str) -> Option<String> {
    let typed = match text.split_once("://") {
        Some((scheme, rest)) if matches!(scheme.to_lowercase().as_str(), "http" | "https") => rest,
        Some(_) => return None,
        None => text,
    };
    let needle = typed.to_lowercase();
    let plain = !needle.is_empty() && !needle.contains(|c: char| c.is_whitespace() || "/?#@:".contains(c));
    if !plain {
        return None;
    }
    let keep_www = needle.starts_with("www.");
    let mut weight: HashMap<String, u32> = HashMap::new();
    for k in known {
        let Some(host) = host_of(k.url) else { continue };
        let host = if keep_www { host } else { strip_www(host) };
        if host.len() > needle.len() && starts_with_fold(host, &needle) {
            *weight.entry(host.to_lowercase()).or_default() += k.score;
        }
    }
    let best = weight.into_iter().max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))?;
    Some(format!("{}{}", text, &best.0[needle.len()..]))
}

/// Host of an http(s) URL without parsing it or allocating.
fn host_of(url: &str) -> Option<&str> {
    let (scheme, rest) = url.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    let host = if let Some(after_bracket) = authority.strip_prefix('[') {
        let end = after_bracket.find(']')?;
        &authority[..end + 2]
    } else {
        authority.split(':').next().unwrap_or("")
    };
    (!host.is_empty() && !host.bytes().any(|b| b <= b' ' || b == 0x7f)).then_some(host)
}

fn strip_www(host: &str) -> &str {
    if host.get(..4).is_some_and(|p| p.eq_ignore_ascii_case("www.")) {
        &host[4..]
    } else {
        host
    }
}

fn starts_with_fold(hay: &str, prefix: &str) -> bool {
    hay.get(..prefix.len()).is_some_and(|p| p.eq_ignore_ascii_case(prefix))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 8_640_000;

    fn lib_with(visits: &[(&str, &str, i64)]) -> Library {
        let mut lib = Library::default();
        for (url, title, time) in visits {
            lib.record_visit(url, title, *time);
        }
        lib
    }

    fn urls(a: &Answer) -> Vec<&str> {
        a.items.iter().map(|i| i.url.as_str()).collect()
    }

    #[test]
    fn semantic_vector_finds_a_history_row_that_text_does_not_match() {
        let mut lib = lib_with(&[("https://cpu.example/cache", "Aquele artigo sobre cache de CPU", NOW)]);
        let id = lib.history[0].id;
        lib.semantic.insert(id, "Aquele artigo sobre cache de CPU", "cpu.example", vec![1.0, 0.0]);
        assert!(query(&lib, "processador", NOW).items.is_empty(), "text only finds nothing");
        let a = query_with_semantic(&lib, "processador", NOW, Some(&[0.9, 0.1]));
        assert_eq!(urls(&a), ["https://cpu.example/cache"]);
        assert_eq!(a.items[0].history_id, Some(id));
        let unrelated = query_with_semantic(&lib, "processador", NOW, Some(&[0.0, 1.0]));
        assert!(unrelated.items.is_empty(), "unrelated vector below the threshold is dropped");
    }

    #[test]
    fn semantic_rows_are_limited_and_do_not_duplicate_text_matches() {
        let mut lib = Library::default();
        for i in 0..20 {
            lib.record_visit(&format!("https://s{i}.example/"), &format!("Cache {i}"), NOW - i);
            let id = lib.history[0].id;
            lib.semantic.insert(id, &format!("Cache {i}"), &format!("s{i}.example"), vec![1.0, 0.0]);
        }
        let a = query_with_semantic(&lib, "cache", NOW, Some(&[1.0, 0.0]));
        assert_eq!(a.items.len(), MAX_ITEMS);
        let urls: Vec<&str> = a.items.iter().map(|i| i.url.as_str()).collect();
        assert_eq!(urls.len(), urls.iter().collect::<std::collections::HashSet<_>>().len(), "no duplicate rows");
    }

    #[test]
    fn rows_match_title_or_address_and_rank_by_frecency() {
        let mut lib = lib_with(&[
            ("https://old.example.com/", "Example old", NOW - 200 * 86_400),
            ("https://new.example.com/", "Example new", NOW),
            ("https://other.org/", "Other", NOW),
        ]);
        lib.bump_typed("https://old.example.com/");
        let a = query(&lib, "example", NOW);
        assert_eq!(urls(&a), ["https://new.example.com/", "https://old.example.com/"]);
        assert_eq!(urls(&query(&lib, "OTHER.org", NOW)), ["https://other.org/"]);
        assert!(query(&lib, "", NOW).items.is_empty());
        assert!(query(&lib, "zzz", NOW).items.is_empty());
    }

    #[test]
    fn every_word_must_match() {
        let lib = lib_with(&[("https://a.com/x", "Rust book", NOW), ("https://b.com/", "Rust news", NOW)]);
        assert_eq!(urls(&query(&lib, "rust book", NOW)), ["https://a.com/x"]);
    }

    #[test]
    fn bookmarks_are_flagged_and_history_rows_carry_their_id() {
        let mut lib = lib_with(&[("https://a.com/", "A", NOW)]);
        lib.add_bookmark("https://a.com/", "A marked", None);
        lib.add_bookmark("https://b.com/", "B marked", None);
        let a = query(&lib, "marked", NOW);
        let item = |u: &str| a.items.iter().find(|i| i.url == u).unwrap();
        assert!(item("https://a.com/").bookmark);
        assert_eq!(item("https://a.com/").history_id, Some(lib.history[0].id));
        assert_eq!(item("https://b.com/").history_id, None);
    }

    #[test]
    fn rows_are_limited() {
        let visits: Vec<(String, String, i64)> = (0..20).map(|i| (format!("https://s{i}.com/"), "site".into(), NOW)).collect();
        let refs: Vec<(&str, &str, i64)> = visits.iter().map(|(u, t, n)| (u.as_str(), t.as_str(), *n)).collect();
        assert_eq!(query(&lib_with(&refs), "site", NOW).items.len(), MAX_ITEMS);
    }

    /// The rows a full sort of every match would give.
    fn full_sort(lib: &Library, text: &str) -> Vec<Item> {
        let terms: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
        let mut hits: Vec<Known> = known_addresses(lib, NOW).into_iter().filter(|k| matches(k, &terms)).collect();
        hits.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.url.cmp(b.url)));
        hits.into_iter().take(MAX_ITEMS).map(into_item).collect()
    }

    #[test]
    fn top_k_equals_the_full_sort_with_ties_accents_and_removals() {
        let mut lib = Library::default();
        for i in 0..60i64 {
            // Three ages only, so most scores are tied and the address decides.
            let age = (i % 3) * 40 * 86_400;
            lib.record_visit(&format!("https://s{}.example/ação", (i * 37) % 60), "Programação", NOW - age);
        }
        for text in ["programação", "PROGRAMAÇÃO", "example", "s1", "s59", "nothing"] {
            assert_eq!(query(&lib, text, NOW).items, full_sort(&lib, text), "{text}");
        }
        while let Some(id) = query(&lib, "example", NOW).items.first().and_then(|i| i.history_id) {
            lib.history.retain(|h| h.id != id);
            assert_eq!(query(&lib, "example", NOW).items, full_sort(&lib, "example"), "{} left", lib.history.len());
        }
        assert!(lib.history.is_empty());
    }

    #[test]
    fn inline_completes_the_host_of_the_best_site() {
        let lib = lib_with(&[
            ("https://www.youtube.com/watch?v=1", "Video", NOW),
            ("https://yosemite.example/", "Park", NOW - 300 * 86_400),
        ]);
        assert_eq!(query(&lib, "yo", NOW).inline.as_deref(), Some("youtube.com"));
        assert_eq!(query(&lib, "Yo", NOW).inline.as_deref(), Some("Youtube.com"));
        assert_eq!(query(&lib, "https://you", NOW).inline.as_deref(), Some("https://youtube.com"));
        assert_eq!(query(&lib, "www.yo", NOW).inline.as_deref(), Some("www.youtube.com"));
    }

    #[test]
    fn inline_stays_empty_when_nothing_or_too_much_is_typed() {
        let lib = lib_with(&[("https://youtube.com/a", "Video", NOW), ("about:blank", "", NOW)]);
        for text in ["youtube.com", "xyz", "yo u", "youtube.com/a", "", "yo?", "godri://yo"] {
            assert_eq!(query(&lib, text, NOW).inline, None, "{text}");
        }
    }

    #[test]
    fn a_host_beats_another_by_summed_frecency() {
        let lib = lib_with(&[
            ("https://alpha.com/1", "x", NOW),
            ("https://alpha.com/2", "x", NOW),
            ("https://alps.org/", "x", NOW),
        ]);
        assert_eq!(query(&lib, "al", NOW).inline.as_deref(), Some("alpha.com"));
    }

    #[test]
    fn inline_completion_handles_port_userinfo_and_host_case() {
        let lib = lib_with(&[("https://user:pw@YouTube.com:8443/watch?v=1", "Video", NOW)]);
        assert_eq!(query(&lib, "yo", NOW).inline.as_deref(), Some("youtube.com"));
        assert_eq!(query(&lib, "YOUTU", NOW).inline.as_deref(), Some("YOUTUbe.com"));
    }

    #[cfg(not(debug_assertions))]
    #[test]
    fn a_full_history_answers_in_under_10_ms() {
        let mut lib = Library::default();
        for i in 0..5000 {
            lib.record_visit(&format!("https://site{}.example.com/page/{i}", i % 700), &format!("Page {i}"), NOW - i);
        }
        // The best of several runs: load only ever adds time, so the fastest run is the true cost, and a loaded machine must not fail the test;
        // a query that is really slow is slow in every run. The median gets a wide bound against a pathological slowdown.
        let mut times: Vec<std::time::Duration> = (0..15)
            .map(|_| {
                let start = std::time::Instant::now();
                let a = query(&lib, "site1", NOW);
                let took = start.elapsed();
                assert!(!a.items.is_empty() && a.inline.is_some());
                took
            })
            .collect();
        times.sort();
        assert!(times[0].as_millis() < 10, "best of {times:?}");
        assert!(times[times.len() / 2].as_millis() < 40, "median of {times:?}");
    }
}
