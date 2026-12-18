//! Double-buffered Win32 GDI drawing primitives (`< 1 ms` startup, ClearType text).

use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    Arc, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreatePen,
    CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, Ellipse, ExtCreatePen, FillRect, GetDC,
    GetStockObject, LineTo, MoveToEx, Polygon, Polyline, ReleaseDC, RoundRect, SelectObject,
    SetBkMode, SetTextColor, BS_SOLID, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET,
    DRAW_TEXT_FORMAT, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE,
    DT_VCENTER, FF_SWISS, HBITMAP, HDC, HFONT, HGDIOBJ, HPEN, LOGBRUSH, NULL_BRUSH, NULL_PEN,
    OUT_DEFAULT_PRECIS, PS_ENDCAP_ROUND, PS_GEOMETRIC, PS_JOIN_ROUND, PS_SOLID, SRCCOPY,
    TRANSPARENT,
};

pub use godri_chrome::{Align, Color, Rect};
use godri_chrome::{Font, Surface};

pub struct Fonts {
    pub ui: HFONT,
    pub bold: HFONT,
    pub small: HFONT,
    pub hero: HFONT,
}

impl Fonts {
    pub fn create(scale: f64) -> Self {
        Self {
            ui: make_font((15.0 * scale).round() as i32, 400),
            bold: make_font((15.0 * scale).round() as i32, 600),
            small: make_font((13.0 * scale).round() as i32, 400),
            hero: make_font((34.0 * scale).round() as i32, 700),
        }
    }

    pub fn destroy(&mut self) {
        unsafe {
            for f in [&mut self.ui, &mut self.bold, &mut self.small, &mut self.hero] {
                if !f.is_invalid() {
                    let _ = DeleteObject(HGDIOBJ(f.0));
                    *f = HFONT::default();
                }
            }
        }
    }
}

fn make_font(px_height: i32, weight: i32) -> HFONT {
    // SAFETY: constant font name and valid Win32 flags.
    unsafe {
        CreateFontW(
            -px_height.max(8),
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            FF_SWISS.0 as u32,
            w!("Segoe UI"),
        )
    }
}

pub struct GdiBackbuffer {
    pub mem_dc: HDC,
    bmp: HBITMAP,
    old_bmp: HGDIOBJ,
    pub size: (i32, i32),
}

impl GdiBackbuffer {
    pub fn ensure(slot: &mut Option<Self>, screen_dc: HDC, w: i32, h: i32) -> Option<HDC> {
        let (w, h) = (w.max(1), h.max(1));
        if let Some(buf) = slot {
            if buf.size == (w, h) {
                return Some(buf.mem_dc);
            }
        }
        *slot = None;
        unsafe {
            let mem_dc = CreateCompatibleDC(Some(screen_dc));
            if mem_dc.is_invalid() {
                return None;
            }
            let bmp = CreateCompatibleBitmap(screen_dc, w, h);
            if bmp.is_invalid() {
                let _ = DeleteDC(mem_dc);
                return None;
            }
            let old_bmp = SelectObject(mem_dc, HGDIOBJ(bmp.0));
            *slot = Some(Self { mem_dc, bmp, old_bmp, size: (w, h) });
        }
        slot.as_ref().map(|b| b.mem_dc)
    }
}

impl Drop for GdiBackbuffer {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.mem_dc, self.old_bmp);
            let _ = DeleteObject(HGDIOBJ(self.bmp.0));
            let _ = DeleteDC(self.mem_dc);
        }
    }
}

pub struct Canvas<'a> {
    pub dc: HDC,
    pub fonts: &'a Fonts,
    pub scale: f64,
}

impl<'a> Canvas<'a> {
    pub fn px(&self, v: f64) -> i32 {
        (v * self.scale).round() as i32
    }

    pub fn px_rect(&self, r: Rect) -> RECT {
        RECT {
            left: self.px(r.x),
            top: self.px(r.y),
            right: self.px(r.x + r.w),
            bottom: self.px(r.y + r.h),
        }
    }

    pub fn fill_rect(&self, r: Rect, color: Color) {
        let pr = self.px_rect(r);
        if pr.right <= pr.left || pr.bottom <= pr.top {
            return;
        }
        unsafe {
            let br = CreateSolidBrush(COLORREF(color));
            let _ = FillRect(self.dc, &pr, br);
            let _ = DeleteObject(HGDIOBJ(br.0));
        }
    }

    pub fn round_rect(&self, r: Rect, radius: f64, fill: Color, stroke: Option<Color>) {
        let pr = self.px_rect(r);
        if pr.right <= pr.left || pr.bottom <= pr.top {
            return;
        }
        let d = (self.px(radius) * 2).max(0);
        unsafe {
            let br = CreateSolidBrush(COLORREF(fill));
            let old_br = SelectObject(self.dc, HGDIOBJ(br.0));
            let (pen, old_pen) = match stroke {
                Some(c) => {
                    let p = CreatePen(PS_SOLID, 1, COLORREF(c));
                    (Some(p), SelectObject(self.dc, HGDIOBJ(p.0)))
                }
                None => (None, SelectObject(self.dc, GetStockObject(NULL_PEN))),
            };
            let _ = RoundRect(self.dc, pr.left, pr.top, pr.right, pr.bottom, d, d);
            SelectObject(self.dc, old_pen);
            if let Some(p) = pen {
                let _ = DeleteObject(HGDIOBJ(p.0));
            }
            SelectObject(self.dc, old_br);
            let _ = DeleteObject(HGDIOBJ(br.0));
        }
    }

