//! Double-buffered Win32 GDI drawing primitives (`< 1 ms` startup, ClearType text).
//! GDI objects and icon masks are cached per context; painting is clipped to the
//! damaged rectangles so edits, hover and scrolling only copy the affected area.

use std::cell::RefCell;
use std::collections::HashMap;

use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Gdi::{
    AlphaBlend, Arc, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateDIBSection,
    CreateFontW, CreatePen, CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, Ellipse,
    ExtCreatePen, FillRect, GetDC, GetStockObject, GetTextExtentPoint32W, IntersectClipRect,
    LineTo, MoveToEx, Polygon, Polyline, ReleaseDC, RestoreDC, RoundRect, SaveDC, SelectObject,
    SetBkMode, SetTextColor, AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER,
    BLENDFUNCTION, BS_SOLID, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET,
    DIB_RGB_COLORS, DRAW_TEXT_FORMAT, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX,
    DT_RIGHT, DT_SINGLELINE, DT_VCENTER, FF_SWISS, HBITMAP, HBRUSH, HDC, HFONT, HGDIOBJ, HPEN,
    LOGBRUSH, NULL_BRUSH, NULL_PEN, OUT_DEFAULT_PRECIS, PS_ENDCAP_ROUND, PS_GEOMETRIC,
    PS_JOIN_ROUND, PS_SOLID, SRCCOPY, TRANSPARENT,
};

use super::icons::Icon;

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

    pub fn intersect(self, other: Rect) -> Option<Rect> {
        let x0 = self.x.max(other.x);
        let y0 = self.y.max(other.y);
        let x1 = self.right().min(other.right());
        let y1 = self.bottom().min(other.bottom());
        if x1 > x0 && y1 > y0 {
            Some(Rect::new(x0, y0, x1 - x0, y1 - y0))
        } else {
            None
        }
    }
}

/// Accumulates logical dirty regions between frames. More than a handful of
/// rectangles falls back to a full repaint.
#[derive(Clone, Debug, Default)]
pub struct Damage {
    pub full: bool,
    pub rects: Vec<Rect>,
}

impl Damage {
    pub fn mark_full(&mut self) {
        self.full = true;
        self.rects.clear();
    }

    pub fn add(&mut self, r: Rect) {
        if self.full || r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        self.rects.push(r);
        if self.rects.len() > 16 {
            self.mark_full();
        }
    }

    pub fn has_damage(&self) -> bool {
        self.full || !self.rects.is_empty()
    }
}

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

fn capacity_round(v: i32) -> i32 {
    (((v.max(1) + 127) / 128) * 128).max(1)
}

impl GdiBackbuffer {
    /// Reuses the persistent bitmap while it is large enough; grows with 128px
    /// capacity rounding so dragging a window does not reallocate every frame.
    pub fn ensure(slot: &mut Option<Self>, screen_dc: HDC, w: i32, h: i32) -> Option<HDC> {
        let (w, h) = (w.max(1), h.max(1));
        if let Some(buf) = slot {
            if buf.size.0 >= w && buf.size.1 >= h {
                return Some(buf.mem_dc);
            }
        }
        *slot = None;
        let (cw, ch) = (capacity_round(w), capacity_round(h));
        unsafe {
            let mem_dc = CreateCompatibleDC(Some(screen_dc));
            if mem_dc.is_invalid() {
                return None;
            }
            let bmp = CreateCompatibleBitmap(screen_dc, cw, ch);
            if bmp.is_invalid() {
                let _ = DeleteDC(mem_dc);
                return None;
            }
            let old_bmp = SelectObject(mem_dc, HGDIOBJ(bmp.0));
            *slot = Some(Self { mem_dc, bmp, old_bmp, size: (cw, ch) });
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct IconKey {
    icon: Icon,
    w: i32,
    h: i32,
    sw16: i32,
    color: u32,
}

struct IconBitmap {
    dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
}

impl Drop for IconBitmap {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(HGDIOBJ(self.bmp.0));
            let _ = DeleteDC(self.dc);
        }
    }
}

/// Upper bound on cached text widths; the cache is cleared when reached so dynamic
/// strings (such as the omnibox) cannot grow it without limit.
const MAX_TEXT_WIDTHS: usize = 1024;

/// Per-window GDI resource cache: brushes, pens, text widths and anti-aliased
/// icon masks. Cleared on DPI/scale changes and on drop.
#[derive(Default)]
pub struct GdiCache {
    brushes: HashMap<u32, HBRUSH>,
    pens: HashMap<(u32, u32), HPEN>,
    text_w: HashMap<(usize, String), f64>,
    icons: HashMap<IconKey, IconBitmap>,
}

impl GdiCache {
    fn brush(&mut self, color: COLORREF) -> HBRUSH {
        if let Some(&b) = self.brushes.get(&color.0) {
            return b;
        }
        let b = unsafe { CreateSolidBrush(color) };
        self.brushes.insert(color.0, b);
        b
    }

