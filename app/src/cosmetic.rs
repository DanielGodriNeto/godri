//! Page-side scripts for cosmetic filtering, shared by both engines: collecting the class
//! names and ids a page uses, and putting a style sheet into it. Pure text work; running the
//! scripts is up to each engine.

use std::borrow::Cow;
use std::io::Write;

use serde::Deserialize;

/// Script that answers with the class names and ids the page uses, as JSON text.
pub const COLLECT_SCRIPT: &str = r"JSON.stringify({c:Array.from(new Set(Array.from(document.querySelectorAll('[class]')).flatMap(function(e){return String(e.getAttribute('class')).split(/\s+/)}))).slice(0,5000),i:Array.from(new Set(Array.from(document.querySelectorAll('[id]')).map(function(e){return e.id}))).slice(0,5000)})";

/// Longest class or id name taken from a page, and how many of each.
const MAX_NAME: usize = 200;
const MAX_NAMES: usize = 5000;

/// Script that puts `css` into the page as a constructed style sheet (a `<style>` element
/// could be refused by the page's content security policy). `slot` keeps the site's own
/// rules and the generic rules apart, so each pass replaces only its earlier sheet.
pub fn inject_script(slot: u8, css: &str) -> String {
    let mut buf = Vec::with_capacity(css.len() + 256);
    let _ = write!(
        buf,
        "(function(){{try{{var k=Symbol.for('godri.cosmetic.{slot}');var d=document;var s=new CSSStyleSheet();s.replaceSync("
    );
    if serde_json::to_writer(&mut buf, css).is_err() {
        buf.extend_from_slice(b"\"\"");
    }
    buf.extend_from_slice(
        b");var l=Array.from(d.adoptedStyleSheets).filter(function(x){return x!==d[k]});l.push(s);d.adoptedStyleSheets=l;d[k]=s;}catch(e){}})()",
    );
    // SAFETY: prefix, suffix, and `serde_json::to_writer` output are all valid UTF-8.
    unsafe { String::from_utf8_unchecked(buf) }
}

#[derive(Deserialize)]
struct RawNames<'a> {
    #[serde(borrow, default)]
    c: Vec<Cow<'a, str>>,
    #[serde(borrow, default)]
    i: Vec<Cow<'a, str>>,
}

fn clean_names<'a>(items: Vec<Cow<'a, str>>) -> Vec<String> {
    items
        .into_iter()
        .filter(|n| !n.is_empty() && n.len() <= MAX_NAME && !n.chars().any(char::is_whitespace))
        .take(MAX_NAMES)
        .map(|n| n.into_owned())
        .collect()
}

/// Reads the names `COLLECT_SCRIPT` produced, as the JSON text it returns. Names that are
/// empty, too long or contain whitespace are dropped, and the lists are capped.
pub fn parse_names(json: &str) -> Option<(Vec<String>, Vec<String>)> {
    let raw: RawNames<'_> = serde_json::from_str(json).ok()?;
    Some((clean_names(raw.c), clean_names(raw.i)))
}

/// Like `parse_names`, for an engine that reports a script result as JSON text of a string
/// (WebView2 does): JSON text inside JSON text.
pub fn parse_collected(answer: &str) -> Option<(Vec<String>, Vec<String>)> {
    let inner: Cow<'_, str> = serde_json::from_str(answer).ok()?;
    parse_names(&inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_style_sheet_script_carries_the_css_as_one_string_literal() {
        let script = inject_script(1, "a{display:none!important}\nb[x=\"y\"]{display:none!important}");
        assert!(script.contains(r#"s.replaceSync("a{display:none!important}\nb[x=\"y\"]{display:none!important}")"#), "{script}");
        assert!(script.contains("godri.cosmetic.1") && script.contains("adoptedStyleSheets"));
        assert!(!script.contains("<style"));
        // One `}` closes try, one closes catch, one closes the function body: no doubled brace
        // that would leave the script unparseable and silently swallowed by catch-free failure.
        assert!(script.ends_with(";d[k]=s;}catch(e){}})()"), "{script}");
        assert!(!script.contains("}}catch"), "{script}");
    }

    #[test]
    fn the_collected_names_are_read_and_cleaned() {
        let answer = serde_json::to_string(r#"{"c":["ad","","has space","x"],"i":["top"]}"#).unwrap();
        assert_eq!(parse_collected(&answer), Some((vec!["ad".to_string(), "x".to_string()], vec!["top".to_string()])));
        assert_eq!(parse_collected("null"), None);
        assert_eq!(parse_collected("\"not json\""), None);
        let long = serde_json::to_string(&format!(r#"{{"c":["{}"],"i":[]}}"#, "a".repeat(MAX_NAME + 1))).unwrap();
        assert_eq!(parse_collected(&long), Some((vec![], vec![])));
    }

    #[test]
    fn names_come_straight_from_plain_json_too() {
        assert_eq!(parse_names(r#"{"c":["a"],"i":["b"]}"#), Some((vec!["a".to_string()], vec!["b".to_string()])));
        assert_eq!(parse_names("nope"), None);
    }

    #[test]
    fn a_page_cannot_make_the_lists_longer_than_the_cap() {
        let many: Vec<String> = (0..MAX_NAMES + 10).map(|n| format!("c{n}")).collect();
        let json = serde_json::json!({"c": many, "i": []}).to_string();
        assert_eq!(parse_names(&json).unwrap().0.len(), MAX_NAMES);
    }
}
