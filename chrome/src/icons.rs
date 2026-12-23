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

/// Side, in logical px, of the navigation and shield icons of the Classic bar.
/// At 100% the stroke is 2 px; at 150% and 200% it is 3 and 4 px (`stroke_px`).
pub const BAR_ICON_PX: f64 = 20.0;
/// Bar icon sizes (device-independent px). One table, one rule: `draw_centered`.
/// Each size is picked so the visible ink matches: arrows and reload ~16 px,
/// shield ~16x19, gear 18x18 (measured with `coverage` at 100%).
pub const ARROW_ICON_PX: f64 = 24.0;
pub const RELOAD_ICON_PX: f64 = 18.0;
pub const SHIELD_ICON_PX: f64 = 21.0;
/// Tab strip and window buttons: 18 px, stroke 2 at 100%.
pub const TAB_ICON_PX: f64 = 18.0;

/// Size in px of a toolbar icon (nav, shield, site).
pub fn bar_icon_px(icon: Icon) -> f64 {
    match icon {
        Icon::Back | Icon::Forward => ARROW_ICON_PX,
        Icon::Reload => RELOAD_ICON_PX,
        Icon::Shield => SHIELD_ICON_PX,
        _ => BAR_ICON_PX,
    }
}

/// Draws `icon` as a `size` px square centred in `r`. One rule for every bar
/// slot: the slot keeps its size and click area; only the drawing shrinks.
pub fn draw_centered<S: Surface + ?Sized>(c: &S, icon: Icon, r: Rect, size: f64, color: Color) {
    let inner = Rect::new(r.x + (r.w - size) / 2.0, r.y + (r.h - size) / 2.0, size, size);
    draw(c, icon, inner, color);
}

