//! The right-click menu of Chromium pages: which entries Godri adds, which native entries
//! it keeps, and how they are laid out. Pure logic; `webview2_ext` applies it to WebView2.

/// Longest address or selection the menu acts on.
const MAX_TEXT: usize = 2_000;
/// Longest selection quoted in the "search" label.
const LABEL_TEXT: usize = 28;

/// Where a page opened from the menu goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    /// A new active tab.
    Foreground,
    /// A new tab behind the current one.
    Background,
    /// A new tab in the current tab's stack (group), made if it has none.
    Stack,
}

/// What a page opened from the menu is: a link address, or words to search for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Goal {
    /// An http(s) address, already checked by `web_url`.
    Address(String),
    /// Words for the user's search engine, never read as an address.
    Search(String),
}

/// What a chosen custom entry does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Opens the goal in a new tab.
    Open(Placement, Goal),
    /// Puts the text on the clipboard.
    Copy(String),
    /// Saves the selected text as a note linked to the page.
    Note(String),
    /// Opens the page's DevTools.
    Inspect,
}

/// What the user right-clicked, as far as the menu cares.
#[derive(Debug, Default, Clone)]
pub struct Target {
    pub link: Option<String>,
    pub selection: Option<String>,
    pub editable: bool,
}

/// One entry Godri adds to the menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Custom {
    pub label: String,
    pub action: Action,
}

/// A place in the finished menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    /// The native entry at this index of the original list.
    Native(usize),
    /// The custom entry at this index.
    Custom(usize),
    Separator,
}

/// `text` when it is a web address (http or https, no spaces or control characters, bounded).
pub fn web_url(text: &str) -> Option<String> {
    let text = text.trim();
    let rest = text.strip_prefix("https://").or_else(|| text.strip_prefix("http://"))?;
    let clean = text.len() <= MAX_TEXT && !text.chars().any(|c| c.is_whitespace() || c.is_control());
    (clean && !rest.is_empty()).then(|| text.to_string())
}

/// Search words from a selection: whitespace collapsed, bounded, `None` when blank.
pub fn search_words(selection: &str) -> Option<String> {
    let words = selection.split_whitespace().collect::<Vec<_>>().join(" ");
    let words: String = words.chars().take(MAX_TEXT).collect();
    (!words.is_empty()).then_some(words)
}

fn shorten(text: &str) -> String {
    if text.chars().count() <= LABEL_TEXT {
        return text.to_string();
    }
    let head: String = text.chars().take(LABEL_TEXT).collect();
    format!("{}...", head.trim_end())
}

/// The entries Godri adds for `target`, in display order.
pub fn customs(target: &Target) -> Vec<Custom> {
    let mut out = Vec::new();
    if let Some(link) = target.link.as_deref().and_then(web_url) {
        let entry = |label: &str, action| Custom { label: label.to_string(), action };
        out.push(entry("Abrir link em nova aba", Action::Open(Placement::Foreground, Goal::Address(link.clone()))));
        out.push(entry("Abrir link em segundo plano", Action::Open(Placement::Background, Goal::Address(link.clone()))));
        out.push(entry("Abrir link na pilha", Action::Open(Placement::Stack, Goal::Address(link.clone()))));
        out.push(entry("Copiar endereço do link", Action::Copy(link)));
    }
    if let Some(words) = target.selection.as_deref().and_then(search_words).filter(|_| !target.editable) {
        out.push(Custom { label: format!("Pesquisar \"{}\"", shorten(&words)), action: Action::Open(Placement::Foreground, Goal::Search(words.clone())) });
        out.push(Custom { label: "Salvar seleção em nota".to_string(), action: Action::Note(words) });
    }
    out.push(Custom { label: "Inspecionar".to_string(), action: Action::Inspect });
    out
}

/// The address to open for `goal`: a link as is (re-checked), search words through the
/// search engine. `None` for an address that is not http(s).
pub fn goal_url(goal: &Goal, search_engine: &str) -> Option<String> {
    match goal {
        Goal::Address(address) => web_url(address),
        Goal::Search(words) => Some(crate::router::search_url(words, search_engine)),
    }
}

