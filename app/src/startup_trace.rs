//! Startup timing. With `TANDEM_TRACE_STARTUP=1` each `mark` prints the
//! milliseconds since the process started to stderr; otherwise it costs nothing.

use std::sync::OnceLock;
use std::time::Instant;

static START: OnceLock<Instant> = OnceLock::new();
static ENABLED: OnceLock<bool> = OnceLock::new();

/// Starts the clock; call first thing in `main`.
pub fn begin() {
    let _ = START.set(Instant::now());
}

pub fn mark(label: &str) {
    if !*ENABLED.get_or_init(|| std::env::var_os("TANDEM_TRACE_STARTUP").is_some()) {
        return;
    }
    let ms = START.get().map_or(0, |s| s.elapsed().as_millis());
    let wall = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
    eprintln!("[startup] {ms:>5} ms  wall={wall}  {label}");
}
