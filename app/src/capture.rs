//! Page-capture helpers that need no WebView2: data URLs for the UI, the
//! rules for where an agent may save a screenshot and where the user's own
//! captures go (`Pictures\Godri`).

use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const MAX_PATH_CHARS: usize = 240;
/// Largest picture the UI may hand back for saving, in bytes.
const MAX_UPLOAD: usize = 16 * 1024 * 1024;
const PNG_MAGIC: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

/// What happens with a finished page capture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    /// Written to the screenshots folder.
    Save,
    /// Given to the UI to crop, then saved.
    Crop,
    /// Given to the UI to put on the clipboard.
    Copy,
}

impl Delivery {
    /// The mode for a `capture` command's flags; cropping wins over copying.
    pub fn from_flags(area: bool, copy: bool) -> Self {
        match (area, copy) {
            (true, _) => Self::Crop,
            (false, true) => Self::Copy,
            (false, false) => Self::Save,
        }
    }

    /// The name the UI's `onCapture` hook receives.
    pub fn ui_mode(self) -> &'static str {
        match self {
            Self::Copy => "copy",
            _ => "crop",
        }
    }
}

/// Encodes `bytes` as standard base64 (`=`-padded) and appends to `out`.
pub fn push_base64(out: &mut String, bytes: &[u8]) {
    out.reserve(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16) | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8) | u32::from(*chunk.get(2).unwrap_or(&0));
        out.push(B64[(n >> 18) as usize & 63] as char);
        out.push(B64[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { B64[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { B64[n as usize & 63] as char } else { '=' });
    }
}

/// `data:<mime>;base64,<bytes>` for handing an image to the UI.
pub fn data_url(mime: &str, bytes: &[u8]) -> String {
    let mut out = String::with_capacity(mime.len() + 13 + bytes.len().div_ceil(3) * 4);
    out.push_str("data:");
    out.push_str(mime);
    out.push_str(";base64,");
    push_base64(&mut out, bytes);
    out
}

/// Checks a screenshot destination: an absolute local `.png` path, with no
/// parent segments, no network share and no alternate data stream.
pub fn check_screenshot_path(text: &str) -> Result<PathBuf, &'static str> {
    let path = Path::new(text);
    let drive_colon = text.char_indices().filter(|&(_, c)| c == ':').map(|(i, _)| i).collect::<Vec<_>>();
    let ok = text.chars().count() <= MAX_PATH_CHARS
        && path.is_absolute()
        && !text.starts_with("\\\\")
        && !text.starts_with("//")
        && drive_colon == [1]
        && !text.chars().any(is_hidden_char)
        && text.split(['\\', '/']).all(|part| !part.is_empty() && part != "." && part != "..")
        && path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("png"))
        && path.file_name().is_some();
    ok.then(|| path.to_path_buf()).ok_or("bad_path")
}

/// Control characters, and Unicode format characters (bidi overrides,
/// zero-width marks) that could make a path display as something else.
fn is_hidden_char(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}' | '\u{00AD}' | '\u{061C}')
}

/// Writes `bytes` to `path`. Without `force` an existing file is never touched.
pub fn save_screenshot(path: &Path, bytes: &[u8], force: bool) -> Result<(), &'static str> {
    let mut options = OpenOptions::new();
    options.write(true);
    if force {
        options.create(true).truncate(true);
    } else {
        options.create_new(true);
    }
    let mut file = options.open(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => "file_exists",
        _ => "write_failed",
    })?;
    file.write_all(bytes).map_err(|_| "write_failed")
}

/// Decodes standard base64 (padding optional). `None` for any other character,
/// a bad length or more than `MAX_UPLOAD` bytes of output.
pub fn decode_base64(text: &str) -> Option<Vec<u8>> {
    let digits = text.trim_end_matches('=').as_bytes();
    if digits.len() % 4 == 1 || digits.len() / 4 * 3 > MAX_UPLOAD {
        return None;
    }
    let mut out = Vec::with_capacity(digits.len() / 4 * 3 + 2);
    for chunk in digits.chunks(4) {
        let mut n = 0u32;
        for &c in chunk {
            n = (n << 6) | B64.iter().position(|&b| b == c)? as u32;
        }
        n <<= 6 * (4 - chunk.len()) as u32;
        let bytes = n.to_be_bytes();
        out.extend_from_slice(&bytes[1..chunk.len()]);
    }
    Some(out)
}

/// A picture an engine read back from its pixels, as the bytes of a PNG file. `None` for an
/// empty picture or when encoding fails.
pub fn encode_png(image: &image::RgbaImage) -> Option<Vec<u8>> {
    if image.width() == 0 || image.height() == 0 {
        return None;
    }
    let mut bytes = Vec::new();
    image.write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png).ok()?;
    Some(bytes)
}

