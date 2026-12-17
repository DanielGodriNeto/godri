//! Shared pure UI state primitives: text input, scrolling, and hit rectangles.

use super::canvas::Rect;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextInput {
    pub focused: bool,
    pub text: String,
    pub select_all: bool,
}

impl TextInput {
    pub fn focus_with(&mut self, value: &str) {
        self.focused = true;
        self.text = value.to_string();
        self.select_all = !self.text.is_empty();
    }

    pub fn blur_with(&mut self, value: &str) {
        self.focused = false;
        self.select_all = false;
        self.text = value.to_string();
    }

    pub fn push_str(&mut self, s: &str) {
        if self.select_all {
            self.text.clear();
            self.select_all = false;
        }
        for ch in s.chars().filter(|c| !c.is_control()) {
            self.text.push(ch);
        }
    }

    pub fn backspace(&mut self) {
        if self.select_all {
            self.text.clear();
            self.select_all = false;
        } else {
            self.text.pop();
        }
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
