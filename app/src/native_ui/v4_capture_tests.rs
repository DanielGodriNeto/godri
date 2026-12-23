//! Captura sem janela da faixa de abas v4: desenha com o Canvas GDI real em um
//! DC de memória e grava BMP em `GODRI_CAPTURE_DIR`. `#[ignore]`: só roda com
//! `cargo test -- --ignored v4_capture` e a variável definida.

use super::canvas::{Canvas, Fonts, GdiCache};
use super::*;
use std::cell::RefCell;
use std::ffi::c_void;
use std::path::Path;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GdiFlush, SelectObject, SetBkMode, TRANSPARENT, BITMAPINFO, BITMAPINFOHEADER,
    DIB_RGB_COLORS, HGDIOBJ,
};

struct Case {
    name: &'static str,
    pos: TabsPosition,
    scale: f64,
    w: f64,
    h: f64,
    theme: fn() -> Theme,
    /// Wheel delta on the tab list before drawing; zero keeps it at the top.
    scroll: f64,
    drawer: bool,
    active_http: bool,
}

fn sumi() -> Theme {
    Theme::sumi_dark()
}

fn washi() -> Theme {
    Theme::washi_light()
}

fn cases() -> Vec<Case> {
    let base = |name, pos, scale| Case { name, pos, scale, w: 1280.0, h: 800.0, theme: sumi, scroll: 0.0, drawer: false, active_http: false };
    vec![
        base("top-100", TabsPosition::Top, 1.0),
        base("top-150", TabsPosition::Top, 1.5),
        base("left-100", TabsPosition::Left, 1.0),
        base("left-150", TabsPosition::Left, 1.5),
        base("bottom-100", TabsPosition::Bottom, 1.0),
        base("bottom-150", TabsPosition::Bottom, 1.5),
        base("right-100", TabsPosition::Right, 1.0),
        base("right-150", TabsPosition::Right, 1.5),
        Case { name: "left-100-rolada-meio", scroll: 300.0, ..base("", TabsPosition::Left, 1.0) },
        Case { name: "left-100-rolada-fim", scroll: 100_000.0, ..base("", TabsPosition::Left, 1.0) },
        Case { name: "left-100-so-icones", w: 1000.0, ..base("", TabsPosition::Left, 1.0) },
        Case { name: "right-100-gaveta", drawer: true, ..base("", TabsPosition::Right, 1.0) },
        Case { name: "left-100-washi", theme: washi, ..base("", TabsPosition::Left, 1.0) },
        Case { name: "left-100-640x480", w: 640.0, h: 480.0, ..base("", TabsPosition::Left, 1.0) },
        Case { name: "left-100-ativa-http", active_http: true, ..base("", TabsPosition::Left, 1.0) },
        Case { name: "left-125-ativa-http", active_http: true, ..base("", TabsPosition::Left, 1.25) },
        Case { name: "left-150-ativa-http", active_http: true, ..base("", TabsPosition::Left, 1.5) },
        Case { name: "left-175-ativa-http", active_http: true, ..base("", TabsPosition::Left, 1.75) },
        Case { name: "left-200-ativa-http", active_http: true, ..base("", TabsPosition::Left, 2.0) },
        Case { name: "left-640-ativa-http", w: 640.0, active_http: true, ..base("", TabsPosition::Left, 1.0) },
    ]
}

/// 40 tabs: short and long titles, 6 pinned, one private, one plain http.
/// Tab 25 is active unless the case asks for the http one (tab 12).
/// Goes through `sync_tabs`, the same snapshot path the app uses.
fn build_state(case: &Case) -> ChromeState {
    let active = if case.active_http { 12 } else { 25 };
    let tabs: Vec<TabView> = (0..40u32)
        .map(|i| {
            let title = if i % 3 == 0 {
                format!("Aba {i}")
            } else {
                format!("Título longo de pesquisa número {i} com texto extra para cortar")
            };
            let url = if i == 12 { "http://exemplo.test/".to_string() } else { format!("https://example.com/{i}") };
            let mut tab = tab_view(i + 1, title, url);
            tab.active = i as usize == active;
            tab.pinned = i < 6;
            tab.private = i == 10;
            tab
        })
        .collect();
    let mut state = ChromeState { shell: layout::Shell::V4, ..ChromeState::default() };
    state.sync_tabs(&tabs, false, None);
    if case.drawer {
        state.active_panel = Some(PanelKind::Bookmarks);
    }
    state
}

fn tab_view(id: u32, title: String, url: String) -> TabView {
    TabView {
        id,
        url,
        title,
        engine: "servo",
        active: false,
        pinned: false,
        hibernated: false,
        loading: false,
        group: None,
        group_suggested: false,
        group_why: Vec::new(),
        workspace: "Geral".into(),
        zoom: 1.0,
        agent: false,
        private: false,
        reader: false,
        tiled: false,
        tab_mb: None,
        hover_url: None,
        can_back: true,
        can_forward: false,
        audible: false,
        muted: false,
        blocked: 0,
        agent_waiting: None,
        agent_waiting_by: None,
    }
}

