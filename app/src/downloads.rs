//! Downloads started by Chromium tabs. Kept in memory only; files go to the
//! user's Downloads folder and never overwrite an existing file.

use std::path::{Path, PathBuf};

use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DownloadState {
    Running,
    Done,
    Failed,
    Cancelled,
}

/// Stops one running download in its engine. False when it could no longer be stopped.
pub type Canceller = Box<dyn Fn() -> bool>;

#[derive(Clone, Debug, Serialize)]
pub struct Download {
    pub id: u32,
    pub url: String,
    pub file: String,
    pub state: DownloadState,
    /// Started in a private tab: kept in memory for the session, never written to disk.
    #[serde(skip)]
    pub private: bool,
    /// The engine running this download can cancel it.
    pub cancelable: bool,
}

/// Most entries kept in the list, in memory and on disk. The oldest finished ones go first.
pub const MAX_LISTED: usize = 500;
/// First line of the file. A file without it is ignored.
const HEADER: &str = "godri-downloads 1";

#[derive(Default)]
pub struct Downloads {
    items: Vec<Download>,
    next_id: u32,
    /// The folder the user chose; `None` means the default Downloads folder.
    folder: Option<PathBuf>,
    ask_location: bool,
    reveal_when_done: bool,
    cancellers: Vec<(u32, Canceller)>,
    /// Cancelled downloads whose engine has not reported the end yet.
    ending: Vec<u32>,
}

/// Cancels a running download; its partial file goes once the engine reports the end. False when the engine cannot
/// cancel it (or it already ended). The list is not borrowed while the engine runs.
pub fn cancel(downloads: &std::cell::RefCell<Downloads>, id: u32) -> bool {
    let Some(stop) = downloads.borrow_mut().begin_cancel(id) else { return false };
    let stopped = stop();
    downloads.borrow_mut().end_cancel(id, stopped);
    stopped
}

/// Deletes the file at `path` if there is one. Never removes a folder.
fn remove_partial(path: &str) {
    let _ = std::fs::remove_file(path);
}

/// Names `unique_path` tries before it gives up.
const MAX_UNIQUE_TRIES: u32 = 1000;

/// First free path for `name` in `dir`: `x.zip`, `x (1).zip`, `x (2).zip`, ...
/// `None` when every candidate is taken: the caller must refuse, never reuse a name.
/// `taken` is asked in order and never again after the first free answer, so it may
/// claim the name as a side effect.
pub fn unique_path(dir: &Path, name: &str, taken: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let first = dir.join(name);
    if !taken(&first) {
        return Some(first);
    }
    let as_path = Path::new(name);
    let stem = as_path.file_stem().and_then(|s| s.to_str()).unwrap_or(name);
    let extension = as_path.extension().and_then(|e| e.to_str());
    (1u32..=MAX_UNIQUE_TRIES)
        .map(|n| match extension {
            Some(ext) => dir.join(format!("{stem} ({n}).{ext}")),
            None => dir.join(format!("{stem} ({n})")),
        })
        .find(|candidate| !taken(candidate))
}

/// Claims `path` by creating it empty. True when the name is NOT ours: it exists,
/// or the file cannot be created (fail closed, so the next name is tried).
pub fn claim_fails(path: &Path) -> bool {
    use std::fs::OpenOptions;
    OpenOptions::new().write(true).create_new(true).open(path).is_err()
}

/// The name to save under: a reserved Windows device name (`CON.txt`, `nul`, `COM1`, ...)
/// would open a device instead of a file, so it gets a `_` in front.
pub fn safe_name(name: &str) -> String {
    if crate::print::is_reserved_name(name) { format!("_{name}") } else { name.to_string() }
}

/// Where files go: the folder the user chose when it is still a usable local folder, else the
/// user's Downloads folder; the engine's own suggestion is the last fallback.
pub fn downloads_dir(chosen: Option<&Path>, suggested: &Path) -> PathBuf {
    let chosen = chosen.and_then(|dir| crate::download_dir::resolve(&dir.to_string_lossy()).ok());
    let home = std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join("Downloads"));
    chosen
        .or_else(|| home.filter(|d| d.is_dir()))
        .or_else(|| suggested.parent().map(Path::to_path_buf))
        .unwrap_or_default()
}

