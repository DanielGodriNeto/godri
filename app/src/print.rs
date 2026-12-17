//! "Save as PDF": file names and the never-overwrite rule. The printing itself is WebView2's
//! (`webview2_ext::print_to_pdf`).

use std::fs::OpenOptions;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// Page margins for a saved PDF.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Margins {
    /// About one centimetre, the usual browser default.
    Normal,
    /// Half of that.
    Small,
    /// Edge to edge.
    None,
}

impl Margins {
    /// Each margin in inches, the unit WebView2 takes.
    pub fn inches(self) -> f64 {
        match self {
            Self::Normal => 0.4,
            Self::Small => 0.2,
            Self::None => 0.0,
        }
    }
}

/// Paper size of a saved PDF.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Paper {
    A4,
    Letter,
    Legal,
}

impl Paper {
    /// Width and height in inches, upright (WebView2 turns the sheet for landscape).
    pub fn inches(self) -> (f64, f64) {
        match self {
            Self::A4 => (8.27, 11.69),
            Self::Letter => (8.5, 11.0),
            Self::Legal => (8.5, 14.0),
        }
    }
}

/// How a page is laid out when saved as PDF.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PdfOptions {
    pub landscape: bool,
    pub margins: Margins,
    /// Print background colours and images.
    pub backgrounds: bool,
    pub paper: Paper,
    /// Print the page title and address, the date and page numbers at the edges.
    pub header_footer: bool,
}

impl Default for PdfOptions {
    fn default() -> Self {
        Self { landscape: false, margins: Margins::Normal, backgrounds: false, paper: Paper::A4, header_footer: false }
    }
}

/// Longest page title kept in a file name, in characters.
const MAX_NAME_CHARS: usize = 80;
const FALLBACK_NAME: &str = "pagina";
/// Device names Windows refuses for a file, whatever the extension.
const RESERVED: [&str; 24] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9", "CONIN$", "CONOUT$",
];
/// Superscript digits Windows also treats as COM and LPT port numbers.
const SUPERSCRIPT_DIGITS: [char; 3] = ['\u{00B9}', '\u{00B2}', '\u{00B3}'];
/// Characters Windows does not allow in a file name.
const FORBIDDEN: [char; 9] = ['<', '>', ':', '"', '/', '\\', '|', '?', '*'];
/// Names tried before giving up: `x.pdf`, `x (1).pdf`, ... `x (999).pdf`.
const MAX_ATTEMPTS: u32 = 1000;

/// True when `name` is a Windows device name: the part before the first dot, with spaces and
/// dots trimmed, is CON, PRN, AUX, NUL, COM1-9, LPT1-9, CONIN$, CONOUT$ or COM/LPT with a
/// superscript digit, in any letter case.
pub fn is_reserved_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").trim_matches(|c: char| c == '.' || c.is_whitespace());
    let upper = stem.to_uppercase();
    RESERVED.contains(&upper.as_str())
        || ["COM", "LPT"].iter().any(|port| upper.strip_prefix(port).is_some_and(|rest| rest.chars().count() == 1 && rest.chars().all(|c| SUPERSCRIPT_DIGITS.contains(&c))))
}

fn pdf_stem(title: &str) -> String {
    let cleaned: String = title.chars().map(|c| if c.is_control() || FORBIDDEN.contains(&c) { ' ' } else { c }).collect();
    let words = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let bounded: String = words.chars().take(MAX_NAME_CHARS).collect();
    let stem = bounded.trim_matches(|c: char| c == '.' || c.is_whitespace());
    if stem.is_empty() || is_reserved_name(stem) { FALLBACK_NAME.to_string() } else { stem.to_string() }
}

/// Claims a free path for the PDF of `title` in `dir` by creating an empty file there, so
/// nothing can take the name between now and the save. Only "already exists" moves on to the
/// next name; any other error (folder not writable, ...) or `MAX_ATTEMPTS` names in use gives `None`.
pub fn reserve_pdf(dir: &Path, title: &str) -> Option<PathBuf> {
    if dir.as_os_str().is_empty() || !dir.is_dir() {
        return None;
    }
    let stem = pdf_stem(title);
    for attempt in 0..MAX_ATTEMPTS {
        let name = if attempt == 0 { format!("{stem}.pdf") } else { format!("{stem} ({attempt}).pdf") };
        let path = dir.join(name);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(_) => return Some(path),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(_) => return None,
        }
    }
    None
}

/// Why a PDF save could not start.
#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The page cannot be printed: not a Chromium tab, hibernated, agent tab or reader view.
    Engine,
    /// No file could be created in the Downloads folder.
    Folder,
}

