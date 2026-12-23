//! Resolution-independent vector icons defined in the canonical 24x24 grid
//! (`icons/icons.txt`, 2-unit padding, 2-unit strokes).

use crate::state::PanelKind;
use crate::surface::{Color, Rect, Surface};

include!(concat!(env!("OUT_DIR"), "/icon_paths.rs"));

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    Back,
    Forward,
    Reload,
    Close,
    Home,
    Star,
    Lock,
    Shield,
    Info,
    Menu,
    Dots,
    Plus,
    Minus,
    Puzzle,
    Phone,
    Search,
    Bookmark,
    Download,
    History,
    Feed,
    Ai,
    Note,
    Reading,
    Window,
    Memory,
    Sliders,
    Panel,
    ChevronDown,
    ChevronRight,
    ChevronLeft,
    Check,
    Trash,
    Folder,
    Pin,
    Moon,
    Swap,
    External,
    Edit,
    Layers,
    Globe,
    Cloud,
    Clock,
    Grid,
    Warn,
    Keyboard,
    Cmd,
    Paint,
    Bolt,
    Tabs,
    Layout,
    Zoom,
    Copy,
    Undo,
    File,
    Sound,
    Muted,
    Camera,
    Reader,
    Minimize,
    Maximize,
    Restore,
    WinClose,
    Godri,
    Print,
    TextSmaller,
    TextLarger,
    Thermo,
    Settings,
    GroupNote,
    Tile,
}

