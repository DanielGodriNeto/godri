//! Local panic record. Writes source location, app version and time only.
//! The panic message and payload are never written: they can carry URLs,
//! page text or keys.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const FILE_NAME: &str = "crash.log";
/// Hard cap on the file. A write that would pass it starts the file over.
const MAX_BYTES: u64 = 32 * 1024;
/// Longest record line kept on disk.
const MAX_LINE: usize = 256;

/// Keeps the crate-relative path (`app/src/...`, `chrome/src/...`, `src/...`)
/// and reduces everything else (dependencies, absolute paths with the user
/// name) to the file name.
fn short_file(file: &str) -> String {
    let normalized = file.replace('\\', "/");
    if ["app/src/", "chrome/src/", "src/"]
        .iter()
        .any(|p| normalized.starts_with(p))
    {
        normalized
    } else {
        normalized
            .rsplit('/')
            .next()
            .unwrap_or("unknown")
            .to_string()
    }
}

/// One record line: `<unix secs> v<version> <file>:<line>:<col>\n`.
pub fn format_record(file: &str, line: u32, col: u32, version: &str, unix_secs: u64) -> String {
    let mut out = format!(
        "{unix_secs} v{version} {}:{line}:{col}\n",
        short_file(file)
    );
    if out.len() > MAX_LINE {
        let mut end = MAX_LINE - 1;
        while !out.is_char_boundary(end) {
            end -= 1;
        }
        out.truncate(end);
        out.push('\n');
    }
    out
}

/// Appends one record line to `dir/crash.log`, honouring the byte cap.
pub fn append_record(dir: &Path, line: &str) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let path: PathBuf = dir.join(FILE_NAME);
    let current = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    let restart = current + line.len() as u64 > MAX_BYTES;
    let mut file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(restart)
        .append(!restart)
        .open(&path)?;
    file.write_all(line.as_bytes())
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Installs a panic hook that appends a location-only record to `dir`.
/// The previous hook is not chained: the default hook prints the payload.
pub fn install(dir: PathBuf) {
    std::panic::set_hook(Box::new(move |info| {
        let (file, line, col) = match info.location() {
            Some(loc) => (loc.file(), loc.line(), loc.column()),
            None => ("unknown", 0, 0),
        };
        let record = format_record(file, line, col, env!("GODRI_BUILD_VERSION"), unix_now());
        let _ = append_record(&dir, &record);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "godri-crashlog-{tag}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn record_keeps_location_and_version_only() {
        let line = format_record("src/ai_mcp.rs", 42, 7, "1.2.3", 1000);
        assert_eq!(line, "1000 v1.2.3 src/ai_mcp.rs:42:7\n");
    }

    #[test]
    fn dependency_and_absolute_paths_keep_only_file_name() {
        let abs = format_record(
            r"C:\Users\Someone\.cargo\registry\src\index\dep-1.0\src\lib.rs",
            3,
            1,
            "0.1.0",
            5,
        );
        assert_eq!(abs, "5 v0.1.0 lib.rs:3:1\n");
        let unix = format_record("/home/u/dep/src/x.rs", 1, 1, "0.1.0", 5);
        assert_eq!(unix, "5 v0.1.0 x.rs:1:1\n");
    }

    #[test]
    fn workspace_windows_path_keeps_crate_relative_part() {
        let line = format_record(r"app\src\native_ui\mod.rs", 9, 2, "0.1.0", 5);
        assert_eq!(line, "5 v0.1.0 app/src/native_ui/mod.rs:9:2\n");
        let chrome = format_record(r"chrome\src\tabs.rs", 1, 1, "0.1.0", 5);
        assert_eq!(chrome, "5 v0.1.0 chrome/src/tabs.rs:1:1\n");
    }

    #[test]
    fn long_non_ascii_name_truncates_on_char_boundary() {
        let long = format!("src/{}.rs", "é".repeat(300));
        let line = format_record(&long, 1, 1, "0.1.0", 5);
        assert!(line.len() <= MAX_LINE);
        assert!(line.ends_with('\n'));
    }

    #[test]
    fn record_line_is_capped() {
        let long = "a".repeat(1000);
        let line = format_record(&long, 1, 1, "0.1.0", 5);
        assert!(line.len() <= MAX_LINE);
        assert!(line.ends_with('\n'));
    }

    #[test]
    fn size_cap_holds() {
        let dir = temp_dir("cap");
        let line = format_record("src/a.rs", 1, 1, "0.1.0", 1);
        for _ in 0..2000 {
            append_record(&dir, &line).expect("append");
        }
        let len = fs::metadata(dir.join(FILE_NAME)).expect("meta").len();
        assert!(len <= MAX_BYTES, "file is {len} bytes");
        assert!(len > 0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn panic_with_url_writes_no_url() {
        let dir = temp_dir("panic");
        install(dir.clone());
        let result = std::panic::catch_unwind(|| {
            panic!("visit https://secret.example/?token=abc123 now");
        });
        let _ = std::panic::take_hook();
        assert!(result.is_err());
        let text = fs::read_to_string(dir.join(FILE_NAME)).expect("crash file");
        assert!(!text.contains("secret.example"), "{text}");
        assert!(!text.contains("token"), "{text}");
        assert!(!text.contains("abc123"), "{text}");
        assert!(text.contains(" app/src/crashlog.rs:"), "{text}");
        let _ = fs::remove_dir_all(&dir);
    }
}