fn render(case: &Case) -> Vec<u8> {
    let px_w = (case.w * case.scale).round() as i32;
    let px_h = (case.h * case.scale).round() as i32;
    let theme = (case.theme)();
    let mut state = build_state(case);
    state.scale = case.scale;
    let _ = state.set_tabs_position(case.pos);
    state.update_scroll_bounds(case.w, case.h, &theme);
    slices::relayout(&mut state, case.w, case.h, &theme);
    if case.scroll != 0.0 {
        let tabs = state.regions(case.w, case.h, &theme).tabs;
        godri_chrome::tabbar::v4::scroll_by(&mut state, tabs, &theme, case.scroll);
    }
    let fonts = Fonts::create(case.scale);
    let cache = RefCell::new(GdiCache::default());
    let mut bytes = vec![0u8; (px_w * px_h * 4) as usize];
    unsafe {
        let mem = CreateCompatibleDC(None);
        // A fresh DC is OPAQUE with white background: each text would get a white box.
        let _ = SetBkMode(mem, TRANSPARENT);
        let bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: px_w,
                biHeight: -px_h,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut c_void = std::ptr::null_mut();
        let bmp = CreateDIBSection(Some(mem), &bi, DIB_RGB_COLORS, &mut bits, None, 0).expect("DIB");
        let old = SelectObject(mem, HGDIOBJ(bmp.0));
        {
            let canvas = Canvas { dc: mem, fonts: &fonts, scale: case.scale, cache: &cache };
            let regions = state.regions(case.w, case.h, &theme);
            canvas.fill_rect(Rect::new(0.0, 0.0, case.w, case.h), theme.bg0);
            let cr = shell_v4::page(&regions);
            if state.snap.active_url.starts_with("godri://") {
                startpage::draw(&canvas, cr, &state, &theme);
            } else {
                canvas.fill_rect(cr, theme.bg1);
            }
            shell_v4::draw(&canvas, &state, &regions, &theme);
            slices::draw(&canvas, &state, &theme);
            shell_v4::draw_suggestions(&canvas, &state, &regions, &theme);
        }
        let _ = GdiFlush();
        let src = std::slice::from_raw_parts(bits as *const u8, bytes.len());
        bytes.copy_from_slice(src);
        SelectObject(mem, old);
        let _ = DeleteObject(HGDIOBJ(bmp.0));
        let _ = DeleteDC(mem);
    }
    bytes
}

/// Writes a 32 bpp BMP. The buffer is top-down BGRA; BMP stores rows bottom-up.
fn write_bmp(path: &Path, bgra: &[u8], w: i32, h: i32) {
    let row = (w * 4) as usize;
    let size = row * h as usize;
    let mut out = Vec::with_capacity(54 + size);
    out.extend_from_slice(b"BM");
    out.extend((54u32 + size as u32).to_le_bytes());
    out.extend([0u8; 4]);
    out.extend(54u32.to_le_bytes());
    out.extend(40u32.to_le_bytes());
    out.extend(w.to_le_bytes());
    out.extend(h.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(32u16.to_le_bytes());
    out.extend([0u8; 24]);
    for y in (0..h as usize).rev() {
        out.extend_from_slice(&bgra[y * row..(y + 1) * row]);
    }
    std::fs::write(path, out).expect("write bmp");
}

#[test]
#[ignore = "gera imagens das abas v4; exige GODRI_CAPTURE_DIR"]
fn v4_capture_tab_cases() {
    let dir = std::env::var("GODRI_CAPTURE_DIR").expect("GODRI_CAPTURE_DIR");
    std::fs::create_dir_all(&dir).expect("dir");
    for case in cases() {
        let bytes = render(&case);
        let w = (case.w * case.scale).round() as i32;
        let h = (case.h * case.scale).round() as i32;
        write_bmp(&Path::new(&dir).join(format!("{}.bmp", case.name)), &bytes, w, h);
    }
}

#[test]
#[ignore = "mede a largura real dos rótulos de segurança; só imprime"]
fn v4_medir_rotulos_seguranca() {
    for scale in [1.0, 1.5] {
        let fonts = Fonts::create(scale);
        let cache = RefCell::new(GdiCache::default());
        unsafe {
            let mem = CreateCompatibleDC(None);
            let canvas = Canvas { dc: mem, fonts: &fonts, scale, cache: &cache };
            for label in ["Não seguro", "Certificado inválido"] {
                eprintln!("MEDIDA scale={scale} font=Small label={label:?} w={:.2}", godri_chrome::Surface::text_width(&canvas, godri_chrome::Font::Small, label));
            }
            let _ = DeleteDC(mem);
        }
    }
}