impl Icon {
    pub const ALL: &'static [Icon] = &[
        Icon::Back,
        Icon::Forward,
        Icon::Reload,
        Icon::Close,
        Icon::Home,
        Icon::Star,
        Icon::Lock,
        Icon::Shield,
        Icon::Info,
        Icon::Menu,
        Icon::Dots,
        Icon::Plus,
        Icon::Minus,
        Icon::Puzzle,
        Icon::Phone,
        Icon::Search,
        Icon::Bookmark,
        Icon::Download,
        Icon::History,
        Icon::Feed,
        Icon::Ai,
        Icon::Note,
        Icon::Reading,
        Icon::Window,
        Icon::Memory,
        Icon::Sliders,
        Icon::Panel,
        Icon::ChevronDown,
        Icon::ChevronRight,
        Icon::ChevronLeft,
        Icon::Check,
        Icon::Trash,
        Icon::Folder,
        Icon::Pin,
        Icon::Moon,
        Icon::Swap,
        Icon::External,
        Icon::Edit,
        Icon::Layers,
        Icon::Globe,
        Icon::Cloud,
        Icon::Clock,
        Icon::Grid,
        Icon::Warn,
        Icon::Keyboard,
        Icon::Cmd,
        Icon::Paint,
        Icon::Bolt,
        Icon::Tabs,
        Icon::Layout,
        Icon::Zoom,
        Icon::Copy,
        Icon::Undo,
        Icon::File,
        Icon::Sound,
        Icon::Muted,
        Icon::Camera,
        Icon::Reader,
        Icon::Minimize,
        Icon::Maximize,
        Icon::Restore,
        Icon::WinClose,
        Icon::Godri,
        Icon::Print,
        Icon::TextSmaller,
        Icon::TextLarger,
        Icon::Thermo,
        Icon::Settings,
        Icon::GroupNote,
        Icon::Tile,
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
            Icon::Home => "home",
            Icon::Star => "star",
            Icon::Lock => "lock",
            Icon::Shield => "shield",
            Icon::Info => "info",
            Icon::Menu => "menu",
            Icon::Dots => "dots",
            Icon::Plus => "plus",
            Icon::Minus => "minus",
            Icon::Puzzle => "puzzle",
            Icon::Phone => "phone",
            Icon::Search => "search",
            Icon::Bookmark => "bookmark",
            Icon::Download => "download",
            Icon::History => "history",
            Icon::Feed => "rss",
            Icon::Ai => "sparkle",
            Icon::Note => "note",
            Icon::Reading => "reading",
            Icon::Window => "window",
            Icon::Memory => "memory",
            Icon::Sliders => "sliders",
            Icon::Panel => "panel",
            Icon::ChevronDown => "chevD",
            Icon::ChevronRight => "chevR",
            Icon::ChevronLeft => "chevL",
            Icon::Check => "check",
            Icon::Trash => "trash",
            Icon::Folder => "folder",
            Icon::Pin => "pin",
            Icon::Moon => "moon",
            Icon::Swap => "swap",
            Icon::External => "external",
            Icon::Edit => "edit",
            Icon::Layers => "layers",
            Icon::Globe => "globe",
            Icon::Cloud => "cloud",
            Icon::Clock => "clock",
            Icon::Grid => "grid",
            Icon::Warn => "warn",
            Icon::Keyboard => "keyboard",
            Icon::Cmd => "cmd",
            Icon::Paint => "paint",
            Icon::Bolt => "bolt",
            Icon::Tabs => "tabs",
            Icon::Layout => "layout",
            Icon::Zoom => "zoom",
            Icon::Copy => "copy",
            Icon::Undo => "undo",
            Icon::File => "file",
            Icon::Sound => "sound",
            Icon::Muted => "muted",
            Icon::Camera => "camera",
            Icon::Reader => "reader",
            Icon::Minimize => "winMin",
            Icon::Maximize => "winMax",
            Icon::Restore => "winRestore",
            Icon::WinClose => "winClose",
            Icon::Godri => "godri",
            Icon::Print => "print",
            Icon::TextSmaller => "textSmaller",
            Icon::TextLarger => "textLarger",
            Icon::Thermo => "thermo",
            Icon::Settings => "settings",
            Icon::GroupNote => "groupNote",
            Icon::Tile => "grid",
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

/// Draws a vector icon centered in `bounds` through the surface's `draw_icon`.
pub fn draw<S: Surface + ?Sized>(c: &S, icon: Icon, bounds: Rect, color: Color) {
    c.draw_icon(icon, bounds, color);
}

/// Default vector fallback: flattens the canonical path into polylines mapped
/// into `bounds` with a 2-unit stroke (at least 1px).
pub fn draw_path<S: Surface + ?Sized>(c: &S, icon: Icon, bounds: Rect, color: Color) {
    if bounds.w <= 0.0 || bounds.h <= 0.0 {
        return;
    }
    let side = bounds.w.min(bounds.h);
    let ox = bounds.x + (bounds.w - side) * 0.5;
    let oy = bounds.y + (bounds.h - side) * 0.5;
    let scale = side / 24.0;
    let width = stroke_px(side);
    let map = |x: f64, y: f64| (ox + x * scale, oy + y * scale);

    let mut poly: Vec<(f64, f64)> = Vec::new();
    let flush = |c: &S, poly: &mut Vec<(f64, f64)>| {
        if poly.len() >= 2 {
            c.polyline(&poly[..], color, width);
        }
        poly.clear();
    };
    for (x1, y1, x2, y2) in flatten(icon.path()) {
        let a = map(x1, y1);
        if poly.is_empty() {
            poly.push(a);
        } else {
            let last = *poly.last().unwrap();
            if (last.0 - a.0).abs() > 1e-9 || (last.1 - a.1).abs() > 1e-9 {
                flush(c, &mut poly);
                poly.push(a);
            }
        }
        poly.push(map(x2, y2));
    }
    flush(c, &mut poly);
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

/// Flattens the canonical path grammar (M, L, C, Q, Z, absolute and relative)
/// into line segments in grid units.
pub fn flatten(path: &str) -> Vec<(f64, f64, f64, f64)> {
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
/// Stroke width in device pixels for an icon drawn in a `side` px square.
/// The set uses 2-unit strokes on a 24-unit grid, so the width scales with the
/// physical size and is never rounded. Minimum 1 px.
pub fn stroke_px(side: f64) -> f64 {
    (2.0 * side.max(1.0) / 24.0).max(1.0)
}

/// Samples per pixel edge for the coverage mask (8x8 = 64 levels of alpha).
const SUBSAMPLES: usize = 8;

/// Alpha mask of `icon` at `w` x `h` device pixels, stroke `sw_px` wide.
/// Each pixel is sampled on an 8x8 grid. A sample is inside when it lies
/// within half the stroke width of a segment. Alpha = inside / 64.
pub fn coverage(icon: Icon, w: i32, h: i32, sw_px: f64) -> Vec<u8> {
    let mut out = vec![0u8; (w.max(0) * h.max(0)) as usize];
    if w <= 0 || h <= 0 {
        return out;
    }
    let side = w.min(h) as f64;
    let ox = (w as f64 - side) * 0.5;
    let oy = (h as f64 - side) * 0.5;
    let scale = side / 24.0;
    let half = sw_px * 0.5;
    let half2 = half * half;
    let segs: Vec<(f64, f64, f64, f64)> = flatten(icon.path())
        .into_iter()
        .map(|(x1, y1, x2, y2)| (ox + x1 * scale, oy + y1 * scale, ox + x2 * scale, oy + y2 * scale))
        .collect();
    if segs.is_empty() {
        return out;
    }
    let total = (SUBSAMPLES * SUBSAMPLES) as f64;
    let step = 1.0 / SUBSAMPLES as f64;
    for y in 0..h {
        for x in 0..w {
            let mut inside = 0usize;
            for sj in 0..SUBSAMPLES {
                let py = y as f64 + (sj as f64 + 0.5) * step;
                for si in 0..SUBSAMPLES {
                    let px = x as f64 + (si as f64 + 0.5) * step;
                    let hit = segs.iter().any(|&(x1, y1, x2, y2)| {
                        let dx = x2 - x1;
                        let dy = y2 - y1;
                        let len2 = dx * dx + dy * dy;
                        let t = if len2 > 1e-9 {
                            (((px - x1) * dx + (py - y1) * dy) / len2).clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                        let qx = px - (x1 + t * dx);
                        let qy = py - (y1 + t * dy);
                        qx * qx + qy * qy <= half2
                    });
                    if hit {
                        inside += 1;
                    }
                }
            }
            if inside > 0 {
                out[(y * w + x) as usize] = ((inside as f64 / total) * 255.0).round() as u8;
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
    fn paths_only_use_mlcqz() {
        for (name, path) in ICON_PATHS {
            for c in path.bytes().filter(|b| b.is_ascii_alphabetic()) {
                assert!(
                    matches!(c, b'M' | b'm' | b'L' | b'l' | b'C' | b'c' | b'Q' | b'q' | b'Z' | b'z'),
                    "{name}: unsupported command `{}`",
                    c as char
                );
            }
        }
    }

    #[test]
    fn canonical_icon_names_are_all_covered() {
        for (name, _) in ICON_PATHS {
            assert!(
                Icon::ALL.iter().any(|i| i.name() == *name),
                "canonical icon `{name}` has no Icon variant"
            );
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
        for &icon in Icon::ALL {
            let mask = coverage(icon, 24, 24, stroke_px(24.0));
            assert_eq!(mask.len(), 24 * 24);
            assert!(mask.iter().any(|&a| a > 0), "empty coverage for {}", icon.name());
        }
        assert_eq!(coverage(Icon::Close, 0, 24, stroke_px(24.0)).len(), 0);
    }

    #[test]
    fn stroke_is_two_units_scaled_and_never_below_one_pixel() {
        assert!((stroke_px(24.0) - 2.0).abs() < 1e-9);
        assert!((stroke_px(16.0) - 4.0 / 3.0).abs() < 1e-9);
        assert_eq!(stroke_px(4.0), 1.0);
    }

    #[test]
    fn every_icon_has_a_full_mask_at_each_ui_size() {
        for &icon in Icon::ALL {
            for side in [12, 16, 20, 24] {
                let mask = coverage(icon, side, side, stroke_px(side as f64));
                assert_eq!(mask.len(), (side * side) as usize);
                assert!(mask.iter().any(|&a| a >= 128), "{} empty at {side}", icon.name());
            }
        }
    }

    #[test]
    fn ink_matches_stroke_area_for_a_straight_line() {
        // Minus is one horizontal run of 14 units. Ink must equal stroke x length.
        let side = 16;
        let mask = coverage(Icon::Minus, side, side, stroke_px(side as f64));
        let ink: f64 = mask.iter().map(|&a| a as f64 / 255.0).sum();
        let expected = stroke_px(side as f64) * 14.0 * side as f64 / 24.0;
        assert!((ink - expected).abs() / expected < 0.08, "ink {ink} vs {expected}");
    }

    #[test]
    fn canonical_table_uses_only_supported_commands_and_parses() {
        for (name, path) in ICON_PATHS {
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

    #[test]
    fn close_z_returns_to_subpath_start() {
        let segs = flatten("M4 4L10 4L10 10Z");
        assert_eq!(segs.len(), 3);
        assert_eq!(segs[2], (10.0, 10.0, 4.0, 4.0));
    }

    #[test]
    fn draw_path_emits_polyline_commands() {
        use crate::headless::Headless;
        let c = Headless::new();
        draw_path(&c, Icon::Close, Rect::new(0.0, 0.0, 24.0, 24.0), 0xffffff);
        assert!(c.commands() > 0);
    }
}
