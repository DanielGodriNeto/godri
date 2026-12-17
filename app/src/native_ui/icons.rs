//! Resolution-independent vector icons defined in a normalized 24x24 viewBox
//! and drawn via geometric GDI paths scaled to any display DPI/size.

use windows::Win32::Foundation::COLORREF;

use super::canvas::{Canvas, Rect};
use super::PanelKind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Back,
    Forward,
    Reload,
    Close,
    Plus,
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
    Minimize,
    Maximize,
    Restore,
    ChevronDown,
    ChevronRight,
}

impl Icon {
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
}

#[derive(Clone, Copy)]
struct BoxMap {
    ox: f64,
    oy: f64,
    s: f64,
}

impl BoxMap {
    fn fit(bounds: Rect, pad: f64) -> Self {
        let side = (bounds.w.min(bounds.h) - pad * 2.0).max(8.0);
        let ox = bounds.x + (bounds.w - side) * 0.5;
        let oy = bounds.y + (bounds.h - side) * 0.5;
        Self { ox, oy, s: side / 24.0 }
    }

    fn pt(self, x: f64, y: f64) -> (f64, f64) {
        (self.ox + x * self.s, self.oy + y * self.s)
    }

    fn pts(self, raw: &[(f64, f64)]) -> Vec<(f64, f64)> {
        raw.iter().map(|&(x, y)| self.pt(x, y)).collect()
    }

    fn rect(self, x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect::new(self.ox + x * self.s, self.oy + y * self.s, w * self.s, h * self.s)
    }
}

