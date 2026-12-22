//! Koi lake for the native start page: pure simulation plus ASCII density rasterizer.
//! No drawing here. `cells` returns one glyph per covered grid cell (body or spot), the
//! caller paints them with a monospace font. Positions use "cell widths" on both axes;
//! `ASPECT` (cell height / cell width) stretches y when rasterizing.

const SEG: usize = 18;
const STEP: f64 = 1.7;
const ASPECT: f64 = 2.1;
const RAMP: &[u8; 10] = b" .:-=+*#%@";
const RADII: [f64; SEG] =
    [1.6, 2.4, 2.9, 3.0, 2.8, 2.5, 2.1, 1.7, 1.4, 1.15, 0.95, 0.8, 0.65, 0.55, 0.45, 0.4, 0.3, 0.25];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cell {
    pub col: u16,
    pub row: u16,
    pub ch: u8,
    pub spot: bool,
}

struct Fish {
    s: f64,
    a: f64,
    turn: f64,
    rate: f64,
    v: f64,
    spots: f64,
    pts: [(f64, f64); SEG],
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) as f64) / (1u64 << 31) as f64
    }
    fn range(&mut self, a: f64, b: f64) -> f64 {
        a + self.next() * (b - a)
    }
}

pub struct Koi {
    cols: usize,
    rows: usize,
    rng: Rng,
    fish: Vec<Fish>,
    cache: Vec<Cell>,
}

impl Default for Koi {
    fn default() -> Self {
        Self { cols: 0, rows: 0, rng: Rng(0x9e3779b97f4a7c15), fish: Vec::new(), cache: Vec::new() }
    }
}

impl Koi {
    pub fn size(&self) -> (usize, usize) {
        (self.cols, self.rows)
    }

    pub fn fish_count(&self) -> usize {
        self.fish.len()
    }

    /// Re-seeds the lake when the grid changes. Returns true if it changed.
    pub fn resize(&mut self, cols: usize, rows: usize) -> bool {
        let (cols, rows) = (cols.max(8), rows.max(8));
        if (cols, rows) == (self.cols, self.rows) {
            return false;
        }
        self.cols = cols;
        self.rows = rows;
        let n = ((cols * rows) as f64 / 2400.0).round().clamp(4.0, 11.0) as usize;
        self.fish = (0..n).map(|_| self.make_fish()).collect();
        self.cache = self.rasterize();
        true
    }

    fn make_fish(&mut self) -> Fish {
        let h = self.rows as f64 * ASPECT;
        let (x, y) = (self.rng.range(0.0, self.cols as f64), self.rng.range(0.0, h));
        let a = self.rng.range(0.0, std::f64::consts::TAU);
        let s = self.rng.range(0.75, 1.15);
        let mut pts = [(0.0, 0.0); SEG];
        for (i, p) in pts.iter_mut().enumerate() {
            *p = (x - a.cos() * i as f64 * STEP * s, y - a.sin() * i as f64 * STEP * s);
        }
        Fish {
            s,
            a,
            turn: self.rng.range(0.0, 6.28),
            rate: self.rng.range(0.25, 0.55),
            v: self.rng.range(3.0, 5.5),
            spots: self.rng.range(0.0, 6.28),
            pts,
        }
    }

    pub fn step(&mut self, dt: f64) {
        let dt = dt.clamp(0.0, 0.1);
        let (cols, h) = (self.cols as f64, self.rows as f64 * ASPECT);
        for i in 0..self.fish.len() {
            let jitter = self.rng.range(-0.4, 0.4);
            let f = &mut self.fish[i];
            f.turn += dt * f.rate;
            f.a += f.turn.sin() * dt * 0.9;
            let head = f.pts[0];
            let nx = head.0 + f.a.cos() * f.v * dt;
            let ny = head.1 + f.a.sin() * f.v * dt;
            f.pts[0] = (nx, ny);
            if nx < -6.0 || nx > cols + 6.0 || ny < -6.0 || ny > h + 6.0 {
                f.a = (h / 2.0 - ny).atan2(cols / 2.0 - nx) + jitter;
            }
            for j in 1..SEG {
                let (dx, dy) = (f.pts[j - 1].0 - f.pts[j].0, f.pts[j - 1].1 - f.pts[j].1);
                let d = dx.hypot(dy).max(1e-9);
                let e = (d - STEP * f.s) / d;
                f.pts[j].0 += dx * e;
                f.pts[j].1 += dy * e;
            }
        }
        self.cache = self.rasterize();
    }

    /// Rasterizes bodies then spots; a spot cell replaces the body glyph on the same cell.
    /// Glyph cells of the current frame (rasterized once per `step`/`resize`).
    pub fn cells(&self) -> &[Cell] {
        &self.cache
    }