/// Splits the file the user picked in the save dialog into folder and name. The folder must
/// still be a usable local folder; a name without a file part is refused.
pub fn split_choice(chosen: &Path) -> Option<(PathBuf, String)> {
    let name = chosen.file_name()?.to_str()?.to_string();
    let dir = crate::download_dir::resolve(&chosen.parent()?.to_string_lossy()).ok()?;
    Some((dir, name))
}

/// The argument that makes Explorer show `file` selected. A quote would end the quoted path and
/// let the rest act as extra Explorer arguments; real Windows file names never contain one.
pub fn reveal_arg(file: &str) -> Option<String> {
    (!file.contains('"') && Path::new(file).is_absolute()).then(|| format!("/select,\"{file}\""))
}

/// Shows `file` in Explorer. With `GODRI_BENCH_REVEAL_LOG` set (bench/tests), records the
/// exact Explorer argument in that file instead of opening a window.
pub fn reveal(file: &str) {
    use std::os::windows::process::CommandExt;
    if let Some(arg) = reveal_arg(file) {
        if let Some(log) = std::env::var_os("GODRI_BENCH_REVEAL_LOG").filter(|v| !v.is_empty()) {
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(log) {
                use std::io::Write;
                let _ = writeln!(f, "{arg}");
            }
            return;
        }
        let _ = std::process::Command::new("explorer").raw_arg(arg).spawn();
    }
}

impl Downloads {
    /// Asks where to save each file (settings `askDownloadLocation`).
    pub fn set_ask_location(&mut self, on: bool) {
        self.ask_location = on;
    }

    pub fn ask_location(&self) -> bool {
        self.ask_location
    }

    /// Shows the file in its folder when a download finishes (settings `revealDownloads`).
    pub fn set_reveal_when_done(&mut self, on: bool) {
        self.reveal_when_done = on;
    }

    pub fn reveal_when_done(&self) -> bool {
        self.reveal_when_done
    }

    /// Remembers the folder from the settings; text that is not a valid path clears it.
    pub fn set_folder(&mut self, text: Option<&str>) {
        self.folder = text.and_then(|t| crate::download_dir::validate(t).ok());
    }

    /// The folder for the next download or PDF.
    pub fn dir(&self, suggested: &Path) -> PathBuf {
        downloads_dir(self.folder.as_deref(), suggested)
    }

    /// True while any download has not finished.
    pub fn any_running(&self) -> bool {
        self.items.iter().any(|d| d.state == DownloadState::Running)
    }

    pub fn items(&self) -> &[Download] {
        &self.items
    }

    pub fn file_of(&self, id: u32) -> Option<&str> {
        self.items.iter().find(|d| d.id == id).map(|d| d.file.as_str())
    }

    /// Picks a free target for a new download and records it as running.
    /// `exists` tells whether a path is already on disk (or claims it).
    /// `None` when no free name exists: the download must be cancelled.
    /// Private by default: a download started here is never saved. Use `start_in(.., false)`
    /// for a download from a normal tab.
    pub fn start(&mut self, url: &str, dir: &Path, name: &str, exists: impl Fn(&Path) -> bool) -> Option<PathBuf> {
        self.start_in(url, dir, name, exists, true)
    }

    /// `private` true keeps the download out of the saved file; false lets it be saved.
    pub fn start_in(
        &mut self,
        url: &str,
        dir: &Path,
        name: &str,
        exists: impl Fn(&Path) -> bool,
        private: bool,
    ) -> Option<PathBuf> {
        let reserved = |p: &Path| self.items.iter().any(|d| Path::new(&d.file) == p) || exists(p);
        let name = safe_name(name);
        let target = unique_path(dir, &name, reserved)?;
        self.next_id += 1;
        let file = target.to_string_lossy().into_owned();
        self.items.push(Download { id: self.next_id, url: url.into(), file, state: DownloadState::Running, private, cancelable: false });
        self.trim();
        Some(target)
    }

    /// Drops the oldest finished entries while the list is over `MAX_LISTED`.
    /// Running entries stay, so a live download is never forgotten.
    fn trim(&mut self) {
        while self.items.len() > MAX_LISTED {
            match self.items.iter().position(|d| d.state != DownloadState::Running) {
                Some(index) => {
                    self.items.remove(index);
                }
                None => break,
            }
        }
    }

