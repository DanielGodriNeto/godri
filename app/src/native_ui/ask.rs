//! The permission request of the active tab, on the `Permission` layer of both UIs.
//! Decisions only: the window work is in `floating`.

use std::cell::Cell;
use std::rc::Rc;

use godri_chrome::{Font, Surface};

use super::canvas::{Align, Rect};
use super::layer::{Button, Event, Paint, Reason};
use super::theme::Theme;
use crate::permissions::Prompt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Target {
    Remember,
    Allow,
    Block,
}

/// Where everything goes, in the layer's own logical px.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Layout {
    pub size: (f64, f64),
    pub lines: Vec<(String, Rect)>,
    pub remember: Option<Rect>,
    pub allow: Option<Rect>,
    pub block: Rect,
}

const MAX_W: f64 = 420.0;
const PAD: f64 = 14.0;
const GAP: f64 = 8.0;
const LINE_H: f64 = 20.0;
const ROW_H: f64 = 24.0;
const BUTTON_H: f64 = 30.0;
const BUTTON_W: f64 = 96.0;
const REMEMBER: &str = "Lembrar";

/// Greedy wrap that loses nothing: a word wider than the line is broken by characters.
fn wrap(text: &str, width: f64, measure: &dyn Fn(&str) -> f64) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_inclusive(' ') {
        if !line.is_empty() && measure(&format!("{line}{}", word.trim_end())) > width {
            lines.push(std::mem::take(&mut line));
        }
        for c in word.chars() {
            line.push(c);
            if c != ' ' && line.chars().count() > 1 && measure(&line) > width {
                line.pop();
                lines.push(std::mem::replace(&mut line, c.to_string()));
            }
        }
    }
    lines.push(line);
    lines.into_iter().map(|l| l.trim_end().to_owned()).collect()
}

/// `client`: the room the layer can take. The whole message is always laid out; when it
/// does not fit with the answers under it, only Block is offered, above the text.
pub(super) fn layout(message: &str, can_remember: bool, client: (f64, f64), measure: &dyn Fn(&str) -> f64) -> Layout {
    let w = (client.0 - 2.0 * GAP).min(MAX_W).max(120.0);
    let inner = w - 2.0 * PAD;
    let wrapped = wrap(message, inner - 2.0, measure);
    let text_h = wrapped.len() as f64 * LINE_H;
    let remember_h = if can_remember { ROW_H + GAP } else { 0.0 };
    let full = PAD + text_h + GAP + remember_h + BUTTON_H + PAD;
    let fits = full <= client.1;
    let button_w = BUTTON_W.min((inner - GAP) / 2.0);
    let top = if fits { PAD } else { PAD + BUTTON_H + GAP };
    let lines = wrapped
        .into_iter()
        .enumerate()
        .map(|(i, t)| (t, Rect::new(PAD, top + i as f64 * LINE_H, inner, LINE_H)))
        .collect();
    let buttons_y = if fits { full - PAD - BUTTON_H } else { PAD };
    let block = Rect::new(w - PAD - button_w, buttons_y, button_w, BUTTON_H);
    Layout {
        size: (w, if fits { full } else { top + text_h + PAD }),
        lines,
        remember: (fits && can_remember).then(|| Rect::new(PAD, PAD + text_h + GAP, BUTTON_W.min(inner), ROW_H)),
        allow: fits.then(|| Rect::new(block.x - GAP - button_w, buttons_y, button_w, BUTTON_H)),
        block,
    }
}

#[derive(Clone)]
pub(super) struct Card {
    pub id: u64,
    pub layout: Layout,
    pub theme: Theme,
    pub selected: Target,
    pub remember: bool,
    pressed: Option<Target>,
    /// Set by the paint when the window is smaller than the layout.
    pub cut: Rc<Cell<bool>>,
}

impl Card {
    fn new(id: u64, layout: Layout, theme: Theme) -> Self {
        Self { id, layout, theme, selected: Target::Block, remember: false, pressed: None, cut: Rc::default() }
    }

    /// The controls on offer, in Tab order.
    fn targets(&self) -> Vec<(Target, Rect)> {
        let l = &self.layout;
        [(Target::Remember, l.remember), (Target::Allow, l.allow), (Target::Block, Some(l.block))]
            .into_iter()
            .filter_map(|(t, r)| Some((t, r?)))
            .collect()
    }

    pub(super) fn hit(&self, x: f64, y: f64) -> Option<Target> {
        self.targets().into_iter().find(|(_, r)| r.contains(x, y)).map(|(t, _)| t)
    }

    fn step(&mut self, forward: bool) -> Outcome {
        let targets = self.targets();
        let n = targets.len();
        let at = targets.iter().position(|(t, _)| *t == self.selected).unwrap_or(n - 1);
        self.selected = targets[(at + if forward { 1 } else { n - 1 }) % n].0;
        Outcome::Repaint
    }

    fn answer(&self, allow: bool) -> Outcome {
        // Never allowed while part of the question is off the window.
        if allow && (self.cut.get() || self.layout.allow.is_none()) {
            return Outcome::Nothing;
        }
        let remember = self.remember && self.layout.remember.is_some();
        Outcome::Answer { id: self.id, allow, remember }
    }

