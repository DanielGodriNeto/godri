//! Resolution-independent vector icons defined in the canonical 24x24 grid
//! (`icons/icons.txt`, 2-unit padding, 1.6-unit round strokes) and rasterized
//! into anti-aliased alpha masks at the exact physical pixel size.

use windows::Win32::Foundation::COLORREF;

use super::canvas::{Canvas, Rect};
use super::PanelKind;

include!(concat!(env!("OUT_DIR"), "/icon_paths.rs"));

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    Back,
    Forward,
    Reload,
    Close,
    Plus,
    Minus,
    Shield,
    Settings,
    Bookmark,
    History,
    Download,
    Note,
    Reading,
    Feed,
    Ai,
    Tile,
    Search,
    Cloud,
    Layers,
    Sound,
    Muted,
    GroupNote,
    Minimize,
    Maximize,
    Restore,
    ChevronDown,
    ChevronRight,
    Globe,
}

impl Icon {
    pub const ALL: &'static [Icon] = &[
        Icon::Back,
        Icon::Forward,
        Icon::Reload,
        Icon::Close,
        Icon::Plus,
        Icon::Minus,
        Icon::Shield,
        Icon::Settings,
        Icon::Bookmark,
        Icon::History,
        Icon::Download,
        Icon::Note,
        Icon::Reading,
        Icon::Feed,
        Icon::Ai,
        Icon::Tile,
        Icon::Search,
        Icon::Cloud,
        Icon::Layers,
        Icon::Sound,
        Icon::Muted,
        Icon::GroupNote,
        Icon::Minimize,
        Icon::Maximize,
        Icon::Restore,
        Icon::ChevronDown,
        Icon::ChevronRight,
        Icon::Globe,
    ];

    pub fn from_panel(kind: PanelKind) -> Self {
        match kind {
            PanelKind::Bookmarks => Icon::Bookmark,
            PanelKind::History => Icon::History,
            PanelKind::Downloads => Icon::Download,
            PanelKind::Notes => Icon::Note,
            PanelKind::Reading => Icon::Reading,
            PanelKind::Feeds => Icon::Feed,
            PanelKind::Ai => Icon::Ai,
            PanelKind::Settings => Icon::Settings,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Icon::Back => "back",
            Icon::Forward => "forward",
            Icon::Reload => "reload",
            Icon::Close => "close",
            Icon::Plus => "plus",
            Icon::Minus => "minus",
            Icon::Shield => "shield",
            Icon::Settings => "settings",
            Icon::Bookmark => "bookmark",
            Icon::History => "history",
            Icon::Download => "download",
            Icon::Note => "note",
            Icon::Reading => "reading",
            Icon::Feed => "rss",
            Icon::Ai => "sparkle",
            Icon::Tile => "grid",
            Icon::Search => "search",
            Icon::Cloud => "cloud",
            Icon::Layers => "layers",
            Icon::Sound => "sound",
            Icon::Muted => "muted",
            Icon::GroupNote => "groupNote",
            Icon::Minimize => "winMin",
            Icon::Maximize => "winMax",
            Icon::Restore => "winRestore",
            Icon::ChevronDown => "chevD",
            Icon::ChevronRight => "chevR",
            Icon::Globe => "globe",
        }
    }

    pub fn path(self) -> &'static str {
        let name = self.name();
        ICON_PATHS
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, p)| *p)
            .unwrap_or("M12 4L12 20M4 12L20 12")
    }
}

/// Draws a vector icon centered in `bounds`, anti-aliased at the physical pixel grid.
pub fn draw(c: &Canvas<'_>, icon: Icon, bounds: Rect, color: COLORREF) {
    c.draw_icon(icon, bounds, color);
}

struct PathReader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> PathReader<'a> {
    fn skip(&mut self) {
        while self.pos < self.bytes.len() {
            match self.bytes[self.pos] {
                b' ' | b',' | b'\n' | b'\r' | b'\t' => self.pos += 1,
                _ => break,
            }
        }
    }

    fn command(&mut self) -> Option<u8> {
        self.skip();
        let b = *self.bytes.get(self.pos)?;
        if b.is_ascii_alphabetic() {
            self.pos += 1;
            Some(b)
        } else {
            None
        }
    }

    fn number(&mut self) -> Option<f64> {
        self.skip();
        let start = self.pos;
        if matches!(self.bytes.get(self.pos), Some(b'+') | Some(b'-')) {
            self.pos += 1;
        }
        let mut dot = false;
        while let Some(&b) = self.bytes.get(self.pos) {
            if b.is_ascii_digit() {
                self.pos += 1;
            } else if b == b'.' && !dot {
                dot = true;
                self.pos += 1;
            } else {
                break;
            }
        }
        if self.pos == start || (self.pos == start + 1 && !self.bytes[start].is_ascii_digit()) {
            return None;
        }
        std::str::from_utf8(&self.bytes[start..self.pos]).ok()?.parse().ok()
    }
}