/// Default vector fallback: maps the canonical path into `bounds`, snaps axis
/// aligned lines to whole device pixels and strokes it with a whole-pixel width.
pub fn draw_path<S: Surface + ?Sized>(c: &S, icon: Icon, bounds: Rect, color: Color) {
    if bounds.w <= 0.0 || bounds.h <= 0.0 {
        return;
    }
    let side = bounds.w.min(bounds.h);
    let ox = bounds.x + (bounds.w - side) * 0.5;
    let oy = bounds.y + (bounds.h - side) * 0.5;
    let width = stroke_px(side);

    let mut poly: Vec<(f64, f64)> = Vec::new();
    let flush = |c: &S, poly: &mut Vec<(f64, f64)>| {
        if poly.len() >= 2 {
            c.polyline(&poly[..], color, width);
        }
        poly.clear();
    };
    for (x1, y1, x2, y2) in device_segments(icon, ox, oy, side, width) {
        if poly.last().is_none_or(|l| (l.0 - x1).abs() > 1e-9 || (l.1 - y1).abs() > 1e-9) {
            flush(c, &mut poly);
            poly.push((x1, y1));
        }
        poly.push((x2, y2));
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

/// A device-space line segment (x1, y1, x2, y2) in physical pixels.
type Seg = (f64, f64, f64, f64);

/// Stroke width in whole physical pixels for an icon drawn in a `side` px square.
/// Stroke steps per UI size: 16 px -> 1, 20/24 -> 2, 30/32 -> 3, 40 and up -> 4.
/// Whole pixels only. At 40 px a 4 px stroke leaves fewer partial pixels than 3 px.
pub fn stroke_px(side: f64) -> f64 {
    if side <= 16.0 {
        1.0
    } else if side <= 24.0 {
        2.0
    } else if side <= 36.0 {
        3.0
    } else {
        4.0
    }
}

fn is_odd_width(width: f64) -> bool {
    (width.round() as i64) % 2 == 1
}

/// Maps the canonical path into device pixels for a `side` px square at (ox, oy).
/// Odd stroke widths centre the drawing on a pixel centre (half-pixel shift), so
/// a centred stroke covers whole pixels and mirror pairs stay exact.
fn device_segments(icon: Icon, ox: f64, oy: f64, side: f64, width: f64) -> Vec<Seg> {
    // A 1 px stroke at 16 px needs one pixel of inset: snapping the bottom and
    // right edges to pixel centres would otherwise land on the border pixel.
    let inset = if width <= 1.0 { 1.0 } else { 0.0 };
    let scale = (side - 2.0 * inset) / 24.0;
    let shift = if is_odd_width(width) { 0.5 } else { 0.0 };
    let map = |x: f64, y: f64| {
        (ox + inset + x * scale + shift, oy + inset + y * scale + shift)
    };
    let raw: Vec<Seg> = flatten(icon.path())
        .into_iter()
        .map(|(x1, y1, x2, y2)| {
            let a = map(x1, y1);
            let b = map(x2, y2);
            (a.0, a.1, b.0, b.1)
        })
        .collect();
    snap_axis_aligned(&raw, width)
}

/// Snaps the endpoints of horizontal and vertical segments (length >= 0.5 px) to
/// the pixel grid: centre of a pixel for odd widths, pixel edge for even widths.
/// A point shared by several segments gets the same snapped coordinate everywhere.
/// Curves and diagonals keep their exact coordinates.
fn snap_axis_aligned(segs: &[Seg], width: f64) -> Vec<Seg> {
    let odd = is_odd_width(width);
    let snap = |v: f64| if odd { v.floor() + 0.5 } else { v.round() };
    let key = |x: f64, y: f64| ((x * 1e4).round() as i64, (y * 1e4).round() as i64);
    let mut sx = std::collections::HashMap::new();
    let mut sy = std::collections::HashMap::new();
    for &(x1, y1, x2, y2) in segs {
        let len = ((x2 - x1).powi(2) + (y2 - y1).powi(2)).sqrt();
        if len < 1e-9 {
            // A closing Z on the start point: nothing to snap, and snapping
            // it would move a shared curve endpoint off its mirror position.
            continue;
        }
        if len < 0.05 {
            // A dot (zero-length segment) snaps on both axes.
            for (x, y) in [(x1, y1), (x2, y2)] {
                sx.insert(key(x, y), snap(x));
                sy.insert(key(x, y), snap(y));
            }
            continue;
        }
        if len < 0.5 {
            continue;
        }
        if (y1 - y2).abs() < 1e-6 {
            for (x, y) in [(x1, y1), (x2, y2)] {
                sy.insert(key(x, y), snap(y));
            }
        }
        if (x1 - x2).abs() < 1e-6 {
            for (x, y) in [(x1, y1), (x2, y2)] {
                sx.insert(key(x, y), snap(x));
            }
        }
    }
    let point = |x: f64, y: f64| {
        let k = key(x, y);
        (sx.get(&k).copied().unwrap_or(x), sy.get(&k).copied().unwrap_or(y))
    };
    segs.iter()
        .map(|&(x1, y1, x2, y2)| {
            let a = point(x1, y1);
            let b = point(x2, y2);
            (a.0, a.1, b.0, b.1)
        })
        .collect()
}

/// Samples per pixel edge for the coverage mask (8x8 = 64 levels of alpha).
const SUBSAMPLES: usize = 8;

/// Alpha mask of `icon` at `w` x `h` device pixels, stroke `sw_px` wide.
/// The icon fills the largest centred square. Each pixel is sampled on an 8x8
/// grid. A sample is inside when it lies within half the stroke width of a
/// segment. Alpha = inside / 64.
pub fn coverage(icon: Icon, w: i32, h: i32, sw_px: f64) -> Vec<u8> {
    if w <= 0 || h <= 0 {
        return Vec::new();
    }
    let side = w.min(h) as f64;
    let ox = (w as f64 - side) * 0.5;
    let oy = (h as f64 - side) * 0.5;
    let segs = device_segments(icon, ox, oy, side, sw_px);
    raster(&segs, w, h, sw_px)
}

/// Rasterizes device-space segments into an alpha mask of `w` x `h` pixels.
fn raster(segs: &[Seg], w: i32, h: i32, sw_px: f64) -> Vec<u8> {
    let mut out = vec![0u8; (w.max(0) * h.max(0)) as usize];
    if segs.is_empty() || w <= 0 || h <= 0 {
        return out;
    }
    let half2 = (sw_px * 0.5).powi(2);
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
                        // The epsilon makes samples exactly on the edge tie the same
                        // way on both sides of a mirror pair.
                        qx * qx + qy * qy <= half2 + 1e-9
                    });
                    if hit {
                        inside += 1;
                    }
                }
            }
            if inside > 0 {
                out[(y * w + x) as usize] = boost_alpha(((inside as f64 / total) * 255.0).round() as u8);
            }
        }
    }
    out
}

/// Gain for partial-coverage pixels. Curves and diagonals spread their ink over
/// many light pixels, so they read lighter than straights. Pixels at 0 and 255
/// stay as they are, so straight strokes keep their whole-pixel edges.
const PARTIAL_GAIN: f64 = 1.5;

