//! `%APPDATA%\Godri\agent.log`: time, command, tab id and host. The entry
//! type holds nothing else, so typed text, script code, cookies and page
//! content cannot end up in the file.

use std::collections::HashMap;
use std::io::Write;
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::OnceLock;

const FILE_NAME: &str = "agent.log";
/// Past this size the file is moved to `agent.log.1`.
const MAX_BYTES: u64 = 1024 * 1024;

pub struct Entry<'a> {
    pub unix: i64,
    pub cmd: &'a str,
    pub tab: Option<u32>,
    pub host: &'a str,
}

impl Entry<'_> {
    pub fn line(&self) -> String {
        let tab = self.tab.map_or_else(|| "-".to_string(), |t| t.to_string());
        format!("{} {} tab={} host={}", iso_utc(self.unix), clean_word(self.cmd), tab, clean_host(self.host))
    }
}

/// Host of a URL, or `-`.
pub fn host_of(url: &str) -> String {
    url::Url::parse(url).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_else(|| "-".into())
}

fn clean_word(text: &str) -> String {
    let word: String = text.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').take(24).collect();
    if word.is_empty() { "-".into() } else { word }
}

pub(crate) fn clean_host(host: &str) -> String {
    let kept: String = host
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']'))
        .take(253)
        .collect();
    if kept.is_empty() { "-".into() } else { kept }
}

/// `2026-12-08T10:00:00Z` from Unix seconds.
pub fn iso_utc(unix: i64) -> String {
    let days = unix.div_euclid(86_400);
    let secs = unix.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", secs / 3600, secs % 3600 / 60, secs % 60)
}

/// Days since 1970-01-01 to (year, month, day); Howard Hinnant's algorithm.
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// Appends one entry; failures are ignored, the log must never stop a command.
pub fn append(entry: &Entry) {
    append_line(FILE_NAME, &entry.line());
}

/// Appends `line` to the data file `file_name`, rotating it past 1 MiB. The caller builds the
/// line from clean parts only. Failures are ignored. Writes happen on a background thread so a
/// command never waits on disk; the queue is bounded and a full queue drops the line.
pub fn append_line(file_name: &str, line: &str) {
    let _ = sender().try_send((file_name.to_string(), line.to_string()));
}

fn sender() -> &'static SyncSender<(String, String)> {
    static SENDER: OnceLock<SyncSender<(String, String)>> = OnceLock::new();
    SENDER.get_or_init(|| {
        let (tx, rx) = mpsc::sync_channel(256);
        let _ = std::thread::Builder::new().name("agent-log".into()).spawn(move || writer_loop(rx));
        tx
    })
}

struct OpenLog {
    file: std::fs::File,
    path: std::path::PathBuf,
    bytes: u64,
}

fn open_log(file_name: &str) -> Option<OpenLog> {
    let path = crate::store::path(file_name)?;
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let mut bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    if bytes > MAX_BYTES {
        rotate(&path);
        bytes = 0;
    }
    let file = std::fs::OpenOptions::new().create(true).append(true).open(&path).ok()?;
    Some(OpenLog { file, path, bytes })
}

fn rotate(path: &std::path::Path) {
    let mut old = path.as_os_str().to_owned();
    old.push(".1");
    let _ = std::fs::rename(path, old);
}

fn writer_loop(rx: Receiver<(String, String)>) {
    let mut open: HashMap<String, OpenLog> = HashMap::new();
    while let Ok((file_name, line)) = rx.recv() {
        if !open.contains_key(&file_name) {
            let Some(log) = open_log(&file_name) else { continue };
            open.insert(file_name.clone(), log);
        }
        let line_len = line.len() as u64 + 1;
        if open.get(&file_name).is_some_and(|log| log.bytes + line_len > MAX_BYTES) {
            if let Some(mut log) = open.remove(&file_name) {
                drop(log.file);
                rotate(&log.path);
                if let Ok(file) = std::fs::OpenOptions::new().create(true).append(true).open(&log.path) {
                    log.file = file;
                    log.bytes = 0;
                    open.insert(file_name.clone(), log);
                }
            }
        }
        if let Some(log) = open.get_mut(&file_name) {
            if writeln!(log.file, "{line}").is_ok() {
                let _ = log.file.flush();
                log.bytes += line_len;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_time_command_tab_and_host_only() {
        let entry = Entry { unix: 1_765_195_200, cmd: "type", tab: Some(4), host: "example.com" };
        assert_eq!(entry.line(), "2025-12-08T12:00:00Z type tab=4 host=example.com");
    }

    #[test]
    fn epoch_and_leap_day_convert_correctly() {
        assert_eq!(iso_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso_utc(951_782_400), "2000-02-29T00:00:00Z");
    }

    #[test]
    fn host_is_extracted_from_urls_and_never_the_path_or_query() {
        let host = host_of("https://user:pass@shop.example.com:8443/cart?token=abc#frag");
        assert_eq!(host, "shop.example.com");
        assert_eq!(host_of("not a url"), "-");
    }

    #[test]
    fn hostile_text_cannot_inject_lines_or_fields() {
        let entry = Entry { unix: 0, cmd: "read\nFAKE", tab: None, host: "a.com\r\n2099 forged host=x" };
        let line = entry.line();
        assert!(line.chars().all(|c| !c.is_control()));
        assert_eq!(line.lines().count(), 1);
        assert!(line.starts_with("1970-01-01T00:00:00Z readFAKE tab=- host=a.com2099forgedhostx"));
    }

    #[test]
    fn an_entry_has_no_room_for_typed_text() {
        // The struct only accepts these four fields; typed text has nowhere to go.
        let typed = "hunter2-card-4111111111111111";
        let entry = Entry { unix: 0, cmd: "type", tab: Some(1), host: "bank.test" };
        assert!(!entry.line().contains(typed));
        assert_eq!(entry.line().split(' ').count(), 4);
    }
}
