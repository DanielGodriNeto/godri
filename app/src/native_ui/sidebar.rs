use super::canvas::{Canvas, Rect};
use super::theme::Theme;
use super::{ChromeState, HitTarget};

pub fn panel_width(state: &ChromeState) -> f64 {
    if state.active_panel.is_some() { 300.0 } else { 0.0 }
}

pub fn draw(c: &Canvas<'_>, rect: Rect, _state: &ChromeState, theme: &Theme) {
    c.fill_rect(rect, theme.bg2);
}

pub fn hit_test(_rect: Rect, _state: &ChromeState, _theme: &Theme, _x: f64, _y: f64) -> HitTarget {
    HitTarget::None
}