/// Toast text for a saved PDF: the file name only, never the full path.
pub fn saved_message(path: &Path) -> String {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    format!("PDF salvo em Downloads: {name}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pdf_name(title: &str) -> String {
        format!("{}.pdf", pdf_stem(title))
    }

    #[test]
    fn titles_become_safe_file_names() {
        assert_eq!(pdf_name("Rust: a linguagem / guia?"), "Rust a linguagem guia.pdf");
        assert_eq!(pdf_name("  ..evil..  "), "evil.pdf");
        assert_eq!(pdf_name("../../Windows/System32"), "Windows System32.pdf");
        assert_eq!(pdf_name("a\u{0}b\nc"), "a b c.pdf");
    }

    #[test]
    fn empty_or_reserved_titles_use_the_fallback() {
        for title in ["", "   ", "???", "con", "NUL", "...", "lpt1"] {
            assert_eq!(pdf_name(title), "pagina.pdf", "{title}");
        }
        assert_eq!(pdf_name("console"), "console.pdf");
    }

    #[test]
    fn margins_are_in_inches_and_shrink() {
        assert!(Margins::Normal.inches() > Margins::Small.inches() && Margins::Small.inches() > Margins::None.inches());
        assert_eq!(Margins::None.inches(), 0.0);
        assert!(!PdfOptions::default().landscape && !PdfOptions::default().backgrounds && !PdfOptions::default().header_footer);
    }

    #[test]
    fn paper_sizes_are_upright_and_distinct() {
        for paper in [Paper::A4, Paper::Letter, Paper::Legal] {
            let (w, h) = paper.inches();
            assert!(w < h, "{paper:?} is taller than wide");
        }
        assert!(Paper::Legal.inches().1 > Paper::Letter.inches().1);
        assert_ne!(Paper::A4.inches(), Paper::Letter.inches());
        assert_eq!(PdfOptions::default().paper, Paper::A4);
    }

    #[test]
    fn device_names_are_reserved_by_their_stem() {
        for name in ["CON", "con.txt", " Nul .pdf", "aux.", "COM1", "com9.x.y", "LPT3", "CONIN$", "conout$.pdf", "COM\u{00B9}", "lpt\u{00B2}.pdf", "COM\u{00B3}"] {
            assert!(is_reserved_name(name), "{name}");
        }
        for name in ["COM0", "COM10", "console", "com", "LPT", "my con", "CON x", "COM\u{00B9}\u{00B2}", "doc.con"] {
            assert!(!is_reserved_name(name), "{name}");
        }
        assert_eq!(pdf_name("con.txt"), "pagina.pdf");
        assert_eq!(pdf_name("COM\u{00B2}"), "pagina.pdf");
    }

    #[test]
    fn an_error_other_than_exists_gives_up_instead_of_looping() {
        let dir = std::env::temp_dir().join(format!("godri-pdf-err-{}", std::process::id()));
        // A folder where the file would go: creating a file there fails, not with "already exists".
        std::fs::create_dir_all(dir.join("Doc.pdf")).unwrap();
        assert_eq!(reserve_pdf(&dir, "Doc"), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn reserving_stops_after_the_attempt_cap() {
        let dir = std::env::temp_dir().join(format!("godri-pdf-cap-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Doc.pdf"), b"").unwrap();
        for n in 1..MAX_ATTEMPTS {
            std::fs::write(dir.join(format!("Doc ({n}).pdf")), b"").unwrap();
        }
        assert_eq!(reserve_pdf(&dir, "Doc"), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn long_titles_are_cut() {
        let name = pdf_name(&"x".repeat(500));
        assert_eq!(name.chars().count(), MAX_NAME_CHARS + 4);
        assert!(name.ends_with(".pdf"));
    }

    #[test]
    fn reserving_never_reuses_a_name() {
        let dir = std::env::temp_dir().join(format!("godri-pdf-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let first = reserve_pdf(&dir, "Doc").unwrap();
        let second = reserve_pdf(&dir, "Doc").unwrap();
        assert_eq!(first.file_name().unwrap(), "Doc.pdf");
        assert_eq!(second.file_name().unwrap(), "Doc (1).pdf");
        std::fs::write(&first, b"keep").unwrap();
        let third = reserve_pdf(&dir, "Doc").unwrap();
        assert_eq!(std::fs::read(&first).unwrap(), b"keep");
        assert_eq!(third.file_name().unwrap(), "Doc (2).pdf");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_missing_folder_reserves_nothing() {
        assert_eq!(reserve_pdf(Path::new(""), "Doc"), None);
        assert_eq!(reserve_pdf(Path::new("C:/definitely/not/here"), "Doc"), None);
    }

    #[test]
    fn the_toast_names_only_the_file() {
        assert_eq!(saved_message(Path::new("C:/Users/x/Downloads/Doc.pdf")), "PDF salvo em Downloads: Doc.pdf");
    }
}
