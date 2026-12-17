//! Tiling: two to four tabs shown side by side inside the content area.
//! Pure layout and bookkeeping; `tabs.rs` decides which engine views to show.

use crate::engine::Bounds;

pub const MIN_TILES: usize = 2;
pub const MAX_TILES: usize = 4;
/// Space between two tiles, in logical pixels. The UI draws the draggable
/// dividers in this gap, so it is wide enough to grab.
pub const GAP: f64 = 6.0;
/// Smallest share of the area a column or row may take.
pub const MIN_FRACTION: f64 = 0.15;
/// How far the shares may stray from a sum of 1 before they are refused.
const SUM_SLACK: f64 = 0.01;

/// Columns and rows of the grid for `count` tiles: 2 and 3 are columns, 4 is 2x2.
/// Any other count is one cell.
pub fn grid(count: usize) -> (usize, usize) {
    match count {
        2 => (2, 1),
        3 => (3, 1),
        4 => (2, 2),
        _ => (1, 1),
    }
}

/// How the area is shared: one share per column (they add up to 1) and the
/// share of the top row when there are two rows.
#[derive(Clone, Debug, PartialEq)]
pub struct Split {
    pub cols: Vec<f64>,
    pub row: f64,
}

impl Split {
    /// Equal shares for `count` tiles.
    pub fn even(count: usize) -> Self {
        let (cols, _) = grid(count);
        Self { cols: vec![1.0 / cols as f64; cols], row: 0.5 }
    }

    /// Shares the UI sent, checked against `count`: the right number of finite
    /// columns, none under `MIN_FRACTION`, adding up to about 1 (then made
    /// exact), and a row share inside the same limits. `None` otherwise.
    pub fn checked(count: usize, cols: &[f64], row: f64) -> Option<Self> {
        let (want, _) = grid(count);
        let most = 1.0 - MIN_FRACTION * (want - 1) as f64;
        let sum: f64 = cols.iter().sum();
        let cols_ok = cols.len() == want && cols.iter().all(|c| c.is_finite() && (MIN_FRACTION..=most).contains(c)) && (sum - 1.0).abs() <= SUM_SLACK;
        let row_ok = row.is_finite() && (MIN_FRACTION..=1.0 - MIN_FRACTION).contains(&row);
        (cols_ok && row_ok).then(|| Self { cols: cols.iter().map(|c| c / sum).collect(), row })
    }
}

/// Where each of `count` tiles goes. Any count other than 2 to 4 returns the
/// whole area once. A split that does not fit `count` is treated as even.
pub fn layout(area: Bounds, count: usize, split: &Split) -> Vec<Bounds> {
    if !(MIN_TILES..=MAX_TILES).contains(&count) {
        return vec![area];
    }
    let (cols, rows) = grid(count);
    let even = Split::even(count);
    let split = if split.cols.len() == cols { split } else { &even };
    let avail_w = area.width - GAP * (cols - 1) as f64;
    let avail_h = area.height - GAP * (rows - 1) as f64;
    let heights = if rows == 2 { vec![avail_h * split.row, avail_h * (1.0 - split.row)] } else { vec![avail_h] };
    let mut left = Vec::with_capacity(cols);
    let mut x = area.x;
    for share in &split.cols {
        left.push(x);
        x += avail_w * share + GAP;
    }
    (0..count)
        .map(|i| {
            let (col, row) = (i % cols, i / cols);
            Bounds {
                x: left[col],
                y: area.y + heights[..row].iter().sum::<f64>() + GAP * row as f64,
                width: (avail_w * split.cols[col]).max(1.0),
                height: heights[row].max(0.0),
            }
        })
        .collect()
}

/// The tab ids tiled together, in screen order (left to right, top to bottom).
pub struct Tile {
    ids: Vec<u32>,
    split: Split,
}

impl Default for Tile {
    fn default() -> Self {
        Self { ids: Vec::new(), split: Split::even(0) }
    }
}

impl Tile {
    /// Replaces the set (shares go back to even). False (and no change) unless 2 to 4 distinct ids.
    pub fn set(&mut self, ids: &[u32]) -> bool {
        let distinct = ids.iter().enumerate().all(|(i, id)| !ids[..i].contains(id));
        if !(MIN_TILES..=MAX_TILES).contains(&ids.len()) || !distinct {
            return false;
        }
        self.ids = ids.to_vec();
        self.split = Split::even(ids.len());
        true
    }

    pub fn clear(&mut self) {
        self.ids.clear();
        self.split = Split::even(0);
    }

    pub fn contains(&self, id: u32) -> bool {
        self.ids.contains(&id)
    }

    /// Drops `id`; a set left with fewer than two tabs is dissolved.
    pub fn remove(&mut self, id: u32) {
        let before = self.ids.len();
        self.ids.retain(|x| *x != id);
        if self.ids.len() < MIN_TILES {
            return self.clear();
        }
        if self.ids.len() != before {
            self.split = Split::even(self.ids.len());
        }
    }

    pub fn ids(&self) -> &[u32] {
        &self.ids
    }

    #[cfg(test)]
    pub fn split(&self) -> &Split {
        &self.split
    }

    /// The shares to draw `count` visible tiles with: the stored ones while they
    /// fit that many tiles, even shares otherwise.
    pub fn split_for(&self, count: usize) -> Split {
        if self.split.cols.len() == grid(count).0 {
            self.split.clone()
        } else {
            Split::even(count)
        }
    }

