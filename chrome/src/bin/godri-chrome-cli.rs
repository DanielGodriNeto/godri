use std::cell::RefCell;
use std::fmt::Write as _;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::process::ExitCode;

use godri_chrome::headless::{self, Metric};
use godri_chrome::icons::{self, Icon};
use godri_chrome::{tabbar, toolbar, Align, ChromeState, Color, Font, Rect, Surface, Theme};

fn usage() {
    eprintln!("usage: godri-chrome-cli <bench|pieces|icons|toolbar> [options]");
    eprintln!("  bench  [--tabs N] [--iters N]");
    eprintln!("  pieces [--tabs N] [--iters N] [--json]");
    eprintln!("  icons  [--size 24] [--scale 1|2] [--out file.ppm]");
    eprintln!("  toolbar [--out-dir DIR] [--label NAME] [--scales 1,1.5,2] [--themes sumi,washi] [--tab-states]");
}

fn parse_num(args: &mut impl Iterator<Item = String>, flag: &str) -> Result<usize, String> {
    args.next()
        .and_then(|v| v.parse::<usize>().ok())
        .ok_or_else(|| format!("{flag} expects a positive integer"))
}

fn metric_line(m: &Metric) -> String {
    let total_ms = m.total_ns as f64 / 1_000_000.0;
    let per_op_us = m.per_op_ns() / 1_000.0;
    let mut line = format!(
        "{:<15} ops={:<6} total={:>9.3} ms  per_op={:>8.3} us",
        m.name,
        m.ops,
        total_ms,
        per_op_us
    );
    if m.commands > 0 {
        let _ = write!(
            line,
            "  cmds/op={:.1}",
            m.commands as f64 / m.ops.max(1) as f64
        );
    }
    line
}

