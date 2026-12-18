//! Dependency-free geometry and drawing surface abstraction.

use crate::icons::{self, Icon};

pub type Color = u32;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub const fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(self) -> f64 {
        self.x + self.w
    }

    pub fn bottom(self) -> f64 {
        self.y + self.h
    }

    pub fn contains(self, px: f64, py: f64) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Font {
    Ui,
    Bold,
    Small,
    Hero,
}

/// Drawing backend used by the chrome renderer.
///
/// The app maps this onto Win32 GDI; the CLI maps it onto a counting surface
/// so layout and draw can run headless with no window.
pub trait Surface {
    fn fill_rect(&self, r: Rect, color: Color);
    fn round_rect(&self, r: Rect, radius: f64, fill: Color, stroke: Option<Color>);
    fn text(&self, font: Font, text: &str, r: Rect, color: Color, align: Align);
    fn line(&self, x0: f64, y0: f64, x1: f64, y1: f64, color: Color, width: f64);
    fn polyline(&self, pts: &[(f64, f64)], color: Color, width: f64);
    fn polygon(&self, pts: &[(f64, f64)], fill: Option<Color>, stroke: Option<(Color, f64)>);
    fn circle(&self, cx: f64, cy: f64, r: f64, fill: Option<Color>, stroke: Option<(Color, f64)>);
    fn arc(&self, rect: Rect, sx: f64, sy: f64, ex: f64, ey: f64, color: Color, width: f64);

    /// Restricts drawing to `r` for the duration of `f` when the backend supports it.
    fn with_clip<F: FnOnce()>(&self, _r: Rect, f: F) {
        f();
    }

    /// Draws a canonical vector icon inside `bounds`. The default flattens the
    /// icon path into polylines; backends may override with a raster mask.
    fn draw_icon(&self, icon: Icon, bounds: Rect, color: Color) {
        icons::draw_path(self, icon, bounds, color);
    }

    /// Approximate advance width of `text` in pixels.
    fn text_width(&self, _font: Font, text: &str) -> f64 {
        text.chars().count() as f64 * 7.4
    }
}