fn quad(points: &mut Vec<(f64, f64)>, p0: (f64, f64), p1: (f64, f64), p2: (f64, f64)) {
    let steps = 10;
    for i in 1..=steps {
        let t = i as f64 / steps as f64;
        let u = 1.0 - t;
        let x = u * u * p0.0 + 2.0 * u * t * p1.0 + t * t * p2.0;
        let y = u * u * p0.1 + 2.0 * u * t * p1.1 + t * t * p2.1;
        points.push((x, y));
    }
}

fn cubic(points: &mut Vec<(f64, f64)>, p0: (f64, f64), p1: (f64, f64), p2: (f64, f64), p3: (f64, f64)) {
    let steps = 12;
    for i in 1..=steps {
        let t = i as f64 / steps as f64;
        let u = 1.0 - t;
        let x = u * u * u * p0.0 + 3.0 * u * u * t * p1.0 + 3.0 * u * t * t * p2.0 + t * t * t * p3.0;
        let y = u * u * u * p0.1 + 3.0 * u * u * t * p1.1 + 3.0 * u * t * t * p2.1 + t * t * t * p3.1;
        points.push((x, y));
    }
}

/// Flattens the canonical path grammar (M, L, C, Q, Z) into line segments in grid units.
fn flatten(path: &str) -> Vec<(f64, f64, f64, f64)> {
    let mut segments = Vec::new();
    let mut reader = PathReader { bytes: path.as_bytes(), pos: 0 };
    let mut cur = (0.0_f64, 0.0_f64);
    let mut start = (0.0_f64, 0.0_f64);
    let mut cmd: Option<u8> = None;
    while reader.pos < reader.bytes.len() {
        if let Some(c) = reader.command() {
            cmd = Some(c);
            if c == b'Z' || c == b'z' {
                segments.push((cur.0, cur.1, start.0, start.1));
                cur = start;
                cmd = None;
                continue;
            }
        }
        let Some(c) = cmd else {
            if reader.pos >= reader.bytes.len() {
                break;
            }
            panic!("icon path: unexpected data at byte {} in `{path}`", reader.pos);
        };
        match c {
            b'M' | b'm' => {
                let (Some(x), Some(y)) = (reader.number(), reader.number()) else { break };
                cur = if c == b'm' { (cur.0 + x, cur.1 + y) } else { (x, y) };
                start = cur;
                cmd = Some(if c == b'm' { b'l' } else { b'L' });
            }
            b'L' | b'l' => {
                let (Some(x), Some(y)) = (reader.number(), reader.number()) else { break };
                let next = if c == b'l' { (cur.0 + x, cur.1 + y) } else { (x, y) };
                segments.push((cur.0, cur.1, next.0, next.1));
                cur = next;
            }
            b'Q' | b'q' => {
                let (Some(cx), Some(cy), Some(x), Some(y)) =
                    (reader.number(), reader.number(), reader.number(), reader.number())
                else {
                    break;
                };
                let ctrl = if c == b'q' { (cur.0 + cx, cur.1 + cy) } else { (cx, cy) };
                let end = if c == b'q' { (cur.0 + x, cur.1 + y) } else { (x, y) };
                let mut pts = vec![cur];
                quad(&mut pts, cur, ctrl, end);
                for w in pts.windows(2) {
                    segments.push((w[0].0, w[0].1, w[1].0, w[1].1));
                }
                cur = end;
            }
            b'C' | b'c' => {
                let (Some(c1x), Some(c1y), Some(c2x), Some(c2y), Some(x), Some(y)) = (
                    reader.number(),
                    reader.number(),
                    reader.number(),
                    reader.number(),
                    reader.number(),
                    reader.number(),
                ) else {
                    break;
                };
                let rel = |px: f64, py: f64| if c == b'c' { (cur.0 + px, cur.1 + py) } else { (px, py) };
                let (c1, c2, end) = (rel(c1x, c1y), rel(c2x, c2y), rel(x, y));
                let mut pts = vec![cur];
                cubic(&mut pts, cur, c1, c2, end);
                for w in pts.windows(2) {
                    segments.push((w[0].0, w[0].1, w[1].0, w[1].1));
                }
                cur = end;
            }
            b'Z' | b'z' => unreachable!("handled above"),
            other => panic!("icon path: unsupported command `{}` in `{path}`", other as char),
        }
    }
    segments
}

