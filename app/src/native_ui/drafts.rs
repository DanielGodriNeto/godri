//! Address bar text left unfinished in a tab. Memory only, never on disk, and
//! only ever handed back to the tab it was typed in (private tabs included).

use godri_chrome::{ChromeTab, TextInput};

const MAX_DRAFTS: usize = 64;
const MAX_TEXT: usize = 8 * 1024;

struct Draft {
    tab: u32,
    url: String,
    input: TextInput,
}

/// No `Debug` with contents: the text may come from a private tab.
#[derive(Default)]
pub struct Drafts(Vec<Draft>);

impl Drafts {
    /// `url` is the address of the tab when the text was typed.
    pub fn save(&mut self, tab: u32, url: &str, input: &TextInput) {
        if input.text.is_empty() || input.text.len() > MAX_TEXT {
            return;
        }
        self.0.retain(|d| d.tab != tab);
        if self.0.len() >= MAX_DRAFTS {
            self.0.remove(0);
        }
        let mut input = input.clone();
        input.preedit.clear();
        self.0.push(Draft { tab, url: url.to_owned(), input });
    }

    pub fn take(&mut self, tab: u32) -> Option<TextInput> {
        let at = self.0.iter().position(|d| d.tab == tab)?;
        Some(self.0.remove(at).input)
    }

    /// Drops the drafts of closed tabs and of tabs that navigated elsewhere.
    pub fn retain_live(&mut self, tabs: &[ChromeTab]) {
        self.0.retain(|d| tabs.iter().any(|t| t.id == d.tab && t.url == d.url));
    }
}