/// Name for a new stack made around the page at `url`: its host without `www.`.
pub fn stack_name(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#', ':']).next().unwrap_or("");
    let host = host.strip_prefix("www.").unwrap_or(host);
    if host.is_empty() { "Pilha".to_string() } else { host.to_string() }
}

/// Position for a tab opened from the tab at `source`: right after it, or at the end when
/// the source is pinned (a new tab must not land among the pinned ones).
pub fn insert_at(source: usize, source_pinned: bool, len: usize) -> usize {
    if source_pinned { len } else { (source + 1).min(len) }
}

/// Native entries Godri keeps: editing, images, page navigation and print. Everything else
/// (open in a new window, share, web capture, ...) is dropped because Godri has its own.
pub fn keep_native(name: &str) -> bool {
    matches!(
        name,
        "cut" | "copy" | "paste" | "pasteAsPlainText" | "selectAll" | "undo" | "redo" | "saveImageAs" | "copyImage" | "copyImageLocation" | "back" | "forward" | "reload" | "print"
    )
}

/// Spell-check entries (the suggestions for a misspelled word, "add to dictionary"). WebView2
/// names them `spellCheck` in its docs; the match is by prefix and case-insensitive so a nearby
/// spelling still counts. They go first, as in Chromium, and only exist for a misspelled word.
pub fn is_spell_entry(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.starts_with("spellcheck") || name.starts_with("spellingsuggestion") || name.starts_with("addtodictionary")
}

/// The final menu: spell-check entries, then custom entries, then the kept native ones. `native`
/// lists each original entry as `(name, is_separator)`. Separators never lead, trail or repeat.
pub fn layout(native: &[(String, bool)], custom_count: usize) -> Vec<Slot> {
    let mut slots: Vec<Slot> = native.iter().enumerate().filter(|(_, (name, separator))| !separator && is_spell_entry(name)).map(|(i, _)| Slot::Native(i)).collect();
    if !slots.is_empty() && custom_count > 0 {
        slots.push(Slot::Separator);
    }
    slots.extend((0..custom_count).map(Slot::Custom));
    for (index, (name, separator)) in native.iter().enumerate() {
        if *separator || (keep_native(name) && !is_spell_entry(name)) {
            let slot = if *separator { Slot::Separator } else { Slot::Native(index) };
            push_tidy(&mut slots, slot, custom_count);
        }
    }
    if slots.last() == Some(&Slot::Separator) {
        slots.pop();
    }
    slots
}

/// Adds `slot`; the first native entry after the customs gets a separator before it.
fn push_tidy(slots: &mut Vec<Slot>, slot: Slot, custom_count: usize) {
    let last = slots.last().copied();
    match (slot, last) {
        (Slot::Separator, None | Some(Slot::Separator)) => {}
        (Slot::Native(_), Some(Slot::Custom(_))) if custom_count > 0 => {
            slots.push(Slot::Separator);
            slots.push(slot);
        }
        (Slot::Separator, Some(Slot::Custom(_))) => {}
        _ => slots.push(slot),
    }
}

