//! Embeds every file under `ui/` into the binary as a `UI_FILES` table and generates
//! both icon renderers from the canonical `icons/icons.txt` source.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=ui");
    println!("cargo:rerun-if-changed=icons/icons.txt");
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("out dir"));
    let icons = icons_from_canonical(&manifest.join("icons").join("icons.txt"), &out_dir);
    let root = manifest.join("ui");
    let mut files = Vec::new();
    collect(&root, &root, &mut files);
    files.sort();
    files.retain(|(relative, _)| relative != "js/icons.js");
    files.push(("js/icons.js".to_string(), icons.to_string_lossy().into_owned()));
    files.sort();
    let mut out = String::from("/// Every file under `ui/`, as (relative path with `/`, bytes).\n");
    out.push_str("pub static UI_FILES: &[(&str, &[u8])] = &[\n");
    for (relative, absolute) in &files {
        let _ = writeln!(out, "    ({relative:?}, include_bytes!({absolute:?})),");
    }
    out.push_str("];\n");
    let dest = out_dir.join("ui_files.rs");
    std::fs::write(dest, out).expect("write ui_files.rs");
}

/// Parses the canonical TSV icon table and writes the generated Rust table and JS module.
fn icons_from_canonical(source: &Path, out_dir: &Path) -> PathBuf {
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
        entries.push((name, path));
    }
    let mut rust = String::from("/// Generated from `icons/icons.txt` by `build.rs`.\n");
    rust.push_str("pub static ICON_PATHS: &[(&str, &str)] = &[\n");
    for (name, path) in &entries {
        let _ = writeln!(rust, "    ({name:?}, {path:?}),");
    }
    rust.push_str("];\n");
    std::fs::write(out_dir.join("icon_paths.rs"), rust).expect("write icon_paths.rs");

    let mut js = String::from(
        "(function (T) {\n  \"use strict\";\n  /* Generated from app/icons/icons.txt by build.rs. Original 24x24 vector art, 1.6-unit round strokes, currentColor. */\n  const P = {\n",
    );
    for (name, path) in &entries {
        let _ = writeln!(js, "    {name}: \"{path}\",");
    }
    js.push_str(
        "  };\n  function icon(name, size, cls) {\n    const s = document.createElement(\"span\");\n    s.className = \"ico\" + (cls ? \" \" + cls : \"\");\n    const px = size || 16;\n    const rem = px / 16 + \"rem\";\n    s.style.width = rem;\n    s.style.height = rem;\n    const sw = Math.max(1.6, 24 / px);\n    s.innerHTML = '<svg viewBox=\"0 0 24 24\" width=\"100%\" height=\"100%\" aria-hidden=\"true\" stroke-width=\"' + sw + '\"><path d=\"' + (P[name] || P.info) + '\"/></svg>';\n    return s;\n  }\n  T.icon = icon;\n  T.iconNames = Object.keys(P);\n})((window.T = window.T || {}));\n",
    );
    let dest = out_dir.join("icons.js");
    std::fs::write(&dest, js).expect("write icons.js");
    dest
}

/// Walks `dir`, pushing (relative `/` path, absolute path) for each file.
fn collect(root: &Path, dir: &Path, files: &mut Vec<(String, String)>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(root, &path, files);
            continue;
        }
        let Ok(relative) = path.strip_prefix(root) else { continue };
        let relative = relative.to_string_lossy().replace('\\', "/");
        files.push((relative, path.to_string_lossy().into_owned()));
        println!("cargo:rerun-if-changed={}", path.display());
    }
}