    fn pen(&mut self, color: COLORREF, px_width: u32) -> HPEN {
        let key = (color.0, px_width.max(1));
        if let Some(&p) = self.pens.get(&key) {
            return p;
        }
        let lb = LOGBRUSH { lbStyle: BS_SOLID, lbColor: color, lbHatch: 0 };
        let style = PS_GEOMETRIC.0 | PS_SOLID.0 | PS_ENDCAP_ROUND.0 | PS_JOIN_ROUND.0;
        let p = unsafe {
            ExtCreatePen(windows::Win32::Graphics::Gdi::PEN_STYLE(style), key.1, &lb, None)
        };
        self.pens.insert(key, p);
        p
    }

    fn solid_pen(&mut self, color: COLORREF) -> HPEN {
        let key = (color.0, 0);
        if let Some(&p) = self.pens.get(&key) {
            return p;
        }
        let p = unsafe { CreatePen(PS_SOLID, 1, color) };
        self.pens.insert(key, p);
        p
    }

    pub fn clear(&mut self) {
        self.icons.clear();
        self.text_w.clear();
        unsafe {
            for (_, p) in self.pens.drain() {
                let _ = DeleteObject(HGDIOBJ(p.0));
            }
            for (_, b) in self.brushes.drain() {
                let _ = DeleteObject(HGDIOBJ(b.0));
            }
        }
    }
}

impl Drop for GdiCache {
    fn drop(&mut self) {
        self.clear();
    }
}

fn build_icon_bitmap(target: HDC, key: IconKey) -> Option<IconBitmap> {
    let (w, h) = (key.w.max(1), key.h.max(1));
    unsafe {
        let mem_dc = CreateCompatibleDC(Some(target));
        if mem_dc.is_invalid() {
            return None;
        }
        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: (w * h * 4) as u32,
            ..Default::default()
        };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let Ok(bmp) = CreateDIBSection(Some(mem_dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
            let _ = DeleteDC(mem_dc);
            return None;
        };
        if bits.is_null() {
            let _ = DeleteObject(HGDIOBJ(bmp.0));
            let _ = DeleteDC(mem_dc);
            return None;
        }
        let r = (key.color & 0xff) as u32;
        let g = ((key.color >> 8) & 0xff) as u32;
        let b = ((key.color >> 16) & 0xff) as u32;
        let cov = super::icons::coverage(key.icon, w, h, key.sw16 as f64 / 16.0);
        let pixels = std::slice::from_raw_parts_mut(bits as *mut u8, (w * h * 4) as usize);
        for (i, &a8) in cov.iter().enumerate() {
            let a = a8 as u32;
            let o = i * 4;
            pixels[o] = (b * a / 255) as u8;
            pixels[o + 1] = (g * a / 255) as u8;
            pixels[o + 2] = (r * a / 255) as u8;
            pixels[o + 3] = a8;
        }
        let old = SelectObject(mem_dc, HGDIOBJ(bmp.0));
        Some(IconBitmap { dc: mem_dc, bmp, old })
    }
}

pub struct Canvas<'a> {
    pub dc: HDC,
    pub fonts: &'a Fonts,
    pub scale: f64,
    pub cache: &'a RefCell<GdiCache>,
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

    /// Restricts drawing to `r` for the duration of `f`, then restores the DC clip.
    pub fn with_clip<F: FnOnce()>(&self, r: Rect, f: F) {
        let pr = self.px_rect(r);
        if pr.right <= pr.left || pr.bottom <= pr.top {
            return;
        }
        unsafe {
            let saved = SaveDC(self.dc);
            if saved != 0 {
                let _ = IntersectClipRect(self.dc, pr.left, pr.top, pr.right, pr.bottom);
                f();
                let _ = RestoreDC(self.dc, saved);
            } else {
                f();
            }
        }
    }

    pub fn fill_rect(&self, r: Rect, color: COLORREF) {
        let pr = self.px_rect(r);
        if pr.right <= pr.left || pr.bottom <= pr.top {
            return;
        }
        let br = self.cache.borrow_mut().brush(color);
        unsafe {
            let _ = FillRect(self.dc, &pr, br);
        }
    }