    /// The engine that writes to `path` says how to cancel it. Only a running download,
    /// whose file this list claimed, can be matched.
    pub fn set_canceller(&mut self, path: &Path, stop: Canceller) {
        let Some(item) = self.items.iter_mut().rev().find(|d| d.state == DownloadState::Running && Path::new(&d.file) == path) else { return };
        item.cancelable = true;
        self.cancellers.push((item.id, stop));
    }

    /// Marks the download cancelled before the engine is told, so its end report finds it so.
    fn begin_cancel(&mut self, id: u32) -> Option<Canceller> {
        let index = self.cancellers.iter().position(|(i, _)| *i == id)?;
        let item = self.items.iter_mut().find(|d| d.id == id && d.state == DownloadState::Running)?;
        item.state = DownloadState::Cancelled;
        item.cancelable = false;
        self.ending.push(id);
        Some(self.cancellers.remove(index).1)
    }

    /// The file stays here: the download may have completed before the engine was told.
    fn end_cancel(&mut self, id: u32, stopped: bool) {
        // Not in `ending`: the end report already arrived and settled the state.
        if stopped || !self.ending.contains(&id) {
            return;
        }
        // The engine had already ended it: its report decides between done and failed.
        self.ending.retain(|i| *i != id);
        if let Some(item) = self.items.iter_mut().find(|d| d.id == id) {
            item.state = DownloadState::Running;
        }
    }

    /// Takes the end report of a cancelled download, so it never lands on another one.
    /// A failure confirms the cancel, so the partial goes. A success means the file is whole:
    /// it stays and the download is done.
    fn finish_cancelled(&mut self, url: &str, path: Option<&Path>, ok: bool) -> bool {
        let found = self.ending.iter().position(|id| {
            self.items.iter().any(|d| d.id == *id && d.url == url && path.is_none_or(|p| Path::new(&d.file) == p))
        });
        let Some(index) = found else { return false };
        let id = self.ending.remove(index);
        if let Some(item) = self.items.iter_mut().find(|d| d.id == id) {
            if ok {
                item.state = DownloadState::Done;
            } else {
                remove_partial(&item.file);
            }
        }
        true
    }

    /// Marks the matching running download as finished. True when one matched.
    pub fn finish(&mut self, url: &str, path: Option<&Path>, ok: bool) -> bool {
        if self.finish_cancelled(url, path, ok) {
            return ok;
        }
        let matches = |d: &Download| {
            d.state == DownloadState::Running
                && d.url == url
                && path.is_none_or(|p| Path::new(&d.file) == p)
        };
        let Some(item) = self.items.iter_mut().rev().find(|d| matches(d)) else { return false };
        item.state = if ok { DownloadState::Done } else { DownloadState::Failed };
        item.cancelable = false;
        let id = item.id;
        self.cancellers.retain(|(i, _)| *i != id);
        true
    }
}

/// Escapes a field so it fits on one tab-separated line.
fn escape(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c => out.push(c),
        }
    }
}

fn unescape(text: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next()? {
            '\\' => out.push('\\'),
            't' => out.push('\t'),
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            _ => return None,
        }
    }
    Some(out)
}

/// The file bytes for the list. Private downloads are left out. A download that was still
/// running is saved as failed: it cannot resume after a restart.
pub fn encode(items: &[Download]) -> Vec<u8> {
    let saved: Vec<&Download> = items.iter().filter(|d| !d.private).collect();
    let skip = saved.len().saturating_sub(MAX_LISTED);
    let mut out = String::new();
    out.push_str(HEADER);
    out.push('\n');
    for d in saved.into_iter().skip(skip) {
        let state = match d.state {
            DownloadState::Done => "done",
            DownloadState::Cancelled => "cancelled",
            DownloadState::Running | DownloadState::Failed => "failed",
        };
        out.push_str(&d.id.to_string());
        out.push('\t');
        out.push_str(state);
        out.push('\t');
        escape(&d.file, &mut out);
        out.push('\t');
        escape(&d.url, &mut out);
        out.push('\n');
    }
    out.into_bytes()
}