/// Per-pixel anti-aliased stroke coverage for `icon` at a `w x h` physical bitmap.
pub fn coverage(icon: Icon, w: i32, h: i32, sw_px: f64) -> Vec<u8> {
    let mut out = vec![0u8; (w.max(0) * h.max(0)) as usize];
    if w <= 0 || h <= 0 {
        return out;
    }
    let side = w.min(h) as f64;
    let ox = (w as f64 - side) * 0.5;
    let oy = (h as f64 - side) * 0.5;
    let scale = side / 24.0;
    let half = (sw_px * 0.5).max(0.5);
    let segs: Vec<(f64, f64, f64, f64)> = flatten(icon.path())
        .into_iter()
        .map(|(x1, y1, x2, y2)| {
            (ox + x1 * scale, oy + y1 * scale, ox + x2 * scale, oy + y2 * scale)
        })
        .collect();
    if segs.is_empty() {
        return out;
    }
    for y in 0..h {
        let py = y as f64 + 0.5;
        for x in 0..w {
            let px = x as f64 + 0.5;
            let mut best = f64::MAX;
            for &(x1, y1, x2, y2) in &segs {
                let dx = x2 - x1;
                let dy = y2 - y1;
                let len2 = dx * dx + dy * dy;
                let t = if len2 > 1e-9 {
                    (((px - x1) * dx + (py - y1) * dy) / len2).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let cx = x1 + t * dx;
                let cy = y1 + t * dy;
                let d2 = (px - cx) * (px - cx) + (py - cy) * (py - cy);
                if d2 < best {
                    best = d2;
                }
            }
            let d = best.sqrt();
            let a = (half + 0.5 - d).clamp(0.0, 1.0);
            if a > 0.0 {
                out[(y * w + x) as usize] = (a * 255.0).round() as u8;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_has_a_canonical_path() {
        for &icon in Icon::ALL {
            assert!(!icon.path().is_empty(), "missing path for {}", icon.name());
            assert!(ICON_PATHS.iter().any(|(name, _)| *name == icon.name()));
        }
    }

    #[test]
    fn icon_names_exist_in_canonical_table() {
        for &icon in Icon::ALL {
            assert!(ICON_PATHS.iter().any(|(name, _)| *name == icon.name()), "{}", icon.name());
        }
    }

    #[test]
    fn panel_kinds_all_map_to_vector_icons() {
        for &kind in PanelKind::ALL {
            let _ = Icon::from_panel(kind);
        }
    }

    #[test]
    fn coverage_is_non_empty_and_bounded() {
        let mask = coverage(Icon::Close, 24, 24, 1.6);
        assert_eq!(mask.len(), 24 * 24);
        assert!(mask.iter().any(|&a| a > 0));
    }

    #[test]
    fn canonical_table_uses_only_supported_commands_and_parses() {
        for (name, path) in ICON_PATHS {
            for c in path.bytes().filter(|b| b.is_ascii_alphabetic()) {
                assert!(
                    matches!(c, b'M' | b'm' | b'L' | b'l' | b'C' | b'c' | b'Q' | b'q' | b'Z' | b'z'),
                    "{name}: unsupported command `{}`",
                    c as char
                );
            }
            assert!(!flatten(path).is_empty(), "{name}: path produced no segments");
        }
    }

    #[test]
    #[should_panic(expected = "unsupported command")]
    fn unsupported_command_fails_loudly() {
        let _ = flatten("M0 0A10 10 0 0 1 5 5");
    }

    #[test]
    fn relative_commands_are_relative_to_current_point() {
        let absolute = flatten("M10 10L15 12");
        let relative = flatten("M10 10l5 2");
        assert_eq!(relative.len(), 1);
        assert_eq!(relative[0], (10.0, 10.0, 15.0, 12.0));
        assert_eq!(absolute, relative);
    }
}
