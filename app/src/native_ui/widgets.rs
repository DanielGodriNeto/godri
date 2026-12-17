//! Shared pure UI state primitives: text input, scrolling, and hit rectangles.

use super::canvas::Rect;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextInput {
    pub focused: bool,
    pub text: String,
    /// Cursor byte index (always on a UTF-8 char boundary).
    pub cursor: usize,
    /// Selection anchor byte index; `None` means no selection.
    pub anchor: Option<usize>,
    pub scroll_x: f64,
    pub preedit: String,
}

impl TextInput {
    fn clamp_cursor(&self, mut idx: usize) -> usize {
        idx = idx.min(self.text.len());
        while idx > 0 && !self.text.is_char_boundary(idx) {
            idx -= 1;
        }
        idx
    }

    fn prev_boundary(&self, idx: usize) -> usize {
        if idx == 0 {
            return 0;
        }
        self.text[..idx].char_indices().next_back().map(|(i, _)| i).unwrap_or(0)
    }

    fn next_boundary(&self, idx: usize) -> usize {
        if idx >= self.text.len() {
            return self.text.len();
        }
        let ch = self.text[idx..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
        idx + ch
    }

    fn word_left(&self, idx: usize) -> usize {
        let mut i = self.clamp_cursor(idx);
        while i > 0 {
            let prev = self.prev_boundary(i);
            if !self.text[prev..i].chars().all(|c| c.is_whitespace()) {
                break;
            }
            i = prev;
        }
        while i > 0 {
            let prev = self.prev_boundary(i);
            if self.text[prev..i].chars().all(|c| c.is_whitespace()) {
                break;
            }
            i = prev;
        }
        i
    }

    fn word_right(&self, idx: usize) -> usize {
        let mut i = self.clamp_cursor(idx);
        while i < self.text.len() {
            let next = self.next_boundary(i);
            if !self.text[i..next].chars().all(|c| c.is_whitespace()) {
                break;
            }
            i = next;
        }
        while i < self.text.len() {
            let next = self.next_boundary(i);
            if self.text[i..next].chars().all(|c| c.is_whitespace()) {
                break;
            }
            i = next;
        }
        i
    }

    /// Returns `(start, end)` ordered selection byte indices when non-empty.
    pub fn selection(&self) -> Option<(usize, usize)> {
        let a = self.anchor?;
        let (a, b) = (self.clamp_cursor(a), self.clamp_cursor(self.cursor));
        if a == b { None } else { Some((a.min(b), a.max(b))) }
    }

    pub fn has_selection(&self) -> bool {
        self.selection().is_some()
    }

    pub fn select_all(&mut self) {
        self.anchor = Some(0);
        self.cursor = self.text.len();
    }

    pub fn clear_selection(&mut self) {
        self.anchor = None;
    }

    fn delete_selection(&mut self) -> bool {
        let Some((a, b)) = self.selection() else {
            return false;
        };
        self.text.replace_range(a..b, "");
        self.cursor = a;
        self.anchor = None;
        true
    }

    fn replace_selection(&mut self, s: &str) -> bool {
        if self.delete_selection() {
            self.text.insert_str(self.cursor, s);
            self.cursor += s.len();
            return true;
        }
        false
    }

    pub fn focus_with(&mut self, value: &str) {
        self.focused = true;
        self.text = value.to_string();
        self.cursor = self.text.len();
        self.anchor = if self.text.is_empty() { None } else { Some(0) };
        self.scroll_x = 0.0;
        self.preedit.clear();
    }

    pub fn blur_with(&mut self, value: &str) {
        self.focused = false;
        self.anchor = None;
        self.cursor = self.text.len();
        self.text = value.to_string();
        self.cursor = self.text.len();
        self.scroll_x = 0.0;
        self.preedit.clear();
    }

    pub fn push_str(&mut self, s: &str) {
        self.insert_text(s);
    }

    /// Compatibility shim: focus_with selects all via anchor=0/cursor=len.
    fn select_all_legacy(&self) -> bool {
        self.anchor == Some(0) && self.cursor == self.text.len() && !self.text.is_empty()
    }

    pub fn insert_text(&mut self, s: &str) {
        self.cursor = self.clamp_cursor(self.cursor);
        if self.anchor == Some(0) && self.cursor == self.text.len() && !self.text.is_empty() {
            self.text.clear();
            self.cursor = 0;
            self.anchor = None;
        }
        if self.has_selection() {
            self.replace_selection(s);
            return;
        }
        let clean: String = s.chars().filter(|c| !c.is_control()).collect();
        self.text.insert_str(self.cursor, &clean);
        self.cursor += clean.len();
        self.anchor = None;
    }

    pub fn backspace(&mut self) {
        if self.delete_selection() {
            return;
        }
        if self.anchor == Some(0) && self.cursor == self.text.len() && !self.text.is_empty() {
            self.text.clear();
            self.cursor = 0;
            self.anchor = None;
            return;
        }
        self.cursor = self.clamp_cursor(self.cursor);
        let prev = self.prev_boundary(self.cursor);
        if prev != self.cursor {
            self.text.replace_range(prev..self.cursor, "");
            self.cursor = prev;
        }
        self.anchor = None;
    }

    pub fn delete(&mut self) {
        if self.delete_selection() {
            return;
        }
        self.cursor = self.clamp_cursor(self.cursor);
        let next = self.next_boundary(self.cursor);
        if next != self.cursor {
            self.text.replace_range(self.cursor..next, "");
        }
        self.anchor = None;
    }

    pub fn move_left(&mut self, shift: bool) {
        let next = self.prev_boundary(self.clamp_cursor(self.cursor));
        self.move_to(next, shift);
    }

    pub fn move_right(&mut self, shift: bool) {
        let next = self.next_boundary(self.clamp_cursor(self.cursor));
        self.move_to(next, shift);
    }

    pub fn move_word_left(&mut self, shift: bool) {
        let next = self.word_left(self.cursor);
        self.move_to(next, shift);
    }

    pub fn move_word_right(&mut self, shift: bool) {
        let next = self.word_right(self.cursor);
        self.move_to(next, shift);
    }

    pub fn move_home(&mut self, shift: bool) {
        self.move_to(0, shift);
    }

    pub fn move_end(&mut self, shift: bool) {
        let end = self.text.len();
        self.move_to(end, shift);
    }

    fn move_to(&mut self, next: usize, shift: bool) {
        let next = self.clamp_cursor(next);
        if shift {
            if self.anchor.is_none() {
                self.anchor = Some(self.cursor);
            }
        } else {
            self.anchor = None;
        }
        self.cursor = next;
        if self.anchor == Some(self.cursor) {
            self.anchor = None;
        }
    }

    pub fn selected_text(&self) -> Option<String> {
        let (a, b) = self.selection()?;
        Some(self.text[a..b].to_string())
    }

    pub fn cut(&mut self) -> Option<String> {
        let selected = self.selected_text()?;
        let _ = crate::clipboard::set_text(&selected);
        self.delete_selection();
        Some(selected)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScrollState {
    pub offset: f64,
    pub max_scroll: f64,
}

impl ScrollState {
    pub fn scroll_by(&mut self, delta: f64) {
        self.offset = (self.offset + delta).clamp(0.0, self.max_scroll.max(0.0));
    }

    pub fn set_bounds(&mut self, content_h: f64, viewport_h: f64) {
        self.max_scroll = (content_h - viewport_h).max(0.0);
        self.offset = self.offset.clamp(0.0, self.max_scroll);
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct HitBox<T> {
    pub rect: Rect,
    pub target: T,
}

pub fn hit_boxes<T: Clone>(boxes: &[HitBox<T>], x: f64, y: f64) -> Option<T> {
    boxes.iter().rev().find(|b| b.rect.contains(x, y)).map(|b| b.target.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_input_edits_on_char_boundaries() {
        let mut t = TextInput::default();
        t.focus_with("á😀b");
        assert_eq!(t.selection(), Some((0, t.text.len())));
        t.push_str("x");
        assert_eq!(t.text, "x");
        t.move_home(false);
        t.push_str("é");
        assert_eq!(t.text, "éx");
        t.move_end(false);
        t.backspace();
        assert_eq!(t.text, "é");
        t.delete();
        assert_eq!(t.text, "é");
    }

    #[test]
    fn selection_and_word_navigation() {
        let mut t = TextInput::default();
        t.focused = true;
        t.text = "abc def".into();
        t.cursor = t.text.len();
        t.move_word_left(true);
        assert_eq!(t.selected_text().as_deref(), Some("def"));
        t.move_home(false);
        t.move_word_right(false);
        assert_eq!(t.text[..t.cursor].trim_end(), "abc");
    }
}