/// Draws a resolution-independent vector icon centered inside `bounds`.
pub fn draw(c: &Canvas<'_>, icon: Icon, bounds: Rect, color: COLORREF) {
    let m = BoxMap::fit(bounds, 4.0);
    let sw = (1.35 * m.s / 0.75).clamp(1.05, 1.85);

    match icon {
        Icon::Back => {
            let (x0, y0) = m.pt(19.0, 12.0);
            let (x1, y1) = m.pt(5.5, 12.0);
            c.line(x0, y0, x1, y1, color, sw);
            c.polyline(&m.pts(&[(11.5, 6.0), (5.5, 12.0), (11.5, 18.0)]), color, sw);
        }
        Icon::Forward => {
            let (x0, y0) = m.pt(5.0, 12.0);
            let (x1, y1) = m.pt(18.5, 12.0);
            c.line(x0, y0, x1, y1, color, sw);
            c.polyline(&m.pts(&[(12.5, 6.0), (18.5, 12.0), (12.5, 18.0)]), color, sw);
        }
        Icon::Reload => {
            let r = m.rect(5.0, 5.0, 14.0, 14.0);
            let (sx, sy) = m.pt(17.5, 7.5);
            let (ex, ey) = m.pt(18.5, 14.0);
            c.arc(r, sx, sy, ex, ey, color, sw);
            c.polyline(&m.pts(&[(15.0, 4.5), (18.5, 8.0), (14.5, 9.5)]), color, sw);
        }
        Icon::Close => {
            let (a0, a1) = (m.pt(6.5, 6.5), m.pt(17.5, 17.5));
            let (b0, b1) = (m.pt(17.5, 6.5), m.pt(6.5, 17.5));
            c.line(a0.0, a0.1, a1.0, a1.1, color, sw);
            c.line(b0.0, b0.1, b1.0, b1.1, color, sw);
        }
        Icon::Plus => {
            let (h0, h1) = (m.pt(5.0, 12.0), m.pt(19.0, 12.0));
            let (v0, v1) = (m.pt(12.0, 5.0), m.pt(12.0, 19.0));
            c.line(h0.0, h0.1, h1.0, h1.1, color, sw);
            c.line(v0.0, v0.1, v1.0, v1.1, color, sw);
        }
        Icon::Shield => {
            let pts = m.pts(&[(12.0, 3.0), (19.5, 6.0), (19.5, 12.0), (12.0, 21.0), (4.5, 12.0), (4.5, 6.0), (12.0, 3.0)]);
            c.polyline(&pts, color, sw);
            c.polyline(&m.pts(&[(8.8, 12.2), (11.2, 14.6), (15.6, 9.6)]), color, sw);
        }
        Icon::Settings => {
            let (cx, cy) = m.pt(12.0, 12.0);
            c.circle(cx, cy, 3.2 * m.s, None, Some((color, sw)));
            c.circle(cx, cy, 7.6 * m.s, None, Some((color, sw)));
            for &(a, b) in &[(12.0, 2.2), (12.0, 21.8), (2.2, 12.0), (21.8, 12.0)] {
                let (px, py) = m.pt(a, b);
                let (ix, iy) = m.pt(if a == 12.0 { 12.0 } else if a < 12.0 { 4.8 } else { 19.2 }, if b == 12.0 { 12.0 } else if b < 12.0 { 4.8 } else { 19.2 });
                c.line(px, py, ix, iy, color, sw);
            }
        }
        Icon::Bookmark => {
            let pts = m.pts(&[(6.5, 4.0), (17.5, 4.0), (17.5, 20.5), (12.0, 16.0), (6.5, 20.5), (6.5, 4.0)]);
            c.polyline(&pts, color, sw);
        }
        Icon::History => {
            let (cx, cy) = m.pt(12.0, 12.0);
            c.circle(cx, cy, 8.5 * m.s, None, Some((color, sw)));
            c.polyline(&m.pts(&[(12.0, 7.0), (12.0, 12.4), (16.0, 14.5)]), color, sw);
        }
        Icon::Download => {
            let (t, b) = (m.pt(12.0, 4.0), m.pt(12.0, 15.5));
            c.line(t.0, t.1, b.0, b.1, color, sw);
            c.polyline(&m.pts(&[(7.5, 11.2), (12.0, 15.8), (16.5, 11.2)]), color, sw);
            c.polyline(&m.pts(&[(5.0, 17.0), (5.0, 20.0), (19.0, 20.0), (19.0, 17.0)]), color, sw);
        }
        Icon::Note => {
            c.polyline(&m.pts(&[(5.0, 19.0), (6.0, 14.2), (16.0, 4.2), (19.8, 8.0), (9.8, 18.0), (5.0, 19.0)]), color, sw);
        }
        Icon::Reading => {
            c.polyline(&m.pts(&[(4.0, 6.0), (12.0, 8.0), (20.0, 6.0), (20.0, 18.5), (12.0, 20.0), (4.0, 18.5), (4.0, 6.0)]), color, sw);
            let (t, b) = (m.pt(12.0, 8.0), m.pt(12.0, 20.0));
            c.line(t.0, t.1, b.0, b.1, color, sw);
        }
        Icon::Feed => {
            let (cx, cy) = m.pt(6.5, 17.5);
            c.circle(cx, cy, 1.8 * m.s, Some(color), None);
            c.arc(m.rect(-2.0, 9.0, 17.0, 17.0), cx + 7.5 * m.s, cy, cx, cy - 7.5 * m.s, color, sw);
            c.arc(m.rect(-7.0, 4.0, 27.0, 27.0), cx + 12.5 * m.s, cy, cx, cy - 12.5 * m.s, color, sw);
        }
        Icon::Ai => {
            let pts = m.pts(&[(12.0, 3.0), (14.4, 9.6), (21.0, 12.0), (14.4, 14.4), (12.0, 21.0), (9.6, 14.4), (3.0, 12.0), (9.6, 9.6), (12.0, 3.0)]);
            c.polygon(&pts, None, Some((color, sw)));
        }
        Icon::Tile => {
            c.polyline(&m.pts(&[(4.5, 4.5), (19.5, 4.5), (19.5, 19.5), (4.5, 19.5), (4.5, 4.5)]), color, sw);
            let (h0, h1) = (m.pt(4.5, 12.0), m.pt(19.5, 12.0));
            let (v0, v1) = (m.pt(12.0, 4.5), m.pt(12.0, 19.5));
            c.line(h0.0, h0.1, h1.0, h1.1, color, sw);
            c.line(v0.0, v0.1, v1.0, v1.1, color, sw);
        }
        Icon::Search => {
            let (cx, cy) = m.pt(10.5, 10.5);
            c.circle(cx, cy, 5.8 * m.s, None, Some((color, sw)));
            let (a, b) = (m.pt(14.8, 14.8), m.pt(19.5, 19.5));
            c.line(a.0, a.1, b.0, b.1, color, sw);
        }
        Icon::Cloud => {
            c.polyline(
                &m.pts(&[
                    (6.5, 17.5),
                    (17.5, 17.5),
                    (20.0, 15.5),
                    (19.8, 12.5),
                    (17.2, 11.2),
                    (15.2, 8.0),
                    (11.0, 7.5),
                    (8.5, 10.2),
                    (5.5, 11.5),
                    (4.5, 14.5),
                    (6.5, 17.5),
                ]),
                color,
                sw,
            );
        }
        Icon::Layers => {
            c.polyline(&m.pts(&[(12.0, 4.0), (20.0, 8.5), (12.0, 13.0), (4.0, 8.5), (12.0, 4.0)]), color, sw);
            c.polyline(&m.pts(&[(4.5, 12.5), (12.0, 16.8), (19.5, 12.5)]), color, sw);
            c.polyline(&m.pts(&[(4.5, 16.5), (12.0, 20.5), (19.5, 16.5)]), color, sw);
        }
        Icon::Minimize => {
            let (a, b) = (m.pt(6.0, 12.0), m.pt(18.0, 12.0));
            c.line(a.0, a.1, b.0, b.1, color, sw);
        }
        Icon::Maximize => {
            c.polyline(&m.pts(&[(6.0, 6.0), (18.0, 6.0), (18.0, 18.0), (6.0, 18.0), (6.0, 6.0)]), color, sw);
        }
        Icon::Restore => {
            c.polyline(&m.pts(&[(6.0, 9.0), (15.0, 9.0), (15.0, 18.0), (6.0, 18.0), (6.0, 9.0)]), color, sw);
            c.polyline(&m.pts(&[(9.0, 9.0), (9.0, 6.0), (18.0, 6.0), (18.0, 15.0), (15.0, 15.0)]), color, sw);
        }
        Icon::ChevronDown => {
            c.polyline(&m.pts(&[(7.0, 9.5), (12.0, 14.5), (17.0, 9.5)]), color, sw);
        }
        Icon::ChevronRight => {
            c.polyline(&m.pts(&[(9.5, 7.0), (14.5, 12.0), (9.5, 17.0)]), color, sw);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn box_map_scales_cleanly_at_any_resolution() {
        for side in [16.0, 24.0, 48.0, 96.0] {
            let m = BoxMap::fit(Rect::new(10.0, 20.0, side, side), 4.0);
            let (x0, y0) = m.pt(0.0, 0.0);
            let (x1, y1) = m.pt(24.0, 24.0);
            assert!(x0 >= 10.0 && y0 >= 20.0);
            assert!(x1 <= 10.0 + side + 0.01 && y1 <= 20.0 + side + 0.01);
        }
    }

    #[test]
    fn panel_kinds_all_map_to_vector_icons() {
        for &kind in PanelKind::ALL {
            let _ = Icon::from_panel(kind);
        }
    }
}
