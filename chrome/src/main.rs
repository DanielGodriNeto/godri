use std::process::ExitCode;

use godri_chrome::headless;

fn usage() {
    eprintln!("usage: godri-chrome [--tabs N] [--iters N]");
    eprintln!("headless timing for layout, draw, open, switch and close N tabs");
}

fn main() -> ExitCode {
    let mut tabs = 100usize;
    let mut iters = 100usize;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--tabs" => {
                let Some(value) = args.next().and_then(|v| v.parse::<usize>().ok()) else {
                    usage();
                    return ExitCode::from(2);
                };
                tabs = value;
            }
            "--iters" => {
                let Some(value) = args.next().and_then(|v| v.parse::<usize>().ok()) else {
                    usage();
                    return ExitCode::from(2);
                };
                iters = value;
            }
            "-h" | "--help" => {
                usage();
                return ExitCode::SUCCESS;
            }
            other => {
                eprintln!("unknown argument: {other}");
                usage();
                return ExitCode::from(2);
            }
        }
    }
    if tabs == 0 || iters == 0 {
        eprintln!("--tabs and --iters must be >= 1");
        return ExitCode::from(2);
    }

    let report = headless::run(tabs, iters);
    println!("godri-chrome headless: tabs={} iters={}", report.tabs, report.iters);
    for metric in report.metrics() {
        let total_ms = metric.total_ns as f64 / 1_000_000.0;
        let per_op_us = metric.per_op_ns() / 1_000.0;
        let commands = if metric.commands > 0 {
            format!(" cmds/op={:.1}", metric.commands as f64 / metric.ops.max(1) as f64)
        } else {
            String::new()
        };
        println!(
            "{:<7} ops={:<5} total={:>9.3} ms  per_op={:>8.3} us{commands}",
            metric.name, metric.ops, total_ms, per_op_us
        );
    }
    ExitCode::SUCCESS
}