fn run_bench(args: &mut impl Iterator<Item = String>) -> Result<(), String> {
    let mut tabs = 100usize;
    let mut iters = 100usize;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--tabs" => tabs = parse_num(&mut *args, "--tabs")?,
            "--iters" => iters = parse_num(&mut *args, "--iters")?,
            "-h" | "--help" => {
                usage();
                return Ok(());
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    if tabs == 0 || iters == 0 {
        return Err("--tabs and --iters must be >= 1".into());
    }
    let report = headless::run(tabs, iters);
    println!("godri-chrome headless: tabs={} iters={}", report.tabs, report.iters);
    for metric in report.metrics() {
        println!("{}", metric_line(&metric));
    }
    Ok(())
}

fn json_metric(m: &Metric) -> String {
    format!(
        "{{\"name\":\"{}\",\"ops\":{},\"total_ms\":{:.3},\"per_op_us\":{:.3},\"commands\":{},\"commands_per_op\":{:.3},\"checksum\":{}}}",
        m.name,
        m.ops,
        m.total_ns as f64 / 1_000_000.0,
        m.per_op_ns() / 1_000.0,
        m.commands,
        m.commands as f64 / m.ops.max(1) as f64,
        m.checksum
    )
}

fn run_pieces(args: &mut impl Iterator<Item = String>) -> Result<(), String> {
    let mut tabs = 100usize;
    let mut iters = 100usize;
    let mut json = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--tabs" => tabs = parse_num(&mut *args, "--tabs")?,
            "--iters" => iters = parse_num(&mut *args, "--iters")?,
            "--json" => json = true,
            "-h" | "--help" => {
                usage();
                return Ok(());
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    if tabs == 0 || iters == 0 {
        return Err("--tabs and --iters must be >= 1".into());
    }
    let report = headless::pieces(tabs, iters);
    if json {
        let rows: Vec<String> = report.metrics().iter().map(json_metric).collect();
        println!(
            "{{\"tabs\":{},\"iters\":{},\"metrics\":[{}]}}",
            report.tabs,
            report.iters,
            rows.join(",")
        );
    } else {
        println!("godri-chrome pieces: tabs={} iters={}", report.tabs, report.iters);
        for metric in report.metrics() {
            println!("{}", metric_line(&metric));
        }
    }
    Ok(())
}

fn run_icons(args: &mut impl Iterator<Item = String>) -> Result<(), String> {
    let mut size = 24usize;
    let mut scale = 1usize;
    let mut out = String::from("icons.ppm");
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--size" => size = parse_num(&mut *args, "--size")?,
            "--scale" => scale = parse_num(&mut *args, "--scale")?,
            "--out" => out = args.next().ok_or_else(|| "--out expects a path".to_string())?,
            "-h" | "--help" => {
                usage();
                return Ok(());
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    if size == 0 || size > 512 {
        return Err("--size must be between 1 and 512".into());
    }
    if scale != 1 && scale != 2 {
        return Err("--scale must be 1 or 2".into());
    }
    let px = (size * scale) as i32;
    let sw_px = godri_chrome::icons::stroke_px(px as f64);
    let count = Icon::ALL.len();
    let cols = 10usize.min(count.max(1));
    let rows = (count + cols - 1) / cols;
    let gap = ((px / 8).max(2)) as usize;
    let sheet_w = cols * px as usize + (cols + 1) * gap;
    let sheet_h = rows * px as usize + (rows + 1) * gap;

    let bg = (0x0eu32, 0x14u32, 0x18u32);
    let fg = (0xedu32, 0xe8u32, 0xdfu32);
    let mut img = vec![bg; sheet_w * sheet_h];
    let mut ink_pixels = 0usize;

    for (i, &icon) in Icon::ALL.iter().enumerate() {
        let col = i % cols;
        let row = i / cols;
        let x0 = gap + col * (px as usize + gap);
        let y0 = gap + row * (px as usize + gap);
        let mask = icons::coverage(icon, px, px, sw_px);
        for y in 0..px as usize {
            for x in 0..px as usize {
                let a = mask[y * px as usize + x];
                if a == 0 {
                    continue;
                }
                ink_pixels += 1;
                let t = a as f64 / 255.0;
                let p = &mut img[(y0 + y) * sheet_w + (x0 + x)];
                p.0 = (bg.0 as f64 + (fg.0 as f64 - bg.0 as f64) * t).round() as u32;
                p.1 = (bg.1 as f64 + (fg.1 as f64 - bg.1 as f64) * t).round() as u32;
                p.2 = (bg.2 as f64 + (fg.2 as f64 - bg.2 as f64) * t).round() as u32;
            }
        }
    }

    let file = File::create(&out).map_err(|e| format!("create {out}: {e}"))?;
    let mut w = BufWriter::new(file);
    writeln!(w, "P3\n{sheet_w} {sheet_h}\n255").map_err(|e| e.to_string())?;
    for y in 0..sheet_h {
        for x in 0..sheet_w {
            let p = img[y * sheet_w + x];
            write!(w, "{} {} {} ", p.0, p.1, p.2).map_err(|e| e.to_string())?;
        }
        writeln!(w).map_err(|e| e.to_string())?;
    }
    w.flush().map_err(|e| e.to_string())?;
    println!(
        "path={} size={}px logical={} scale={} icons={} sheet={}x{} ink_pixels={}",
        out, px, size, scale, count, sheet_w, sheet_h, ink_pixels
    );
    Ok(())
}

/// Traço usado pela Classic para um ícone de `side` pixels reais.
fn classic_stroke(side: f64) -> f64 {
    icons::stroke_px(side)
}

/// Superfície de software: pinta a barra Classic (`tabbar::draw` e
/// `toolbar::draw`) sem janela. Ícones seguem o mesmo caminho do app:
/// retângulo em pixels reais, traço pela regra da Classic e máscara
/// `icons::coverage`. Texto vira barra cinza (sem fonte no modo offscreen).
struct Raster {
    w: usize,
    h: usize,
    scale: f64,
    px: RefCell<Vec<u32>>,
    icons_log: RefCell<Vec<String>>,
}

impl Raster {
    fn new(w_log: f64, h_log: f64, scale: f64, bg: Color) -> Self {
        let w = (w_log * scale).round() as usize;
        let h = (h_log * scale).round() as usize;
        Self { w, h, scale, px: RefCell::new(vec![bg; w * h]), icons_log: RefCell::new(Vec::new()) }
    }

    fn put(&self, x: i32, y: i32, color: Color, a: f64) {
        if x < 0 || y < 0 || x as usize >= self.w || y as usize >= self.h || a <= 0.0 {
            return;
        }
        let mut px = self.px.borrow_mut();
        let dst = &mut px[y as usize * self.w + x as usize];
        let mix = |shift: u32| {
            let f = ((color >> shift) & 0xff) as f64;
            let b = ((*dst >> shift) & 0xff) as f64;
            (b + (f - b) * a.min(1.0)).round() as u32
        };
        *dst = mix(0) | (mix(8) << 8) | (mix(16) << 16);
    }

    fn dev(&self, v: f64) -> f64 {
        v * self.scale
    }

    fn seg(&self, x0: f64, y0: f64, x1: f64, y1: f64, width: f64, color: Color) {
        let (ax, ay, bx, by) = (self.dev(x0), self.dev(y0), self.dev(x1), self.dev(y1));
        let hw = self.dev(width) / 2.0;
        let (dx, dy) = (bx - ax, by - ay);
        let len2 = dx * dx + dy * dy;
        let minx = (ax.min(bx) - hw).floor() as i32;
        let maxx = (ax.max(bx) + hw).ceil() as i32;
        let miny = (ay.min(by) - hw).floor() as i32;
        let maxy = (ay.max(by) + hw).ceil() as i32;
        for py in miny..=maxy {
            for px in minx..=maxx {
                let (cx, cy) = (px as f64 + 0.5, py as f64 + 0.5);
                let t = if len2 == 0.0 { 0.0 } else { (((cx - ax) * dx + (cy - ay) * dy) / len2).clamp(0.0, 1.0) };
                let (qx, qy) = (ax + t * dx - cx, ay + t * dy - cy);
                if qx * qx + qy * qy <= hw * hw {
                    self.put(px, py, color, 1.0);
                }
            }
        }
    }

    fn fill_poly(&self, pts: &[(f64, f64)], color: Color) {
        let p: Vec<(f64, f64)> = pts.iter().map(|&(x, y)| (self.dev(x), self.dev(y))).collect();
        let (mut ymin, mut ymax) = (f64::MAX, f64::MIN);
        for &(_, y) in &p {
            ymin = ymin.min(y);
            ymax = ymax.max(y);
        }
        for py in ymin.floor() as i32..=ymax.ceil() as i32 {
            let yc = py as f64 + 0.5;
            let mut xs = Vec::new();
            for i in 0..p.len() {
                let (x0, y0) = p[i];
                let (x1, y1) = p[(i + 1) % p.len()];
                if (y0 <= yc && y1 > yc) || (y1 <= yc && y0 > yc) {
                    xs.push(x0 + (yc - y0) * (x1 - x0) / (y1 - y0));
                }
            }
            xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            for pair in xs.chunks(2) {
                if let [a, b] = pair {
                    for px in a.round() as i32..b.round() as i32 {
                        self.put(px, py, color, 1.0);
                    }
                }
            }
        }
    }
}

fn in_rrect(px: f64, py: f64, r: (f64, f64, f64, f64), rr: f64) -> bool {
    let (x0, y0, x1, y1) = r;
    if px < x0 || px > x1 || py < y0 || py > y1 {
        return false;
    }
    let cx = px.clamp(x0 + rr, (x1 - rr).max(x0 + rr));
    let cy = py.clamp(y0 + rr, (y1 - rr).max(y0 + rr));
    (px - cx).powi(2) + (py - cy).powi(2) <= rr * rr
}

impl Surface for Raster {
    fn fill_rect(&self, r: Rect, color: Color) {
        for py in self.dev(r.y).round() as i32..self.dev(r.bottom()).round() as i32 {
            for px in self.dev(r.x).round() as i32..self.dev(r.right()).round() as i32 {
                self.put(px, py, color, 1.0);
            }
        }
    }

    fn round_rect(&self, r: Rect, radius: f64, fill: Color, stroke: Option<Color>) {
        let d = (self.dev(r.x), self.dev(r.y), self.dev(r.right()), self.dev(r.bottom()));
        let rr = self.dev(radius);
        for py in d.1.floor() as i32..=d.3.ceil() as i32 {
            for px in d.0.floor() as i32..=d.2.ceil() as i32 {
                let (cx, cy) = (px as f64 + 0.5, py as f64 + 0.5);
                if !in_rrect(cx, cy, d, rr) {
                    continue;
                }
                match stroke {
                    Some(s) if !in_rrect(cx, cy, (d.0 + 1.0, d.1 + 1.0, d.2 - 1.0, d.3 - 1.0), (rr - 1.0).max(0.0)) => {
                        self.put(px, py, s, 1.0)
                    }
                    _ => self.put(px, py, fill, 1.0),
                }
            }
        }
    }

    fn text(&self, _font: Font, text: &str, r: Rect, color: Color, align: Align) {
        let w = self.text_width(_font, text).min(r.w);
        let x = match align {
            Align::Left => r.x,
            Align::Center => r.x + (r.w - w) / 2.0,
            Align::Right => r.right() - w,
        };
        let h = 6.0;
        let y = r.y + (r.h - h) / 2.0;
        for py in self.dev(y).round() as i32..self.dev(y + h).round() as i32 {
            for px in self.dev(x).round() as i32..self.dev(x + w).round() as i32 {
                self.put(px, py, color, 0.55);
            }
        }
    }

    fn line(&self, x0: f64, y0: f64, x1: f64, y1: f64, color: Color, width: f64) {
        self.seg(x0, y0, x1, y1, width, color);
    }

    fn polyline(&self, pts: &[(f64, f64)], color: Color, width: f64) {
        for w in pts.windows(2) {
            self.seg(w[0].0, w[0].1, w[1].0, w[1].1, width, color);
        }
    }

    fn polygon(&self, pts: &[(f64, f64)], fill: Option<Color>, stroke: Option<(Color, f64)>) {
        if let Some(c) = fill {
            self.fill_poly(pts, c);
        }
        if let Some((c, width)) = stroke {
            for i in 0..pts.len() {
                let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
                self.seg(a.0, a.1, b.0, b.1, width, c);
            }
        }
    }

    fn circle(&self, cx: f64, cy: f64, r: f64, fill: Option<Color>, stroke: Option<(Color, f64)>) {
        let ring: Vec<(f64, f64)> = (0..=48)
            .map(|i| {
                let t = i as f64 / 48.0 * std::f64::consts::TAU;
                (cx + r * t.cos(), cy + r * t.sin())
            })
            .collect();
        if let Some(c) = fill {
            self.fill_poly(&ring[..48], c);
        }
        if let Some((c, width)) = stroke {
            self.polyline(&ring, c, width);
        }
    }

    fn arc(&self, _rect: Rect, sx: f64, sy: f64, ex: f64, ey: f64, color: Color, width: f64) {
        self.seg(sx, sy, ex, ey, width, color);
    }

    fn draw_icon(&self, icon: Icon, b: Rect, color: Color) {
        let (x0, y0) = (self.dev(b.x).round() as i32, self.dev(b.y).round() as i32);
        let (x1, y1) = (self.dev(b.right()).round() as i32, self.dev(b.bottom()).round() as i32);
        let (w, h) = (x1 - x0, y1 - y0);
        if w <= 0 || h <= 0 {
            return;
        }
        let sw = classic_stroke(w.min(h) as f64);
        let sw16 = (sw * 16.0).round().max(1.0) / 16.0;
        let cov = icons::coverage(icon, w, h, sw16);
        for y in 0..h {
            for x in 0..w {
                let a = cov[(y * w + x) as usize];
                if a > 0 {
                    self.put(x0 + x, y0 + y, color, a as f64 / 255.0);
                }
            }
        }
        self.icons_log.borrow_mut().push(format!(
            "{:<12} rect=({:.0},{:.0},{:.0},{:.0}) dev={}x{} sw={:.3}",
            icon.name(),
            b.x,
            b.y,
            b.w,
            b.h,
            w,
            h,
            sw16
        ));
    }
}

fn write_ppm(path: &str, r: &Raster) -> Result<(), String> {
    let file = File::create(path).map_err(|e| format!("create {path}: {e}"))?;
    let mut w = BufWriter::new(file);
    writeln!(w, "P6\n{} {}\n255", r.w, r.h).map_err(|e| e.to_string())?;
    for &p in r.px.borrow().iter() {
        w.write_all(&[(p & 0xff) as u8, ((p >> 8) & 0xff) as u8, ((p >> 16) & 0xff) as u8])
            .map_err(|e| e.to_string())?;
    }
    w.flush().map_err(|e| e.to_string())
}

/// Estado de exemplo: três abas, a do meio ativa, página com histórico.
fn toolbar_sample_state(tab_states: bool) -> ChromeState {
    let mut state = ChromeState::default();
    state.open_tab("Início");
    state.open_tab("Documentação do Godri");
    state.open_tab("Notas");
    let active = state.snap.tabs.iter().find(|t| t.active).map(|t| t.id);
    state.snap.active_id = active;
    state.snap.active_url = "https://example.com/docs".to_string();
    state.snap.can_back = true;
    state.snap.can_forward = false;
    state.snap.loading = false;
    if tab_states {
        // Audible tab (sound icon) and private tab (padlock) for the icon review.
        for tab in state.snap.tabs.iter_mut() {
            if tab.title == "Documentação do Godri" {
                tab.audible = true;
            }
            if tab.title == "Notas" {
                tab.private = true;
            }
        }
    }
    state
}

fn run_toolbar(args: &mut impl Iterator<Item = String>) -> Result<(), String> {
    let mut out_dir = ".".to_string();
    let mut label = "frame".to_string();
    let mut scales = vec![1.0f64];
    let mut themes = vec!["sumi".to_string(), "washi".to_string()];
    let mut width = 1000.0f64;
    let mut tab_states = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--out-dir" => out_dir = args.next().ok_or("--out-dir expects a path")?,
            "--label" => label = args.next().ok_or("--label expects a name")?,
            "--scales" => {
                let v = args.next().ok_or("--scales expects a list")?;
                scales = v
                    .split(',')
                    .map(|s| s.trim().parse::<f64>().map_err(|_| format!("bad scale: {s}")))
                    .collect::<Result<_, _>>()?;
            }
            "--themes" => {
                let v = args.next().ok_or("--themes expects a list")?;
                themes = v.split(',').map(|s| s.trim().to_string()).collect();
            }
            "--tab-states" => tab_states = true,
            "--width" => width = args.next().and_then(|v| v.parse().ok()).ok_or("--width expects a number")?,
            "-h" | "--help" => {
                usage();
                return Ok(());
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    for name in &themes {
        let theme = match name.as_str() {
            "sumi" => Theme::sumi_dark(),
            "washi" => Theme::washi_light(),
            other => return Err(format!("unknown theme: {other}")),
        };
        for &scale in &scales {
            let state = toolbar_sample_state(tab_states);
            let (tb, nb) = (theme.tabbar_h(), theme.toolbar_h());
            let r = Raster::new(width, tb + nb, scale, theme.bg0);
            tabbar::draw(&r, Rect::new(0.0, 0.0, width, tb), &state, &theme);
            toolbar::draw(&r, Rect::new(0.0, tb, width, nb), &state, &theme);
            let path = format!("{out_dir}/{label}_{name}_{}.ppm", (scale * 100.0).round() as u32);
            write_ppm(&path, &r)?;
            println!("path={path} device={}x{} scale={scale}", r.w, r.h);
            for line in r.icons_log.borrow().iter() {
                println!("  {name} @{scale}: {line}");
            }
        }
    }
    Ok(())
}

fn dispatch(args: &mut impl Iterator<Item = String>) -> Result<(), String> {
    let Some(cmd) = args.next() else {
        return Err("missing subcommand".into());
    };
    match cmd.as_str() {
        "bench" => run_bench(&mut *args),
        "pieces" => run_pieces(&mut *args),
        "icons" => run_icons(&mut *args),
        "toolbar" => run_toolbar(&mut *args),
        "-h" | "--help" => {
            usage();
            Ok(())
        }
        other => Err(format!("unknown subcommand: {other}")),
    }
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    match dispatch(&mut args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            usage();
            ExitCode::from(2)
        }
    }
}