    pub fn text(&self, font: HFONT, text: &str, r: Rect, color: Color, align: Align) {
        let mut pr = self.px_rect(r);
        if text.is_empty() || pr.right <= pr.left || pr.bottom <= pr.top {
            return;
        }
        let a = match align {
            Align::Left => DT_LEFT,
            Align::Center => DT_CENTER,
            Align::Right => DT_RIGHT,
        };
        unsafe {
            let old_font = SelectObject(self.dc, HGDIOBJ(font.0));
            SetTextColor(self.dc, COLORREF(color));
            let mut utf16: Vec<u16> = text.encode_utf16().collect();
            let flags = DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX | a;
            let _ = DrawTextW(self.dc, &mut utf16, &mut pr, DRAW_TEXT_FORMAT(flags.0));
            SelectObject(self.dc, old_font);
        }
    }

    fn geo_pen(&self, color: Color, width: f64) -> HPEN {
        let lb = LOGBRUSH { lbStyle: BS_SOLID, lbColor: COLORREF(color), lbHatch: 0 };
        let px_w = (width * self.scale).round().max(1.0) as u32;
        let style = PS_GEOMETRIC.0 | PS_SOLID.0 | PS_ENDCAP_ROUND.0 | PS_JOIN_ROUND.0;
        unsafe { ExtCreatePen(windows::Win32::Graphics::Gdi::PEN_STYLE(style), px_w, &lb, None) }
    }

    pub fn line(&self, x0: f64, y0: f64, x1: f64, y1: f64, color: Color, width: f64) {
        unsafe {
            let pen = self.geo_pen(color, width);
            let old = SelectObject(self.dc, HGDIOBJ(pen.0));
            let _ = MoveToEx(self.dc, self.px(x0), self.px(y0), None);
            let _ = LineTo(self.dc, self.px(x1), self.px(y1));
            SelectObject(self.dc, old);
            let _ = DeleteObject(HGDIOBJ(pen.0));
        }
    }

    pub fn polyline(&self, pts: &[(f64, f64)], color: Color, width: f64) {
        if pts.len() < 2 {
            return;
        }
        let gdi: Vec<POINT> = pts.iter().map(|&(x, y)| POINT { x: self.px(x), y: self.px(y) }).collect();
        unsafe {
            let pen = self.geo_pen(color, width);
            let old = SelectObject(self.dc, HGDIOBJ(pen.0));
            let _ = Polyline(self.dc, &gdi);
            SelectObject(self.dc, old);
            let _ = DeleteObject(HGDIOBJ(pen.0));
        }
    }

    pub fn polygon(&self, pts: &[(f64, f64)], fill: Option<Color>, stroke: Option<(Color, f64)>) {
        if pts.len() < 3 {
            return;
        }
        let gdi: Vec<POINT> = pts.iter().map(|&(x, y)| POINT { x: self.px(x), y: self.px(y) }).collect();
        unsafe {
            let (br, old_br) = match fill {
                Some(c) => {
                    let b = CreateSolidBrush(COLORREF(c));
                    (Some(b), SelectObject(self.dc, HGDIOBJ(b.0)))
                }
                None => (None, SelectObject(self.dc, GetStockObject(NULL_BRUSH))),
            };
            let (pen, old_pen) = match stroke {
                Some((c, w)) => {
                    let p = self.geo_pen(c, w);
                    (Some(p), SelectObject(self.dc, HGDIOBJ(p.0)))
                }
                None => (None, SelectObject(self.dc, GetStockObject(NULL_PEN))),
            };
            let _ = Polygon(self.dc, &gdi);
            SelectObject(self.dc, old_pen);
            if let Some(p) = pen {
                let _ = DeleteObject(HGDIOBJ(p.0));
            }
            SelectObject(self.dc, old_br);
            if let Some(b) = br {
                let _ = DeleteObject(HGDIOBJ(b.0));
            }
        }
    }

    pub fn circle(&self, cx: f64, cy: f64, r: f64, fill: Option<Color>, stroke: Option<(Color, f64)>) {
        let (l, t, ri, b) = (self.px(cx - r), self.px(cy - r), self.px(cx + r), self.px(cy + r));
        unsafe {
            let (br, old_br) = match fill {
                Some(c) => {
                    let br_h = CreateSolidBrush(COLORREF(c));
                    (Some(br_h), SelectObject(self.dc, HGDIOBJ(br_h.0)))
                }
                None => (None, SelectObject(self.dc, GetStockObject(NULL_BRUSH))),
            };
            let (pen, old_pen) = match stroke {
                Some((c, w)) => {
                    let p = self.geo_pen(c, w);
                    (Some(p), SelectObject(self.dc, HGDIOBJ(p.0)))
                }
                None => (None, SelectObject(self.dc, GetStockObject(NULL_PEN))),
            };
            let _ = Ellipse(self.dc, l, t, ri, b);
            SelectObject(self.dc, old_pen);
            if let Some(p) = pen {
                let _ = DeleteObject(HGDIOBJ(p.0));
            }
            SelectObject(self.dc, old_br);
            if let Some(br_h) = br {
                let _ = DeleteObject(HGDIOBJ(br_h.0));
            }
        }
    }