/// Boosts partial alpha by `PARTIAL_GAIN`, capped at 255. Full and empty pixels
/// are returned unchanged.
pub fn boost_alpha(a: u8) -> u8 {
    if a == 0 || a == 255 {
        return a;
    }
    ((a as f64) * PARTIAL_GAIN).round().min(255.0) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boost_keeps_empty_and_full_pixels() {
        assert_eq!(boost_alpha(0), 0);
        assert_eq!(boost_alpha(255), 255);
    }

    #[test]
    fn boost_raises_partial_pixels_and_caps_at_full() {
        assert_eq!(boost_alpha(100), 150);
        assert_eq!(boost_alpha(200), 255);
        assert!(boost_alpha(1) > 1);
    }

    #[test]
    fn straight_bands_stay_full_inside_and_empty_outside() {
        // Horizontal and vertical 1 px strokes at 16 px must have full alpha on
        // the stroke and zero alpha on both sides, so the boost cannot blur them.
        let w = 16;
        let mask = raster(&[(2.5, 8.5, 13.5, 8.5), (8.5, 2.5, 8.5, 13.5)], w, w, 1.0);
        let at = |x: i32, y: i32| mask[(y * w + x) as usize];
        // Interior only: the round caps at the ends leave partial pixels.
        for x in 4..=12 {
            assert_eq!(at(x, 8), 255, "row 8 col {x} must be full");
        }
        for y in 4..=12 {
            assert_eq!(at(8, y), 255, "col 8 row {y} must be full");
        }
        assert_eq!(at(3, 7), 0, "above the horizontal stroke must be empty");
        assert_eq!(at(3, 9), 0, "below the horizontal stroke must be empty");
        assert_eq!(at(7, 3), 0, "left of the vertical stroke must be empty");
        assert_eq!(at(9, 3), 0, "right of the vertical stroke must be empty");
    }

    #[test]
    fn every_icon_reaches_near_full_alpha_at_each_ui_size() {
        // Curves and diagonals must not stay grey: each icon needs at least one
        // pixel at 240/255 or more at every size used by the UI.
        for &icon in Icon::ALL {
            for side in [16, 20, 24, 32] {
                let mask = coverage(icon, side, side, stroke_px(side as f64));
                let max = mask.iter().copied().max().unwrap_or(0);
                assert!(max >= 240, "{} at {side} px peaks at {max}", icon.name());
            }
        }
    }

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
    fn stroke_is_a_whole_number_of_pixels() {
        assert_eq!(stroke_px(16.0), 1.0);
        assert_eq!(stroke_px(20.0), 2.0);
        assert_eq!(stroke_px(24.0), 2.0);
        assert_eq!(stroke_px(32.0), 3.0);
        assert_eq!(stroke_px(30.0), 3.0);
        assert_eq!(stroke_px(40.0), 4.0);
        assert_eq!(stroke_px(48.0), 4.0);
        assert_eq!(stroke_px(4.0), 1.0);
    }

    #[test]
    fn bar_and_tab_icon_sizes_keep_stroke_2_3_4_at_100_150_200() {
        // (size in logical px, expected stroke at 100%, 150%, 200%)
        let sizes = [
            (ARROW_ICON_PX, 2.0, 3.0, 4.0),
            (RELOAD_ICON_PX, 2.0, 3.0, 3.0),
            (SHIELD_ICON_PX, 2.0, 3.0, 4.0),
            (BAR_ICON_PX, 2.0, 3.0, 4.0),
            (TAB_ICON_PX, 2.0, 3.0, 3.0),
        ];
        for (size, s1, s15, s2) in sizes {
            assert_eq!(stroke_px(size), s1, "stroke of {size}px at 100%");
            assert_eq!(stroke_px(size * 1.5), s15, "stroke of {size}px at 150%");
            assert_eq!(stroke_px(size * 2.0), s2, "stroke of {size}px at 200%");
        }
    }

    #[test]
    fn bar_icon_px_gives_each_toolbar_icon_its_own_size() {
        assert_eq!(bar_icon_px(Icon::Back), 24.0);
        assert_eq!(bar_icon_px(Icon::Forward), 24.0);
        assert_eq!(bar_icon_px(Icon::Reload), 18.0);
        assert_eq!(bar_icon_px(Icon::Shield), 21.0);
        assert_eq!(bar_icon_px(Icon::Settings), 20.0);
    }

    #[test]
    fn draw_centered_places_a_bar_icon_in_the_middle_of_its_slot() {
        struct Spy(std::cell::RefCell<Vec<Rect>>);
        impl Surface for Spy {
            fn fill_rect(&self, _: Rect, _: Color) {}
            fn round_rect(&self, _: Rect, _: f64, _: Color, _: Option<Color>) {}
            fn text(&self, _: crate::surface::Font, _: &str, _: Rect, _: Color, _: crate::surface::Align) {}
            fn line(&self, _: f64, _: f64, _: f64, _: f64, _: Color, _: f64) {}
            fn polyline(&self, _: &[(f64, f64)], _: Color, _: f64) {}
            fn polygon(&self, _: &[(f64, f64)], _: Option<Color>, _: Option<(Color, f64)>) {}
            fn circle(&self, _: f64, _: f64, _: f64, _: Option<Color>, _: Option<(Color, f64)>) {}
            fn arc(&self, _: Rect, _: f64, _: f64, _: f64, _: f64, _: Color, _: f64) {}
            fn draw_icon(&self, _: Icon, b: Rect, _: Color) {
                self.0.borrow_mut().push(b);
            }
        }
        let spy = Spy(std::cell::RefCell::new(Vec::new()));
        draw_centered(&spy, Icon::Back, Rect::new(10.0, 20.0, 32.0, 32.0), BAR_ICON_PX, 0);
        assert_eq!(spy.0.borrow()[0], Rect::new(16.0, 26.0, 20.0, 20.0));
    }

    #[test]
    fn axis_aligned_lines_snap_to_whole_pixels() {
        let odd = snap_axis_aligned(&[(2.0, 8.3, 14.0, 8.3)], 1.0);
        assert_eq!((odd[0].1, odd[0].3), (8.5, 8.5));
        let even = snap_axis_aligned(&[(2.0, 8.3, 14.0, 8.3)], 2.0);
        assert_eq!((even[0].1, even[0].3), (8.0, 8.0));
        let vert = snap_axis_aligned(&[(3.4, 2.0, 3.4, 14.0)], 2.0);
        assert_eq!((vert[0].0, vert[0].2), (3.0, 3.0));
    }

    #[test]
    fn straight_strokes_cover_whole_pixels_only() {
        let h = raster(&snap_axis_aligned(&[(2.0, 8.3, 14.0, 8.3)], 1.0), 16, 16, 1.0);
        let v = raster(&snap_axis_aligned(&[(5.4, 2.0, 5.4, 14.0)], 2.0), 16, 16, 2.0);
        for x in 3..13 {
            assert_eq!(h[8 * 16 + x], 255, "row 8 col {x}");
            assert_eq!(h[7 * 16 + x], 0);
            assert_eq!(h[9 * 16 + x], 0);
        }
        for y in 3..13 {
            assert_eq!(v[y * 16 + 4], 255, "col 4 row {y}");
            assert_eq!(v[y * 16 + 5], 255, "col 5 row {y}");
            assert_eq!(v[y * 16 + 3], 0);
            assert_eq!(v[y * 16 + 6], 0);
        }
    }

    #[test]
    fn symmetric_icons_stay_symmetric_at_every_ui_size() {
        // (icon, mirror left-right, mirror top-bottom). Info is an "i": only left-right.
        let cases = [
            (Icon::Plus, true, true),
            (Icon::Minus, true, true),
            (Icon::Close, true, true),
            (Icon::Info, true, false),
            (Icon::Dots, true, true),
        ];
        for (icon, lr, tb) in cases {
            for side in [16i32, 20, 24, 32, 48] {
                let width = stroke_px(side as f64);
                let mask = coverage(icon, side, side, width);
                let c2 = side + if is_odd_width(width) { 1 } else { 0 };
                for y in 0..side {
                    for x in 0..side {
                        let a = mask[(y * side + x) as usize];
                        let mx = c2 - 1 - x;
                        let my = c2 - 1 - y;
                        if lr && (0..side).contains(&mx) {
                            assert_eq!(a, mask[(y * side + mx) as usize], "{} h-mirror at {side} x={x} y={y} mx={mx}", icon.name());
                        }
                        if tb && (0..side).contains(&my) {
                            assert_eq!(a, mask[(my * side + x) as usize], "{} v-mirror at {side}", icon.name());
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn no_icon_is_clipped_at_the_edge() {
        for &icon in Icon::ALL {
            if matches!(icon, Icon::Godri) {
                continue;
            }
            for side in [16i32, 20, 24, 32, 48] {
                let mask = coverage(icon, side, side, stroke_px(side as f64));
                for y in 0..side {
                    for x in 0..side {
                        if x == 0 || y == 0 || x == side - 1 || y == side - 1 {
                            assert!(mask[(y * side + x) as usize] < 255, "{} clipped at {side}", icon.name());
                        }
                    }
                }
            }
        }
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