/// JSON summary of a built page menu, sent to the UI only when devtools/test hooks are on.
pub fn probe_json(target: &Target, customs: &[Custom], names: &[(String, bool)], slots: &[Slot]) -> String {
    let action = |action: &Action| match action {
        Action::Open(Placement::Foreground, _) => "open-foreground",
        Action::Open(Placement::Background, _) => "open-background",
        Action::Open(Placement::Stack, _) => "open-stack",
        Action::Copy(_) => "copy",
        Action::Note(_) => "note",
        Action::Inspect => "inspect",
    };
    let customs: Vec<_> = customs.iter().map(|c| serde_json::json!({"label": c.label, "action": action(&c.action)})).collect();
    let native: Vec<_> = names.iter().map(|(name, sep)| serde_json::json!({"name": name, "separator": sep})).collect();
    let slots: Vec<_> = slots
        .iter()
        .map(|slot| match slot {
            Slot::Custom(i) => serde_json::json!({"custom": i}),
            Slot::Native(i) => serde_json::json!({"native": i}),
            Slot::Separator => serde_json::json!({"separator": true}),
        })
        .collect();
    serde_json::json!({
        "link": target.link,
        "selection": target.selection,
        "editable": target.editable,
        "customs": customs,
        "native": native,
        "slots": slots,
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(items: &[(&str, bool)]) -> Vec<(String, bool)> {
        items.iter().map(|(a, b)| (a.to_string(), *b)).collect()
    }

    #[test]
    fn only_web_addresses_are_accepted() {
        assert_eq!(web_url(" https://a.com/x?y=1 ").as_deref(), Some("https://a.com/x?y=1"));
        assert!(web_url("http://a.com").is_some());
        for bad in ["javascript:alert(1)", "file:///c:/x", "data:text/html,hi", "godri://settings", "https://", "https://a b", "ftp://a.com", "https://a.com/\nx", ""] {
            assert_eq!(web_url(bad), None, "{bad}");
        }
        assert_eq!(web_url(&format!("https://a.com/{}", "x".repeat(MAX_TEXT))), None);
    }

    #[test]
    fn search_words_collapse_whitespace() {
        assert_eq!(search_words("  rust \n  servo\t ").as_deref(), Some("rust servo"));
        assert_eq!(search_words(" \n "), None);
        assert_eq!(search_words(&"a ".repeat(MAX_TEXT)).unwrap().chars().count(), MAX_TEXT);
    }

    #[test]
    fn a_link_adds_four_entries_and_inspect() {
        let t = Target { link: Some("https://a.com".into()), ..Target::default() };
        let c = customs(&t);
        let labels: Vec<_> = c.iter().map(|c| c.label.as_str()).collect();
        assert_eq!(labels, ["Abrir link em nova aba", "Abrir link em segundo plano", "Abrir link na pilha", "Copiar endereço do link", "Inspecionar"]);
        assert_eq!(c[1].action, Action::Open(Placement::Background, Goal::Address("https://a.com".into())));
        assert_eq!(c[2].action, Action::Open(Placement::Stack, Goal::Address("https://a.com".into())));
        assert_eq!(c[3].action, Action::Copy("https://a.com".into()));
    }

    #[test]
    fn a_script_link_adds_no_link_entries() {
        let t = Target { link: Some("javascript:void(0)".into()), ..Target::default() };
        assert_eq!(customs(&t), vec![Custom { label: "Inspecionar".into(), action: Action::Inspect }]);
    }

    #[test]
    fn a_selection_adds_a_search_and_a_note_but_not_in_a_text_field() {
        let t = Target { selection: Some("rust  browser".into()), ..Target::default() };
        let c = customs(&t);
        assert_eq!(c[0].label, "Pesquisar \"rust browser\"");
        assert_eq!(c[0].action, Action::Open(Placement::Foreground, Goal::Search("rust browser".into())));
        assert_eq!(c[1].label, "Salvar seleção em nota");
        assert_eq!(c[1].action, Action::Note("rust browser".into()));
        assert_eq!(c[2].action, Action::Inspect);
        let field = Target { selection: Some("secret".into()), editable: true, ..Target::default() };
        assert_eq!(customs(&field).len(), 1);
    }

    #[test]
    fn a_long_selection_is_shortened_in_the_label_only() {
        let long = "palavra ".repeat(20);
        let t = Target { selection: Some(long.clone()), ..Target::default() };
        let c = customs(&t);
        assert!(c[0].label.ends_with("...\""), "{}", c[0].label);
        assert!(matches!(&c[0].action, Action::Open(_, Goal::Search(words)) if words == long.trim()));
    }

    #[test]
    fn selected_text_is_always_searched_never_opened() {
        for text in ["javascript:alert(1)", "file:///C:/x", "example.com"] {
            let url = goal_url(&Goal::Search(text.into()), "duckduckgo").unwrap();
            assert!(url.starts_with("https://duckduckgo.com/?q="), "{url}");
        }
        assert_eq!(goal_url(&Goal::Address("javascript:alert(1)".into()), "duckduckgo"), None);
        assert_eq!(goal_url(&Goal::Address("https://a.com/x".into()), "duckduckgo").as_deref(), Some("https://a.com/x"));
    }

    #[test]
    fn stack_names_come_from_the_host() {
        assert_eq!(stack_name("https://www.rust-lang.org/learn?x=1"), "rust-lang.org");
        assert_eq!(stack_name("http://localhost:8080/a"), "localhost");
        assert_eq!(stack_name("about:blank"), "about");
        assert_eq!(stack_name(""), "Pilha");
    }

    #[test]
    fn new_tabs_land_after_their_source_unless_it_is_pinned() {
        assert_eq!(insert_at(2, false, 5), 3);
        assert_eq!(insert_at(4, false, 5), 5);
        assert_eq!(insert_at(0, true, 5), 5);
    }

    #[test]
    fn native_keep_list_drops_window_and_share_entries() {
        for kept in ["copy", "paste", "saveImageAs", "back", "print"] {
            assert!(keep_native(kept), "{kept}");
        }
        for dropped in ["openLinkInNewWindow", "share", "webCapture", "inspectElement", "saveAs", "copyLinkLocation", ""] {
            assert!(!keep_native(dropped), "{dropped}");
        }
    }

    #[test]
    fn spell_check_entries_lead_the_menu_and_are_kept() {
        assert!(is_spell_entry("spellCheck") && is_spell_entry("addToDictionary") && is_spell_entry("SpellingSuggestion0"));
        assert!(!is_spell_entry("copy") && !is_spell_entry(""));
        let native = n(&[("spellCheck", false), ("spellCheck", false), ("addToDictionary", false), ("", true), ("cut", false), ("paste", false)]);
        assert_eq!(
            layout(&native, 1),
            vec![Slot::Native(0), Slot::Native(1), Slot::Native(2), Slot::Separator, Slot::Custom(0), Slot::Separator, Slot::Native(4), Slot::Native(5)]
        );
        assert_eq!(layout(&native, 0), vec![Slot::Native(0), Slot::Native(1), Slot::Native(2), Slot::Separator, Slot::Native(4), Slot::Native(5)]);
        assert_eq!(layout(&n(&[("spellCheck", false)]), 0), vec![Slot::Native(0)]);
    }

    #[test]
    fn layout_puts_customs_first_with_one_separator_before_native() {
        let native = n(&[("back", false), ("forward", false), ("", true), ("share", false), ("", true), ("print", false)]);
        let slots = layout(&native, 2);
        assert_eq!(slots, vec![Slot::Custom(0), Slot::Custom(1), Slot::Separator, Slot::Native(0), Slot::Native(1), Slot::Separator, Slot::Native(5)]);
    }

    #[test]
    fn probe_json_reports_target_customs_native_and_slots() {
        let target = Target { link: Some("https://a.com/b".into()), ..Target::default() };
        let customs = customs(&target);
        let native = n(&[("back", false), ("", true), ("share", false), ("copy", false)]);
        let slots = layout(&native, customs.len());
        let probe: serde_json::Value = serde_json::from_str(&probe_json(&target, &customs, &native, &slots)).unwrap();
        assert_eq!(probe["link"], "https://a.com/b");
        assert_eq!(probe["customs"][0]["label"], "Abrir link em nova aba");
        assert_eq!(probe["customs"][0]["action"], "open-foreground");
        assert_eq!(probe["customs"][3]["action"], "copy");
        assert_eq!(probe["native"][0]["name"], "back");
        assert_eq!(probe["native"][1]["separator"], true);
        assert!(probe["slots"].as_array().is_some_and(|s| s.len() == slots.len()));
    }

    #[test]
    fn layout_never_leads_trails_or_repeats_separators() {
        let native = n(&[("", true), ("share", false), ("", true), ("", true), ("copy", false), ("", true)]);
        assert_eq!(layout(&native, 0), vec![Slot::Native(4)]);
        assert_eq!(layout(&native, 1), vec![Slot::Custom(0), Slot::Separator, Slot::Native(4)]);
        assert_eq!(layout(&n(&[("share", false)]), 1), vec![Slot::Custom(0)]);
        assert_eq!(layout(&[], 0), Vec::<Slot>::new());
    }
}
