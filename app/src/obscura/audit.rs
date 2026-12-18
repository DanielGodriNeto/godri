//! `%APPDATA%\Godri\obscura-audit.log`: one line per site the research agent opened, with the
//! time and the host and nothing else (no URL, path, query or page text). "Limpar histórico"
//! deletes it, together with `agent.log`.

use crate::agent::log;

pub const FILE: &str = "obscura-audit.log";

/// `2026-12-11T09:00:00Z host`, built from the host alone.
pub fn line(unix: i64, host: &str) -> String {
    format!("{} {}", log::iso_utc(unix), log::clean_host(host))
}

/// Appends the entry for `host` now.
pub fn record(host: &str) {
    log::append_line(FILE, &line(crate::unix_now(), host));
}

/// Deletes the audit log and its rotation ("limpar histórico").
pub fn erase() {
    log::close_all();
    let Some(dir) = crate::store::data_dir() else { return };
    for name in [FILE, "obscura-audit.log.1"] {
        let _ = crate::reuse::erase_at_checked(&dir.join(name));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_holds_only_the_time_and_the_host() {
        assert_eq!(line(1_765_195_200, "news.example.com"), "2025-12-08T12:00:00Z news.example.com");
    }

    #[test]
    fn a_hostile_host_cannot_add_lines_paths_or_fields() {
        let l = line(0, "a.com/secret?q=1\r\n2099 forged");
        assert_eq!(l.lines().count(), 1);
        assert!(!l.contains('/') && !l.contains('?'));
        assert_eq!(l.split(' ').count(), 2);
    }
}
