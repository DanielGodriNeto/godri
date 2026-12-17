//! Shared pure UI state primitives; input/scroll live in `godri-chrome`.

pub use godri_chrome::{ScrollState, TextInput};

use super::canvas::Rect;

#[derive(Clone, Debug, PartialEq)]
pub struct HitBox<T> {
    pub rect: Rect,
    pub target: T,
}

pub fn hit_boxes<T: Clone>(boxes: &[HitBox<T>], x: f64, y: f64) -> Option<T> {
    boxes.iter().rev().find(|b| b.rect.contains(x, y)).map(|b| b.target.clone())
}