    pub fn round_rect(&self, r: Rect, radius: f64, fill: COLORREF, stroke: Option<COLORREF>) {
        let pr = self.px_rect(r);
        if pr.right <= pr.left || pr.bottom <= pr.top {
            return;
        }
        let d = (self.px(radius) * 2).max(0);
        let (br, pen) = {
            let mut cache = self.cache.borrow_mut();
            let br = cache.brush(fill);
            let pen = stroke.map(|c| cache.solid_pen(c));
            (br, pen)
        };
        unsafe {
            let old_br = SelectObject(self.dc, HGDIOBJ(br.0));
            let old_pen = match pen {
                Some(p) => SelectObject(self.dc, HGDIOBJ(p.0)),
                None => SelectObject(self.dc, GetStockObject(NULL_PEN)),
            };
            let _ = RoundRect(self.dc, pr.left, pr.top, pr.right, pr.bottom, d, d);
            SelectObject(self.dc, old_pen);
            SelectObject(self.dc, old_br);
        }
    }

    pub fn text_width(&self, font: HFONT, text: &str) -> f64 {
        if text.is_empty() {
            return 0.0;
        }
        let key = (font.0 as usize, text.to_string());
        if let Some(&w) = self.cache.borrow().text_w.get(&key) {
            return w;
        }
        let w = unsafe {
            let old_font = SelectObject(self.dc, HGDIOBJ(font.0));
            let utf16: Vec<u16> = text.encode_utf16().collect();
            let mut size = SIZE::default();
            let _ = GetTextExtentPoint32W(self.dc, &utf16, &mut size);
            SelectObject(self.dc, old_font);
            size.cx as f64 / self.scale
        };
        let mut cache = self.cache.borrow_mut();
        if cache.text_w.len() >= MAX_TEXT_WIDTHS {
            cache.text_w.clear();
        }
        cache.text_w.insert(key, w);
        w
    }