    fn rasterize(&self) -> Vec<Cell> {
        let (cols, rows) = (self.cols, self.rows);
        let mut body = vec![0.0f64; cols * rows];
        let mut spot = vec![0.0f64; cols * rows];
        for f in &self.fish {
            for i in (0..SEG).rev() {
                let spotted = i > 1 && i < 14 && (i as f64 * 0.8 + f.spots).sin() > 0.15;
                let grid = if spotted { &mut spot } else { &mut body };
                let r = RADII[i] * f.s;
                let (px, py) = (f.pts[i].0, f.pts[i].1 / ASPECT);
                let ry = r / ASPECT;
                let (c0, c1) = ((px - r - 1.0).floor().max(0.0) as usize, (px + r + 1.0).ceil().max(0.0) as usize);
                let (r0, r1) = ((py - ry - 1.0).floor().max(0.0) as usize, (py + ry + 1.0).ceil().max(0.0) as usize);
                for row in r0..=r1.min(rows.saturating_sub(1)) {
                    for col in c0..=c1.min(cols.saturating_sub(1)) {
                        let (dx, dy) = (col as f64 + 0.5 - px, (row as f64 + 0.5 - py) * ASPECT);
                        let cov = (r - dx.hypot(dy) + 0.5).clamp(0.0, 1.0);
                        let g = &mut grid[row * cols + col];
                        if cov > *g {
                            *g = cov;
                        }
                    }
                }
            }
        }
        let mut out = Vec::new();
        for row in 0..rows {
            for col in 0..cols {
                let (b, s) = (body[row * cols + col], spot[row * cols + col]);
                let (a, is_spot) = if s >= 40.0 / 255.0 { (s, true) } else { (b, false) };
                if a < 40.0 / 255.0 {
                    continue;
                }
                let idx = (3.0 + (a * 6.99).floor()).min(9.0) as usize;
                out.push(Cell { col: col as u16, row: row as u16, ch: RAMP[idx], spot: is_spot });
            }
        }
        out
    }
}

/// True when the koi should advance: the start page is on screen, the window is shown,
/// not minimized, and the lake area has cells. Menus and focus do not pause it.
pub fn koi_should_run(is_home: bool, window_visible: bool, minimized: bool, cols: usize, rows: usize) -> bool {
    is_home && window_visible && !minimized && cols > 0 && rows > 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn koi_runs_on_visible_start_page_with_area() {
        assert!(koi_should_run(true, true, false, 120, 40));
    }

    #[test]
    fn koi_pauses_when_hidden_minimized_or_not_on_start_page() {
        assert!(!koi_should_run(true, false, false, 120, 40), "hidden window");
        assert!(!koi_should_run(true, true, true, 120, 40), "minimized window");
        assert!(!koi_should_run(false, true, false, 120, 40), "other page");
    }

    #[test]
    fn koi_pauses_on_zero_width_or_height_without_panic() {
        assert!(!koi_should_run(true, true, false, 0, 40));
        assert!(!koi_should_run(true, true, false, 120, 0));
        let mut k = Koi::default();
        k.resize(0, 40);
        k.resize(120, 0);
        k.step(1.0 / 30.0);
    }

    #[test]
    fn menu_and_lost_focus_are_not_pause_reasons() {
        // The rule takes no menu or focus input: an open menu or a lost focus leaves the koi running.
        assert!(koi_should_run(true, true, false, 120, 40));
    }

    fn lake() -> Koi {
        let mut k = Koi::default();
        k.resize(120, 40);
        k
    }

    #[test]
    fn resize_seeds_between_4_and_11_fish_and_ignores_same_size() {
        let mut k = lake();
        assert!((4..=11).contains(&k.fish_count()));
        assert!(!k.resize(120, 40));
        assert!(k.resize(200, 60));
        assert_eq!(k.size(), (200, 60));
    }

    #[test]
    fn tiny_grid_is_clamped() {
        let mut k = Koi::default();
        k.resize(1, 1);
        assert_eq!(k.size(), (8, 8));
    }

    #[test]
    fn cells_stay_in_grid_and_use_ramp_glyphs() {
        let k = lake();
        let cells = k.cells();
        assert!(!cells.is_empty());
        for c in cells {
            assert!((c.col as usize) < 120 && (c.row as usize) < 40);
            assert!(RAMP[3..].contains(&c.ch), "glyph {}", c.ch as char);
        }
    }

    #[test]
    fn fish_move_and_stay_near_the_lake() {
        let mut k = lake();
        let before = k.fish[0].pts[0];
        for _ in 0..300 {
            k.step(1.0 / 30.0);
        }
        assert_ne!(before, k.fish[0].pts[0]);
        for f in &k.fish {
            let (x, y) = f.pts[0];
            assert!(x > -40.0 && x < 160.0 && y > -40.0 && y < 40.0 * ASPECT + 40.0, "({x},{y})");
        }
    }

    #[test]
    fn body_keeps_segment_spacing() {
        let mut k = lake();
        for _ in 0..60 {
            k.step(1.0 / 30.0);
        }
        let f = &k.fish[0];
        let d = (f.pts[0].0 - f.pts[1].0).hypot(f.pts[0].1 - f.pts[1].1);
        assert!((d - STEP * f.s).abs() < 0.5, "d={d}");
    }

    #[test]
    fn simulation_is_deterministic() {
        let (mut a, mut b) = (lake(), lake());
        for _ in 0..30 {
            a.step(0.033);
            b.step(0.033);
        }
        assert_eq!(a.cells(), b.cells());
    }

    #[test]
    fn some_cells_are_spots() {
        assert!(lake().cells().iter().any(|c| c.spot));
    }
}