    /// Replaces the shares when they are valid for this set. False (and no change) otherwise.
    pub fn set_split(&mut self, cols: &[f64], row: f64) -> bool {
        match Split::checked(self.ids.len(), cols, row) {
            Some(split) => {
                self.split = split;
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Bounds = Bounds { x: 10.0, y: 20.0, width: 206.0, height: 106.0 };

    #[test]
    fn two_tiles_are_columns_with_a_gap() {
        let l = layout(AREA, 2, &Split::even(2));
        assert_eq!(l.len(), 2);
        assert_eq!((l[0].x, l[0].width, l[0].height), (10.0, 100.0, 106.0));
        assert_eq!((l[1].x, l[1].width), (116.0, 100.0));
        assert_eq!(l[1].x + l[1].width, AREA.x + AREA.width);
    }

    #[test]
    fn four_tiles_make_a_grid_that_fills_the_area() {
        let l = layout(AREA, 4, &Split::even(4));
        assert_eq!((l[0].x, l[0].y), (10.0, 20.0));
        assert_eq!((l[1].x, l[1].y), (116.0, 20.0));
        assert_eq!((l[2].x, l[2].y), (10.0, 20.0 + 50.0 + 6.0));
        assert_eq!(l[3].y + l[3].height, AREA.y + AREA.height);
        assert_eq!(l[3].x + l[3].width, AREA.x + AREA.width);
    }

    #[test]
    fn three_tiles_are_equal_columns() {
        let l = layout(AREA, 3, &Split::even(3));
        assert!(l.iter().all(|b| (b.width - (206.0 - 12.0) / 3.0).abs() < 1e-9));
    }

    #[test]
    fn other_counts_give_the_whole_area() {
        assert_eq!(layout(AREA, 1, &Split::even(1)), vec![AREA]);
        assert_eq!(layout(AREA, 5, &Split::even(5)), vec![AREA]);
    }

    #[test]
    fn a_held_layout_keeps_zero_height() {
        let held = Bounds { height: 0.0, ..AREA };
        assert!(layout(held, 4, &Split::even(4)).iter().all(|b| b.height == 0.0));
    }

    #[test]
    fn a_set_needs_two_to_four_distinct_tabs() {
        let mut t = Tile::default();
        assert!(!t.set(&[1]));
        assert!(!t.set(&[1, 1]));
        assert!(!t.set(&[1, 2, 3, 4, 5]));
        assert!(t.ids().is_empty());
        assert!(t.set(&[3, 1]));
        assert_eq!(t.ids(), &[3, 1]);
        assert!(t.contains(1) && !t.contains(2));
    }

    #[test]
    fn losing_a_tab_below_two_dissolves_the_set() {
        let mut t = Tile::default();
        t.set(&[1, 2, 3]);
        t.remove(2);
        assert_eq!(t.ids(), &[1, 3]);
        t.remove(1);
        assert!(t.ids().is_empty());
    }

    #[test]
    fn uneven_columns_and_rows_move_the_tiles() {
        let split = Split { cols: vec![0.25, 0.75], row: 0.4 };
        let l = layout(AREA, 4, &split);
        assert_eq!((l[0].width, l[1].width), (50.0, 150.0));
        assert_eq!(l[1].x, 10.0 + 50.0 + 6.0);
        assert_eq!((l[0].height, l[2].height), (40.0, 60.0));
        assert_eq!(l[2].y, 20.0 + 40.0 + 6.0);
        assert_eq!(l[3].x + l[3].width, AREA.x + AREA.width);
    }

    #[test]
    fn a_split_for_another_count_falls_back_to_even() {
        let two = Split { cols: vec![0.3, 0.7], row: 0.5 };
        let l = layout(AREA, 3, &two);
        assert!(l.iter().all(|b| (b.width - 194.0 / 3.0).abs() < 1e-9));
    }

    #[test]
    fn shares_are_checked_before_use() {
        assert!(Split::checked(2, &[0.3, 0.7], 0.5).is_some());
        let fixed = Split::checked(3, &[0.2, 0.3, 0.5005], 0.5).unwrap();
        assert!((fixed.cols.iter().sum::<f64>() - 1.0).abs() < 1e-12);
        assert!(Split::checked(2, &[0.1, 0.9], 0.5).is_none());
        assert!(Split::checked(2, &[0.5, 0.6], 0.5).is_none());
        assert!(Split::checked(2, &[0.5], 0.5).is_none());
        assert!(Split::checked(2, &[f64::NAN, 0.5], 0.5).is_none());
        assert!(Split::checked(4, &[0.5, 0.5], 0.95).is_none());
        assert!(Split::checked(4, &[0.5, 0.5], f64::INFINITY).is_none());
    }

    #[test]
    fn visible_count_decides_whether_the_shares_still_fit() {
        let mut t = Tile::default();
        t.set(&[1, 2, 3, 4]);
        t.set_split(&[0.3, 0.7], 0.4);
        assert_eq!(t.split_for(4).row, 0.4);
        assert_eq!(t.split_for(2).cols, vec![0.3, 0.7]);
        assert_eq!(t.split_for(3), Split::even(3));
    }

    #[test]
    fn the_set_keeps_its_shares_until_it_changes() {
        let mut t = Tile::default();
        t.set(&[1, 2, 3]);
        assert!(t.set_split(&[0.2, 0.3, 0.5], 0.5));
        assert_eq!(t.split().cols, vec![0.2, 0.3, 0.5]);
        assert!(!t.set_split(&[0.5, 0.5], 0.5));
        assert_eq!(t.split().cols, vec![0.2, 0.3, 0.5]);
        t.remove(2);
        assert_eq!(t.split(), &Split::even(2));
        t.set(&[4, 5]);
        t.set_split(&[0.4, 0.6], 0.5);
        t.set(&[4, 5]);
        assert_eq!(t.split(), &Split::even(2));
    }
}
