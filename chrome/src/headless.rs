//! Headless surface and timing harness for each chrome operation.

use std::cell::Cell;
use std::hint::black_box;
use std::time::Instant;

use crate::state::ChromeState;
use crate::surface::{Align, Color, Font, Rect, Surface};
use crate::theme::Theme;
use crate::{tabbar, toolbar};

const WIDTH: f64 = 1280.0;

#[derive(Default)]
pub struct Headless {
    commands: Cell<u64>,
    checksum: Cell<u64>,
}

impl Headless {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn commands(&self) -> u64 {
        self.commands.get()
    }

    pub fn checksum(&self) -> u64 {
        self.checksum.get()
    }

    fn touch(&self, bits: u64) {
        self.commands.set(self.commands.get().saturating_add(1));
        let next = self.checksum.get().wrapping_mul(31).wrapping_add(bits);
        self.checksum.set(next);
    }

    fn rect_bits(r: Rect) -> u64 {
        r.x.to_bits() ^ r.y.to_bits().rotate_left(13) ^ r.w.to_bits().rotate_left(29) ^ r.h.to_bits().rotate_left(47)
    }

    fn points_bits(pts: &[(f64, f64)]) -> u64 {
        let mut bits = pts.len() as u64;
        for &(x, y) in pts {
            bits = bits.rotate_left(5) ^ x.to_bits() ^ y.to_bits().rotate_left(17);
        }
        bits
    }
}

impl Surface for Headless {
    fn fill_rect(&self, r: Rect, color: Color) {
        self.touch(Self::rect_bits(r) ^ (color as u64).rotate_left(23));
    }

    fn round_rect(&self, r: Rect, radius: f64, fill: Color, stroke: Option<Color>) {
        let stroke_bits = stroke.map(|c| (c as u64) << 1 ^ 1).unwrap_or(0);
        self.touch(Self::rect_bits(r) ^ radius.to_bits().rotate_left(7) ^ (fill as u64) ^ stroke_bits);
    }

    fn text(&self, font: Font, text: &str, r: Rect, color: Color, align: Align) {
        let font_bits = font as u64;
        let align_bits = align as u64;
        let text_bits = text.bytes().fold(text.len() as u64, |acc, b| acc.wrapping_mul(33).wrapping_add(b as u64));
        self.touch(Self::rect_bits(r) ^ font_bits ^ (align_bits << 8) ^ (color as u64).rotate_left(11) ^ text_bits);
    }

    fn line(&self, x0: f64, y0: f64, x1: f64, y1: f64, color: Color, width: f64) {
        let bits = x0.to_bits() ^ y0.to_bits().rotate_left(9) ^ x1.to_bits().rotate_left(21)
            ^ y1.to_bits().rotate_left(37) ^ (color as u64).rotate_left(5) ^ width.to_bits();
        self.touch(bits);
    }

    fn polyline(&self, pts: &[(f64, f64)], color: Color, width: f64) {
        self.touch(Self::points_bits(pts) ^ (color as u64).rotate_left(19) ^ width.to_bits());
    }

    fn polygon(&self, pts: &[(f64, f64)], fill: Option<Color>, stroke: Option<(Color, f64)>) {
        let fill_bits = fill.map(|c| (c as u64) << 3).unwrap_or(0);
        let stroke_bits = stroke.map(|(c, w)| ((c as u64) << 1) ^ w.to_bits()).unwrap_or(0);
        self.touch(Self::points_bits(pts) ^ fill_bits ^ stroke_bits);
    }

    fn circle(&self, cx: f64, cy: f64, r: f64, fill: Option<Color>, stroke: Option<(Color, f64)>) {
        let fill_bits = fill.map(|c| (c as u64) << 3).unwrap_or(0);
        let stroke_bits = stroke.map(|(c, w)| ((c as u64) << 1) ^ w.to_bits()).unwrap_or(0);
        self.touch(cx.to_bits() ^ cy.to_bits().rotate_left(13) ^ r.to_bits().rotate_left(27) ^ fill_bits ^ stroke_bits);
    }