/// True when `bytes` starts like a PNG file.
pub fn is_png(bytes: &[u8]) -> bool {
    bytes.len() > PNG_MAGIC.len() && bytes[..PNG_MAGIC.len()] == PNG_MAGIC
}

/// A local date and time, as the file name shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
}

impl Stamp {
    /// `Godri 2026-12-08 15-30-12`: no colons, so it is a legal Windows name.
    pub fn file_stem(&self) -> String {
        format!(
            "Godri {:04}-{:02}-{:02} {:02}-{:02}-{:02}",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        )
    }
}

/// First `<stem>.png`, `<stem> (2).png`, ... that `exists` does not report.
pub fn free_path(dir: &Path, stem: &str, exists: impl Fn(&Path) -> bool) -> PathBuf {
    let first = dir.join(format!("{stem}.png"));
    if !exists(&first) {
        return first;
    }
    (2u32..)
        .map(|n| dir.join(format!("{stem} ({n}).png")))
        .find(|p| !exists(p))
        .unwrap_or(first)
}

/// The user's local time now.
fn local_stamp() -> Stamp {
    // SAFETY: GetLocalTime only fills the structure it returns.
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    Stamp { year: t.wYear, month: t.wMonth, day: t.wDay, hour: t.wHour, minute: t.wMinute, second: t.wSecond }
}

/// Captures folder: `GODRI_CAPTURE_DIR` when set (bench/tests), else `Pictures\Godri`.
fn shots_dir_in(capture: Option<&std::ffi::OsStr>, userprofile: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    match capture {
        Some(dir) if !dir.is_empty() => Some(PathBuf::from(dir)),
        _ => userprofile.map(|h| PathBuf::from(h).join("Pictures").join("Godri")),
    }
}

fn shots_dir() -> Option<PathBuf> {
    shots_dir_in(std::env::var_os("GODRI_CAPTURE_DIR").as_deref(), std::env::var_os("USERPROFILE").as_deref())
}

/// Saves a PNG the UI made (a cropped capture) as a new file in the user's
/// captures folder; returns the path. The UI never chooses the location.
pub fn save_user_capture(base64: &str) -> Result<PathBuf, &'static str> {
    let bytes = decode_base64(base64).filter(|b| is_png(b)).ok_or("bad_image")?;
    save_png_in(&shots_dir().ok_or("no_folder")?, &bytes)
}

/// Saves page-capture bytes (PNG) as a new file in the captures folder.
pub fn save_page_capture(bytes: &[u8]) -> Result<PathBuf, &'static str> {
    if !is_png(bytes) {
        return Err("bad_image");
    }
    save_png_in(&shots_dir().ok_or("no_folder")?, bytes)
}