    fn activate(&mut self, target: Target) -> Outcome {
        match target {
            Target::Remember => {
                self.remember = !self.remember;
                Outcome::Repaint
            }
            Target::Allow => self.answer(true),
            Target::Block => self.answer(false),
        }
    }
}

impl Paint for Card {
    fn paint<S: Surface>(&self, s: &S, size: (f64, f64), _dirty: Rect) {
        let t = &self.theme;
        let l = &self.layout;
        self.cut.set(size.0 + 1.0 < l.size.0 || size.1 + 1.0 < l.size.1);
        let all = Rect::new(0.0, 0.0, size.0, size.1);
        s.fill_rect(all, t.menu_bg);
        s.round_rect(all, 0.0, t.menu_bg, Some(t.line_strong));
        for (line, r) in &l.lines {
            s.text(Font::Ui, line, *r, t.text, Align::Left);
        }
        for (target, r) in self.targets() {
            let selected = target == self.selected;
            if target == Target::Remember {
                if selected {
                    s.round_rect(r, 4.0, t.menu_hover, Some(t.accent));
                }
                let mark = Rect::new(r.x + 4.0, r.y + (r.h - 14.0) / 2.0, 14.0, 14.0);
                let fill = if self.remember { t.accent } else { t.menu_bg };
                s.round_rect(mark, 3.0, fill, Some(t.line_strong));
                let label = Rect::new(mark.x + 20.0, r.y, r.w - 24.0, r.h);
                s.text(Font::Ui, REMEMBER, label, t.text, Align::Left);
                continue;
            }
            let (fill, ink) = if selected { (t.accent, t.on_accent) } else { (t.menu_bg, t.text) };
            s.round_rect(r, 4.0, fill, Some(if selected { t.accent } else { t.line_strong }));
            let label = if target == Target::Allow { "Permitir" } else { "Bloquear" };
            s.text(Font::Bold, label, r, ink, Align::Center);
        }
    }
}

#[derive(Debug, PartialEq)]
pub(super) enum Outcome {
    Nothing,
    Repaint,
    Answer { id: u64, allow: bool, remember: bool },
    /// F6: the keyboard goes back to the window.
    Leave,
    CloseWindow,
}

#[derive(Debug, PartialEq)]
pub(super) enum Change {
    Keep,
    /// A new `open`: the guard starts over.
    Open,
    Repaint,
    Close,
}

/// What the client area looks like, for the layout.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Room {
    pub client: (f64, f64),
    pub scale: f64,
}

#[derive(Default)]
pub(super) struct Asking {
    pub card: Option<Card>,
    room: Option<Room>,
}

impl Asking {
    /// Follows the request of the active tab: hidden when there is none, without an
    /// answer, and opened again with Block selected if it comes back.
    pub(super) fn sync(&mut self, prompt: Option<&Prompt>, room: Room, theme: &Theme, measure: &dyn Fn(&str) -> f64) -> Change {
        let Some(prompt) = prompt else {
            self.room = None;
            return if self.card.take().is_some() { Change::Close } else { Change::Keep };
        };
        let same = self.card.as_ref().filter(|c| c.id == prompt.id);
        let placed = match same {
            Some(card) if self.room == Some(room) => card.layout.clone(),
            _ => layout(&prompt.message(), prompt.can_remember, room.client, measure),
        };
        self.room = Some(room);
        match self.card.as_mut() {
            Some(card) if card.id == prompt.id && card.layout == placed => {
                if card.theme == *theme {
                    Change::Keep
                } else {
                    card.theme = *theme;
                    Change::Repaint
                }
            }
            _ => {
                self.card = Some(Card::new(prompt.id, placed, *theme));
                Change::Open
            }
        }
    }

    /// Layer input. `prompt`: what the model is asking right now; input for any other
    /// request is discarded.
    pub(super) fn event(&mut self, prompt: Option<&Prompt>, event: Event) -> Outcome {
        let Some(card) = self.card.as_mut().filter(|c| prompt.is_some_and(|p| p.id == c.id)) else {
            return Outcome::Nothing;
        };
        match event {
            Event::Key { vk, shift, alt, .. } => match vk {
                0x09 => card.step(!shift),
                0x25 | 0x26 => card.step(false),
                0x27 | 0x28 => card.step(true),
                0x0D | 0x20 => card.activate(card.selected),
                0x73 if alt => Outcome::CloseWindow,
                0x75 => Outcome::Leave,
                _ => Outcome::Nothing,
            },
            Event::Down(Button::Left, x, y) => {
                card.pressed = card.hit(x, y);
                Outcome::Nothing
            }
            Event::Up(Button::Left, x, y) => match card.pressed.take() {
                Some(target) if card.hit(x, y) == Some(target) => {
                    card.selected = target;
                    match card.activate(target) {
                        Outcome::Nothing => Outcome::Repaint,
                        outcome => outcome,
                    }
                }
                _ => Outcome::Nothing,
            },
            // Refuses, and records nothing.
            Event::Dismissed(Reason::Esc) => Outcome::Answer { id: card.id, allow: false, remember: false },
            _ => Outcome::Nothing,
        }
    }
}

#[cfg(test)]
#[path = "ask_tests.rs"]
mod tests;