fn parse_line(line: &str) -> Option<Download> {
    let mut parts = line.split('\t');
    let (id, state, file, url) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let state = match state {
        "done" => DownloadState::Done,
        "failed" => DownloadState::Failed,
        "cancelled" => DownloadState::Cancelled,
        _ => return None,
    };
    Some(Download { id: id.parse().ok()?, url: unescape(url)?, file: unescape(file)?, state, private: false, cancelable: false })
}

/// Reads the list back. A missing header gives an empty list. Bad lines, and a last line
/// cut short (no newline), are skipped. Never panics on any input.
pub fn decode(bytes: &[u8]) -> Vec<Download> {
    let text = String::from_utf8_lossy(bytes);
    let mut lines = text.split_inclusive('\n').filter(|l| l.ends_with('\n')).map(|l| l.trim_end_matches('\n'));
    if lines.next() != Some(HEADER) {
        return Vec::new();
    }
    let mut items: Vec<Download> = lines.filter_map(parse_line).collect();
    let skip = items.len().saturating_sub(MAX_LISTED);
    items.drain(..skip);
    items
}

impl Downloads {
    /// Saves the list to `path` through the shared writer (temp file, then rename).
    /// Without the writer thread this blocks on disk: call it off the UI thread.
    pub fn save(&self, path: &Path) -> bool {
        crate::writer::write(path, encode(&self.items))
    }

    /// Loads the list from `path`. A missing or unreadable file gives an empty list.
    /// Blocks on disk: call it off the UI thread, before the window opens.
    pub fn load(path: &Path) -> Downloads {
        Downloads::from_saved(std::fs::read(path).map(|bytes| decode(&bytes)).unwrap_or_default())
    }

