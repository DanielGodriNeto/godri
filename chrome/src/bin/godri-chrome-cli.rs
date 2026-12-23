use std::fmt::Write as _;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::process::ExitCode;

use godri_chrome::headless::{self, Metric};
use godri_chrome::icons::{self, Icon};

fn usage() {
    eprintln!("usage: godri-chrome-cli <bench|pieces|icons> [options]");
    eprintln!("  bench  [--tabs N] [--iters N]");
    eprintln!("  pieces [--tabs N] [--iters N] [--json]");
    eprintln!("  icons  [--size 24] [--scale 1|2] [--out file.ppm]");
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

fn dispatch(args: &mut impl Iterator<Item = String>) -> Result<(), String> {
    let Some(cmd) = args.next() else {
        return Err("missing subcommand".into());
    };
    match cmd.as_str() {
        "bench" => run_bench(&mut *args),
        "pieces" => run_pieces(&mut *args),
        "icons" => run_icons(&mut *args),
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