    fn arc(&self, rect: Rect, sx: f64, sy: f64, ex: f64, ey: f64, color: Color, width: f64) {
        let bits = Self::rect_bits(rect) ^ sx.to_bits().rotate_left(3) ^ sy.to_bits().rotate_left(11)
            ^ ex.to_bits().rotate_left(23) ^ ey.to_bits().rotate_left(31) ^ (color as u64) ^ width.to_bits();
        self.touch(bits);
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Metric {
    pub name: &'static str,
    pub ops: u64,
    pub total_ns: u128,
    pub commands: u64,
    pub checksum: u64,
}

impl Metric {
    pub fn per_op_ns(&self) -> f64 {
        if self.ops == 0 {
            0.0
        } else {
            self.total_ns as f64 / self.ops as f64
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Report {
    pub tabs: usize,
    pub iters: usize,
    pub layout: Metric,
    pub draw: Metric,
    pub open: Metric,
    pub switch: Metric,
    pub close: Metric,
}

impl Report {
    pub fn metrics(&self) -> [Metric; 5] {
        [self.layout, self.draw, self.open, self.switch, self.close]
    }
}

fn bars(theme: &Theme) -> (Rect, Rect) {
    let tb = Rect::new(0.0, 0.0, WIDTH, theme.tabbar_h());
    let nav = Rect::new(0.0, tb.bottom(), WIDTH, theme.toolbar_h());
    (tb, nav)
}

fn render(state: &ChromeState, theme: &Theme, surface: &Headless) {
    let (tb, nav) = bars(theme);
    tabbar::draw(surface, tb, state, theme);
    toolbar::draw(surface, nav, state, theme);
}

fn seeded(tabs: usize) -> ChromeState {
    let mut state = ChromeState::default();
    for i in 0..tabs {
        state.open_tab(&format!("Tab {i}"));
    }
    state
}

pub fn run(tabs: usize, iters: usize) -> Report {
    let tabs = tabs.max(1);
    let iters = iters.max(1);
    let theme = Theme::vivaldi_dark();
    let (tb, nav) = bars(&theme);
    let state = seeded(tabs);

    // Layout only.
    let start = Instant::now();
    let mut checksum = 0u64;
    for _ in 0..iters {
        let tab_layout = tabbar::layout(tb, &state, &theme);
        let nav_layout = toolbar::layout(nav, &state, &theme);
        checksum ^= (tab_layout.normal.len() + tab_layout.pinned.len() + tab_layout.stack_lines.len()) as u64;
        checksum = checksum.rotate_left(1) ^ nav_layout.omni.w.to_bits() ^ nav_layout.back.x.to_bits();
        black_box((&tab_layout, &nav_layout));
    }
    let layout_ns = start.elapsed().as_nanos();
    let layout = Metric { name: "layout", ops: iters as u64, total_ns: layout_ns, commands: 0, checksum };

    // Draw only, through the headless surface.
    let surface = Headless::new();
    let start = Instant::now();
    for _ in 0..iters {
        render(&state, &theme, &surface);
    }
    let draw_ns = start.elapsed().as_nanos();
    black_box(surface.checksum());
    let draw = Metric {
        name: "draw",
        ops: iters as u64,
        total_ns: draw_ns,
        commands: surface.commands(),
        checksum: surface.checksum(),
    };

    // Open N tabs (state mutation + render).
    let titles: Vec<String> = (0..tabs).map(|i| format!("Tab {i}")).collect();
    let mut state = ChromeState::default();
    let surface = Headless::new();
    let start = Instant::now();
    for title in &titles {
        black_box(state.open_tab(title));
        render(&state, &theme, &surface);
    }
    let open_ns = start.elapsed().as_nanos();
    black_box(surface.checksum());
    let open = Metric {
        name: "open",
        ops: tabs as u64,
        total_ns: open_ns,
        commands: surface.commands(),
        checksum: surface.checksum() ^ state.snap.tabs.len() as u64,
    };

    // Switch across N tabs (state mutation + render).
    let mut state = seeded(tabs);
    let ids: Vec<u32> = state.snap.tabs.iter().map(|t| t.id).collect();
    let surface = Headless::new();
    let start = Instant::now();
    let mut switched = 0u64;
    for &id in &ids {
        if state.switch_tab(id) {
            switched += 1;
        }
        render(&state, &theme, &surface);
    }
    let switch_ns = start.elapsed().as_nanos();
    black_box(surface.checksum());
    let switch = Metric {
        name: "switch",
        ops: switched,
        total_ns: switch_ns,
        commands: surface.commands(),
        checksum: surface.checksum() ^ switched,
    };

    // Close N tabs (state mutation + render).
    let mut state = seeded(tabs);
    let ids: Vec<u32> = state.snap.tabs.iter().map(|t| t.id).collect();
    let surface = Headless::new();
    let start = Instant::now();
    let mut closed = 0u64;
    for &id in &ids {
        if state.close_tab(id) {
            closed += 1;
        }
        render(&state, &theme, &surface);
    }
    let close_ns = start.elapsed().as_nanos();
    black_box(surface.checksum());
    let close = Metric {
        name: "close",
        ops: closed,
        total_ns: close_ns,
        commands: surface.commands(),
        checksum: surface.checksum() ^ state.snap.tabs.len() as u64,
    };

    Report { tabs, iters, layout, draw, open, switch, close }
}