fn save_png_in(dir: &Path, bytes: &[u8]) -> Result<PathBuf, &'static str> {
    std::fs::create_dir_all(dir).map_err(|_| "write_failed")?;
    let stem = local_stamp().file_stem();
    let mut path = free_path(dir, &stem, |p| p.exists());
    for _ in 0..3 {
        match save_screenshot(&path, bytes, false) {
            Err("file_exists") => path = free_path(dir, &stem, |p| p.exists()),
            other => return other.map(|()| path),
        }
    }
    Err("write_failed")
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_read_back_picture_becomes_a_png_that_decodes_to_the_same_pixels() {
        let mut picture = image::RgbaImage::new(3, 2);
        for (x, y, pixel) in picture.enumerate_pixels_mut() {
            *pixel = image::Rgba([x as u8 * 80, y as u8 * 100, 7, 255 - x as u8]);
        }
        let bytes = encode_png(&picture).expect("encodes");
        assert!(is_png(&bytes));
        let back = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png).expect("decodes").to_rgba8();
        assert_eq!(back, picture);
    }

    #[test]
    fn an_empty_picture_is_not_encoded() {
        assert_eq!(encode_png(&image::RgbaImage::new(0, 4)), None);
        assert_eq!(encode_png(&image::RgbaImage::new(4, 0)), None);
    }

    use super::*;

    #[test]
    fn delivery_follows_the_flags() {
        assert_eq!(Delivery::from_flags(false, false), Delivery::Save);
        assert_eq!(Delivery::from_flags(true, false), Delivery::Crop);
        assert_eq!(Delivery::from_flags(true, true), Delivery::Crop);
        assert_eq!(Delivery::from_flags(false, true), Delivery::Copy);
        assert_eq!(Delivery::Copy.ui_mode(), "copy");
        assert_eq!(Delivery::Crop.ui_mode(), "crop");
    }

    #[test]
    fn base64_matches_known_vectors() {
        assert_eq!(data_url("x/y", b""), "data:x/y;base64,");
        assert_eq!(data_url("x/y", b"f"), "data:x/y;base64,Zg==");
        assert_eq!(data_url("x/y", b"fo"), "data:x/y;base64,Zm8=");
        assert_eq!(data_url("x/y", b"foo"), "data:x/y;base64,Zm9v");
        assert_eq!(data_url("x/y", b"foobar"), "data:x/y;base64,Zm9vYmFy");
    }

    #[test]
    fn accepts_absolute_png_paths() {
        assert!(check_screenshot_path(r"C:\Users\a\shots\page.png").is_ok());
        assert!(check_screenshot_path(r"D:\x.PNG").is_ok());
    }

    #[test]
    fn rejects_unsafe_paths() {
        for bad in [
            "page.png",
            r"shots\page.png",
            r"C:\a\..\b.png",
            r"\server\share\a.png",
            r"C:\a\b.png:stream",
            r"C:\a\b.txt",
            r"C:\a\b",
            r"C:\a\.\b.png",
            r"\a\b.png",
            r"C:\a\\b.png",
            "C:\\a\\\u{202E}gnp.exe.png",
            "C:\\a\\b\u{200B}.png",
            "",
        ] {
            assert_eq!(check_screenshot_path(bad), Err("bad_path"), "{bad}");
        }
        assert!(check_screenshot_path(&format!(r"C:\{}.png", "a".repeat(300))).is_err());
    }

    #[test]
    fn base64_round_trips_and_rejects_garbage() {
        for sample in [&b""[..], b"f", b"fo", b"foo", b"foobar", &[0u8, 255, 128, 7, 9][..]] {
            let encoded = data_url("x/y", sample);
            assert_eq!(decode_base64(&encoded["data:x/y;base64,".len()..]).as_deref(), Some(sample));
        }
        assert_eq!(decode_base64("Zm9v\n"), None);
        assert_eq!(decode_base64("Zm9*"), None);
        assert_eq!(decode_base64("Z"), None);
        assert_eq!(decode_base64("Zm9vY"), None);
    }

    #[test]
    fn only_png_bytes_count_as_png() {
        assert!(is_png(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 1]));
        assert!(!is_png(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]));
        assert!(!is_png(b"GIF89a....."));
        assert!(!is_png(b""));
    }

    #[test]
    fn file_names_are_legal_and_never_collide() {
        let stamp = Stamp { year: 2026, month: 12, day: 8, hour: 9, minute: 5, second: 3 };
        assert_eq!(stamp.file_stem(), "Godri 2026-12-08 09-05-03");
        let dir = Path::new("x");
        let taken = [dir.join("a.png"), dir.join("a (2).png")];
        assert_eq!(free_path(dir, "a", |p| taken.contains(&p.to_path_buf())), dir.join("a (3).png"));
        assert_eq!(free_path(dir, "b", |_| false), dir.join("b.png"));
    }

    #[test]
    fn capture_dir_env_overrides_pictures() {
        let env = std::ffi::OsStr::new(r"C:\bench\shots");
        assert_eq!(shots_dir_in(Some(env), Some(std::ffi::OsStr::new(r"C:\Users\u"))), Some(PathBuf::from(r"C:\bench\shots")));
        assert_eq!(shots_dir_in(None, Some(std::ffi::OsStr::new(r"C:\Users\u"))), Some(PathBuf::from(r"C:\Users\u").join("Pictures").join("Godri")));
        assert_eq!(shots_dir_in(Some(std::ffi::OsStr::new("")), None), None);
    }

    #[test]
    fn saving_twice_makes_two_files() {
        let dir = std::env::temp_dir().join(format!("godri-cap-{}", std::process::id()));
        let png = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0];
        let one = save_png_in(&dir, &png).unwrap();
        let two = save_png_in(&dir, &png).unwrap();
        assert_ne!(one, two);
        assert_eq!(std::fs::read(&two).unwrap(), png);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn never_overwrites_without_force() {
        let dir = std::env::temp_dir().join(format!("godri-shot-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.png");
        save_screenshot(&file, b"one", false).unwrap();
        assert_eq!(save_screenshot(&file, b"two", false), Err("file_exists"));
        assert_eq!(std::fs::read(&file).unwrap(), b"one");
        save_screenshot(&file, b"two", true).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"two");
        assert_eq!(save_screenshot(&dir.join("missing").join("b.png"), b"x", false), Err("write_failed"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