    pub fn arc(&self, rect: Rect, sx: f64, sy: f64, ex: f64, ey: f64, color: Color, width: f64) {
        let pr = self.px_rect(rect);
        unsafe {
            let pen = self.geo_pen(color, width);
            let old = SelectObject(self.dc, HGDIOBJ(pen.0));
            let _ = Arc(self.dc, pr.left, pr.top, pr.right, pr.bottom, self.px(sx), self.px(sy), self.px(ex), self.px(ey));
            SelectObject(self.dc, old);
            let _ = DeleteObject(HGDIOBJ(pen.0));
        }
    }
}

impl<'a> Surface for Canvas<'a> {
    fn fill_rect(&self, r: Rect, color: Color) {
        Canvas::fill_rect(self, r, color);
    }

    fn round_rect(&self, r: Rect, radius: f64, fill: Color, stroke: Option<Color>) {
        Canvas::round_rect(self, r, radius, fill, stroke);
    }

    fn text(&self, font: Font, text: &str, r: Rect, color: Color, align: Align) {
        let handle = match font {
            Font::Ui => self.fonts.ui,
            Font::Bold => self.fonts.bold,
            Font::Small => self.fonts.small,
            Font::Hero => self.fonts.hero,
        };
        Canvas::text(self, handle, text, r, color, align);
    }

    fn line(&self, x0: f64, y0: f64, x1: f64, y1: f64, color: Color, width: f64) {
        Canvas::line(self, x0, y0, x1, y1, color, width);
    }

    fn polyline(&self, pts: &[(f64, f64)], color: Color, width: f64) {
        Canvas::polyline(self, pts, color, width);
    }

    fn polygon(&self, pts: &[(f64, f64)], fill: Option<Color>, stroke: Option<(Color, f64)>) {
        Canvas::polygon(self, pts, fill, stroke);
    }

    fn circle(&self, cx: f64, cy: f64, r: f64, fill: Option<Color>, stroke: Option<(Color, f64)>) {
        Canvas::circle(self, cx, cy, r, fill, stroke);
    }

    fn arc(&self, rect: Rect, sx: f64, sy: f64, ex: f64, ey: f64, color: Color, width: f64) {
        Canvas::arc(self, rect, sx, sy, ex, ey, color, width);
    }
}

pub fn begin_frame<F: FnOnce(&Canvas<'_>)>(
    hwnd: HWND,
    px_w: i32,
    px_h: i32,
    scale: f64,
    fonts: &Fonts,
    backbuffer: &mut Option<GdiBackbuffer>,
    draw: F,
) {
    unsafe {
        let screen_dc = GetDC(Some(hwnd));
        if screen_dc.is_invalid() {
            return;
        }
        if let Some(dc) = GdiBackbuffer::ensure(backbuffer, screen_dc, px_w, px_h) {
            let _ = SetBkMode(dc, TRANSPARENT);
            let canvas = Canvas { dc, fonts, scale };
            draw(&canvas);
            let _ = BitBlt(screen_dc, 0, 0, px_w, px_h, Some(dc), 0, 0, SRCCOPY);
        }
        let _ = ReleaseDC(Some(hwnd), screen_dc);
    }
}

/// Redraws just `region` into the existing backbuffer and blits that rectangle to the window.
/// Returns false when there is no matching backbuffer yet (a full paint is still pending).
pub fn redraw_region<F: FnOnce(&Canvas<'_>)>(
    hwnd: HWND,
    px_size: (i32, i32),
    scale: f64,
    fonts: &Fonts,
    backbuffer: &mut Option<GdiBackbuffer>,
    region: Rect,
    draw: F,
) -> bool {
    let Some(buf) = backbuffer.as_mut().filter(|b| b.size == px_size) else { return false };
    let left = (region.x * scale).round() as i32;
    let top = (region.y * scale).round() as i32;
    let right = ((region.x + region.w) * scale).round() as i32;
    let bottom = ((region.y + region.h) * scale).round() as i32;
    let (w, h) = (right - left, bottom - top);
    if w <= 0 || h <= 0 {
        return false;
    }
    unsafe {
        let screen_dc = GetDC(Some(hwnd));
        if screen_dc.is_invalid() {
            return false;
        }
        let _ = SetBkMode(buf.mem_dc, TRANSPARENT);
        let canvas = Canvas { dc: buf.mem_dc, fonts, scale };
        draw(&canvas);
        let _ = BitBlt(screen_dc, left, top, w, h, Some(buf.mem_dc), left, top, SRCCOPY);
        let _ = ReleaseDC(Some(hwnd), screen_dc);
    }
    true
}
