//! Embeds every file under `ui/` into the binary as a `UI_FILES` table and
//! generates `js/icons.js` from the canonical `icons/icons.txt` table.
//! On Windows it also links the icon, version and manifest resources.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=ui");
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("out dir"));
    let icons_source = manifest.join("..").join("icons").join("icons.txt");
    println!("cargo:rerun-if-changed={}", icons_source.display());
    let icons_js = icons_js_from_canonical(&icons_source, &out_dir);

    let root = manifest.join("ui");
    let mut files = Vec::new();
    collect(&root, &root, &mut files);
    files.sort();
    // Replace any checked-in js/icons.js with the generated module.
    files.retain(|(relative, _)| relative.as_str() != "js/icons.js");
    files.push((
        "js/icons.js".to_string(),
        icons_js.to_string_lossy().into_owned(),
    ));
    files.sort();

    let version = std::env::var("GODRI_VERSION")
        .or_else(|_| std::env::var("CARGO_PKG_VERSION"))
        .expect("package version");
    println!("cargo:rustc-env=GODRI_BUILD_VERSION={version}");

    let mut out = String::from("/// Every file under `ui/`, as (relative path with `/`, bytes).\n");
    out.push_str("pub static UI_FILES: &[(&str, &[u8])] = &[\n");
    for (relative, absolute) in &files {
        let _ = writeln!(out, "    ({relative:?}, include_bytes!({absolute:?})),");
    }
    out.push_str("];\n");
    let dest = out_dir.join("ui_files.rs");
    std::fs::write(dest, out).expect("write ui_files.rs");

    embed_windows_resources(&manifest, &out_dir, &version);
}

/// Declares no DPI settings: winit sets DPI awareness at runtime.
const APP_MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
    </application>
  </compatibility>
</assembly>
"#;

/// Gives the Windows executable its icon, version info and manifest. A missing
/// resource compiler only warns: the browser works without them.
fn embed_windows_resources(manifest: &Path, out_dir: &Path, version: &str) {
    println!("cargo:rerun-if-env-changed=RC");
    println!("cargo:rerun-if-env-changed=GODRI_VERSION");
    let is_release = std::env::var_os("GODRI_VERSION").is_some();
    let icon = manifest.join("assets").join("godri.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        println!("cargo:warning=not a Windows target: no icon or version resource");
        return;
    }
    let Some(rc) = std::env::var_os("RC").map(PathBuf::from).or_else(find_rc) else {
        if is_release {
            panic!("release build needs rc.exe: set RC or install the Windows SDK");
        }
        println!("cargo:warning=rc.exe not found (set RC): no icon or version resource");
        return;
    };

    std::fs::write(out_dir.join("godri.manifest"), APP_MANIFEST).expect("write godri.manifest");
    let script = out_dir.join("godri.rc");
    std::fs::write(&script, resource_script(&icon, version)).expect("write godri.rc");

    let res = out_dir.join("godri.res");
    let status = std::process::Command::new(&rc)
        .current_dir(out_dir)
        .args(["/nologo", "/fo"])
        .arg(&res)
        .arg(&script)
        .status();
    match status {
        Ok(status) if status.success() => println!("cargo:rustc-link-arg-bins={}", res.display()),
        other => {
            if is_release {
                panic!("release build needs rc.exe: set RC or install the Windows SDK");
            }
            println!("cargo:warning={} failed ({other:?}): no icon or version resource", rc.display());
        }
    }
}

/// `rc.exe` from the newest installed Windows 10/11 SDK.
fn find_rc() -> Option<PathBuf> {
    let program_files = PathBuf::from(std::env::var_os("ProgramFiles(x86)")?);
    let bin = program_files.join("Windows Kits").join("10").join("bin");
    std::fs::read_dir(bin)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let version: Vec<u32> = name.to_str()?.split('.').map(str::parse).collect::<Result<_, _>>().ok()?;
            let rc = entry.path().join("x64").join("rc.exe");
            rc.is_file().then_some((version, rc))
        })
        .max()
        .map(|(_, rc)| rc)
}

/// The `.rc` source: icon 1, manifest 1 and `VERSIONINFO` for `version` (semver).
fn resource_script(icon: &Path, version: &str) -> String {
    assert!(
        version.chars().all(|c| c.is_ascii_alphanumeric() || ".-+".contains(c)),
        "invalid version: {version:?}"
    );
    let mut parts = version.split(['-', '+']).next().unwrap_or_default().split('.');
    let [major, minor, patch] = [(); 3].map(|()| {
        parts.next().and_then(|part| part.parse::<u16>().ok()).expect("version must be X.Y.Z")
    });
    let flags = if version.contains('-') { "0x2L" } else { "0x0L" };
    let icon = icon.to_string_lossy().replace('\\', "/");
    format!(
        r#"1 ICON "{icon}"
1 24 "godri.manifest"
1 VERSIONINFO
FILEVERSION {major},{minor},{patch},0
PRODUCTVERSION {major},{minor},{patch},0
FILEFLAGSMASK 0x3fL
FILEFLAGS {flags}
FILEOS 0x40004L
FILETYPE 0x1L
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "CompanyName", "Godri"
      VALUE "FileDescription", "Godri"
      VALUE "Comments", "Hybrid browser: Servo when it can, Chromium when it must"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "godri"
      VALUE "OriginalFilename", "godri.exe"
      VALUE "ProductName", "Godri"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    )
}

/// Parses the canonical TSV icon table and writes the generated JS module.
fn icons_js_from_canonical(source: &Path, out_dir: &Path) -> PathBuf {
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

    let mut js = String::from(
        "(function (T) {\n  \"use strict\";\n  /* Generated from icons/icons.txt by build.rs. Original 24x24 vector art, 1.6-unit round strokes, currentColor. */\n  const P = {\n",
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
