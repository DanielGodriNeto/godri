//! Generates `OUT_DIR/icon_paths.rs` from the canonical `icons/icons.txt` table.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let source = manifest.join("..").join("icons").join("icons.txt");
    println!("cargo:rerun-if-changed={}", source.display());
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("out dir"));
    let entries = parse_canonical(&source);

    let mut rust = String::from("/// Generated from `icons/icons.txt` by `build.rs`.\n");
    rust.push_str("pub static ICON_PATHS: &[(&str, &str)] = &[\n");
    for (name, path) in &entries {
        let _ = writeln!(rust, "    ({name:?}, {path:?}),");
    }
    rust.push_str("];\n");
    std::fs::write(out_dir.join("icon_paths.rs"), rust).expect("write icon_paths.rs");
}

fn parse_canonical(source: &Path) -> Vec<(String, String)> {
    let text = std::fs::read_to_string(source).expect("read icons/icons.txt");
    let mut entries = Vec::new();
    for (line_no, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((name, path)) = line.split_once('\t') else {
            panic!("icons/icons.txt:{}: expected name<TAB>path", line_no + 1);
        };
        let (name, path) = (name.trim(), path.trim());
        if name.is_empty() || path.is_empty() {
            panic!("icons/icons.txt:{}: empty name or path", line_no + 1);
        }
        entries.push((name.to_string(), path.to_string()));
    }
    entries
}
