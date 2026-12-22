#!/usr/bin/env python3
"""Writes THIRD-PARTY-NOTICES.txt for the crates linked into godri.exe. Stdlib only.

Reads `cargo metadata --offline --locked` for the godri package on
x86_64-pc-windows-msvc (normal dependencies; dev and build ones do not ship) and
copies the LICENSE/COPYING/NOTICE files found in each crate, including vendored
subfolders. Identical texts appear once. Nothing is invented: crates without a
text are listed as such.
"""
import argparse
import json
import pathlib
import re
import subprocess

TARGET = "x86_64-pc-windows-msvc"
NAMES = re.compile(r"^(licen[cs]e|copying|copyright|notice|unlicense)([-._].*)?$", re.I)
CODE = {".rs", ".py", ".js", ".c", ".cc", ".cpp", ".h", ".hpp", ".sh", ".json", ".toml", ".in"}


def metadata(manifest):
    cmd = ["cargo", "metadata", "--offline", "--locked", "--format-version", "1",
           "--filter-platform", TARGET, "--manifest-path", str(manifest)]
    run = subprocess.run(cmd, capture_output=True, encoding="utf-8",
                         creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
    if run.returncode:
        raise SystemExit(f"cargo metadata failed:\n{run.stderr}")
    return json.loads(run.stdout)


def shipped(meta, root_name):
    """Third-party packages reachable from `root_name` through normal dependencies."""
    packages = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    todo = [i for i in meta["workspace_members"] if packages[i]["name"] == root_name]
    if not todo:
        raise SystemExit(f"package {root_name} not found in the workspace")
    seen = set()
    while todo:
        current = todo.pop()
        if current in seen:
            continue
        seen.add(current)
        for dep in nodes[current]["deps"]:
            if any(kind["kind"] is None for kind in dep["dep_kinds"]):
                todo.append(dep["pkg"])
    own = set(meta["workspace_members"])
    return sorted((packages[i] for i in seen - own), key=lambda p: (p["name"], p["version"]))


def texts(package):
    folder = pathlib.Path(package["manifest_path"]).parent
    found = {p for p in folder.rglob("*")
             if p.is_file() and p.suffix.lower() not in CODE
             and (NAMES.match(p.name) or p.parent.name.lower() == "licenses")}
    if package.get("license_file"):
        declared = folder / package["license_file"]
        if declared.is_file():
            found.add(declared)
    for path in sorted(found):
        text = path.read_text(encoding="utf-8", errors="replace")
        text = "\n".join(line.rstrip() for line in text.splitlines()).strip()
        if text:
            yield path.relative_to(folder).as_posix() if path.is_relative_to(folder) else path.name, text


def source(package):
    if (package.get("source") or "").startswith("registry+"):
        return f"https://crates.io/crates/{package['name']}/{package['version']}"
    origin = package.get("source") or package.get("repository")
    return origin or "source location not declared"


def render(packages):
    blocks = {}  # text -> list of "crate version (file)"
    missing, mpl = [], []
    out = ["THIRD-PARTY NOTICES", "",
           f"Godri for Windows links the {len(packages)} third-party Rust crates below.", ""]
    for p in packages:
        label = f"{p['name']} {p['version']}"
        license_name = p.get("license") or "see license file"
        out.append(f"- {label}: {license_name}")
        if "MPL" in license_name.upper():
            mpl.append(f"- {label}: {source(p)}")
        files = list(texts(p))
        if not files:
            missing.append(f"- {label}: {license_name}; {source(p)}")
        for name, text in files:
            blocks.setdefault(text, []).append(f"{label} ({name})")
    if mpl:
        out += ["", "SOURCE CODE OF MPL-LICENSED CRATES", "",
                "The Source Code Form of these crates is available at:", *mpl]
    if missing:
        out += ["", "CRATES THAT SHIP NO LICENSE TEXT IN THEIR PACKAGE", "", *missing]
    out += ["", "LICENSE TEXTS"]
    for text, users in blocks.items():
        out += ["", "=" * 78, "Applies to: " + ", ".join(users), "=" * 78, "", text]
    return "\n".join(out) + "\n", len(missing), len(mpl), len(blocks)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--manifest", default=pathlib.Path(__file__).resolve().parent.parent / "Cargo.toml")
    parser.add_argument("--output", required=True)
    parser.add_argument("--package", default="godri")
    args = parser.parse_args()
    packages = shipped(metadata(args.manifest), args.package)
    text, missing, mpl, unique = render(packages)
    pathlib.Path(args.output).write_text(text, encoding="utf-8", newline="\r\n")
    print(f"crates={len(packages)} unique_texts={unique} mpl={mpl} without_text={missing}")


if __name__ == "__main__":
    main()