    pub fn text(&self, font: HFONT, text: &str, r: Rect, color: COLORREF, align: Align) {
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
            SetTextColor(self.dc, color);
            let mut utf16: Vec<u16> = text.encode_utf16().collect();
            let flags = DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX | a;
            let _ = DrawTextW(self.dc, &mut utf16, &mut pr, DRAW_TEXT_FORMAT(flags.0));
            SelectObject(self.dc, old_font);
        }
    }

    /// Draws an anti-aliased vector icon from the canonical 24x24 path table.
    pub fn draw_icon(&self, icon: Icon, bounds: Rect, color: COLORREF) {
        let pr = self.px_rect(bounds);
        let (w, h) = (pr.right - pr.left, pr.bottom - pr.top);
        if w <= 0 || h <= 0 {
            return;
        }
        let side = w.min(h) as f64;
        let sw_px = (1.6 * side / 24.0).max(1.0);
        let key = IconKey {
            icon,
            w,
            h,
            sw16: (sw_px * 16.0).round().max(1.0) as i32,
            color: color.0,
        };
        let mut cache = self.cache.borrow_mut();
        if !cache.icons.contains_key(&key) {
            if let Some(ib) = build_icon_bitmap(self.dc, key) {
                cache.icons.insert(key, ib);
            }
        }
        let Some(ib) = cache.icons.get(&key) else { return };
        let ftn = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        unsafe {
            let _ = AlphaBlend(self.dc, pr.left, pr.top, w, h, ib.dc, 0, 0, w, h, ftn);
        }
    }

    fn geo_pen(&self, color: COLORREF, width: f64) -> HPEN {
        let px_w = (width * self.scale).round().max(1.0) as u32;
        self.cache.borrow_mut().pen(color, px_w)
    }

    pub fn line(&self, x0: f64, y0: f64, x1: f64, y1: f64, color: COLORREF, width: f64) {
        let pen = self.geo_pen(color, width);
        unsafe {
            let old = SelectObject(self.dc, HGDIOBJ(pen.0));
            let _ = MoveToEx(self.dc, self.px(x0), self.px(y0), None);
            let _ = LineTo(self.dc, self.px(x1), self.px(y1));
            SelectObject(self.dc, old);
        }
    }

    pub fn polyline(&self, pts: &[(f64, f64)], color: COLORREF, width: f64) {
        if pts.len() < 2 {
            return;
        }
        let gdi: Vec<POINT> = pts.iter().map(|&(x, y)| POINT { x: self.px(x), y: self.px(y) }).collect();
        let pen = self.geo_pen(color, width);
        unsafe {
            let old = SelectObject(self.dc, HGDIOBJ(pen.0));
            let _ = Polyline(self.dc, &gdi);
            SelectObject(self.dc, old);
        }
    }

    pub fn polygon(&self, pts: &[(f64, f64)], fill: Option<COLORREF>, stroke: Option<(COLORREF, f64)>) {
        if pts.len() < 3 {
            return;
        }
        let gdi: Vec<POINT> = pts.iter().map(|&(x, y)| POINT { x: self.px(x), y: self.px(y) }).collect();
        let br = fill.map(|c| self.cache.borrow_mut().brush(c));
        let pen = stroke.map(|(c, w)| self.geo_pen(c, w));
        unsafe {
            let old_br = match br {
                Some(b) => SelectObject(self.dc, HGDIOBJ(b.0)),
                None => SelectObject(self.dc, GetStockObject(NULL_BRUSH)),
            };
            let old_pen = match pen {
                Some(p) => SelectObject(self.dc, HGDIOBJ(p.0)),
                None => SelectObject(self.dc, GetStockObject(NULL_PEN)),
            };
            let _ = Polygon(self.dc, &gdi);
            SelectObject(self.dc, old_pen);
            SelectObject(self.dc, old_br);
        }
    }

    pub fn circle(&self, cx: f64, cy: f64, r: f64, fill: Option<COLORREF>, stroke: Option<(COLORREF, f64)>) {
        let (l, t, ri, b) = (self.px(cx - r), self.px(cy - r), self.px(cx + r), self.px(cy + r));
        let br = fill.map(|c| self.cache.borrow_mut().brush(c));
        let pen = stroke.map(|(c, w)| self.geo_pen(c, w));
        unsafe {
            let old_br = match br {
                Some(b) => SelectObject(self.dc, HGDIOBJ(b.0)),
                None => SelectObject(self.dc, GetStockObject(NULL_BRUSH)),
            };
            let old_pen = match pen {
                Some(p) => SelectObject(self.dc, HGDIOBJ(p.0)),
                None => SelectObject(self.dc, GetStockObject(NULL_PEN)),
            };
            let _ = Ellipse(self.dc, l, t, ri, b);
            SelectObject(self.dc, old_pen);
            SelectObject(self.dc, old_br);
        }
    }

    pub fn arc(&self, rect: Rect, sx: f64, sy: f64, ex: f64, ey: f64, color: COLORREF, width: f64) {
        let pr = self.px_rect(rect);
        let pen = self.geo_pen(color, width);
        unsafe {
            let old = SelectObject(self.dc, HGDIOBJ(pen.0));
            let _ = Arc(self.dc, pr.left, pr.top, pr.right, pr.bottom, self.px(sx), self.px(sy), self.px(ex), self.px(ey));
            SelectObject(self.dc, old);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// Runs one frame clipped to `damage` (logical rectangles). Empty damage on an
/// already painted window skips work; an explicit full damage passes the whole
/// window. Only the damaged physical rectangles are copied to the screen.
pub fn begin_frame<F: FnMut(&Canvas<'_>)>(
    hwnd: HWND,
    px_w: i32,
    px_h: i32,
    scale: f64,
    fonts: &Fonts,
    backbuffer: &mut Option<GdiBackbuffer>,
    cache: &RefCell<GdiCache>,
    damage: &Damage,
    mut draw: F,
) {
    let mut rects: Vec<RECT> = Vec::new();
    let clamp_rect = |l: f64, t: f64, r: f64, b: f64| -> Option<RECT> {
        let pr = RECT {
            left: (l * scale).floor().max(0.0).min(px_w as f64) as i32,
            top: (t * scale).floor().max(0.0).min(px_h as f64) as i32,
            right: (r * scale).ceil().max(0.0).min(px_w as f64) as i32,
            bottom: (b * scale).ceil().max(0.0).min(px_h as f64) as i32,
        };
        (pr.right > pr.left && pr.bottom > pr.top).then_some(pr)
    };
    if damage.full || damage.rects.is_empty() {
        rects.push(RECT { left: 0, top: 0, right: px_w.max(1), bottom: px_h.max(1) });
    } else {
        for r in &damage.rects {
            if let Some(pr) = clamp_rect(r.x, r.y, r.right(), r.bottom()) {
                rects.push(pr);
            }
        }
    }
    if rects.is_empty() {
        return;
    }
    unsafe {
        let screen_dc = GetDC(Some(hwnd));
        if screen_dc.is_invalid() {
            return;
        }
        if let Some(dc) = GdiBackbuffer::ensure(backbuffer, screen_dc, px_w, px_h) {
            let _ = SetBkMode(dc, TRANSPARENT);
            let canvas = Canvas { dc, fonts, scale, cache };
            for pr in rects {
                let saved = SaveDC(dc);
                if saved != 0 {
                    let _ = IntersectClipRect(dc, pr.left, pr.top, pr.right, pr.bottom);
                    draw(&canvas);
                    let _ = RestoreDC(dc, saved);
                } else {
                    draw(&canvas);
                }
                let w = pr.right - pr.left;
                let h = pr.bottom - pr.top;
                let _ = BitBlt(screen_dc, pr.left, pr.top, w, h, Some(dc), pr.left, pr.top, SRCCOPY);
            }
        }
        let _ = ReleaseDC(Some(hwnd), screen_dc);
    }
}
