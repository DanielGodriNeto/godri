//! The right-click menu of Servo pages. Servo 0.8 reports what was clicked (a link, an image,
//! editable text) and a short list of its own actions; Godri shows its own menu for them
//! (the same entries as the Chromium page menu where Servo gives enough to build them).
//! Servo does not report the selected text, so the engine asks the page for it with a script
//! first; the "search" entry is built from that text exactly as in the Chromium menu (always a
//! search-engine address, never the text itself as an address). Servo has no DevTools to open.
//! Pure logic; `servo_engine` connects it to Servo.

use crate::page_menu::{self, Action, Goal, Placement, Target};

/// An action Servo itself carries out when chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Native {
    Back,
    Forward,
    Reload,
    Cut,
    Copy,
    Paste,
    SelectAll,
}

impl Native {
    fn label(self) -> &'static str {
        match self {
            Self::Back => "Voltar",
            Self::Forward => "Avançar",
            Self::Reload => "Recarregar",
            Self::Cut => "Recortar",
            Self::Copy => "Copiar",
            Self::Paste => "Colar",
            Self::SelectAll => "Selecionar tudo",
        }
    }
}

/// What the user right-clicked and which of Servo's own actions exist (`true` = enabled).
#[derive(Debug, Default, Clone)]
pub struct Input {
    pub link: Option<String>,
    pub image: Option<String>,
    pub editable: bool,
    /// The text selected in the page, as the page reports it.
    pub selection: Option<String>,
    pub natives: Vec<(Native, bool)>,
}

/// What a chosen entry does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Do {
    /// Servo carries it out.
    Native(Native),
    /// Godri opens a page in a new tab.
    Open(Placement, Goal),
    /// Godri puts the text on the clipboard.
    Copy(String),
    /// Godri saves the text as a note linked to the page.
    Note(String),
}

/// One line of the menu: an entry, or a separator when `what` is `None`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub label: String,
    pub what: Option<Do>,
    pub enabled: bool,
}

impl Entry {
    fn separator() -> Self {
        Self { label: String::new(), what: None, enabled: false }
    }

    fn item(label: &str, what: Do) -> Self {
        Self { label: label.to_string(), what: Some(what), enabled: true }
    }
}

/// The entries for `input`: link and image entries first, then Servo's own actions, with one
/// separator between the groups. Servo's own link and image actions are not used; Godri's
/// replace them, and only for http(s) addresses.
pub fn entries(input: &Input) -> Vec<Entry> {
    let mut customs = Vec::new();
    let target = Target { link: input.link.clone(), selection: input.selection.clone(), editable: input.editable };
    for custom in page_menu::customs(&target) {
        match custom.action {
            Action::Open(placement, goal) => customs.push(Entry::item(&custom.label, Do::Open(placement, goal))),
            Action::Copy(text) => customs.push(Entry::item(&custom.label, Do::Copy(text))),
            Action::Note(text) => customs.push(Entry::item(&custom.label, Do::Note(text))),
            Action::Inspect => {}
        }
    }
    if let Some(image) = input.image.as_deref().and_then(page_menu::web_url) {
        customs.push(Entry::item("Abrir imagem em nova aba", Do::Open(Placement::Foreground, Goal::Address(image.clone()))));
        customs.push(Entry::item("Copiar endereço da imagem", Do::Copy(image)));
    }
    let natives: Vec<Entry> = input
        .natives
        .iter()
        .map(|(native, enabled)| Entry { label: native.label().to_string(), what: Some(Do::Native(*native)), enabled: *enabled })
        .collect();
    let mut out = customs;
    if !out.is_empty() && !natives.is_empty() {
        out.push(Entry::separator());
    }
    out.extend(natives);
    out
}

/// What the page UI needs to draw the menu: label, whether it can be chosen, separator or not.
pub fn lines(entries: &[Entry]) -> Vec<(String, bool, bool)> {
    entries.iter().map(|e| (e.label.clone(), e.enabled, e.what.is_none())).collect()
}