    /// The list as it was saved. Ids continue after the largest one, so none is reused.
    fn from_saved(items: Vec<Download>) -> Downloads {
        let next_id = items.iter().map(|d| d.id).max().unwrap_or(0);
        Downloads { items, next_id, ..Default::default() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    const SENTINEL: &str = "PRIVATE-SENTINEL-7f3a";

    fn finished(url: &str, file: &str, ok: bool) -> Downloads {
        let mut d = Downloads::default();
        d.start_in(url, Path::new("D"), file, |_| false, false).unwrap();
        d.finish(url, None, ok);
        d
    }

    #[test]
    fn default_start_is_never_saved() {
        let mut d = Downloads::default();
        d.start("https://a/default.zip", Path::new("D"), "default.zip", |_| false).unwrap();
        d.finish("https://a/default.zip", None, true);
        assert!(!String::from_utf8_lossy(&encode(d.items())).contains("default.zip"));
        let mut saved = Downloads::default();
        saved.start_in("https://a/normal.zip", Path::new("D"), "normal.zip", |_| false, false).unwrap();
        saved.finish("https://a/normal.zip", None, true);
        assert!(String::from_utf8_lossy(&encode(saved.items())).contains("normal.zip"));
    }

    #[test]
    fn round_trip_keeps_url_file_state_and_id() {
        let mut d = Downloads::default();
        d.start_in("https://a/x\tq\\n?y=1", Path::new("D"), "x y.zip", |_| false, false).unwrap();
        d.start_in("https://b/z\r\nw", Path::new("D"), "z.zip", |_| false, false).unwrap();
        d.finish("https://a/x\tq\\n?y=1", None, true);
        d.finish("https://b/z\r\nw", None, false);
        let back = Downloads::load_from_bytes_for_test(&encode(&d.items));
        assert_eq!(back.items.len(), 2);
        for (got, want) in back.items.iter().zip(d.items.iter()) {
            assert_eq!((got.id, &got.url, &got.file, got.state), (want.id, &want.url, &want.file, want.state));
        }
        assert_eq!(back.next_id, 2);
    }

    #[test]
    fn running_download_loads_as_failed() {
        let mut d = Downloads::default();
        d.start_in("https://a/x.zip", Path::new("D"), "x.zip", |_| false, false).unwrap();
        let back = Downloads::load_from_bytes_for_test(&encode(&d.items));
        assert_eq!(back.items[0].state, DownloadState::Failed);
    }

    #[test]
    fn private_url_never_reaches_the_file() {
        let mut d = Downloads::default();
        let url = format!("https://secret.example/{SENTINEL}");
        d.start_in(&url, Path::new("D"), "private.zip", |_| false, true).unwrap();
        d.finish(&url, None, true);
        d.start_in("https://public.example/ok.zip", Path::new("D"), "ok.zip", |_| false, false).unwrap();
        let bytes = encode(&d.items);
        assert!(!String::from_utf8_lossy(&bytes).contains(SENTINEL));
        assert!(!String::from_utf8_lossy(&bytes).contains("private.zip"));
        assert_eq!(Downloads::load_from_bytes_for_test(&bytes).items.len(), 1);
        assert!(d.items()[0].private, "still kept in memory for the session");
    }

    #[test]
    fn truncated_or_corrupt_input_never_panics() {
        let d = finished("https://a/x.zip", "x.zip", true);
        let bytes = encode(&d.items);
        for cut in 0..=bytes.len() {
            let _ = decode(&bytes[..cut]);
        }
        let mut junk = bytes.clone();
        junk[bytes.len() / 2] = 0xFF;
        let _ = decode(&junk);
        assert!(decode(&bytes[..bytes.len() - 1]).is_empty(), "a cut last line is dropped");
        assert!(decode(b"no header\n1\tdone\tD\\x\tu\n").is_empty());
        assert!(decode(b"").is_empty());
        assert!(decode(b"godri-downloads 1\n1\tdone\tbad\\q\tu\n").is_empty(), "bad escape skipped");
    }

    #[test]
    fn list_is_capped_and_keeps_running_entries() {
        let mut d = Downloads::default();
        d.start_in("https://run/x", Path::new("D"), "run.zip", |_| false, false).unwrap();
        for i in 0..MAX_LISTED + 20 {
            d.start_in(&format!("https://a/{i}"), Path::new("D"), &format!("f{i}.zip"), |_| false, false).unwrap();
            d.finish(&format!("https://a/{i}"), None, true);
        }
        assert_eq!(d.items().len(), MAX_LISTED);
        assert!(d.any_running(), "the running entry survives the trim");
        let back = Downloads::load_from_bytes_for_test(&encode(d.items()));
        assert_eq!(back.items.len(), MAX_LISTED, "file keeps at most MAX_LISTED");
    }

    #[test]
    fn save_and_load_round_trip_in_a_temp_folder() {
        let dir = std::env::temp_dir().join(format!("godri-dl-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("downloads.v1");
        let d = finished("https://a/x.zip", "x.zip", true);
        assert!(d.save(&path));
        let back = Downloads::load(&path);
        assert_eq!(back.items().len(), 1);
        assert_eq!(back.items()[0].url, "https://a/x.zip");
        let leftovers = std::fs::read_dir(&dir).unwrap().count();
        assert_eq!(leftovers, 1, "no temp file left behind");
        assert!(Downloads::load(&dir.join("missing")).items().is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    impl Downloads {
        fn load_from_bytes_for_test(bytes: &[u8]) -> Downloads {
            Downloads::from_saved(decode(bytes))
        }
    }

    fn taken(set: &[&str]) -> impl Fn(&Path) -> bool {
        let set: HashSet<PathBuf> = set.iter().map(PathBuf::from).collect();
        move |p| set.contains(p)
    }

    #[test]
    fn free_name_is_kept() {
        let dir = Path::new("D");
        assert_eq!(unique_path(dir, "x.zip", taken(&[])), Some(dir.join("x.zip")));
    }

    #[test]
    fn counter_goes_before_the_extension() {
        let dir = Path::new("D");
        let used = taken(&["D\\x.zip", "D\\x (1).zip"]);
        let got = unique_path(dir, "x.zip", used);
        assert_eq!(got, Some(dir.join("x (2).zip")));
    }

    #[test]
    fn names_without_extension_work() {
        let dir = Path::new("D");
        let got = unique_path(dir, "README", taken(&["D\\README"]));
        assert_eq!(got, Some(dir.join("README (1)")));
    }

    #[test]
    fn a_chosen_folder_wins_only_while_it_is_a_usable_folder() {
        let temp = std::env::temp_dir();
        let mut d = Downloads::default();
        assert_ne!(d.dir(Path::new("")), temp, "no choice yet");
        d.set_folder(Some(&temp.to_string_lossy()));
        assert_eq!(d.dir(Path::new("")), temp);
        let gone = temp.join("godri-no-such-folder-xyz");
        d.set_folder(Some(&gone.to_string_lossy()));
        assert_ne!(d.dir(Path::new("")), gone, "a missing folder falls back");
        d.set_folder(Some(r"\\server\share"));
        assert_ne!(d.dir(Path::new("")), Path::new(r"\\server\share"));
        d.set_folder(None);
        assert_eq!(d.dir(Path::new("a.zip")), downloads_dir(None, Path::new("a.zip")));
    }

    #[test]
    fn any_running_is_true_only_until_every_download_finishes() {
        let mut d = Downloads::default();
        assert!(!d.any_running());
        d.start("https://a/x.zip", Path::new("D"), "x.zip", |_| false).unwrap();
        assert!(d.any_running());
        d.finish("https://a/x.zip", None, true);
        assert!(!d.any_running());
    }

    #[test]
    fn device_names_get_a_prefix() {
        for name in ["CON", "nul.txt", "COM1.zip", "lpt\u{00B2}.pdf", "CONOUT$"] {
            assert_eq!(safe_name(name), format!("_{name}"));
        }
        for name in ["console.txt", "x.zip", "COM10", "doc.con"] {
            assert_eq!(safe_name(name), name);
        }
        let mut d = Downloads::default();
        let got = d.start("https://a/con.txt", Path::new("D"), "con.txt", |_| false).unwrap();
        assert_eq!(got, Path::new("D").join("_con.txt"));
    }

    #[test]
    fn no_free_name_gives_none_and_never_reuses_one() {
        let dir = Path::new("D");
        assert_eq!(unique_path(dir, "x.zip", |_| true), None);
        let mut d = Downloads::default();
        assert_eq!(d.start("https://a/x.zip", dir, "x.zip", |_| true), None);
        assert!(d.items().is_empty());
    }

    #[test]
    fn claiming_creates_the_file_once() {
        let dir = std::env::temp_dir().join(format!("godri-claim-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let first = unique_path(&dir, "x.zip", claim_fails).unwrap();
        let second = unique_path(&dir, "x.zip", claim_fails).unwrap();
        assert_ne!(first, second);
        assert!(first.exists() && second.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn parallel_downloads_of_one_name_do_not_collide() {
        let mut d = Downloads::default();
        let dir = Path::new("D");
        let a = d.start("https://a/x.zip", dir, "x.zip", |_| false).unwrap();
        let b = d.start("https://b/x.zip", dir, "x.zip", |_| false).unwrap();
        assert_ne!(a, b);
        assert_eq!(d.items().len(), 2);
        assert_eq!(d.items()[0].id, 1);
    }

    #[test]
    fn choice_splits_into_a_usable_folder_and_a_name() {
        let dir = std::env::temp_dir();
        let (got_dir, name) = split_choice(&dir.join("report.pdf")).unwrap();
        assert_eq!(name, "report.pdf");
        assert!(got_dir.is_dir());
    }

    #[test]
    fn choice_in_a_missing_or_network_folder_is_refused() {
        assert!(split_choice(Path::new(r"C:\no-such-folder-godri-test\x.zip")).is_none());
        assert!(split_choice(Path::new(r"\\server\share\x.zip")).is_none());
        assert!(split_choice(Path::new("")).is_none());
    }

    #[test]
    fn reveal_refuses_quotes_and_relative_paths() {
        assert_eq!(reveal_arg(r"C:\Dl\a b.zip").as_deref(), Some(r#"/select,"C:\Dl\a b.zip""#));
        assert!(reveal_arg(r#"C:\Dl\a" /x.zip"#).is_none());
        assert!(reveal_arg("a.zip").is_none());
        // Comma, ampersand, slash and a leading space stay inside the one quoted argument.
        for name in ["a,b.zip", "a&b.zip", " lead.zip", "a /x.zip", "a/b.zip"] {
            let file = format!(r"C:\Dl\{name}");
            assert_eq!(reveal_arg(&file), Some(format!("/select,\"{file}\"")));
        }
    }

    #[test]
    fn reveal_log_env_records_explorer_argument_without_spawning() {
        let log = std::env::temp_dir().join(format!("godri-reveal-{}.log", std::process::id()));
        let _ = std::fs::remove_file(&log);
        std::env::set_var("GODRI_BENCH_REVEAL_LOG", &log);
        reveal(r"C:\Dl\a b.zip");
        std::env::remove_var("GODRI_BENCH_REVEAL_LOG");
        let text = std::fs::read_to_string(&log).unwrap();
        let _ = std::fs::remove_file(&log);
        assert_eq!(text.trim(), r#"/select,"C:\Dl\a b.zip""#);
    }

    #[test]
    fn location_flags_default_off() {
        let mut d = Downloads::default();
        assert!(!d.ask_location() && !d.reveal_when_done());
        d.set_ask_location(true);
        d.set_reveal_when_done(true);
        assert!(d.ask_location() && d.reveal_when_done());
    }

    /// Two running downloads in one folder, each with a partial file, plus a user's file.
    fn two_running(tag: &str, stops: bool) -> (std::cell::RefCell<Downloads>, PathBuf, PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("godri-cancel-{}-{tag}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let other = dir.join("x.zip");
        std::fs::write(&other, b"user file").unwrap();
        let mut d = Downloads::default();
        let a = d.start("https://a/x.zip", &dir, "x.zip", claim_fails).unwrap();
        let b = d.start("https://a/x.zip", &dir, "x.zip", claim_fails).unwrap();
        d.set_canceller(&a, Box::new(move || stops));
        (std::cell::RefCell::new(d), dir, a, b)
    }

    #[test]
    fn cancel_marks_cancelled_and_deletes_only_that_partial() {
        let (d, dir, a, b) = two_running("ok", true);
        assert!(d.borrow().items()[0].cancelable && !d.borrow().items()[1].cancelable);
        assert!(cancel(&d, 1));
        assert_eq!(d.borrow().items()[0].state, DownloadState::Cancelled);
        assert!(!d.borrow().items()[0].cancelable);
        assert!(a.exists(), "the file stays until the engine confirms");
        // The engine's end report for the cancelled one must not fail its twin.
        d.borrow_mut().finish("https://a/x.zip", None, false);
        assert!(!a.exists() && b.exists());
        assert_eq!(std::fs::read(dir.join("x.zip")).unwrap(), b"user file");
        assert_eq!(d.borrow().items()[0].state, DownloadState::Cancelled);
        assert_eq!(d.borrow().items()[1].state, DownloadState::Running);
        assert!(!cancel(&d, 1) && !cancel(&d, 2) && !cancel(&d, 99));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn success_reported_after_cancel_keeps_the_file() {
        let (d, dir, a, _) = two_running("raced", true);
        assert!(cancel(&d, 1));
        assert!(d.borrow_mut().finish("https://a/x.zip", Some(&a), true));
        assert_eq!(d.borrow().items()[0].state, DownloadState::Done);
        assert_eq!(d.borrow().items()[1].state, DownloadState::Running);
        assert!(a.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_download_that_cannot_be_stopped_keeps_its_file() {
        let (d, dir, a, _) = two_running("late", false);
        assert!(!cancel(&d, 1));
        assert!(a.exists());
        assert!(d.borrow_mut().finish("https://a/x.zip", Some(&a), true));
        assert_eq!(d.borrow().items()[0].state, DownloadState::Done);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn cancelled_state_survives_a_round_trip() {
        let (d, dir, _, _) = two_running("saved", true);
        d.borrow_mut().items[0].private = false;
        cancel(&d, 1);
        let back = Downloads::load_from_bytes_for_test(&encode(d.borrow().items()));
        assert_eq!(back.items()[0].state, DownloadState::Cancelled);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn finish_marks_the_matching_download() {
        let mut d = Downloads::default();
        let dir = Path::new("D");
        let a = d.start("https://a/x.zip", dir, "x.zip", |_| false).unwrap();
        d.start("https://b/y.zip", dir, "y.zip", |_| false).unwrap();
        assert!(d.finish("https://a/x.zip", Some(&a), true));
        assert!(!d.finish("https://a/x.zip", Some(&a), true));
        assert!(d.finish("https://b/y.zip", None, false));
        assert_eq!(d.items()[0].state, DownloadState::Done);
        assert_eq!(d.items()[1].state, DownloadState::Failed);
        assert_eq!(d.file_of(1), Some(a.to_string_lossy().as_ref()));
    }
}