/// The entry the user chose, `None` for a bad index, a separator or a disabled entry.
pub fn chosen(entries: &[Entry], index: usize) -> Option<&Do> {
    entries.get(index).filter(|e| e.enabled).and_then(|e| e.what.as_ref())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn natives(list: &[(Native, bool)]) -> Vec<(Native, bool)> {
        list.to_vec()
    }

    fn labels(entries: &[Entry]) -> Vec<&str> {
        entries.iter().map(|e| e.label.as_str()).collect()
    }

    #[test]
    fn a_link_gets_the_godri_entries_then_servos_own_actions() {
        let input = Input { link: Some("https://a.com/x".into()), natives: natives(&[(Native::Back, true), (Native::Forward, false), (Native::Reload, true)]), ..Input::default() };
        let out = entries(&input);
        assert_eq!(labels(&out), ["Abrir link em nova aba", "Abrir link em segundo plano", "Abrir link na pilha", "Copiar endereço do link", "", "Voltar", "Avançar", "Recarregar"]);
        assert_eq!(out[0].what, Some(Do::Open(Placement::Foreground, Goal::Address("https://a.com/x".into()))));
        assert_eq!(out[3].what, Some(Do::Copy("https://a.com/x".into())));
        assert!(out[4].what.is_none());
        assert!(!out[6].enabled, "forward is disabled");
    }

    #[test]
    fn a_selection_adds_a_search_entry_that_is_never_an_address() {
        let input = Input { selection: Some("  rust   browser ".into()), natives: natives(&[(Native::Reload, true)]), ..Input::default() };
        let out = entries(&input);
        assert_eq!(labels(&out), ["Pesquisar \"rust browser\"", "Salvar seleção em nota", "", "Recarregar"]);
        assert_eq!(out[0].what, Some(Do::Open(Placement::Foreground, Goal::Search("rust browser".into()))));
        assert_eq!(out[1].what, Some(Do::Note("rust browser".into())));
        let address = entries(&Input { selection: Some("javascript:alert(1)".into()), ..Input::default() });
        assert!(matches!(&address[0].what, Some(Do::Open(_, Goal::Search(_)))), "an address-like selection is still a search");
        let field = entries(&Input { selection: Some("typed words".into()), editable: true, natives: natives(&[(Native::Paste, true)]), ..Input::default() });
        assert_eq!(labels(&field), ["Colar"], "no search from a text field");
        assert!(entries(&Input { selection: Some("   ".into()), ..Input::default() }).is_empty());
    }

    #[test]
    fn an_image_adds_open_and_copy() {
        let input = Input { image: Some("https://a.com/p.png".into()), natives: natives(&[(Native::Reload, true)]), ..Input::default() };
        assert_eq!(labels(&entries(&input)), ["Abrir imagem em nova aba", "Copiar endereço da imagem", "", "Recarregar"]);
    }

    #[test]
    fn only_web_addresses_get_entries() {
        for bad in ["javascript:alert(1)", "file:///C:/x", "data:text/html,hi", "blob:https://a.com/1", "godri://settings"] {
            let input = Input { link: Some(bad.into()), image: Some(bad.into()), natives: natives(&[(Native::Reload, true)]), ..Input::default() };
            assert_eq!(labels(&entries(&input)), ["Recarregar"], "{bad}");
        }
    }

    #[test]
    fn no_inspect_and_no_leading_or_trailing_separator() {
        let plain = entries(&Input { natives: natives(&[(Native::Copy, true), (Native::SelectAll, true)]), ..Input::default() });
        assert_eq!(labels(&plain), ["Copiar", "Selecionar tudo"]);
        assert!(entries(&Input::default()).is_empty());
        let only_link = entries(&Input { link: Some("https://a.com".into()), ..Input::default() });
        assert!(only_link.last().is_some_and(|e| e.what.is_some()));
        assert!(!labels(&only_link).contains(&"Inspecionar"));
    }

    #[test]
    fn only_enabled_real_entries_can_be_chosen() {
        let input = Input { link: Some("https://a.com".into()), natives: natives(&[(Native::Back, false), (Native::Reload, true)]), ..Input::default() };
        let out = entries(&input);
        assert!(matches!(chosen(&out, 0), Some(Do::Open(Placement::Foreground, _))));
        assert_eq!(chosen(&out, 4), None, "separator");
        assert_eq!(chosen(&out, 5), None, "disabled");
        assert_eq!(chosen(&out, 6), Some(&Do::Native(Native::Reload)));
        assert_eq!(chosen(&out, 99), None);
    }

    #[test]
    fn lines_tell_the_ui_what_to_draw() {
        let out = entries(&Input { natives: natives(&[(Native::Copy, true), (Native::Paste, false)]), ..Input::default() });
        assert_eq!(lines(&out), vec![("Copiar".to_string(), true, false), ("Colar".to_string(), false, false)]);
    }
}
